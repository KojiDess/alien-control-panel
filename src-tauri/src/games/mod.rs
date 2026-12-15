//! Game library: finds installed games from the common launchers, and detects which one is
//! running by matching process paths against each game's install folder.

pub mod art;
pub mod vdf;

use crate::settings::ManualGame;
use base64::Engine;
use serde::Serialize;
use std::path::{Path, PathBuf};
use sysinfo::System;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub source: String,
    pub dir: String,
    /// Exact executable when known (manual games); otherwise anything inside `dir` counts.
    pub exe: Option<String>,
    #[serde(skip)]
    pub image: Option<PathBuf>,
    pub has_image: bool,
    /// What kind of picture `image` is, so the UI can fit logos instead of cropping them.
    pub art: Option<art::Art>,
    /// Folder to look for the game's exe icon in, when the picture is found lazily.
    #[serde(skip)]
    pub icon_dir: Option<PathBuf>,
}

fn game(id: String, name: String, source: &str, dir: PathBuf, exe: Option<String>, image: Option<PathBuf>) -> Game {
    let has_image = image.is_some();
    let art = image.as_ref().map(|_| art::Art::Cover);
    Game { id, name, source: source.into(), dir: dir.to_string_lossy().into_owned(), exe, image, has_image, art, icon_dir: None }
}

pub fn scan(manual: &[ManualGame]) -> Vec<Game> {
    let mut all = Vec::new();
    all.extend(steam());
    all.extend(epic());
    all.extend(xbox());
    all.extend(gog());
    all.extend(ubisoft());
    all.extend(riot());
    for m in manual {
        let dir = Path::new(&m.exe).parent().map(Path::to_path_buf).unwrap_or_default();
        all.push(game(m.id.clone(), m.name.clone(), "Added by you", dir, Some(m.exe.clone()), None));
    }
    all.retain(|g| !g.dir.is_empty());
    all.sort_by_key(|g| g.name.to_lowercase());
    all.dedup_by(|a, b| a.dir.eq_ignore_ascii_case(&b.dir) && a.exe == b.exe);
    art::fill(&mut all);
    all
}

fn steam() -> Vec<Game> {
    let root = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\Program Files (x86)\Steam"));
    let Ok(lf) = std::fs::read_to_string(root.join(r"steamapps\libraryfolders.vdf")) else { return vec![] };
    let doc = vdf::parse(&lf);
    let mut libs: Vec<PathBuf> = doc
        .get("libraryfolders")
        .map(|v| v.entries().iter().filter_map(|(_, e)| e.str("path").map(PathBuf::from)).collect())
        .unwrap_or_default();
    if libs.is_empty() {
        libs.push(root.clone());
    }
    let mut out = Vec::new();
    for lib in libs {
        let Ok(rd) = std::fs::read_dir(lib.join("steamapps")) else { continue };
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(txt) = std::fs::read_to_string(f.path()) else { continue };
            let doc = vdf::parse(&txt);
            let Some(st) = doc.get("AppState") else { continue };
            let (Some(appid), Some(title), Some(dir)) = (st.str("appid"), st.str("name"), st.str("installdir")) else { continue };
            if is_steam_tool(appid, title) {
                continue;
            }
            let img = steam_image(&root, appid);
            out.push(game(format!("steam:{appid}"), title.to_string(), "Steam", lib.join(r"steamapps\common").join(dir), None, img));
        }
    }
    out
}

fn is_steam_tool(appid: &str, name: &str) -> bool {
    let n = name.to_lowercase();
    appid == "228980"
        || n.contains("redistributable")
        || n.starts_with("proton")
        || n.starts_with("steam linux runtime")
        || n.contains("steamworks")
}

/// Steam art, wide header first (it suits the list thumbnail and the banner).
/// Old Steam: librarycache/<appid>_header.jpg. Current Steam: librarycache/<appid>/<hash>/library_header.jpg.
const STEAM_ART: [&str; 6] = ["header.jpg", "library_header.jpg", "library_hero.jpg", "library_capsule.jpg", "library_600x900.jpg", "capsule_616x353.jpg"];

fn steam_image(root: &Path, appid: &str) -> Option<PathBuf> {
    let cache = root.join(r"appcache\librarycache");
    let mut found: Vec<(usize, PathBuf)> = Vec::new();
    for (rank, name) in STEAM_ART.iter().enumerate() {
        let p = cache.join(format!("{appid}_{name}"));
        if p.is_file() {
            found.push((rank, p));
        }
    }
    let mut stack = vec![(cache.join(appid), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 2 {
                    stack.push((p, depth + 1));
                }
            } else if let Some(rank) = p.file_name().and_then(|n| n.to_str()).and_then(|n| STEAM_ART.iter().position(|a| a.eq_ignore_ascii_case(n))) {
                found.push((rank, p));
            }
        }
    }
    found.into_iter().min_by_key(|(r, _)| *r).map(|(_, p)| p)
}

fn epic() -> Vec<Game> {
    let dir = PathBuf::from(r"C:\ProgramData\Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out = Vec::new();
    for f in rd.flatten() {
        if f.path().extension().is_none_or(|e| e != "item") {
            continue;
        }
        let Ok(txt) = std::fs::read_to_string(f.path()) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) else { continue };
        let is_game = v["AppCategories"].as_array().is_some_and(|c| c.iter().any(|x| x == "games"));
        let is_dlc = v["MainGameAppName"].as_str().is_some_and(|m| Some(m) != v["AppName"].as_str());
        let (Some(name), Some(loc), Some(app)) = (v["DisplayName"].as_str(), v["InstallLocation"].as_str(), v["AppName"].as_str()) else { continue };
        if !is_game || is_dlc {
            continue;
        }
        out.push(game(format!("epic:{app}"), name.into(), "Epic Games", PathBuf::from(loc), None, None));
    }
    out
}

fn xbox() -> Vec<Game> {
    let mut out = Vec::new();
    for drive in b'C'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\XboxGames", drive as char));
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() || e.file_name() == "GameSave" {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            let content = if p.join("Content").is_dir() { p.join("Content") } else { p.clone() };
            out.push(game(format!("xbox:{}", name.to_lowercase()), name, "Xbox", content, None, None));
        }
    }
    out
}

fn gog() -> Vec<Game> {
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\GOG.com\Games") else { return vec![] };
    k.enum_keys()
        .flatten()
        .filter_map(|id| {
            let g = k.open_subkey(&id).ok()?;
            let name: String = g.get_value("gameName").ok()?;
            let path: String = g.get_value("path").ok()?;
            Some(game(format!("gog:{id}"), name, "GOG", PathBuf::from(path), None, None))
        })
        .collect()
}

fn ubisoft() -> Vec<Game> {
    let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs") else { return vec![] };
    k.enum_keys()
        .flatten()
        .filter_map(|id| {
            let dir: String = k.open_subkey(&id).ok()?.get_value("InstallDir").ok()?;
            let p = PathBuf::from(dir.replace('/', "\\"));
            let name = p.file_name()?.to_string_lossy().to_string();
            Some(game(format!("ubisoft:{id}"), name, "Ubisoft Connect", p, None, None))
        })
        .collect()
}

fn riot() -> Vec<Game> {
    let Ok(rd) = std::fs::read_dir(r"C:\Riot Games") else { return vec![] };
    rd.flatten()
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().eq_ignore_ascii_case("Riot Client"))
        .map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            game(format!("riot:{}", name.to_lowercase()), name, "Riot Games", e.path(), None, None)
        })
        .collect()
}

pub fn image_data_url(g: &Game) -> Option<String> {
    let found;
    let p = match (&g.image, &g.icon_dir) {
        (Some(p), _) => p,
        (None, Some(dir)) => {
            found = art::main_exe_cached(dir, &g.name)?;
            &found
        }
        _ => return None,
    };
    let (mime, bytes) = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        ("image/png", art::exe_icon_png(p)?)
    } else {
        (art::mime(p), std::fs::read(p).ok()?)
    };
    Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// The running game, if any: the game whose folder (or exe) contains a running process.
/// The most specific folder wins (a game inside another game's folder).
pub fn running(games: &[Game], sys: &System) -> Option<String> {
    let exes: Vec<String> = sys
        .processes()
        .values()
        .filter_map(|p| p.exe().map(|e| e.to_string_lossy().to_lowercase()))
        .collect();
    running_in(games, &exes)
}

/// The library game one of these (lowercased) executable paths belongs to; the deepest
/// install folder wins when folders nest.
pub fn running_in(games: &[Game], exes: &[String]) -> Option<String> {
    games
        .iter()
        .filter(|g| {
            let dir = format!("{}\\", g.dir.trim_end_matches('\\').to_lowercase());
            exes.iter().any(|e| match &g.exe {
                Some(x) => e.eq_ignore_ascii_case(x),
                None => e.starts_with(&dir),
            })
        })
        .max_by_key(|g| g.dir.len())
        .map(|g| g.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_games_on_any_drive() {
        let g = |id: &str, dir: &str| game(id.into(), id.into(), "Steam", PathBuf::from(dir), None, None);
        let games = vec![
            g("steam:2483190", r"C:\Program Files (x86)\Steam\steamapps\common\ForzaHorizon6"),
            g("steam:1", r"D:\SteamLibrary\steamapps\common\Game"),
            g("steam:2", r"D:\SteamLibrary\steamapps\common\Game\Sub"),
        ];
        let run = |p: &str| running_in(&games, &[p.to_lowercase()]);
        assert_eq!(run(r"C:\Program Files (x86)\Steam\steamapps\common\ForzaHorizon6\ForzaHorizon6.exe"), Some("steam:2483190".into()));
        assert_eq!(run(r"D:\SteamLibrary\steamapps\common\Game\bin\game.exe"), Some("steam:1".into()));
        assert_eq!(run(r"D:\SteamLibrary\steamapps\common\Game\Sub\x.exe"), Some("steam:2".into()));
        assert_eq!(run(r"D:\SteamLibrary\steamapps\common\GameTwo\x.exe"), None, "no prefix match on sibling folder");
        assert_eq!(run(r"C:\Windows\explorer.exe"), None);
    }

    #[test]
    fn finds_current_and_old_steam_art() {
        let root = std::env::temp_dir().join(format!("acp-steam-art-{}", std::process::id()));
        let cache = root.join(r"appcache\librarycache");
        let hashed = cache.join("2357570").join("32426bd2");
        std::fs::create_dir_all(&hashed).unwrap();
        std::fs::create_dir_all(cache.join("2357570").join("9df7b7f3")).unwrap();
        std::fs::write(hashed.join("library_header.jpg"), b"x").unwrap();
        std::fs::write(cache.join("2357570").join("9df7b7f3").join("library_hero.jpg"), b"x").unwrap();
        std::fs::write(cache.join("2357570").join("da42bd29.jpg"), b"x").unwrap(); // small icon, not art
        std::fs::write(cache.join("427520_header.jpg"), b"x").unwrap();
        assert_eq!(steam_image(&root, "2357570"), Some(hashed.join("library_header.jpg")));
        assert_eq!(steam_image(&root, "427520"), Some(cache.join("427520_header.jpg")));
        assert_eq!(steam_image(&root, "1"), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn filters_steam_tools() {
        assert!(is_steam_tool("228980", "Steamworks Common Redistributables"));
        assert!(is_steam_tool("1493710", "Proton Experimental"));
        assert!(!is_steam_tool("570", "Dota 2"));
    }

    #[test]
    fn scan_runs_on_this_machine() {
        // Smoke test: must not panic whatever launchers are installed.
        let games = scan(&[ManualGame { id: "manual:x".into(), name: "X".into(), exe: r"C:\Games\X\x.exe".into() }]);
        assert!(games.iter().any(|g| g.id == "manual:x" && g.dir == r"C:\Games\X"));
    }
}
