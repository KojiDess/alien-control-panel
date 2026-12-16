//! Loading a settings file that doesn't fully parse: values this version can't read (from a
//! newer version, or edited by hand) are left out one by one and the rest is kept.

use super::Settings;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const BACKUPS: usize = 5;

/// The settings in `json`, and the places of the values that had to be left out. A field left
/// out gets its default. Err: not JSON, or not settings at all.
pub fn parse(json: &[u8]) -> Result<(Settings, Vec<String>), String> {
    let v: Value = serde_json::from_slice(json).map_err(|e| e.to_string())?;
    if !v.is_object() {
        return Err("not a settings file".into());
    }
    if let Ok(s) = read(&v) {
        return Ok((s, Vec::new()));
    }
    let mut skipped = Vec::new();
    let fixed = repair(&v, &[], &|x| read(x).is_ok(), &mut skipped).ok_or("no usable settings in it")?;
    Ok((read(&fixed)?, skipped))
}

fn read(v: &Value) -> Result<Settings, String> {
    serde_json::from_value(v.clone()).map_err(|e| e.to_string())
}

/// Entries that mean something else once a part is missing go as a whole: Ctrl+Alt+Q without
/// its unreadable Alt is another shortcut.
fn all_or_nothing(path: &[&str]) -> bool {
    matches!(path, ["shortcuts", _])
}

/// Parts without which their entry is no use: a theme needs its name and its colors.
fn essential(path: &[&str]) -> bool {
    matches!(path, ["themes", _, "name" | "lighting"])
}

/// `v` without the parts that don't parse; None when nothing of it can stay. `ok` tells
/// whether the settings parse with a given value in this place, and nothing else around it.
fn repair(v: &Value, path: &[&str], ok: &dyn Fn(&Value) -> bool, skipped: &mut Vec<String>) -> Option<Value> {
    if ok(v) {
        return Some(v.clone());
    }
    if all_or_nothing(path) {
        return None;
    }
    let before = skipped.len();
    let out = match v {
        Value::Object(m) => repair_object(m, path, ok, skipped),
        // Lists of lists are fan curves: a curve with points missing is not the user's curve.
        Value::Array(a) if ok(&Value::Array(Vec::new())) && !a.iter().any(Value::is_array) => {
            let mut out = Vec::new();
            for (i, item) in a.iter().enumerate() {
                let i = i.to_string();
                let at = [path, &[&i]].concat();
                match repair(item, &at, &|x| ok(&Value::Array(vec![x.clone()])), skipped) {
                    Some(x) => out.push(x),
                    None => skipped.push(at.join(".")),
                }
            }
            Some(Value::Array(out))
        }
        _ => None,
    }
    .filter(|x| ok(x));
    if out.is_none() {
        skipped.truncate(before); // the caller names the whole entry instead
    }
    out
}

fn repair_object(m: &Map<String, Value>, path: &[&str], ok: &dyn Fn(&Value) -> bool, skipped: &mut Vec<String>) -> Option<Value> {
    // Every field is optional: judge each one alone. Otherwise the others have to stay.
    let optional = ok(&Value::Object(Map::new()));
    let mut out = if optional { Map::new() } else { m.clone() };
    for (k, v) in m {
        let at = [path, &[k.as_str()]].concat();
        let rest = out.clone();
        let fits = |x: &Value| {
            let mut o = if optional { Map::new() } else { rest.clone() };
            o.insert(k.clone(), x.clone());
            ok(&Value::Object(o))
        };
        match repair(v, &at, &fits, skipped) {
            Some(x) => drop(out.insert(k.clone(), x)),
            None if !optional => {}
            None if essential(&at) => return None,
            None => skipped.push(at.join(".")),
        }
    }
    Some(Value::Object(out))
}

/// Keep a copy of the file under a name of its own (`settings.json.bad-<unix ms>`), and only
/// the newest few of those.
pub fn back_up(path: &Path) -> bool {
    let Some(prefix) = path.file_name().map(|n| format!("{}.bad-", n.to_string_lossy())) else { return false };
    let named = |t: u64| path.with_file_name(format!("{prefix}{t}"));
    let mut t = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    while named(t).exists() {
        t += 1;
    }
    if std::fs::copy(path, named(t)).is_err() {
        return false;
    }
    let entries = path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    let mut all: Vec<(u64, PathBuf)> =
        entries.filter_map(|e| Some((e.file_name().to_str()?.strip_prefix(&prefix)?.parse().ok()?, e.path()))).collect();
    all.sort();
    for (_, old) in all.iter().rev().skip(BACKUPS) {
        let _ = std::fs::remove_file(old);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A settings file in its own temp folder, removed again at the end.
    struct Bench(PathBuf);
    impl Bench {
        fn new(content: &[u8]) -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!("alien-panel-settings-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::create_dir_all(&dir).unwrap();
            let b = Self(dir);
            b.write(content);
            b
        }
        fn write(&self, content: &[u8]) {
            std::fs::write(self.0.join("settings.json"), content).unwrap();
        }
        fn store(&self) -> Store {
            Store::at(self.0.join("settings.json"))
        }
        /// Contents of the backups, oldest first.
        fn backups(&self) -> Vec<Vec<u8>> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().path()).filter(|p| p.to_string_lossy().contains(".bad-")).collect();
            names.sort();
            names.iter().map(|p| std::fs::read(p).unwrap()).collect()
        }
    }
    impl Drop for Bench {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn load(json: &str) -> Settings {
        Bench::new(json.as_bytes()).store().load()
    }

    #[test]
    fn an_unknown_role_becomes_no_role() {
        let s = load(
            r#"{"kill_awcc":true,"light_setup_done":["d"],
                "light_meta":{"d/1":{"name":"Lid","keyboard":false,"role":"lid"},"d/2":{"role":"power"}}}"#,
        );
        assert_eq!(s.light_meta["d/1"], LightMeta { name: Some("Lid".into()), keyboard: Some(false), role: None, position: None });
        assert_eq!(s.light_meta["d/2"].role, Some(LightRole::Power));
        assert!(s.kill_awcc);
        assert_eq!(s.light_setup_done, ["d"]);
    }

    #[test]
    fn bad_entries_are_skipped_on_their_own() {
        let s = load(
            r##"{"brightness_key":118,"hidden_games":["a",5,"b"],
                "light_meta":{"d/1":7,"d/2":{"name":"Kept"}},
                "shortcuts":{"gmode":{"vk":"F1","ctrl":true},"fans_bios":{"vk":81,"ctrl":true,"alt":"yes"},"preset_next":{"vk":80,"ctrl":true}},
                "themes":[{"name":5,"lighting":{}},{"name":"No colors","lighting":3},"x",{"name":"Kept","lighting":{"colors":{"a":"#ff0000","b":1}}}],
                "games":{"steam:1":false,"steam:2":{"enabled":true,"thermal":161}},
                "manual_games":[{"id":"x"},{"id":"manual:a","name":"A","exe":"a.exe"}]}"##,
        );
        assert_eq!(s.brightness_key, 118);
        assert_eq!(s.hidden_games, ["a", "b"]);
        assert_eq!(s.light_meta.keys().collect::<Vec<_>>(), ["d/2"]);
        // A half-read chord would be a different shortcut, so it goes as a whole.
        assert_eq!(s.shortcuts.keys().collect::<Vec<_>>(), ["preset_next"]);
        assert_eq!(s.themes.len(), 1);
        assert_eq!((s.themes[0].name.as_str(), s.themes[0].lighting.colors.len()), ("Kept", 1));
        assert_eq!(s.games.keys().collect::<Vec<_>>(), ["steam:2"]);
        assert_eq!(s.games["steam:2"].thermal, Some(161));
        assert_eq!(s.manual_games.len(), 1);
    }

    #[test]
    fn unknown_enum_values_fall_back_to_the_default_of_their_field() {
        let s = load(
            r##"{"desktop":{"turbo_off":true,
                    "fans":{"50":{"mode":"silent","target":30},"51":{"mode":"curve","curve":[[40,20],["x",1]],"sensor":6}},
                    "lighting":{"brightness":40,"colors":{"a":"#ff0000"},"effect":{"kind":"sparkle","speed":"fast","color2":"#00ff00"}}},
                "games":{"g":{"enabled":true,"turbo":"max","lighting":{"effect":{"kind":"wave","speed":"warp"}}}}}"##,
        );
        assert!(s.desktop.turbo_off);
        assert_eq!((s.desktop.fans["50"].mode, s.desktop.fans["50"].target), (FanMode::Bios, 30));
        assert_eq!(s.desktop.fans["51"].curve, FanSetting::default().curve, "no half curves");
        assert_eq!((s.desktop.fans["51"].mode, s.desktop.fans["51"].sensor), (FanMode::Curve, Some(6)));
        let l = &s.desktop.lighting;
        assert_eq!((l.brightness, l.colors.len()), (40, 1));
        assert_eq!(l.effect, Effect { kind: EffectKind::Static, speed: Speed::Fast, color2: Some("#00ff00".into()) });
        let g = &s.games["g"];
        assert!(g.enabled && g.turbo.is_none());
        assert_eq!(g.lighting.as_ref().unwrap().effect, Effect { kind: EffectKind::Wave, ..Default::default() });
    }

    #[test]
    fn a_repaired_file_is_backed_up_and_saved_once() {
        let bad = br#"{"kill_awcc":true,"light_meta":{"d/1":{"role":"lid"}}}"#;
        let b = Bench::new(bad);
        b.store().load();
        assert_eq!(b.backups(), [bad.to_vec()]);
        assert!(b.store().load().kill_awcc, "the repaired settings are on disk");
        assert_eq!(b.backups().len(), 1, "nothing left to repair");
    }

    #[test]
    fn a_good_or_missing_file_makes_no_backup() {
        let b = Bench::new(br#"{"kill_awcc":true}"#);
        assert!(b.store().load().kill_awcc);
        assert!(b.backups().is_empty());
        std::fs::remove_file(b.0.join("settings.json")).unwrap();
        assert_eq!(b.store().load(), Settings::default());
        assert!(b.backups().is_empty());
    }

    #[test]
    fn an_unreadable_file_starts_fresh_with_a_backup() {
        for bad in [&b"{ not json"[..], b"", b"[]", b"\"text\"", b"{\"kill_awcc\":\xff}"] {
            let b = Bench::new(bad);
            assert_eq!(b.store().load(), Settings::default());
            assert_eq!(b.backups(), [bad.to_vec()]);
        }
    }

    #[test]
    fn later_failures_keep_earlier_backups_up_to_a_few() {
        let b = Bench::new(b"broken 0");
        std::fs::write(b.0.join("settings.json.bad-notes"), b"not ours").unwrap();
        for i in 0..8 {
            b.write(format!("broken {i}").as_bytes());
            b.store().load();
        }
        let left: Vec<String> = b.backups().into_iter().map(|c| String::from_utf8(c).unwrap()).collect();
        assert_eq!(left, ["broken 3", "broken 4", "broken 5", "broken 6", "broken 7", "not ours"]);
    }
}
