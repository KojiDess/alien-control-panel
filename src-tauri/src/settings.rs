//! Persistent settings (%APPDATA%\Alien Control Panel\settings.json).
//!
//! The Desktop profile applies when no game is running. While a library game runs, the
//! "All games" profile (key `*`, like AWCC's Global game profile) and then the game's own
//! profile are layered on top. Each overrides only the parts it sets (thermal preset or fans,
//! lighting, turbo); anything left unset falls through to the layer below.

mod repair;

use crate::shortcuts::{Chord, Theme};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FanMode {
    #[default]
    Bios,
    Fixed,
    Curve,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FanSetting {
    pub mode: FanMode,
    /// Fixed mode: % of max RPM (0 = lowest the BIOS allows).
    pub target: u8,
    /// Curve mode: (°C, % of max RPM) points.
    pub curve: Vec<(i32, u8)>,
    /// Sensor the curve follows; None = CPU fan → CPU, GPU fan → GPU.
    pub sensor: Option<u8>,
}

impl Default for FanSetting {
    fn default() -> Self {
        Self { mode: FanMode::Bios, target: 50, curve: vec![(40, 25), (55, 35), (70, 55), (80, 75), (90, 100)], sensor: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum EffectKind {
    #[default]
    Static,
    /// Each light fades to 10 % of its color and back.
    Breathing,
    /// Every light moves through the hue wheel together.
    Cycle,
    /// Each light blends between its color and `color2`.
    Morph,
    /// The hue wheel sweeps across the lights, keyboard first, left to right.
    Wave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    Slow,
    #[default]
    Medium,
    Fast,
}

impl Speed {
    /// One full cycle of the effect.
    pub fn period_ms(self) -> u64 {
        match self {
            Speed::Slow => 6000,
            Speed::Medium => 3000,
            Speed::Fast => 1500,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Effect {
    pub kind: EffectKind,
    pub speed: Speed,
    /// Morph target, "#rrggbb"; white when unset.
    pub color2: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightingSetting {
    /// 0-100
    pub brightness: u8,
    /// "device-key/light-id" → "#rrggbb"
    pub colors: BTreeMap<String, String>,
    pub effect: Effect,
}

impl Default for LightingSetting {
    fn default() -> Self {
        Self { brightness: 100, colors: BTreeMap::new(), effect: Effect::default() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Profile {
    /// fan id (decimal string) → setting
    pub fans: BTreeMap<String, FanSetting>,
    pub lighting: LightingSetting,
    pub turbo_off: bool,
    /// Thermal preset the user picked; None until they pick one here.
    pub preset: Option<u8>,
}

/// Processor boost mode while a profile is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Boost {
    /// Whatever the power plan had before Alien Panel touched it.
    #[default]
    Normal,
    Off,
    Aggressive,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GameProfile {
    pub enabled: bool,
    /// Thermal preset (e.g. 0xA1 Performance) switched to while the game runs; the preset
    /// that was active before comes back when it closes. Fans follow the BIOS on that preset.
    /// Ignored when `fans` is set: manual fan control needs the Custom preset.
    pub thermal: Option<u8>,
    pub fans: Option<BTreeMap<String, FanSetting>>,
    pub lighting: Option<LightingSetting>,
    pub turbo: Option<Boost>,
    /// Pre-0.1.4 field, read once and folded into `turbo`.
    #[serde(skip_serializing)]
    pub turbo_off: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManualGame {
    pub id: String,
    pub name: String,
    pub exe: String,
}

/// What a light is, as the user answered in the light setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightRole {
    Keyboard,
    Back,
    Head,
    Power,
    Other,
    /// Nothing lit up: this id is not used, the light is hidden.
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LightMeta {
    pub name: Option<String>,
    pub keyboard: Option<bool>,
    /// Wins over the model's light map, the name and `keyboard`, except that a power button
    /// by map or name stays one (see `lighting::setup::resolve`).
    pub role: Option<LightRole>,
    /// Keyboard zones: place from the left, 0 first.
    pub position: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub desktop: Profile,
    pub games: BTreeMap<String, GameProfile>,
    pub manual_games: Vec<ManualGame>,
    pub hidden_games: Vec<String>,
    /// "device-key/light-id" → user name / keyboard flag
    pub light_meta: BTreeMap<String, LightMeta>,
    /// device key → extra light ids the user added for unmapped models
    pub extra_lights: BTreeMap<String, Vec<u8>>,
    /// Device keys whose light setup is finished.
    pub light_setup_done: Vec<String>,
    pub kill_awcc: bool,
    pub close_to_tray: bool,
    pub start_with_windows: bool,
    /// Turbo off, Quiet, steady and dimmer lights while Windows battery saver is on.
    pub follow_battery_saver: bool,
    /// Virtual key that steps the lighting brightness (F18 = Fn+F7 on Alienware laptops).
    pub brightness_key: u16,
    /// Shortcut action id (see `shortcuts::Action`) → key combination
    pub shortcuts: BTreeMap<String, Chord>,
    pub themes: Vec<Theme>,
    /// Brightness from before the lights were turned off, per profile ("desktop" or game key)
    pub lit_before: BTreeMap<String, u8>,
}

/// F18, what Fn+F7 sends on Alienware laptops.
pub const FN_F7: u16 = 0x81;

impl Default for Settings {
    fn default() -> Self {
        Self {
            desktop: Profile::default(),
            games: BTreeMap::new(),
            manual_games: Vec::new(),
            hidden_games: Vec::new(),
            light_meta: BTreeMap::new(),
            extra_lights: BTreeMap::new(),
            light_setup_done: Vec::new(),
            kill_awcc: false,
            close_to_tray: true,
            start_with_windows: false,
            follow_battery_saver: true,
            brightness_key: FN_F7,
            shortcuts: BTreeMap::new(),
            themes: Vec::new(),
            lit_before: BTreeMap::new(),
        }
    }
}

/// Key of the profile applied to every library game (AWCC's "Global game profile").
pub const ALL_GAMES: &str = "*";

/// Preset that "Performance" means on this machine (new or legacy id).
pub fn performance_id(profiles: &[u8]) -> Option<u8> {
    [0xA1, 0x98].into_iter().find(|p| profiles.contains(p))
}

/// Preset that "Quiet" means on this machine, if it has one.
pub fn quiet_id(profiles: &[u8]) -> Option<u8> {
    [0xA3, 0x96].into_iter().find(|p| profiles.contains(p))
}

/// Every game gets Performance and aggressive Turbo unless the user set up All games
/// themselves. Older settings move their per-game turbo on/off to the new field.
/// Returns true if anything changed.
pub fn migrate(s: &mut Settings, profiles: &[u8]) -> bool {
    let mut changed = false;
    for g in s.games.values_mut() {
        if let Some(off) = g.turbo_off.take() {
            g.turbo = g.turbo.or(Some(if off { Boost::Off } else { Boost::Normal }));
            changed = true;
        }
    }
    // Without a thermal interface this launch (not elevated, say) wait for one that has it.
    if !s.games.contains_key(ALL_GAMES) && !profiles.is_empty() {
        s.games.insert(
            ALL_GAMES.into(),
            GameProfile { enabled: true, thermal: performance_id(profiles), turbo: Some(Boost::Aggressive), ..Default::default() },
        );
        changed = true;
    }
    changed
}

pub fn fan_map(m: &BTreeMap<String, FanSetting>) -> HashMap<u8, FanSetting> {
    m.iter().filter_map(|(k, v)| k.parse::<u8>().ok().map(|id| (id, v.clone()))).collect()
}

pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = base.join("Alien Control Panel");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub struct Store {
    path: PathBuf,
}

impl Store {
    /// The simulator keeps its own file so it never touches real settings.
    pub fn new(simulated: bool) -> Self {
        let name = if simulated { "settings.simulated.json" } else { "settings.json" };
        Self { path: data_dir().join(name) }
    }

    #[cfg(test)]
    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn load(&self) -> Settings {
        let (settings, problem) = match std::fs::read(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
            Err(e) => (Settings::default(), format!("Settings file was unreadable ({e}); starting fresh")),
            Ok(json) => match repair::parse(&json) {
                Ok((s, skipped)) if skipped.is_empty() => return s,
                Ok((s, skipped)) => {
                    let more = if skipped.len() > 3 { ", …" } else { "" };
                    let first = skipped.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                    (s, format!("Skipped {} unreadable settings ({first}{more}), kept the rest", skipped.len()))
                }
                Err(e) => (Settings::default(), format!("Settings file was unreadable ({e}); starting fresh")),
            },
        };
        if repair::back_up(&self.path) {
            crate::activity::push(format!("{problem}. The original is kept next to it"));
            self.save(&settings); // or the next launch would find the same problem
        } else {
            crate::activity::push(format!("{problem}. The original couldn't be backed up"));
        }
        settings
    }

    pub fn save(&self, s: &Settings) {
        let tmp = self.path.with_extension("json.tmp");
        if let Ok(json) = serde_json::to_string_pretty(s) {
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_or_partial_files_load_with_defaults() {
        let s: Settings = serde_json::from_str(r#"{"desktop":{"turbo_off":true}}"#).unwrap();
        assert!(s.desktop.turbo_off);
        assert_eq!(s.desktop.lighting.brightness, 100);
        assert!(s.close_to_tray);
    }

    #[test]
    fn light_names_from_before_the_light_setup_load_unchanged() {
        let json = r#"{"light_meta":{"187c:0550/1":{"name":"Rear","keyboard":false},"187c:0550/2":{"name":null,"keyboard":true}},"extra_lights":{"187c:0550":[9]}}"#;
        let s: Settings = serde_json::from_str(json).unwrap();
        assert_eq!(s.light_meta["187c:0550/1"], LightMeta { name: Some("Rear".into()), keyboard: Some(false), role: None, position: None });
        assert_eq!(s.light_meta["187c:0550/2"].keyboard, Some(true));
        assert_eq!(s.extra_lights["187c:0550"], [9]);
        assert!(s.light_setup_done.is_empty());
    }

    #[test]
    fn round_trips() {
        let mut s = Settings::default();
        s.desktop.fans.insert("50".into(), FanSetting { mode: FanMode::Curve, ..Default::default() });
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        assert_eq!(fan_map(&back.desktop.fans)[&50].mode, FanMode::Curve);
    }
}

#[cfg(test)]
mod migrate_tests {
    use super::*;

    #[test]
    fn new_install_gets_performance_and_aggressive_for_all_games() {
        let mut s = Settings::default();
        assert!(migrate(&mut s, &[0xA3, 0xA0, 0xA1, 0x00]));
        let all = &s.games[ALL_GAMES];
        assert!(all.enabled);
        assert_eq!(all.thermal, Some(0xA1));
        assert_eq!(all.turbo, Some(Boost::Aggressive));
        assert!(!migrate(&mut s, &[0xA1]), "second run changes nothing");
    }

    #[test]
    fn legacy_machine_uses_legacy_performance_id() {
        let mut s = Settings::default();
        migrate(&mut s, &[0x96, 0x97, 0x98, 0x00]);
        assert_eq!(s.games[ALL_GAMES].thermal, Some(0x98));
    }

    #[test]
    fn waits_for_a_thermal_interface() {
        let mut s = Settings::default();
        assert!(!migrate(&mut s, &[]));
        assert!(!s.games.contains_key(ALL_GAMES));
    }

    #[test]
    fn keeps_a_user_all_games_profile() {
        let mut s = Settings::default();
        s.games.insert(ALL_GAMES.into(), GameProfile { enabled: false, ..Default::default() });
        migrate(&mut s, &[0xA1]);
        assert!(!s.games[ALL_GAMES].enabled);
    }

    #[test]
    fn old_turbo_off_field_moves_to_turbo() {
        let json = r#"{"games":{"steam:1":{"enabled":true,"turbo_off":true},"steam:2":{"enabled":true,"turbo_off":false}}}"#;
        let mut s: Settings = serde_json::from_str(json).unwrap();
        migrate(&mut s, &[0xA1]);
        assert_eq!(s.games["steam:1"].turbo, Some(Boost::Off));
        assert_eq!(s.games["steam:2"].turbo, Some(Boost::Normal));
        assert!(!serde_json::to_string(&s.games).unwrap().contains("turbo_off"));
    }
}
