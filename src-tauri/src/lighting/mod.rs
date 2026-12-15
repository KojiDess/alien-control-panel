//! AlienFX lighting: find the lighting controllers, name their lights, and apply colors.
//!
//! Known models get a named light map. Unknown models get numbered lights; the user can find
//! each one with "Identify" (it flashes), rename it, mark it as keyboard, or add more IDs.

pub mod hid;
pub mod effects;
pub mod protocol;

use crate::activity;
use crate::settings::{LightingSetting, Settings};
use anyhow::{anyhow, Result};
use protocol::{v4, v5, v6, Api, Rgb};
use serde::Serialize;
use std::thread::sleep;
use std::time::Duration;

#[derive(Debug, Clone, Serialize)]
pub struct LightInfo {
    pub id: u8,
    pub name: String,
    pub keyboard: bool,
    /// The power button: always a steady color, effects leave it alone.
    pub power: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceView {
    pub key: String,
    pub name: String,
    pub api: Api,
    /// true when the lights come from a known model map rather than generic numbering
    pub mapped: bool,
    pub lights: Vec<LightInfo>,
}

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
    list.iter().map(|&(id, name, keyboard)| LightInfo { id, name: name.into(), keyboard, power: false }).collect()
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
        Api::V5 => (0..4).map(|i| LightInfo { id: i, name: format!("Keyboard zone {}", i + 1), keyboard: true, power: false }).collect(),
        Api::V4 | Api::V6 => (0..8).map(|i| LightInfo { id: i, name: format!("Light {}", i + 1), keyboard: false, power: false }).collect(),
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
    pub simulated: bool,
}

impl Lighting {
    pub fn discover(simulated: bool, model: &str) -> Self {
        let mut devices = Vec::new();
        if simulated {
            devices.push(Device {
                key: "187c:0550".into(),
                name: "Lighting controller (simulated)".into(),
                api: Api::V4,
                mapped: true,
                base: known_map(0x187C, 0x0550, "Alienware m15 R6").unwrap(),
                hid: None,
                feature_len: 0,
                v6_ready: false,
                errors: ErrorGate::default(),
                last_brightness: None,
            });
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
        Self { devices, last: None, simulated }
    }

    /// The lights effects animate, in the order they travel: keyboard zones first (left to
    /// right by id), then the other lights by id. The power button is left out: it glitches
    /// when animated, so it keeps its own color.
    pub fn order(&self, s: &Settings) -> Vec<String> {
        let mut all: Vec<(bool, u8, String)> = Vec::new();
        for d in &self.devices {
            for l in lights_of(d, s).into_iter().filter(|l| !l.power) {
                all.push((!l.keyboard, l.id, light_key(&d.key, l.id)));
            }
        }
        all.sort();
        all.into_iter().map(|(.., k)| k).collect()
    }

    pub fn views(&self, s: &Settings) -> Vec<DeviceView> {
        self.devices
            .iter()
            .map(|d| DeviceView { key: d.key.clone(), name: d.name.clone(), api: d.api, mapped: d.mapped, lights: lights_of(d, s) })
            .collect()
    }

    /// Send colors if they changed since the last call (or `force`).
    pub fn apply(&mut self, setting: &LightingSetting, s: &Settings, force: bool) {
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
            let ids: Vec<u8> = lights.iter().map(|l| l.id).collect();
            let result = send(d, &colors, &ids, setting.brightness);
            if result.is_err() {
                d.last_brightness = None; // resend it once the device answers again
            }
            let err = result.err().map(|e| e.to_string());
            if d.errors.report(err.as_deref()) {
                activity::push(format!("Lighting {}: {}", d.key, err.unwrap_or_default()));
            }
        }
    }

    /// Flash one light white so the user can find it, then restore.
    pub fn identify(&mut self, device: &str, id: u8, s: &Settings) -> Result<()> {
        let d = self.devices.iter_mut().find(|d| d.key == device).ok_or_else(|| anyhow!("no such device"))?;
        if d.hid.is_none() {
            return Ok(());
        }
        let ids: Vec<u8> = lights_of(d, s).iter().map(|l| l.id).collect();
        for k in 0..6 {
            let c = if k % 2 == 0 { (255, 255, 255) } else { (0, 0, 0) };
            send(d, &[(id, c)], &ids, 100)?;
            sleep(Duration::from_millis(250));
        }
        if let Some(last) = self.last.clone() {
            self.apply(&last, s, true);
        }
        Ok(())
    }
}

fn lights_of(d: &Device, s: &Settings) -> Vec<LightInfo> {
    let mut v = d.base.clone();
    if let Some(extra) = s.extra_lights.get(&d.key) {
        for &id in extra {
            if !v.iter().any(|l| l.id == id) {
                v.push(LightInfo { id, name: format!("Light {}", id + 1), keyboard: false, power: false });
            }
        }
    }
    let is_power = |n: &str| n.to_lowercase().contains("power");
    for l in &mut v {
        l.power = is_power(&l.name); // by the model's map, so renaming it changes nothing
        if let Some(m) = s.light_meta.get(&light_key(&d.key, l.id)) {
            if let Some(n) = m.name.as_ref().filter(|n| !n.trim().is_empty()) {
                l.name = n.clone();
                l.power |= is_power(n);
            }
            if let Some(k) = m.keyboard {
                l.keyboard = k;
            }
        }
    }
    v.sort_by_key(|l| l.id);
    v
}

fn send(d: &mut Device, colors: &[(u8, Rgb)], all_ids: &[u8], brightness: u8) -> Result<()> {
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
        let name = |n: &str| LightMeta { name: Some(n.into()), keyboard: None };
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
        s.light_meta.insert("187c:0550/3".into(), crate::settings::LightMeta { name: Some("Logo".into()), keyboard: None });
        let v = l.views(&s);
        assert_eq!(v[0].lights.len(), 8);
        assert_eq!(v[0].lights.iter().filter(|l| l.keyboard).count(), 4);
        assert_eq!(v[0].lights[3].name, "Logo");
    }
}
