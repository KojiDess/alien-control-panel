//! Guided light setup: what the user told us each light is, and what follows from it.
//!
//! On a model without a light map the app can't tell which light is the power button, and the
//! power button glitches when animated. So effects wait until the setup is done, and after it
//! only lights somebody identified are animated.

use super::protocol::Api;
use super::{light_key, LightInfo};
use crate::settings::{LightMeta, LightRole, Settings};
use serde::Deserialize;
use std::collections::BTreeSet;

pub const MAX_NAME: usize = 40;

/// One light as answered in the setup.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SetupLight {
    pub id: u8,
    /// None: the user skipped it.
    pub role: Option<LightRole>,
    /// None: keep the name it has. Blank: back to the default name.
    #[serde(default)]
    pub name: Option<String>,
    /// Keyboard zones only: place from the left, 0 first.
    #[serde(default)]
    pub position: Option<u8>,
}

/// v5 devices are RGB keyboards without a power button, so nothing on them can glitch.
fn may_hide_power(mapped: bool, api: Api) -> bool {
    !mapped && api != Api::V5
}

/// Effects stay off on this device until the light setup is done.
pub fn needs_setup(mapped: bool, api: Api, device: &str, s: &Settings) -> bool {
    may_hide_power(mapped, api) && !s.light_setup_done.iter().any(|d| d == device)
}

/// Whether effects leave this light on its own color: the power button, everything before
/// the setup is done, and afterwards any light nobody identified (it may be the power button).
pub fn is_steady(l: &LightInfo, mapped: bool, api: Api, needs_setup: bool) -> bool {
    let identified = l.role.is_some() || l.keyboard;
    l.power || needs_setup || (may_hide_power(mapped, api) && !identified)
}

/// Apply what the user said about a light on top of the map and the generic numbering.
/// A role wins over the map and the keyboard flag, but it never frees a power button: what the
/// map or a name calls power stays steady, since animating the real one glitches.
pub fn resolve(l: &mut LightInfo, meta: Option<&LightMeta>) {
    let is_power = |n: &str| n.to_lowercase().contains("power");
    l.map_power = is_power(&l.name); // by the model's map, so renaming it changes nothing
    l.power = l.map_power;
    let Some(m) = meta else { return };
    if let Some(n) = m.name.as_ref().filter(|n| !n.trim().is_empty()) {
        l.name = n.clone();
        l.power |= is_power(n);
    }
    if let Some(k) = m.keyboard {
        l.keyboard = k;
    }
    if let Some(r) = m.role {
        l.role = Some(r);
        l.keyboard = r == LightRole::Keyboard;
        l.power |= r == LightRole::Power;
    }
    l.position = m.position.filter(|_| l.keyboard);
}

/// A rename or keyboard switch from the Lighting page. It knows nothing about roles, so the
/// role stays, unless the keyboard switch contradicts it.
pub fn edit_meta(old: Option<&LightMeta>, new: LightMeta) -> LightMeta {
    let (mut role, mut position) = old.map(|m| (m.role, m.position)).unwrap_or_default();
    match (role, new.keyboard) {
        (Some(LightRole::Keyboard), Some(false)) => {
            role = Some(LightRole::Other);
            position = None;
        }
        (Some(LightRole::Back | LightRole::Head | LightRole::Other | LightRole::None), Some(true)) => role = Some(LightRole::Keyboard),
        _ => {}
    }
    LightMeta { name: new.name, keyboard: new.keyboard, role, position }
}

fn check(known: &[u8], lights: &[SetupLight]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    let mut positions = BTreeSet::new();
    for l in lights {
        let n = l.id as u16 + 1;
        if !known.contains(&l.id) {
            return Err(format!("Light {n} is not on this device"));
        }
        if !ids.insert(l.id) {
            return Err(format!("Light {n} is listed twice"));
        }
        match (l.role == Some(LightRole::Keyboard), l.position) {
            (true, None) => return Err(format!("Light {n} has no place on the keyboard")),
            (true, Some(p)) if !positions.insert(p) => return Err("Two keyboard zones have the same place".into()),
            (false, Some(_)) => return Err(format!("Light {n} has a place on the keyboard but isn't part of it")),
            _ => {}
        }
        if let Some(name) = &l.name {
            if name.trim().chars().count() > MAX_NAME {
                return Err(format!("The name of light {n} is longer than {MAX_NAME} characters"));
            }
            if name.chars().any(char::is_control) {
                return Err(format!("The name of light {n} has characters that can't be used"));
            }
        }
    }
    if ids.len() != known.len() {
        return Err("Some lights are missing from the setup".into());
    }
    if !lights.iter().any(|l| l.role.is_some_and(|r| r != LightRole::None)) {
        return Err("No light was identified, so there is nothing to save".into());
    }
    Ok(())
}

/// Check a finished setup and write all of it to the settings, or nothing at all.
/// `known` lists every light id of the device, hidden ones included.
pub fn save(s: &mut Settings, device: &str, known: &[u8], mut lights: Vec<SetupLight>) -> Result<(), String> {
    check(known, &lights)?;
    lights.sort_by_key(|l| l.position);
    let mut next = 0;
    for l in lights {
        let m = s.light_meta.entry(light_key(device, l.id)).or_default();
        if let Some(n) = l.name {
            m.name = Some(n.trim().to_string()).filter(|n| !n.is_empty());
        }
        m.role = l.role;
        m.position = l.position.map(|_| {
            next += 1;
            next - 1
        });
        if let Some(r) = l.role {
            m.keyboard = Some(r == LightRole::Keyboard); // for versions without roles
        }
    }
    if !s.light_setup_done.iter().any(|d| d == device) {
        s.light_setup_done.push(device.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn light(name: &str, keyboard: bool) -> LightInfo {
        LightInfo { id: 0, name: name.into(), keyboard, ..Default::default() }
    }
    fn meta(name: Option<&str>, keyboard: Option<bool>, role: Option<LightRole>) -> LightMeta {
        LightMeta { name: name.map(str::to_string), keyboard, role, position: None }
    }
    fn resolved(mut l: LightInfo, m: LightMeta) -> LightInfo {
        resolve(&mut l, Some(&m));
        l
    }
    fn answer(id: u8, role: LightRole, position: Option<u8>) -> SetupLight {
        SetupLight { id, role: Some(role), name: None, position }
    }

    #[test]
    fn power_matches_the_cases_shared_with_the_preview() {
        let cases: serde_json::Value = serde_json::from_str(include_str!("../../../tests/light-power.json")).unwrap();
        for c in cases.as_array().unwrap() {
            let role = serde_json::from_value(c["role"].clone()).unwrap();
            let l = resolved(light(c["base"].as_str().unwrap(), false), meta(c["typed"].as_str(), None, role));
            assert_eq!(l.power, c["power"], "{}", c["name"]);
            assert_eq!(is_steady(&l, c["mapped"] == true, Api::V4, false), c["steady"] == true, "{}", c["name"]);
        }
    }

    #[test]
    fn a_role_wins_over_map_and_keyboard_flag_but_never_frees_a_power_button() {
        let l = resolved(light("Power button", false), meta(None, None, Some(LightRole::Head)));
        assert!(l.power && l.role == Some(LightRole::Head));
        let l = resolved(light("Light 1", false), meta(Some("Power strip"), Some(true), Some(LightRole::Other)));
        assert!(l.power && !l.keyboard);
        let l = resolved(light("Back left", true), meta(None, Some(true), Some(LightRole::Other)));
        assert!(!l.power && !l.keyboard);
        let l = resolved(light("Light 1", false), meta(Some("Corner"), None, Some(LightRole::Power)));
        assert!(l.power && !l.keyboard);
        let l = resolved(light("Light 1", false), meta(None, Some(false), Some(LightRole::Keyboard)));
        assert!(l.keyboard && !l.power);
    }

    #[test]
    fn without_a_role_name_and_flag_decide_as_before() {
        let l = resolved(light("Power button", false), meta(Some("Corner"), None, None));
        assert!(l.power && l.role.is_none() && l.name == "Corner");
        let l = resolved(light("Light 1", false), meta(Some("  "), Some(true), None));
        assert!(l.keyboard && !l.power && l.name == "Light 1");
    }

    #[test]
    fn position_only_counts_on_the_keyboard() {
        let mut m = meta(None, None, Some(LightRole::Back));
        m.position = Some(2);
        assert_eq!(resolved(light("Light 1", false), m.clone()).position, None);
        m.role = Some(LightRole::Keyboard);
        assert_eq!(resolved(light("Light 1", false), m).position, Some(2));
    }

    #[test]
    fn only_unmapped_devices_that_can_have_a_power_button_need_setup() {
        let mut s = Settings::default();
        assert!(needs_setup(false, Api::V4, "a", &s));
        assert!(needs_setup(false, Api::V6, "a", &s));
        assert!(!needs_setup(false, Api::V5, "a", &s));
        assert!(!needs_setup(true, Api::V4, "a", &s));
        s.light_setup_done.push("a".into());
        assert!(!needs_setup(false, Api::V4, "a", &s));
        assert!(needs_setup(false, Api::V4, "b", &s), "each device on its own");
    }

    #[test]
    fn unidentified_lights_stay_steady_after_the_setup() {
        let unknown = light("Light 3", false);
        let mut known = unknown.clone();
        known.role = Some(LightRole::Other);
        assert!(is_steady(&known, false, Api::V4, true), "setup not done");
        assert!(!is_steady(&known, false, Api::V4, false));
        assert!(is_steady(&unknown, false, Api::V4, false), "skipped: could be the power button");
        assert!(!is_steady(&light("Light 3", true), false, Api::V4, false), "marked as keyboard by hand");
        assert!(!is_steady(&unknown, true, Api::V4, false));
        assert!(!is_steady(&unknown, false, Api::V5, false));
        known.power = true;
        assert!(is_steady(&known, true, Api::V4, false));
    }

    #[test]
    fn saves_roles_names_and_places() {
        let mut s = Settings::default();
        s.light_meta.insert("d/2".into(), meta(Some("Mine"), None, None));
        let mut power = answer(0, LightRole::Power, None);
        power.name = Some(" Power button ".into());
        save(&mut s, "d", &[0, 1, 2, 3], vec![power, answer(1, LightRole::Keyboard, Some(9)), answer(2, LightRole::Keyboard, Some(4)), answer(3, LightRole::None, None)]).unwrap();
        assert_eq!(s.light_meta["d/0"], LightMeta { name: Some("Power button".into()), keyboard: Some(false), role: Some(LightRole::Power), position: None });
        assert_eq!(s.light_meta["d/2"], LightMeta { name: Some("Mine".into()), keyboard: Some(true), role: Some(LightRole::Keyboard), position: Some(0) });
        assert_eq!(s.light_meta["d/1"].position, Some(1), "places are renumbered from 0");
        assert_eq!(s.light_meta["d/3"].role, Some(LightRole::None));
        assert_eq!(s.light_setup_done, ["d"]);
    }

    #[test]
    fn saving_again_replaces_the_earlier_answers() {
        let mut s = Settings::default();
        save(&mut s, "d", &[0, 1], vec![answer(0, LightRole::None, None), answer(1, LightRole::Keyboard, Some(0))]).unwrap();
        let skipped = SetupLight { id: 1, role: None, name: Some("".into()), position: None };
        save(&mut s, "d", &[0, 1], vec![answer(0, LightRole::Back, None), skipped]).unwrap();
        assert_eq!(s.light_meta["d/0"].role, Some(LightRole::Back));
        assert_eq!((s.light_meta["d/1"].role, s.light_meta["d/1"].position), (None, None));
        assert_eq!(s.light_meta["d/1"].name, None);
        assert_eq!(s.light_setup_done.len(), 1);
    }

    #[test]
    fn a_bad_result_changes_nothing() {
        let named = |n: String| SetupLight { name: Some(n), ..answer(1, LightRole::Back, None) };
        let kb = |id, p| answer(id, LightRole::Keyboard, p);
        let back = |id| answer(id, LightRole::Back, None);
        let bad: Vec<(&str, Vec<SetupLight>)> = vec![
            ("missing light", vec![back(0)]),
            ("unknown light", vec![back(0), back(1), back(7)]),
            ("same light twice", vec![back(0), back(0)]),
            ("same place twice", vec![kb(0, Some(1)), kb(1, Some(1))]),
            ("keyboard without a place", vec![kb(0, None), back(1)]),
            ("place off the keyboard", vec![back(0), answer(1, LightRole::Back, Some(0))]),
            ("long name", vec![back(0), named("x".repeat(MAX_NAME + 1))]),
            ("control character", vec![back(0), named("a\nb".into())]),
            ("nothing lit up", vec![answer(0, LightRole::None, None), answer(1, LightRole::None, None)]),
            ("all skipped", vec![SetupLight { role: None, ..back(0) }, SetupLight { role: None, ..back(1) }]),
        ];
        for (why, lights) in bad {
            let mut s = Settings::default();
            assert!(save(&mut s, "d", &[0, 1], lights).is_err(), "{why}");
            assert_eq!(s, Settings::default(), "{why}");
        }
    }

    #[test]
    fn renaming_keeps_the_role_and_the_keyboard_switch_changes_it() {
        let old = LightMeta { name: Some("A".into()), keyboard: Some(true), role: Some(LightRole::Keyboard), position: Some(3) };
        let m = edit_meta(Some(&old), meta(Some("B"), Some(true), None));
        assert_eq!((m.name.as_deref(), m.role, m.position), (Some("B"), Some(LightRole::Keyboard), Some(3)));
        let m = edit_meta(Some(&old), meta(Some("A"), Some(false), None));
        assert_eq!((m.role, m.position), (Some(LightRole::Other), None));
        let m = edit_meta(Some(&m), meta(None, Some(true), None));
        assert_eq!(m.role, Some(LightRole::Keyboard));
        let power = meta(None, Some(false), Some(LightRole::Power));
        assert_eq!(edit_meta(Some(&power), meta(None, Some(true), None)).role, Some(LightRole::Power), "never animated by a stray click");
        assert_eq!(edit_meta(None, meta(Some("B"), Some(true), None)), meta(Some("B"), Some(true), None));
    }

    #[test]
    fn answers_come_in_as_lowercase_json() {
        let l: SetupLight = serde_json::from_str(r#"{"id":3,"role":"none"}"#).unwrap();
        assert_eq!(l, answer(3, LightRole::None, None));
        let l: SetupLight = serde_json::from_str(r#"{"id":3,"role":null,"name":null,"position":null}"#).unwrap();
        assert_eq!(l.role, None);
    }
}
