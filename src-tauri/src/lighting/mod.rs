//! AlienFX lighting: find the lighting controllers, name their lights, and apply colors.
//!
//! Known models get a named light map. Unknown models get numbered lights until the user runs
//! the light setup (`setup`), which flashes each one and asks what it is; effects wait for it.

pub mod hid;
pub mod effects;
pub mod protocol;
pub mod setup;

use crate::activity;
use crate::settings::{LightRole, LightingSetting, Settings};
use anyhow::{anyhow, Result};
use protocol::{v4, v5, v6, Api, Rgb};
use serde::Serialize;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Serialize)]
pub struct LightInfo {
    pub id: u8,
    pub name: String,
    pub keyboard: bool,
    /// The power button: always a steady color, effects leave it alone.
    pub power: bool,
    /// The model's own light map calls it the power button.
    pub map_power: bool,
    /// What the user said it is in the light setup; None = going by map, name and flag.
    pub role: Option<LightRole>,
    /// Keyboard zones: place from the left, when the light setup recorded it.
    pub position: Option<u8>,
    /// Effects leave it on its own color: the power button, or a light that may be it.
    pub steady: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    pub key: String,
    pub name: String,
    pub api: Api,
    /// true when the lights come from a known model map rather than generic numbering
    pub mapped: bool,
    pub lights: Vec<LightInfo>,
    /// Ids that lit nothing in the light setup. Only a new setup shows them.
    pub hidden: Vec<LightInfo>,
    /// Effects are off here until the light setup is done.
    pub needs_setup: bool,
    /// The light flashing right now.
    pub flashing: Option<u8>,
}

/// A light switched on alone so the user can find it.
struct Flash {
    device: String,
    id: u8,
    until: Instant,
}

/// One steady flash, not a blink: the power button glitches when it is written to often.
const FLASH: Duration = Duration::from_secs(2);

struct Device {
    key: String,
    name: String,
    api: Api,
    mapped: bool,
    base: Vec<LightInfo>,
    hid: Option<hid::HidDevice>,
    feature_len: usize,
    v6_ready: bool,
    /// Effects send ~30 frames a second: log a failing send once, not every frame.
    errors: ErrorGate,
    /// v4 brightness already on the device, so frames don't resend it.
    last_brightness: Option<u8>,
}

/// Lets an error through only when it differs from the last one; a success re-arms it.
#[derive(Default)]
pub struct ErrorGate {
    last: Option<String>,
}

impl ErrorGate {
    pub fn report(&mut self, err: Option<&str>) -> bool {
        match err {
            None => {
                self.last = None;
                false
            }
            Some(e) if self.last.as_deref() == Some(e) => false,
            Some(e) => {
                self.last = Some(e.to_string());
                true
            }
        }
    }
}

pub fn light_key(device: &str, id: u8) -> String {
    format!("{device}/{id}")
}

fn named(list: &[(u8, &str, bool)]) -> Vec<LightInfo> {
    list.iter().map(|&(id, name, keyboard)| LightInfo { id, name: name.into(), keyboard, ..Default::default() }).collect()
}

/// Light maps for models we know. `model` is the BIOS product name, e.g. "Alienware m15 R6".
fn known_map(vid: u16, pid: u16, model: &str) -> Option<Vec<LightInfo>> {
    let m = model.to_ascii_lowercase();
    match (vid, pid) {
        (0x187C, 0x0550) if m.contains("m15 r6") || m.contains("m15 r5") => Some(named(&[
            (0, "Back right", false),
            (1, "Back left", false),
            (2, "Power button", false),
            (3, "Alien head", false),
            (4, "Keyboard left", true),
            (5, "Keyboard center-left", true),
            (6, "Keyboard center-right", true),
            (7, "Keyboard right", true),
        ])),
        _ => None,
    }
}

fn generic_map(api: Api) -> Vec<LightInfo> {
    match api {
        Api::V5 => (0..4).map(|i| LightInfo { id: i, name: format!("Keyboard zone {}", i + 1), keyboard: true, ..Default::default() }).collect(),
        Api::V4 | Api::V6 => (0..8).map(|i| LightInfo { id: i, name: format!("Light {}", i + 1), keyboard: false, ..Default::default() }).collect(),
    }
}

/// Brightness after one press of the brightness key: off → 50 → 100 → off; from a level
/// between steps, the next step up.
pub fn next_brightness(cur: u8) -> u8 {
    [50, 100].into_iter().find(|s| *s > cur).unwrap_or(0)
}

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub struct Lighting {
    devices: Vec<Device>,
    last: Option<LightingSetting>,
    flash: Option<Flash>,
    pub simulated: bool,
}

impl Lighting {
    /// `ALIEN_PANEL_SIMULATE=unmapped` simulates a model without a light map.
    pub fn discover(simulated: bool, model: &str) -> Self {
        let mut devices = Vec::new();
        if simulated {
            devices.push(simulated_device(std::env::var_os("ALIEN_PANEL_SIMULATE").is_some_and(|v| v == "unmapped")));
        } else {
            for info in hid::enumerate(&[0x187C, 0x0D62]) {
                let Some(api) = Api::detect(info.vid, info.usage, info.output_len, info.feature_len) else { continue };
                let key = format!("{:04x}:{:04x}", info.vid, info.pid);
                if devices.iter().any(|d: &Device| d.key == key) {
                    continue; // first matching interface wins
                }
                let hid = match hid::HidDevice::open(&info) {
                    Ok(h) => Some(h),
                    Err(e) => {
                        activity::push(format!("Lighting device {key} found but not usable: {e}"));
                        continue;
                    }
                };
                let map = known_map(info.vid, info.pid, model);
                let name = match api {
                    Api::V5 => "RGB keyboard",
                    _ => "Lighting controller",
                };
                activity::push(format!("Found {name} {key} (AlienFX {api:?})"));
                devices.push(Device {
                    key,
                    name: name.into(),
                    api,
                    mapped: map.is_some(),
                    base: map.unwrap_or_else(|| generic_map(api)),
                    hid,
                    feature_len: info.feature_len as usize,
                    v6_ready: false,
                    errors: ErrorGate::default(),
                    last_brightness: None,
                });
            }
        }
        Self { devices, last: None, flash: None, simulated }
    }

    /// The lights effects animate, in the order they travel. Every profile's effect goes
    /// through here, so a light left out (`steady`) is never animated.
    pub fn order(&self, s: &Settings) -> Vec<String> {
        let lights: Vec<_> = self.devices.iter().map(|d| (d.key.as_str(), lights_of(d, s))).collect();
        travel_order(&lights)
    }

    pub fn views(&self, s: &Settings) -> Vec<DeviceView> {
        self.devices
            .iter()
            .map(|d| DeviceView {
                key: d.key.clone(),
                name: d.name.clone(),
                api: d.api,
                mapped: d.mapped,
                lights: lights_of(d, s),
                hidden: all_lights(d, s).into_iter().filter(is_hidden).collect(),
                needs_setup: setup::needs_setup(d.mapped, d.api, &d.key, s),
                flashing: self.flash.as_ref().filter(|f| f.device == d.key).map(|f| f.id),
            })
            .collect()
    }

    /// Check and store a finished light setup, then show the normal colors again.
    pub fn save_setup(&mut self, device: &str, lights: Vec<setup::SetupLight>, s: &mut Settings) -> Result<(), String> {
        let d = self.devices.iter().find(|d| d.key == device).ok_or("This lighting device is not connected")?;
        let known: Vec<u8> = all_lights(d, s).iter().map(|l| l.id).collect();
        setup::save(s, device, &known, lights)?;
        self.flash = None;
        self.last = None;
        Ok(())
    }

    /// Send colors if they changed since the last call (or `force`). A flashing light is
    /// left alone, unless forced; the colors follow when the flash is over.
    pub fn apply(&mut self, setting: &LightingSetting, s: &Settings, force: bool) {
        if force {
            self.flash = None;
        } else if self.flash.is_some() {
            return;
        }
        if !force && self.last.as_ref() == Some(setting) {
            return;
        }
        self.last = Some(setting.clone());
        if self.simulated {
            return;
        }
        for d in &mut self.devices {
            let lights = lights_of(d, s);
            let mut colors: Vec<(u8, Rgb)> = Vec::new();
            for l in &lights {
                if let Some(c) = setting.colors.get(&light_key(&d.key, l.id)).and_then(|h| parse_hex(h)) {
                    colors.push((l.id, c));
                }
            }
            let ids: Vec<u8> = all_lights(d, s).iter().map(|l| l.id).collect(); // hidden ones go dark
            let result = send(d, &colors, &ids, setting.brightness);
            let err = result.err().map(|e| e.to_string());
            if d.errors.report(err.as_deref()) {
                activity::push(format!("Lighting {}: {}", d.key, err.unwrap_or_default()));
            }
        }
    }

    /// Light up one light, white and alone on its device, so the user can find it. Returns
    /// right away: the engine calls `end_flash` when `flash_until` has passed. A new flash
    /// replaces the one before it.
    pub fn identify(&mut self, device: &str, id: u8, s: &Settings, now: Instant) -> Result<()> {
        let d = self.devices.iter_mut().find(|d| d.key == device).ok_or_else(|| anyhow!("no such device"))?;
        let ids: Vec<u8> = all_lights(d, s).iter().map(|l| l.id).collect();
        if !ids.contains(&id) {
            return Err(anyhow!("no such light"));
        }
        self.last = None; // the next apply puts the normal colors back, also after a failed send
        send(d, &flash_colors(d.api, id, &ids), &ids, 100)?;
        self.flash = Some(Flash { device: device.into(), id, until: now + FLASH });
        Ok(())
    }

    pub fn flash_until(&self) -> Option<Instant> {
        self.flash.as_ref().map(|f| f.until)
    }

    /// Ends a flash that has lasted long enough; true means the normal colors are due.
    pub fn end_flash(&mut self, now: Instant) -> bool {
        let over = self.flash_until().is_some_and(|t| now >= t);
        if over {
            self.flash = None;
        }
        over
    }
}

/// The simulated m15 R6, or a model without a light map.
fn simulated_device(unmapped: bool) -> Device {
    let map = if unmapped { None } else { known_map(0x187C, 0x0550, "Alienware m15 R6") };
    Device {
        key: if unmapped { "187c:0551" } else { "187c:0550" }.into(),
        name: "Lighting controller (simulated)".into(),
        api: Api::V4,
        mapped: map.is_some(),
        base: map.unwrap_or_else(|| generic_map(Api::V4)),
        hid: None,
        feature_len: 0,
        v6_ready: false,
        errors: ErrorGate::default(),
        last_brightness: None,
    }
}

/// Keyboard zones first, left to right as placed in the light setup (else by id), then the
/// other lights by id. Same as `lightOrder` in src/effects.ts; both are tested against
/// tests/light-order.json.
fn travel_order(devices: &[(&str, Vec<LightInfo>)]) -> Vec<String> {
    let mut all: Vec<_> = devices
        .iter()
        .flat_map(|(key, lights)| lights.iter().map(move |l| (key, l)))
        .filter(|(_, l)| !l.power && !l.steady)
        .map(|(key, l)| (!l.keyboard, l.position.unwrap_or(u8::MAX), l.id, light_key(key, l.id)))
        .collect();
    all.sort();
    all.into_iter().map(|(.., k)| k).collect()
}

/// White on one light, the others dark. v4 and v6 sends already clear every light without a
/// color; on v5 each one is told to go dark.
fn flash_colors(api: Api, id: u8, all_ids: &[u8]) -> Vec<(u8, Rgb)> {
    let mut colors = vec![(id, (255, 255, 255))];
    if api == Api::V5 {
        colors.extend(all_ids.iter().filter(|&&i| i != id).map(|&i| (i, (0, 0, 0))));
    }
    colors
}

fn is_hidden(l: &LightInfo) -> bool {
    l.role == Some(LightRole::None)
}

/// The lights in use.
fn lights_of(d: &Device, s: &Settings) -> Vec<LightInfo> {
    all_lights(d, s).into_iter().filter(|l| !is_hidden(l)).collect()
}

/// Every light, with the ones that turned out to light nothing.
fn all_lights(d: &Device, s: &Settings) -> Vec<LightInfo> {
    let mut v = d.base.clone();
    if let Some(extra) = s.extra_lights.get(&d.key) {
        for &id in extra {
            if !v.iter().any(|l| l.id == id) {
                v.push(LightInfo { id, name: format!("Light {}", id + 1), keyboard: false, ..Default::default() });
            }
        }
    }
    let needs_setup = setup::needs_setup(d.mapped, d.api, &d.key, s);
    for l in &mut v {
        setup::resolve(l, s.light_meta.get(&light_key(&d.key, l.id)));
        l.steady = setup::is_steady(l, d.mapped, d.api, needs_setup);
    }
    v.sort_by_key(|l| l.id);
    v
}

fn send(d: &mut Device, colors: &[(u8, Rgb)], all_ids: &[u8], brightness: u8) -> Result<()> {
    let result = try_send(d, colors, all_ids, brightness);
    if result.is_err() {
        d.last_brightness = None; // resend it once the device answers again
    }
    result
}

fn try_send(d: &mut Device, colors: &[(u8, Rgb)], all_ids: &[u8], brightness: u8) -> Result<()> {
    let Some(h) = d.hid.as_ref() else { return Ok(()) };
    match d.api {
        Api::V4 => {
            wait_ready_v4(h);
            for p in v4_reports(colors, all_ids, brightness, d.last_brightness) {
                h.set_output_report(&p)?;
            }
            d.last_brightness = Some(brightness);
        }
        Api::V5 => {
            let len = d.feature_len;
            h.set_feature(&v5::reset(len))?;
            for p in v5::set_colors(len, colors) {
                h.set_feature(&p)?;
            }
            h.set_feature(&v5::apply(len))?;
            h.set_feature(&v5::brightness(len, brightness))?;
        }
        Api::V6 => {
            if !d.v6_ready {
                h.write(&v6::init())?;
                d.v6_ready = true;
            }
            for (c, ids) in v6_groups(colors, all_ids) {
                let mask = ids.iter().filter(|&&i| i < 8).fold(0u8, |m, &i| m | 1 << i);
                h.write(&v6::set_color(mask, c, brightness))?;
            }
        }
    }
    Ok(())
}

/// One v4 lighting program: reset, a color per group, apply, then brightness only when it
/// changed (an effect sends ~30 of these a second).
fn v4_reports(colors: &[(u8, Rgb)], all_ids: &[u8], brightness: u8, last_brightness: Option<u8>) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = v4::reset().into_iter().collect();
    for (c, ids) in group_by_color(colors) {
        out.extend(v4::set_color(&ids, c));
    }
    out.push(v4::apply());
    if last_brightness != Some(brightness) {
        out.extend(v4::brightness(all_ids, brightness));
    }
    out
}

/// v6 only changes the lights it is told about: lights without a color get black, or a
/// light switched off would keep its last color (say, a rainbow wave hue).
fn v6_groups(colors: &[(u8, Rgb)], all_ids: &[u8]) -> Vec<(Rgb, Vec<u8>)> {
    let mut groups = group_by_color(colors);
    let off: Vec<u8> = all_ids.iter().copied().filter(|id| !colors.iter().any(|(c, _)| c == id)).collect();
    if !off.is_empty() {
        groups.push(((0, 0, 0), off));
    }
    groups
}

fn wait_ready_v4(h: &hid::HidDevice) {
    for _ in 0..40 {
        match h.get_input_report(v4::LEN) {
            Some(b) if b.get(2) == Some(&v4::BUSY) => sleep(Duration::from_millis(5)),
            _ => return,
        }
    }
}

fn group_by_color(colors: &[(u8, Rgb)]) -> Vec<(Rgb, Vec<u8>)> {
    let mut groups: Vec<(Rgb, Vec<u8>)> = Vec::new();
    for &(id, c) in colors {
        match groups.iter_mut().find(|g| g.0 == c) {
            Some(g) => g.1.push(id),
            None => groups.push((c, vec![id])),
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_button_is_known_by_map_or_by_name() {
        use crate::settings::LightMeta;
        let l = Lighting::discover(true, "Alienware m15 R6");
        let mut s = Settings::default();
        let name = |n: &str| LightMeta { name: Some(n.into()), ..Default::default() };
        s.light_meta.insert("187c:0550/2".into(), name("Corner"));
        assert!(!l.order(&s).contains(&"187c:0550/2".to_string()), "renaming it doesn't make it animate");
        s.light_meta.insert("187c:0550/3".into(), name("My POWER light"));
        assert!(!l.order(&s).contains(&"187c:0550/3".to_string()), "named by the user on an unmapped model");
    }

    #[test]
    fn errors_are_logged_once_until_they_change() {
        let mut g = ErrorGate::default();
        assert!(g.report(Some("busy")));
        assert!(!g.report(Some("busy")), "same error, every frame: logged once");
        assert!(g.report(Some("gone")));
        assert!(!g.report(None));
        assert!(g.report(Some("gone")), "after a success the next error is news again");
    }

    #[test]
    fn v6_blanks_lights_without_color() {
        let groups = v6_groups(&[(0, (255, 0, 0))], &[0, 1, 2]);
        assert!(groups.contains(&((255, 0, 0), vec![0])));
        assert!(groups.contains(&((0, 0, 0), vec![1, 2])));
    }

    #[test]
    fn v4_skips_unchanged_brightness() {
        let colors = [(4, (255, 0, 0)), (5, (0, 255, 0))];
        let fresh = v4_reports(&colors, &[4, 5], 80, None);
        let same = v4_reports(&colors, &[4, 5], 80, Some(80));
        let changed = v4_reports(&colors, &[4, 5], 50, Some(80));
        assert_eq!(fresh.len(), same.len() + 1);
        assert_eq!(fresh.len(), changed.len());
    }

    #[test]
    fn order_puts_keyboard_first_left_to_right() {
        let l = Lighting::discover(true, "Alienware m15 R6");
        let o = l.order(&Settings::default());
        let ids: Vec<&str> = o.iter().map(|k| k.rsplit('/').next().unwrap()).collect();
        assert_eq!(ids, ["4", "5", "6", "7", "0", "1", "3"], "the power button (2) takes no part in effects");
        assert!(o[0].starts_with("187c:0550/"));
    }

    fn simulator(unmapped: bool) -> Lighting {
        Lighting { devices: vec![simulated_device(unmapped)], last: None, flash: None, simulated: true }
    }

    /// Finishes the setup of the simulated unmapped device: 0 power, 1 and 4 keyboard (4 on
    /// the left), 2 unused, 3 head, 5 skipped, 6 and 7 back.
    fn finish_setup(l: &mut Lighting, s: &mut Settings) {
        use LightRole::*;
        let roles = [Some(Power), Some(Keyboard), Some(None), Some(Head), Some(Keyboard), Option::None, Some(Back), Some(Back)];
        let lights = roles
            .into_iter()
            .zip(0u8..)
            .map(|(role, id)| setup::SetupLight { id, role, name: Option::None, position: (role == Some(Keyboard)).then_some(8 - id) })
            .collect();
        l.save_setup("187c:0551", lights, s).unwrap();
    }

    #[test]
    fn order_matches_the_cases_shared_with_the_preview() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../../tests/light-order.json")).unwrap();
        for c in cases.as_array().unwrap() {
            let devices: Vec<(&str, Vec<LightInfo>)> = c["devices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| {
                    let light = |l: &serde_json::Value| LightInfo {
                        id: l["id"].as_u64().unwrap() as u8,
                        keyboard: l["keyboard"] == true,
                        power: l["power"] == true,
                        steady: l["steady"] == true,
                        position: l["position"].as_u64().map(|p| p as u8),
                        ..Default::default()
                    };
                    (d["key"].as_str().unwrap(), d["lights"].as_array().unwrap().iter().map(light).collect())
                })
                .collect();
            let want: Vec<&str> = c["order"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
            assert_eq!(travel_order(&devices), want, "{}", c["name"]);
        }
    }

    #[test]
    fn no_effects_on_an_unmapped_device_until_setup_is_done() {
        let mut l = simulator(true);
        let mut s = Settings::default();
        s.light_meta.insert("187c:0551/4".into(), crate::settings::LightMeta { keyboard: Some(true), ..Default::default() });
        assert!(l.views(&s)[0].needs_setup);
        assert!(l.order(&s).is_empty());
        finish_setup(&mut l, &mut s);
        assert!(!l.views(&s)[0].needs_setup);
        let ids: Vec<String> = l.order(&s).iter().map(|k| k.rsplit('/').next().unwrap().to_string()).collect();
        assert_eq!(ids, ["4", "1", "3", "6", "7"], "no power button (0), unused (2) or skipped light (5)");
    }

    #[test]
    fn a_gated_effect_shows_the_static_colors() {
        use crate::settings::{Effect, EffectKind};
        let l = simulator(true);
        let mut light = LightingSetting::default();
        light.colors.insert("187c:0551/0".into(), "#ff0000".into());
        for kind in [EffectKind::Breathing, EffectKind::Cycle, EffectKind::Morph, EffectKind::Wave] {
            light.effect = Effect { kind, ..Default::default() };
            let f = effects::frame(&light, &l.order(&Settings::default()), 700);
            assert_eq!(f.colors, light.colors, "{kind:?}");
        }
    }

    #[test]
    fn unused_lights_are_hidden_but_can_be_set_up_again() {
        let mut l = simulator(true);
        let mut s = Settings::default();
        finish_setup(&mut l, &mut s);
        let v = &l.views(&s)[0];
        assert_eq!(v.lights.len(), 7);
        assert_eq!(v.hidden.iter().map(|l| l.id).collect::<Vec<_>>(), [2]);
        assert!(l.identify("187c:0551", 2, &s, Instant::now()).is_ok());
    }

    #[test]
    fn mapped_device_is_not_gated() {
        let l = simulator(false);
        let v = &l.views(&Settings::default())[0];
        assert!(v.mapped && !v.needs_setup && v.hidden.is_empty());
        assert!(v.lights.iter().all(|l| l.steady == l.power && l.role.is_none()));
    }

    #[test]
    fn nothing_overwrites_a_flash_until_it_is_over() {
        let mut l = simulator(true);
        let s = Settings::default();
        let colors = LightingSetting::default();
        let t0 = Instant::now();
        l.apply(&colors, &s, false);
        l.identify("187c:0551", 3, &s, t0).unwrap();
        assert_eq!(l.views(&s)[0].flashing, Some(3));
        l.apply(&colors, &s, false);
        assert_eq!(l.last, None, "held back");
        assert!(!l.end_flash(t0 + FLASH / 2));
        l.identify("187c:0551", 4, &s, t0 + FLASH / 2).unwrap();
        assert!(!l.end_flash(t0 + FLASH), "a new flash starts over");
        assert_eq!(l.views(&s)[0].flashing, Some(4));
        assert!(l.end_flash(t0 + 2 * FLASH));
        assert!(!l.end_flash(t0 + 2 * FLASH), "reported once");
        l.apply(&colors, &s, false);
        assert_eq!(l.last, Some(colors), "the same colors are sent again");
    }

    #[test]
    fn a_failed_flash_sends_the_brightness_again() {
        let mut l = simulator(false);
        l.devices[0].hid = Some(hid::HidDevice::broken());
        l.devices[0].last_brightness = Some(80);
        assert!(l.identify("187c:0550", 3, &Settings::default(), Instant::now()).is_err());
        assert_eq!(l.devices[0].last_brightness, None);
        assert!(l.flash_until().is_none());
    }

    #[test]
    fn quitting_ends_a_flash() {
        let mut l = simulator(false);
        let s = Settings::default();
        l.identify("187c:0550", 3, &s, Instant::now()).unwrap();
        l.apply(&LightingSetting::default(), &s, true);
        assert!(l.flash_until().is_none() && l.last.is_some());
    }

    #[test]
    fn unknown_lights_and_devices_are_refused() {
        let mut l = simulator(false);
        let mut s = Settings::default();
        assert!(l.identify("187c:0550", 99, &s, Instant::now()).is_err());
        assert!(l.identify("nope", 0, &s, Instant::now()).is_err());
        assert!(l.save_setup("nope", Vec::new(), &mut s).is_err());
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn v5_flash_tells_the_other_zones_to_go_dark() {
        assert_eq!(flash_colors(Api::V4, 1, &[0, 1]), [(1, (255, 255, 255))]);
        assert_eq!(flash_colors(Api::V5, 1, &[0, 1]), [(1, (255, 255, 255)), (0, (0, 0, 0))]);
    }

    #[test]
    fn next_brightness_steps() {
        assert_eq!(next_brightness(0), 50);
        assert_eq!(next_brightness(30), 50);
        assert_eq!(next_brightness(50), 100);
        assert_eq!(next_brightness(75), 100);
        assert_eq!(next_brightness(100), 0);
    }

    #[test]
    fn parses_colors() {
        assert_eq!(parse_hex("#ff8000"), Some((255, 128, 0)));
        assert_eq!(parse_hex("00ff00"), Some((0, 255, 0)));
        assert_eq!(parse_hex("#fff"), None);
    }

    #[test]
    fn groups_same_colors() {
        let g = group_by_color(&[(1, (1, 1, 1)), (2, (2, 2, 2)), (3, (1, 1, 1))]);
        assert_eq!(g, vec![((1, 1, 1), vec![1, 3]), ((2, 2, 2), vec![2])]);
    }

    #[test]
    fn m15_r6_gets_named_map_and_user_names_win() {
        let l = Lighting::discover(true, "Alienware m15 R6");
        let mut s = Settings::default();
        s.light_meta.insert("187c:0550/3".into(), crate::settings::LightMeta { name: Some("Logo".into()), ..Default::default() });
        let v = l.views(&s);
        assert_eq!(v[0].lights.len(), 8);
        assert_eq!(v[0].lights.iter().filter(|l| l.keyboard).count(), 4);
        assert_eq!(v[0].lights[3].name, "Logo");
    }
}
