//! Global shortcuts and lighting themes: what a key combination is, which ones may be used,
//! and what each action id means. Pure rules, no hardware; the engine carries them out.

use crate::settings::{LightingSetting, Settings};
use crate::system::hotkey::key_name;
use crate::thermal::{profile_name, PROFILE_CUSTOM, PROFILE_GMODE};
use serde::{Deserialize, Serialize};

/// A key press with the modifier keys held at that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Chord {
    pub vk: u16,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

/// Which physical modifier keys are down.
#[derive(Debug, Clone, Copy, Default)]
pub struct Held {
    pub lctrl: bool,
    pub rctrl: bool,
    pub lalt: bool,
    pub ralt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Chord {
    pub fn new(vk: u16, h: Held) -> Self {
        // Windows reports AltGr as left Ctrl + right Alt. That is how many layouts type @ or €,
        // so it must never count as a Ctrl+Alt shortcut.
        let altgr = h.lctrl && h.ralt && !h.rctrl && !h.lalt;
        Self { vk, ctrl: (h.lctrl || h.rctrl) && !altgr, alt: (h.lalt || h.ralt) && !altgr, shift: h.shift, win: h.win }
    }

    /// Ctrl, Alt or Win is held. Shift alone still types.
    fn guarded(&self) -> bool {
        self.ctrl || self.alt || self.win
    }

    /// One name per key, for keycaps.
    pub fn keys(&self) -> Vec<String> {
        let mods = [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, "Win")];
        mods.iter().filter(|m| m.0).map(|m| m.1.to_string()).chain([key_name(self.vk)]).collect()
    }

    /// "Ctrl+Alt+Q"
    pub fn name(&self) -> String {
        self.keys().join("+")
    }
}

const VK_ESCAPE: u16 = 0x1B;

/// Shift, Ctrl, Alt, Windows and the raw-input filler key: never a shortcut on their own (a
/// combo would record its modifier and turn every Ctrl+C into a brightness step).
fn is_modifier(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0xFF)
}

/// Keys pressed all the time while typing or editing text.
fn types_text(vk: u16) -> bool {
    matches!(vk,
        0x08 | 0x09 | 0x0D | 0x14           // Backspace, Tab, Enter, Caps Lock
        | 0x15..=0x1A | 0x1C..=0x1F         // input method keys
        | 0x20..=0x28 | 0x2D | 0x2E         // Space, paging keys, arrows, Insert, Delete
        | 0x30..=0x39 | 0x41..=0x5A         // digits, letters
        | 0x60..=0x6F | 0x90                // number pad, Num Lock
        | 0xBA..=0xC2 | 0xDB..=0xDF | 0xE2  // punctuation, on every layout
        | 0xE5 | 0xE7)
}

/// Keys Windows or nearly every program already acts on. We only watch keys, so both would
/// happen at once.
fn reserved(c: &Chord) -> bool {
    let ctrl_only = c.ctrl && !c.alt && !c.shift && !c.win;
    let alt_only = c.alt && !c.ctrl && !c.win; // with or without Shift
    match c.vk {
        0x09 => c.alt || c.win,                                    // Alt+Tab, Win+Tab
        VK_ESCAPE => alt_only || c.ctrl && !c.alt && !c.win,       // Start, Task Manager
        0x73 => alt_only,                                          // Alt+F4
        0x60..=0x6F => alt_only,                                   // types a character by its code
        0x44 | 0x4C => c.win && !c.ctrl && !c.alt && !c.shift,     // Win+D, Win+L
        0x41 | 0x43 | 0x53 | 0x56 | 0x58 | 0x59 | 0x5A => ctrl_only, // A C S V X Y Z
        _ => false,
    }
}

fn check_reserved(c: &Chord) -> Result<(), String> {
    if reserved(c) {
        return Err(format!("{} already does something in Windows or most programs, pick another", c.name()));
    }
    Ok(())
}

/// What a shortcut does. Its id is the key in `Settings::shortcuts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    GMode,
    PresetNext,
    Preset(u8),
    FansBios,
    TurboToggle,
    LightsToggle,
    BrightnessUp,
    BrightnessDown,
    ThemeNext,
    Theme(String),
}

pub fn theme_action(name: &str) -> String {
    format!("theme:{name}")
}

impl Action {
    pub fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "gmode" => Self::GMode,
            "preset_next" => Self::PresetNext,
            "fans_bios" => Self::FansBios,
            "turbo_toggle" => Self::TurboToggle,
            "lights_toggle" => Self::LightsToggle,
            "brightness_up" => Self::BrightnessUp,
            "brightness_down" => Self::BrightnessDown,
            "theme_next" => Self::ThemeNext,
            _ => match id.split_once(':')? {
                ("preset", p) => Self::Preset(p.parse().ok()?),
                ("theme", t) => Self::Theme(t.to_string()),
                _ => return None,
            },
        })
    }

    /// As the Settings page calls it.
    pub fn label(&self) -> String {
        match self {
            Self::GMode => "G-Mode".into(),
            Self::PresetNext => "Next preset".into(),
            Self::Preset(p) => format!("{} preset", profile_name(*p)),
            Self::FansBios => "All fans to BIOS".into(),
            Self::TurboToggle => "Turbo Boost on or off".into(),
            Self::LightsToggle => "Lights on or off".into(),
            Self::BrightnessUp => "Brightness up".into(),
            Self::BrightnessDown => "Brightness down".into(),
            Self::ThemeNext => "Next theme".into(),
            Self::Theme(t) => format!("{t} theme"),
        }
    }
}

pub fn label(id: &str) -> String {
    Action::parse(id).map(|a| a.label()).unwrap_or_else(|| id.to_string())
}

/// May this action get a shortcut on this machine?
pub fn check_action(s: &Settings, profiles: &[u8], id: &str) -> Result<(), String> {
    match Action::parse(id) {
        None => Err("Unknown shortcut action".into()),
        Some(Action::Preset(p)) if !selectable(profiles).any(|x| x == p) => Err("This machine doesn't have that preset".into()),
        Some(Action::Theme(t)) if !s.themes.iter().any(|x| x.name == t) => Err("That theme no longer exists".into()),
        Some(_) => Ok(()),
    }
}

/// Is this press the brightness key? Fn+F7 counts whatever is held with it, since the
/// keyboard sends that key by itself; any other key only without Ctrl, Alt or Win.
fn is_brightness(s: &Settings, c: &Chord) -> bool {
    c.vk == s.brightness_key && (c.vk == crate::settings::FN_F7 || !c.guarded())
}

/// May `c` run `action`? The answer names whatever already uses it.
pub fn check_chord(s: &Settings, action: &str, c: &Chord) -> Result<(), String> {
    check_reserved(c)?;
    if types_text(c.vk) && !c.guarded() {
        return Err("Hold Ctrl, Alt or Win with that key, or it would fire while you type".into());
    }
    if is_brightness(s, c) {
        return Err(format!("{} is already the brightness key", c.name()));
    }
    match s.shortcuts.iter().find(|(id, x)| *x == c && *id != action) {
        Some((id, _)) => Err(format!("{} is already used by {}", c.name(), label(id))),
        None => Ok(()),
    }
}

/// May `c` become the brightness key? It is stored without its modifiers, so a key that types
/// is refused even when recorded with Ctrl or Alt.
pub fn check_brightness_key(s: &Settings, c: &Chord) -> Result<(), String> {
    let vk = c.vk;
    check_reserved(c)?;
    if types_text(vk) || vk == VK_ESCAPE {
        return Err("That key would change the lights while you type, pick a function key or a special key".into());
    }
    let clash = |c: &Chord| c.vk == vk && (vk == crate::settings::FN_F7 || !c.guarded());
    match s.shortcuts.iter().find(|(_, c)| clash(c)) {
        Some((id, c)) => Err(format!("{} is already used by {}", c.name(), label(id))),
        None => Ok(()),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// The key being recorded
    Record,
    /// Esc while recording
    Cancel,
    /// Step the brightness
    Cycle,
    Run(Action),
    Ignore,
}

/// What a key press does. While recording it is only ever the recorded key.
pub fn on_key(recording: bool, s: &Settings, c: &Chord) -> KeyAction {
    if is_modifier(c.vk) {
        return KeyAction::Ignore;
    }
    if recording {
        return if c.vk == VK_ESCAPE && !c.guarded() { KeyAction::Cancel } else { KeyAction::Record };
    }
    if is_brightness(s, c) {
        return KeyAction::Cycle;
    }
    let hit = s.shortcuts.iter().find(|(_, x)| *x == c).and_then(|(id, _)| Action::parse(id));
    hit.map(KeyAction::Run).unwrap_or(KeyAction::Ignore)
}

/// Presets a shortcut can pick, in the app's order: all but Custom and G-Mode.
fn selectable(profiles: &[u8]) -> impl Iterator<Item = u8> + '_ {
    profiles.iter().copied().filter(|p| *p != PROFILE_CUSTOM && *p != PROFILE_GMODE)
}

/// The preset after `current`, wrapping; the first one from Custom or an unknown preset.
pub fn next_preset(profiles: &[u8], current: Option<u8>) -> Option<u8> {
    let list: Vec<u8> = selectable(profiles).collect();
    let at = list.iter().position(|p| Some(*p) == current);
    list.get(at.map_or(0, |i| (i + 1) % list.len())).copied()
}

/// Saved colors and effect. Its brightness is kept but never applied.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    pub lighting: LightingSetting,
}

pub const THEME_NAME_MAX: usize = 40;

/// `look` with the colors and effect of `theme`, at its own brightness.
pub fn dressed(look: &LightingSetting, theme: &LightingSetting) -> LightingSetting {
    LightingSetting { brightness: look.brightness, ..theme.clone() }
}

fn same_look(a: &LightingSetting, b: &LightingSetting) -> bool {
    a.colors == b.colors && a.effect == b.effect
}

/// Save under a trimmed name. A name already used (in any case) is overwritten and keeps its
/// spelling, so its shortcut keeps working. Returns the stored name.
pub fn save_theme(themes: &mut Vec<Theme>, name: &str, lighting: LightingSetting) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Give the theme a name".into());
    }
    if name.chars().count() > THEME_NAME_MAX {
        return Err(format!("Theme names can have up to {THEME_NAME_MAX} characters"));
    }
    if let Some(t) = themes.iter_mut().find(|t| t.name.to_lowercase() == name.to_lowercase()) {
        t.lighting = lighting;
        return Ok(t.name.clone());
    }
    themes.push(Theme { name: name.into(), lighting });
    Ok(name.into())
}

/// Delete a theme and its shortcut.
pub fn delete_theme(s: &mut Settings, name: &str) -> Result<(), String> {
    let i = s.themes.iter().position(|t| t.name == name).ok_or("That theme no longer exists")?;
    s.themes.remove(i);
    s.shortcuts.remove(&theme_action(name));
    Ok(())
}

/// The theme after the one on show: `last` if it is still what the lights show (two themes may
/// look the same), else the first that matches. From an unsaved look, the first theme.
pub fn next_theme<'a>(themes: &'a [Theme], shown: &LightingSetting, last: Option<&str>) -> Option<&'a Theme> {
    let on = |t: &Theme| same_look(&t.lighting, shown);
    let at = themes.iter().position(|t| Some(t.name.as_str()) == last && on(t)).or_else(|| themes.iter().position(on));
    themes.get(at.map_or(0, |i| (i + 1) % themes.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{EffectKind, FN_F7};

    fn plain(vk: u16) -> Chord {
        Chord { vk, ..Default::default() }
    }
    fn ctrl_alt(vk: u16) -> Chord {
        Chord { vk, ctrl: true, alt: true, ..Default::default() }
    }
    fn with(shortcuts: &[(&str, Chord)]) -> Settings {
        Settings { shortcuts: shortcuts.iter().map(|(a, c)| (a.to_string(), *c)).collect(), ..Default::default() }
    }
    fn look(color: &str) -> LightingSetting {
        LightingSetting { colors: [("a".to_string(), color.to_string())].into(), ..Default::default() }
    }

    #[test]
    fn names_chords() {
        assert_eq!(ctrl_alt(0x51).name(), "Ctrl+Alt+Q");
        assert_eq!(Chord { vk: 0x74, shift: true, win: true, ..Default::default() }.keys(), ["Shift", "Win", "F5"]);
    }

    #[test]
    fn altgr_is_typing_not_ctrl_alt() {
        let c = Chord::new(0x45, Held { lctrl: true, ralt: true, ..Default::default() });
        assert_eq!(c, plain(0x45));
        let c = Chord::new(0x45, Held { lctrl: true, lalt: true, ..Default::default() });
        assert_eq!(c, ctrl_alt(0x45));
        assert!(Chord::new(0x45, Held { ralt: true, ..Default::default() }).alt);
    }

    #[test]
    fn typing_keys_need_a_modifier() {
        let s = Settings::default();
        for vk in [0x42, 0x30, 0x20, 0x0D, 0x08, 0x25, 0x28, 0xBC, 0xDF, 0xE2, 0x65, 0x2E] {
            assert!(check_chord(&s, "gmode", &plain(vk)).is_err(), "vk {vk:#x}");
            assert!(check_chord(&s, "gmode", &Chord { shift: true, ..plain(vk) }).is_err(), "Shift + vk {vk:#x}");
            for c in [Chord { ctrl: true, ..plain(vk) }, ctrl_alt(vk), Chord { win: true, ..plain(vk) }] {
                assert!(check_chord(&s, "gmode", &c).is_ok(), "{}", c.name());
            }
        }
        for vk in [0x70, 0x7B, 0x80, 0x13, 0x2C, 0xAD, 0xB7, 0x07] {
            assert!(check_chord(&s, "gmode", &plain(vk)).is_ok(), "vk {vk:#x}");
        }
    }

    /// tests/chords.json is shared with the simulator's copy of these rules.
    #[test]
    fn which_keys_are_allowed() {
        let s = Settings::default();
        let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../tests/chords.json")).unwrap();
        for c in cases {
            let chord: Chord = serde_json::from_value(c["chord"].clone()).unwrap();
            assert_eq!(check_chord(&s, "gmode", &chord).is_ok(), c["shortcut"], "{} as a shortcut", c["name"]);
            assert_eq!(check_brightness_key(&s, &chord).is_ok(), c["brightness"], "{} as the brightness key", c["name"]);
        }
    }

    #[test]
    fn only_esc_by_itself_cancels() {
        let s = Settings::default();
        assert_eq!(on_key(true, &s, &plain(0x1B)), KeyAction::Cancel);
        assert_eq!(on_key(true, &s, &Chord { ctrl: true, ..plain(0x1B) }), KeyAction::Record);
    }

    #[test]
    fn a_chord_has_one_job() {
        let s = with(&[("preset_next", ctrl_alt(0x51)), ("theme:Neon", plain(0x78))]);
        assert_eq!(check_chord(&s, "gmode", &ctrl_alt(0x51)).unwrap_err(), "Ctrl+Alt+Q is already used by Next preset");
        assert_eq!(check_chord(&s, "gmode", &plain(0x78)).unwrap_err(), "F9 is already used by Neon theme");
        assert!(check_chord(&s, "preset_next", &ctrl_alt(0x51)).is_ok(), "same action again");
        assert!(check_chord(&s, "gmode", &Chord { ctrl: true, ..plain(0x51) }).is_ok());
    }

    #[test]
    fn the_brightness_key_is_taken_too() {
        let mut s = Settings::default();
        assert!(check_chord(&s, "gmode", &plain(FN_F7)).unwrap_err().contains("brightness key"));
        assert!(check_chord(&s, "gmode", &ctrl_alt(FN_F7)).is_err(), "Fn+F7 ignores modifiers");
        s.brightness_key = 0x78;
        assert!(check_chord(&s, "gmode", &plain(0x78)).is_err());
        assert!(check_chord(&s, "gmode", &ctrl_alt(0x78)).is_ok());

        let s = with(&[("gmode", plain(0x78)), ("fans_bios", ctrl_alt(0x79))]);
        assert_eq!(check_brightness_key(&s, &plain(0x78)).unwrap_err(), "F9 is already used by G-Mode");
        assert!(check_brightness_key(&s, &plain(0x79)).is_ok());
    }

    #[test]
    fn only_the_exact_chord_runs() {
        let s = with(&[("gmode", ctrl_alt(0x51))]);
        assert_eq!(on_key(false, &s, &ctrl_alt(0x51)), KeyAction::Run(Action::GMode));
        assert_eq!(on_key(false, &s, &plain(0x51)), KeyAction::Ignore);
        assert_eq!(on_key(false, &s, &Chord { shift: true, ..ctrl_alt(0x51) }), KeyAction::Ignore);
    }

    #[test]
    fn brightness_key_needs_no_modifier_held_except_fn_f7() {
        let mut s = Settings::default();
        assert_eq!(on_key(false, &s, &plain(FN_F7)), KeyAction::Cycle);
        assert_eq!(on_key(false, &s, &ctrl_alt(FN_F7)), KeyAction::Cycle);
        s.brightness_key = 0x7B;
        assert_eq!(on_key(false, &s, &plain(0x7B)), KeyAction::Cycle);
        assert_eq!(on_key(false, &s, &Chord { shift: true, ..plain(0x7B) }), KeyAction::Cycle);
        assert_eq!(on_key(false, &s, &ctrl_alt(0x7B)), KeyAction::Ignore);
        assert_eq!(on_key(false, &s, &plain(FN_F7)), KeyAction::Ignore);
    }

    #[test]
    fn recording_swallows_the_press() {
        let s = with(&[("gmode", plain(0x78))]);
        assert_eq!(on_key(true, &s, &plain(0x78)), KeyAction::Record);
        assert_eq!(on_key(true, &s, &plain(FN_F7)), KeyAction::Record);
        assert_eq!(on_key(true, &s, &plain(0x1B)), KeyAction::Cancel);
        for m in [0x10, 0x11, 0x12, 0xA0, 0xA3, 0x5B, 0x5C, 0xFF] {
            assert_eq!(on_key(true, &s, &plain(m)), KeyAction::Ignore, "vk {m:#x}");
        }
    }

    #[test]
    fn action_ids_parse() {
        assert_eq!(Action::parse("preset:161"), Some(Action::Preset(0xA1)));
        assert_eq!(Action::parse("theme:a:b"), Some(Action::Theme("a:b".into())));
        for bad in ["", "preset:x", "preset:999", "nope", "nope:1"] {
            assert_eq!(Action::parse(bad), None, "{bad}");
        }
        let s = Settings::default();
        assert!(check_action(&s, &[0xA1, 0x00], "preset:161").is_ok());
        assert!(check_action(&s, &[0xA1, 0x00], "preset:0").is_err());
        assert!(check_action(&s, &[0xA1, 0x00], "preset:163").is_err());
        assert!(check_action(&s, &[], "theme:Neon").is_err());
    }

    #[test]
    fn presets_step_quiet_to_max_and_wrap() {
        let p = [0xA3, 0xA2, 0xA0, 0xA1, 0xA4, 0xAB, 0x00];
        let mut cur = Some(0xA3);
        let mut seen = vec![];
        for _ in 0..5 {
            cur = next_preset(&p, cur);
            seen.push(cur.unwrap());
        }
        assert_eq!(seen, [0xA2, 0xA0, 0xA1, 0xA4, 0xA3]);
        assert_eq!(next_preset(&p, Some(0x00)), Some(0xA3));
        assert_eq!(next_preset(&p, None), Some(0xA3));
        assert_eq!(next_preset(&[0x00], None), None);
    }

    #[test]
    fn theme_names_are_trimmed_unique_and_short() {
        let mut t = vec![];
        assert_eq!(save_theme(&mut t, "  Neon ", look("#111111")).unwrap(), "Neon");
        assert_eq!(save_theme(&mut t, "NEON", look("#222222")).unwrap(), "Neon");
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].lighting, look("#222222"));
        assert!(save_theme(&mut t, "   ", look("#111111")).is_err());
        assert!(save_theme(&mut t, &"é".repeat(40), look("#111111")).is_ok());
        assert!(save_theme(&mut t, &"é".repeat(41), look("#111111")).is_err());
    }

    #[test]
    fn deleting_a_theme_removes_its_shortcut() {
        let mut s = with(&[("theme:Neon", plain(0x78)), ("theme_next", plain(0x79))]);
        save_theme(&mut s.themes, "Neon", look("#111111")).unwrap();
        delete_theme(&mut s, "Neon").unwrap();
        assert!(s.themes.is_empty());
        assert_eq!(s.shortcuts.keys().collect::<Vec<_>>(), ["theme_next"]);
        assert!(delete_theme(&mut s, "Neon").is_err());
    }

    #[test]
    fn themes_keep_the_brightness() {
        let now = LightingSetting { brightness: 30, ..look("#111111") };
        let mut theme = look("#222222");
        theme.effect.kind = EffectKind::Wave;
        let d = dressed(&now, &theme);
        assert_eq!((d.brightness, &d.colors, d.effect.kind), (30, &theme.colors, EffectKind::Wave));
    }

    #[test]
    fn next_theme_steps_and_wraps() {
        let t = |n: &str, c| Theme { name: n.into(), lighting: look(c) };
        let all = [t("a", "#111111"), t("twin", "#111111"), t("c", "#333333")];
        let next = |shown: &str, last| next_theme(&all, &look(shown), last).unwrap().name.as_str();
        assert_eq!(next("#999999", None), "a");
        assert_eq!(next("#111111", Some("a")), "twin");
        assert_eq!(next("#111111", Some("twin")), "c", "same look, so the last one picked decides");
        assert_eq!(next("#333333", Some("c")), "a");
        assert_eq!(next("#333333", Some("a")), "a", "c is on show, whatever was picked last");
        assert!(next_theme(&[], &look("#111111"), None).is_none());
    }

    #[test]
    fn settings_keep_shortcuts_and_old_files_have_none() {
        let mut s = with(&[("gmode", ctrl_alt(0x51))]);
        save_theme(&mut s.themes, "Neon", look("#111111")).unwrap();
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let old: Settings = serde_json::from_str(r#"{"brightness_key":129,"kill_awcc":true}"#).unwrap();
        assert!(old.shortcuts.is_empty() && old.themes.is_empty() && old.kill_awcc);
    }
}
