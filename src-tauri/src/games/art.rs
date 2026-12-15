//! Game art for launchers other than Steam. Best first: AWCC's downloaded covers (every
//! launcher, on machines that had AWCC), the launcher's own art (Xbox splash screens and
//! logos, GOG and Riot icons), then the icon of the game's executable.

use super::Game;
use serde::Serialize;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Cover = wide artwork (thumbnail and banner); Logo = square icon or logo, shown fitted
/// in the thumbnail and never stretched into the banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Art {
    Cover,
    Logo,
}

pub struct AwccCover {
    dir: String,
    title: String,
    path: PathBuf,
}

fn norm_dir(s: &str) -> String {
    s.replace("\\\\", "\\").replace('/', "\\").to_lowercase().trim_end_matches('\\').to_string()
}

fn norm_title(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub fn awcc_covers_from(json: &str, covers: &Path) -> Vec<AwccCover> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json.trim_start_matches('\u{feff}')) else { return vec![] };
    v["Games"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|g| {
                    let path = covers.join(g["FanArtPath"].as_str()?);
                    path.is_file().then(|| AwccCover {
                        dir: g["InstallPath"].as_str().map(norm_dir).unwrap_or_default(),
                        title: norm_title(g["Title"].as_str().unwrap_or("")),
                        path,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn awcc_covers() -> Vec<AwccCover> {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return vec![] };
    let base = PathBuf::from(local).join(r"Alienware\Alienware Command Center\GameLibrary");
    std::fs::read_to_string(base.join("GameLibrary.json")).map(|j| awcc_covers_from(&j, &base.join("Covers"))).unwrap_or_default()
}

pub fn find_awcc(list: &[AwccCover], g: &Game) -> Option<PathBuf> {
    let dir = norm_dir(&g.dir);
    let title = norm_title(&g.name);
    list.iter()
        .find(|c| !c.dir.is_empty() && (dir == c.dir || dir.starts_with(&format!("{}\\", c.dir))))
        .or_else(|| list.iter().find(|c| !c.title.is_empty() && c.title == title))
        .map(|c| c.path.clone())
}

/// Values of `key="…"` attributes, in document order (whole attribute names only).
fn attrs<'a>(xml: &'a str, key: &str) -> Vec<&'a str> {
    let pat = format!("{key}=\"");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = xml[from..].find(&pat) {
        let at = from + i;
        let start = at + pat.len();
        let whole = at == 0 || xml[..at].ends_with(|c: char| c.is_whitespace());
        if let Some(len) = xml[start..].find('"') {
            if whole {
                out.push(&xml[start..start + len]);
            }
            from = start + len;
        } else {
            break;
        }
    }
    out
}

/// An image named in a package manifest: the file itself, or its largest scale variant
/// (Logo.png → Logo.scale-200.png, Logo.targetsize-256.png …).
fn resolve(dir: &Path, name: &str) -> Option<PathBuf> {
    let p = dir.join(name);
    if p.is_file() {
        return Some(p);
    }
    let stem = Path::new(name).file_stem()?.to_string_lossy().to_lowercase();
    let parent = p.parent()?;
    std::fs::read_dir(parent)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.starts_with(&format!("{stem}.")) && n.ends_with(".png") && !n.contains("contrast")
        })
        .max_by_key(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .map(|e| e.path())
}

pub fn xbox_art(content: &Path) -> Option<(PathBuf, Art)> {
    let cfg = std::fs::read_to_string(content.join("MicrosoftGame.Config")).ok()?;
    let first = |keys: &[&str]| keys.iter().flat_map(|k| attrs(&cfg, k)).find_map(|n| resolve(content, n));
    first(&["SplashScreenImage"])
        .map(|p| (p, Art::Cover))
        .or_else(|| first(&["Square480x480Logo", "Square150x150Logo", "StoreLogo"]).map(|p| (p, Art::Logo)))
}

fn gog_icon(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        n.starts_with("goggame-") && n.ends_with(".ico")
    })
}

fn riot_icon(g: &Game) -> Option<PathBuf> {
    let want = norm_title(&g.name);
    std::fs::read_dir(r"C:\ProgramData\Riot Games\Metadata").ok()?.flatten().find_map(|e| {
        let n = e.file_name().to_string_lossy().to_string();
        let product = n.strip_suffix(".live")?;
        (norm_title(product) == want).then(|| e.path().join(format!("{n}.ico"))).filter(|p| p.is_file())
    })
}

/// The game's own executable: the one named like the game, else the biggest, within two
/// folder levels; uninstallers, crash reporters and redistributables don't count.
fn main_exe(dir: &Path, name: &str) -> Option<PathBuf> {
    let want = norm_title(name);
    let skip = ["unins", "crash", "redist", "setup", "vc_", "dxsetup", "report", "helper", "cef"];
    let mut found: Vec<(PathBuf, u64)> = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 2 {
                    stack.push((p, depth + 1));
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                let n = p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                if !skip.iter().any(|s| n.contains(s)) {
                    found.push((p, e.metadata().map(|m| m.len()).unwrap_or(0)));
                }
            }
        }
    }
    if let Some((p, _)) = found.iter().find(|(p, _)| p.file_stem().is_some_and(|s| norm_title(&s.to_string_lossy()) == want)) {
        return Some(p.clone());
    }
    found.into_iter().max_by_key(|(_, size)| *size).map(|(p, _)| p)
}

static EXE_CACHE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<PathBuf, Option<PathBuf>>>> =
    std::sync::LazyLock::new(Default::default);

/// `main_exe`, remembered per folder so each library folder is searched once per session.
pub fn main_exe_cached(dir: &Path, name: &str) -> Option<PathBuf> {
    if let Some(hit) = EXE_CACHE.lock().ok().and_then(|c| c.get(dir).cloned()) {
        return hit;
    }
    let found = main_exe(dir, name);
    if let Ok(mut c) = EXE_CACHE.lock() {
        c.insert(dir.to_path_buf(), found.clone());
    }
    found
}

/// Give every game without Steam art the best picture available.
pub fn fill(games: &mut [Game]) {
    let awcc = awcc_covers();
    for g in games.iter_mut().filter(|g| g.image.is_none()) {
        let dir = PathBuf::from(&g.dir);
        let found = find_awcc(&awcc, g)
            .map(|p| (p, Art::Cover))
            .or_else(|| match g.source.as_str() {
                "Xbox" => xbox_art(&dir),
                "GOG" => gog_icon(&dir).map(|p| (p, Art::Logo)),
                "Riot Games" => riot_icon(g).map(|p| (p, Art::Logo)),
                _ => None,
            })
            .or_else(|| g.exe.as_ref().map(PathBuf::from).filter(|p| p.is_file()).map(|p| (p, Art::Logo)));
        if let Some((p, art)) = found {
            g.image = Some(p);
            g.art = Some(art);
            g.has_image = true;
        } else if dir.is_dir() {
            // Searching the folder for the exe is slow on big libraries: leave it to the
            // image request, which runs off the engine thread.
            g.icon_dir = Some(dir);
            g.art = Some(Art::Logo);
            g.has_image = true;
        }
    }
}

pub fn mime(p: &Path) -> &'static str {
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}

/// The executable's largest icon (up to 256 px) as PNG bytes.
pub fn exe_icon_png(exe: &Path) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO};

    if !exe.is_file() {
        return None;
    }
    let wide: Vec<u16> = exe.as_os_str().encode_wide().collect();
    if wide.len() >= 260 {
        return None;
    }
    let mut name = [0u16; 260];
    name[..wide.len()].copy_from_slice(&wide);
    unsafe {
        let mut icon = [HICON::default()];
        if PrivateExtractIconsW(&name, 0, 256, 256, Some(&mut icon), None, 0) == 0 || icon[0].is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let ok = GetIconInfo(icon[0], &mut info).is_ok();
        let result = (|| {
            if !ok || info.hbmColor.is_invalid() {
                return None;
            }
            let mut bm = BITMAP::default();
            if GetObjectW(info.hbmColor.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
                return None;
            }
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut px = vec![0u8; (w * h * 4) as usize];
            let dc = GetDC(None);
            let lines = GetDIBits(dc, info.hbmColor, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if lines == 0 {
                return None;
            }
            let no_alpha = px.chunks(4).all(|c| c[3] == 0);
            for c in px.chunks_mut(4) {
                c.swap(0, 2); // BGRA → RGBA
                if no_alpha {
                    c[3] = 255; // old icons keep transparency in the mask; show them opaque
                }
            }
            let mut out = Vec::new();
            {
                let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                let mut wr = enc.write_header().ok()?;
                wr.write_image_data(&px).ok()?;
            }
            Some(out)
        })();
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(info.hbmColor.into());
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        let _ = DestroyIcon(icon[0]);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("acp-art-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn matches_awcc_cover_by_folder_or_title() {
        let covers = tmp("awcc");
        std::fs::write(covers.join("f.png"), b"x").unwrap();
        std::fs::write(covers.join("m.png"), b"x").unwrap();
        let json = r#"{"Games":[
            {"Title":"Fortnite","FanArtPath":"f.png","InstallPath":"C:\\\\Program Files\\\\Epic Games\\\\Fortnite"},
            {"Title":"Minecraft Launcher","FanArtPath":"m.png","InstallPath":null},
            {"Title":"No Art","FanArtPath":null,"InstallPath":"C:\\Games\\NoArt"},
            {"Title":"Gone","FanArtPath":"missing.png","InstallPath":"C:\\Games\\Gone"}]}"#;
        let list = awcc_covers_from(json, &covers);
        assert_eq!(list.len(), 2, "entries without a file on disk are skipped");
        let g = |name: &str, dir: &str| crate::games::game("x".into(), name.into(), "Epic Games", PathBuf::from(dir), None, None);
        assert_eq!(find_awcc(&list, &g("Fortnite", r"C:\Program Files\Epic Games\Fortnite\")), Some(covers.join("f.png")));
        assert_eq!(find_awcc(&list, &g("Minecraft Launcher", r"C:\XboxGames\Minecraft Launcher\Content")), Some(covers.join("m.png")));
        assert_eq!(find_awcc(&list, &g("minecraft  launcher!", r"D:\x")), Some(covers.join("m.png")), "title match ignores case and punctuation");
        assert_eq!(find_awcc(&list, &g("Other", r"C:\Games\Other")), None);
    }

    #[test]
    fn xbox_prefers_splash_then_square_logo() {
        let d = tmp("xbox");
        let cfg = r#"<Game><ShellVisuals OverrideLogo="GraphicsLogoOverride.png" SplashScreenImage="SplashScreenOverride.png" /><ShellVisuals Square150x150Logo="GraphicsLogo.png" StoreLogo="StoreLogo.png" SplashScreenImage="SplashScreen.png" /></Game>"#;
        std::fs::write(d.join("MicrosoftGame.Config"), cfg).unwrap();
        std::fs::write(d.join("GraphicsLogo.png"), b"x").unwrap();
        std::fs::write(d.join("StoreLogo.png"), b"x").unwrap();
        assert_eq!(xbox_art(&d), Some((d.join("GraphicsLogo.png"), Art::Logo)));
        std::fs::write(d.join("SplashScreen.png"), b"x").unwrap();
        assert_eq!(xbox_art(&d), Some((d.join("SplashScreen.png"), Art::Cover)), "missing override is skipped");
        assert_eq!(xbox_art(&tmp("xbox-empty")), None);
    }

    #[test]
    fn fallback_icon_resolves_lazily() {
        let d = tmp("lazy");
        std::fs::copy(r"C:\Windows\explorer.exe", d.join("ZzTestGame.exe")).unwrap();
        let mut games = vec![crate::games::game("ubisoft:zz".into(), "ZzTestGame".into(), "Ubisoft Connect", d.clone(), None, None)];
        fill(&mut games);
        let g = &games[0];
        assert!(g.image.is_none(), "no folder walk while scanning");
        assert_eq!(g.icon_dir.as_deref(), Some(d.as_path()));
        assert!(g.has_image);
        assert_eq!(g.art, Some(Art::Logo));
        assert!(crate::games::image_data_url(g).unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn mime_by_extension() {
        assert_eq!(mime(Path::new("a.JPG")), "image/jpeg");
        assert_eq!(mime(Path::new("a.png")), "image/png");
        assert_eq!(mime(Path::new("a.ico")), "image/x-icon");
    }

    #[test]
    fn exe_icon_becomes_png() {
        let png = exe_icon_png(Path::new(r"C:\Windows\explorer.exe")).expect("icon");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(exe_icon_png(Path::new(r"C:\does\not\exist.exe")).is_none());
    }
}

