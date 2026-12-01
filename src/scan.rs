//! Finding game launchers, then the games each one installed: how to start
//! every game, where it lives (to notice it running), and whatever art its
//! launcher keeps on disk.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, Serialize)]
pub struct Launcher {
    pub id: &'static str,
    pub name: &'static str,
    /// What "open the launcher" runs: an exe, a URL or a shell: path.
    pub open: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Art {
    pub cover: Option<PathBuf>,
    pub hero: Option<PathBuf>,
    pub logo: Option<PathBuf>,
    /// A picture, or an .exe/.ico to pull the icon from.
    pub icon: Option<PathBuf>,
    /// Store artwork on the web, for Xbox games that aren't installed.
    #[serde(default)]
    pub web_cover: Option<String>,
    #[serde(default)]
    pub web_hero: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub launcher: String,
    /// What starting it runs: an exe, a URL (steam://...) or a shell: path.
    pub target: String,
    #[serde(default)]
    pub args: String,
    /// Install folder: a process running from inside it means it's playing.
    #[serde(default)]
    pub dir: Option<PathBuf>,
    /// The game's own exe, for icons.
    #[serde(default)]
    pub exe: Option<PathBuf>,
    #[serde(default)]
    pub art: Art,
    /// The sleeve colour its launcher suggests (Xbox BackgroundColor).
    #[serde(default)]
    pub tint: Option<String>,
    /// A utility that runs next to games (Wallpaper Engine): starts hidden.
    #[serde(default)]
    pub tool: bool,
    /// "" = installed and current; "update" = an update waits or downloads;
    /// "installing" = still downloading; "sealed" = owned, not installed
    /// (then `target`/`args` install it).
    #[serde(default)]
    pub state: String,
    /// [bytes downloaded, bytes to download] while an update/install runs.
    #[serde(default)]
    pub progress: Option<[u64; 2]>,
    /// Microsoft Store product id (Xbox games): what installs and updates use.
    #[serde(default)]
    pub store_id: Option<String>,
    /// In the Game Pass for PC catalogue.
    #[serde(default)]
    pub pass: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct Scan {
    pub launchers: Vec<Launcher>,
    pub games: Vec<Game>,
    /// Installed programs not taken for games, for adding a missed one.
    pub programs: Vec<Game>,
}

impl Scan {
    fn add_launcher(&mut self, id: &'static str, name: &'static str, open: String) {
        if !self.launchers.iter().any(|l| l.id == id) {
            self.launchers.push(Launcher { id, name, open });
        }
    }
}

/// Launchers known by their uninstall entry: (id, name, DisplayName prefix).
const LAUNCHERS: &[(&str, &str, &str)] = &[
    ("ea", "EA app", "EA app"),
    ("ubisoft", "Ubisoft Connect", "Ubisoft Connect"),
    ("battlenet", "Battle.net", "Battle.net"),
    ("riot", "Riot Client", "Riot Client"),
    ("gog", "GOG Galaxy", "GOG GALAXY"),
    ("rockstar", "Rockstar Games", "Rockstar Games Launcher"),
    ("amazon", "Amazon Games", "Amazon Games"),
];
const ORDER: &[&str] = &[
    "steam", "epic", "xbox", "ea", "ubisoft", "battlenet", "riot", "gog", "rockstar", "amazon",
];

/// Steamworks Common Redistributables: not something anyone plays.
const STEAM_SKIP: &[&str] = &["228980"];
/// Wallpaper Engine, Crosshair X, Mouse X: utilities that run alongside
/// games (often from boot), so they start in B-sides and never "play".
const STEAM_TOOLS: &[&str] = &["431960", "1366800", "4255580"];

pub fn scan() -> Scan {
    let mut s = Scan::default();
    steam(&mut s);
    epic(&mut s);
    xbox(&mut s);
    gog(&mut s);
    registry(&mut s);
    riot_sealed(&mut s);
    xbox_sealed(&mut s);
    // The same folder from two sources (GOG's own key and its uninstall
    // entry, say): the launcher-specific one came first and wins.
    let mut seen = HashSet::new();
    s.games
        .retain(|g| g.dir.as_deref().is_none_or(|d| seen.insert(key(d))));
    for g in &mut s.games {
        g.name = clean(&g.name);
    }
    // Owned on Steam but installed through Xbox (say), or sealed on two
    // launchers: one record is enough. Store titles carry edition names.
    let mut names: HashSet<String> = s
        .games
        .iter()
        .filter(|g| g.state != "sealed")
        .map(|g| base_name(&g.name))
        .collect();
    s.games
        .retain(|g| g.state != "sealed" || names.insert(base_name(&g.name)));
    s.games.sort_by_cached_key(|g| g.name.to_lowercase());
    let mut names = HashSet::new();
    s.programs.retain(|p| {
        p.dir.as_deref().is_none_or(|d| !seen.contains(&key(d))) && names.insert(p.name.to_lowercase())
    });
    s.programs.sort_by_cached_key(|g| g.name.to_lowercase());
    s.launchers
        .sort_by_key(|l| ORDER.iter().position(|o| *o == l.id));
    s
}

// ---------------------------------------------------------------- helpers

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A path for comparing: lowercase, backslashes, no trailing slash.
pub fn key(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// "Call of Duty®" -> "Call of Duty".
pub fn clean(name: &str) -> String {
    name.replace(['®', '™', '©'], "").trim().to_string()
}

/// A name to compare across launchers: "VALORANT PC", "Forza Horizon 5
/// Deluxe Edition" and "Call of Duty®: Black Ops 6 - Standard Edition
/// (Windows)" lose their edition and platform words.
pub fn base_name(name: &str) -> String {
    const NOISE: &[&str] = &[
        "standard", "deluxe", "ultimate", "anniversary", "gold", "complete", "definitive", "premium",
        "edition", "bundle", "pc", "windows", "game", "preview",
    ];
    let n = clean(name).to_lowercase();
    let head = n.split(['(', '–', '—']).next().unwrap_or(&n);
    let head = head.split(" - ").next().unwrap_or(head);
    head.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !NOISE.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The text of the first `<tag>...</tag>`.
fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&close)?;
    Some(xml[start..end].trim().to_string()).filter(|s| !s.is_empty())
}

fn is_exe(p: &Path) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))
}

fn uninstaller(p: &Path) -> bool {
    let n = p
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    ["unins", "uninstall", "cleanup", "setup", "update"]
        .iter()
        .any(|w| n.contains(w))
}

/// Folders that are never one program's own (Program Files itself, ...).
pub fn plausible_dir(p: &Path) -> bool {
    let k = key(p);
    let win = env_path("SystemRoot")
        .map(|w| key(&w))
        .unwrap_or_else(|| "c:\\windows".into());
    let generic = [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "ProgramData",
    ]
    .iter()
    .filter_map(|v| env_path(v))
    .any(|g| key(&g) == k);
    k.len() > 3
        && !generic
        && !k.starts_with(&win)
        && !k.ends_with("\\appdata\\local\\programs")
        && !k.contains("\\common files")
        && !k.contains("\\package cache")
        && p.is_dir()
}

/// The biggest .exe in `dir` (usually the game itself): the shallowest
/// folder that has one wins, up to 5 levels down (Fortnite's is in
/// FortniteGame\Binaries\Win64).
pub fn largest_exe(dir: &Path) -> Option<PathBuf> {
    const SKIP: &[&str] = &[
        "engine", "redist", "_commonredist", "directx", "support", "content", "paks",
        "localization", "uninstall", "crashreporter",
    ];
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..5 {
        let mut best: Option<(u64, PathBuf)> = None;
        let mut next = Vec::new();
        for d in &level {
            let Ok(rd) = fs::read_dir(d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() && !ft.is_symlink() {
                    if !SKIP.contains(&e.file_name().to_string_lossy().to_lowercase().as_str()) {
                        next.push(p);
                    }
                } else if is_exe(&p) && !uninstaller(&p) {
                    let len = e.metadata().map(|m| m.len()).unwrap_or(0);
                    if best.as_ref().is_none_or(|(l, _)| len > *l) {
                        best = Some((len, p));
                    }
                }
            }
        }
        if let Some((_, p)) = best {
            return Some(p);
        }
        // shortcut: very wide trees (whole libraries) stop the search early.
        if next.len() > 400 {
            return None;
        }
        level = next;
    }
    None
}

fn utf16(b: &[u8]) -> String {
    let w: Vec<u16> = b
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&w)
}

/// A file's text, UTF-8 or UTF-16 (MicrosoftGame.config can be either).
fn read_text(path: &Path) -> Option<String> {
    let b = fs::read(path).ok()?;
    if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        return Some(utf16(rest));
    }
    Some(String::from_utf8_lossy(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).into_owned())
}

/// `attr="value"` on the first `<tag ...>` in some XML.
pub fn xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = xml
        .match_indices(&open)
        .map(|(i, _)| i)
        .find(|&i| xml[i + open.len()..].starts_with(char::is_whitespace))?;
    let el = &xml[start..start + xml[start..].find('>')?];
    let k = format!("{attr}=\"");
    let at = el
        .match_indices(&k)
        .map(|(i, _)| i)
        .find(|&i| el[..i].ends_with(char::is_whitespace))?;
    let v = &el[at + k.len()..];
    Some(v[..v.find('"')?].to_string()).filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------- Steam

/// The quoted strings on a line of a Valve KeyValues (.vdf/.acf) file.
pub fn vdf_strings(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut inside = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (inside, c) {
            (false, '"') => inside = true,
            (true, '"') => {
                inside = false;
                out.push(std::mem::take(&mut cur));
            }
            (true, '\\') => cur.extend(chars.next()),
            (true, c) => cur.push(c),
            _ => {}
        }
    }
    out
}

pub fn vdf_value(text: &str, k: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let s = vdf_strings(l);
        (s.len() == 2 && s[0].eq_ignore_ascii_case(k)).then(|| s[1].clone())
    })
}

/// Steam keeps art in librarycache\<appid>\, newer art one folder deeper,
/// and old installs as librarycache\<appid>_<name>.
fn steam_art(cache: &Path, appid: &str, names: &[&str]) -> Option<PathBuf> {
    let dir = cache.join(appid);
    names.iter().find_map(|n| {
        let p = dir.join(n);
        if p.is_file() {
            return Some(p);
        }
        fs::read_dir(&dir)
            .ok()
            .and_then(|rd| rd.flatten().map(|e| e.path().join(n)).find(|p| p.is_file()))
            .or_else(|| Some(cache.join(format!("{appid}_{n}"))).filter(|p| p.is_file()))
    })
}

fn steam(s: &mut Scan) {
    let Some(root) = crate::steam::root() else { return };
    s.add_launcher("steam", "Steam", "steam://open/games".into());
    let cache = root.join("appcache\\librarycache");
    let info = crate::steam::app_info(&root.join("appcache\\appinfo.vdf"));
    let kind = |id: &str| {
        id.parse::<u32>()
            .ok()
            .and_then(|n| info.get(&n))
            .map(|(_, k)| k.to_lowercase())
    };
    for lib in crate::steam::libraries(&root) {
        let apps = lib.join("steamapps");
        let Ok(rd) = fs::read_dir(&apps) else { continue };
        for e in rd.flatten() {
            let f = e.file_name().to_string_lossy().into_owned();
            if !(f.starts_with("appmanifest_") && f.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = fs::read_to_string(e.path()) else {
                continue;
            };
            let (Some(id), Some(name), Some(dir)) = (
                vdf_value(&text, "appid"),
                vdf_value(&text, "name"),
                vdf_value(&text, "installdir"),
            ) else {
                continue;
            };
            let dir = apps.join("common").join(dir);
            let (installed, update, progress) = crate::steam::manifest_state(&text);
            // A fresh install may not have its folder yet; an installed game must.
            if STEAM_SKIP.contains(&id.as_str()) || (installed && !dir.is_dir()) {
                continue;
            }
            let state = if !installed {
                "installing"
            } else if update {
                "update"
            } else {
                ""
            };
            let exe = largest_exe(&dir);
            s.games.push(Game {
                art: Art {
                    cover: steam_art(&cache, &id, &["library_600x900.jpg"]),
                    hero: steam_art(&cache, &id, &["library_hero.jpg", "header.jpg"]),
                    logo: steam_art(&cache, &id, &["logo.png"]),
                    icon: exe.clone(),
                    ..Default::default()
                },
                tool: STEAM_TOOLS.contains(&id.as_str())
                    || matches!(kind(&id).as_deref(), Some("application" | "tool")),
                id: format!("steam:{id}"),
                name,
                launcher: "steam".into(),
                target: format!("steam://rungameid/{id}"),
                state: state.into(),
                progress: progress.filter(|_| !state.is_empty()),
                dir: dir.is_dir().then_some(dir),
                exe,
                ..Default::default()
            });
        }
    }
    // Games this account has played but that aren't installed: sealed
    // records, installed through Steam's own install dialog.
    let played = crate::steam::localconfig(&root)
        .map(|t| crate::steam::played_apps(&t))
        .unwrap_or_default();
    for appid in played {
        let id = appid.to_string();
        let Some((name, kind)) = info.get(&appid) else { continue };
        if !kind.eq_ignore_ascii_case("game")
            || STEAM_SKIP.contains(&id.as_str())
            || s.games.iter().any(|g| g.id == format!("steam:{id}"))
        {
            continue;
        }
        s.games.push(Game {
            art: Art {
                cover: steam_art(&cache, &id, &["library_600x900.jpg"]),
                hero: steam_art(&cache, &id, &["library_hero.jpg", "header.jpg"]),
                logo: steam_art(&cache, &id, &["logo.png"]),
                icon: None,
                ..Default::default()
            },
            id: format!("steam:{id}"),
            name: name.clone(),
            launcher: "steam".into(),
            target: format!("steam://install/{id}"),
            state: "sealed".into(),
            ..Default::default()
        });
    }
}

// ----------------------------------------------------------------- Epic

fn epic(s: &mut Scan) {
    let Some(dir) = env_path("ProgramData")
        .map(|p| p.join("Epic\\EpicGamesLauncher\\Data\\Manifests"))
        .filter(|p| p.is_dir())
    else {
        return;
    };
    s.add_launcher("epic", "Epic Games", "com.epicgames.launcher://store".into());
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().extension().is_none_or(|x| x != "item") {
            continue;
        }
        let Some(m) = fs::read_to_string(e.path())
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        else {
            continue;
        };
        let g = |k: &str| m[k].as_str().unwrap_or("").to_string();
        let install = PathBuf::from(g("InstallLocation"));
        let not_game = m["AppCategories"]
            .as_array()
            .is_some_and(|c| !c.iter().any(|v| v == "games"));
        if not_game || m["bIsIncompleteInstall"] == true || !install.is_dir() {
            continue;
        }
        let exe = Some(install.join(g("LaunchExecutable")))
            .filter(|p| p.is_file())
            .or_else(|| largest_exe(&install));
        s.games.push(Game {
            id: format!("epic:{}", g("AppName")),
            name: g("DisplayName"),
            launcher: "epic".into(),
            target: format!(
                "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true",
                g("CatalogNamespace"),
                g("CatalogItemId"),
                g("AppName")
            ),
            art: Art {
                icon: exe.clone(),
                ..Default::default()
            },
            dir: Some(install),
            exe,
            ..Default::default()
        });
    }
}

// ----------------------------------------------------------------- Xbox

/// The folders listed in a drive's `.GamingRoot` (where the Xbox app
/// installs games): "RGBX", a count, then NUL-separated UTF-16 names.
pub fn gaming_roots(bytes: &[u8]) -> Vec<String> {
    if bytes.len() < 8 || &bytes[..4] != b"RGBX" {
        return Vec::new();
    }
    utf16(&bytes[8..])
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// A picture the config names, or its `.scale-100`-style variant.
fn xbox_logo(content: &Path, rel: &str) -> Option<PathBuf> {
    let p = content.join(rel);
    if p.is_file() {
        return Some(p);
    }
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    ["scale-100", "scale-200", "scale-150", "scale-400"]
        .iter()
        .map(|s| p.with_file_name(format!("{stem}.{s}.png")))
        .find(|p| p.is_file())
}

fn xbox(s: &mut Scan) {
    let families: Vec<String> = env_path("LOCALAPPDATA")
        .and_then(|p| fs::read_dir(p.join("Packages")).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    if families.iter().any(|f| f.starts_with("Microsoft.GamingApp_")) {
        s.add_launcher(
            "xbox",
            "Xbox",
            "shell:AppsFolder\\Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App".into(),
        );
    }
    for root in crate::win::fixed_drives() {
        let Ok(bytes) = fs::read(root.join(".GamingRoot")) else {
            continue;
        };
        for folder in gaming_roots(&bytes) {
            for e in fs::read_dir(root.join(&folder)).into_iter().flatten().flatten() {
                let content = e.path().join("Content");
                let (Some(cfg), Some(manifest)) = (
                    read_text(&content.join("MicrosoftGame.config")),
                    read_text(&content.join("appxmanifest.xml")),
                ) else {
                    continue;
                };
                // DLC and "game stub" packages have no app of their own.
                let (Some(identity), Some(app)) = (
                    xml_attr(&cfg, "Identity", "Name"),
                    xml_attr(&manifest, "Application", "Id"),
                ) else {
                    continue;
                };
                let Some(family) = families
                    .iter()
                    .find(|f| f.strip_prefix(identity.as_str()).is_some_and(|r| r.starts_with('_')))
                else {
                    continue;
                };
                let visual = |a: &str| xml_attr(&cfg, "ShellVisuals", a);
                let pic = |a: &str| visual(a).and_then(|r| xbox_logo(&content, &r));
                s.games.push(Game {
                    id: format!("xbox:{identity}"),
                    name: visual("DefaultDisplayName")
                        .unwrap_or_else(|| e.file_name().to_string_lossy().into_owned()),
                    launcher: "xbox".into(),
                    target: format!("shell:AppsFolder\\{family}!{app}"),
                    art: Art {
                        cover: pic("Square480x480Logo"),
                        hero: pic("SplashScreenImage"),
                        logo: None,
                        icon: pic("Square150x150Logo").or_else(|| pic("StoreLogo")),
                        ..Default::default()
                    },
                    tint: visual("BackgroundColor").filter(|c| c.starts_with('#')),
                    store_id: xml_text(&cfg, "StoreId"),
                    exe: xml_attr(&cfg, "Executable", "Name")
                        .map(|n| content.join(n))
                        .filter(|p| p.is_file()),
                    dir: Some(e.path()),
                    ..Default::default()
                });
            }
        }
    }
}

// ------------------------------------------------------------------ GOG

fn gog(s: &mut Scan) {
    let hk = RegKey::predef(HKEY_LOCAL_MACHINE);
    let galaxy = hk
        .open_subkey("SOFTWARE\\WOW6432Node\\GOG.com\\GalaxyClient\\paths")
        .and_then(|k| k.get_value::<String, _>("client"))
        .ok()
        .map(|d| PathBuf::from(d).join("GalaxyClient.exe"))
        .filter(|p| p.is_file());
    if let Some(g) = &galaxy {
        s.add_launcher("gog", "GOG Galaxy", g.to_string_lossy().into_owned());
    }
    let Ok(games) = hk.open_subkey("SOFTWARE\\WOW6432Node\\GOG.com\\Games") else {
        return;
    };
    for id in games.enum_keys().flatten() {
        let Ok(k) = games.open_subkey(&id) else { continue };
        let v = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
        let (exe, dir) = (PathBuf::from(v("exe")), PathBuf::from(v("path")));
        if !exe.is_file() {
            continue;
        }
        let (target, args) = match &galaxy {
            Some(g) => (
                g.to_string_lossy().into_owned(),
                format!("/command=runGame /gameId={id} /path=\"{}\"", dir.display()),
            ),
            None => (exe.to_string_lossy().into_owned(), v("launchParam")),
        };
        s.games.push(Game {
            id: format!("gog:{id}"),
            name: v("gameName"),
            launcher: "gog".into(),
            target,
            args,
            art: Art {
                icon: Some(exe.clone()),
                ..Default::default()
            },
            dir: Some(dir),
            exe: Some(exe),
            ..Default::default()
        });
    }
}

// ------------------------------------------------------------- Registry

struct Entry {
    key: String,
    name: String,
    publisher: String,
    uninstall: String,
    dir: Option<PathBuf>,
    /// DisplayIcon when it's the program's own exe.
    exe: Option<PathBuf>,
    icon: Option<PathBuf>,
}

fn uninstall_entries() -> Vec<Entry> {
    const UNINSTALL: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
    let views = [
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, 0),
    ];
    let mut out = Vec::new();
    for (hive, view) in views {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(UNINSTALL, KEY_READ | view)
        else {
            continue;
        };
        for k_name in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey_with_flags(&k_name, KEY_READ | view) else {
                continue;
            };
            let s = |n: &str| {
                k.get_value::<String, _>(n)
                    .ok()
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
            };
            let Some(name) = s("DisplayName") else { continue };
            if k.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1
                || s("ParentKeyName").is_some()
            {
                continue;
            }
            // "C:\App\app.exe",0 -> C:\App\app.exe
            let icon = s("DisplayIcon")
                .map(|v| PathBuf::from(v.split(',').next().unwrap_or("").trim().trim_matches('"')))
                .filter(|p| p.is_file());
            let dir = s("InstallLocation")
                .map(|p| PathBuf::from(p.trim_matches('"').replace('/', "\\").trim_end_matches('\\')))
                .filter(|p| plausible_dir(p))
                .or_else(|| {
                    icon.as_deref()
                        .and_then(Path::parent)
                        .map(Path::to_path_buf)
                        .filter(|p| plausible_dir(p))
                });
            out.push(Entry {
                exe: icon
                    .clone()
                    .filter(|p| is_exe(p) && !uninstaller(p) && !key(p).contains("\\package cache\\")),
                key: k_name,
                name,
                publisher: s("Publisher").unwrap_or_default(),
                uninstall: s("UninstallString").unwrap_or_default(),
                dir,
                icon,
            });
        }
    }
    out
}

/// Uninstall entries that are games: by who makes them or where they are.
/// Launchers and clients stay apps.
fn looks_like_game(name: &str, publisher: &str, dir: Option<&Path>) -> bool {
    const PUBLISHERS: &[&str] = &[
        "riot games", "wargaming", "activision", "ubisoft", "electronic arts", "mojang", "mihoyo",
        "cognosphere", "hoyoverse", "rockstar games", "bungie", "blizzard", "roblox", "innersloth",
        "re-logic", "krafton", "facepunch", "robtop", "concernedape", "bethesda", "cd projekt",
        "square enix", "bandai namco", "sega", "capcom", "valve", "paradox", "devolver",
    ];
    let n = name.to_lowercase();
    if [
        "launcher", "client", "connect", "updater", "anti-cheat", "anticheat", "vanguard",
        "game bar", "overlay", "redist", "runtime", "sdk", "driver",
    ]
    .iter()
    .any(|w| n.contains(w))
    {
        return false;
    }
    let p = publisher.to_lowercase();
    let d = dir.map(key).unwrap_or_default();
    PUBLISHERS.iter().any(|x| p.contains(x))
        || d.contains("\\games\\")
        || d.contains(" games\\")
        || d.contains("\\steamlibrary\\")
}

fn riot_client() -> Option<PathBuf> {
    let t = fs::read_to_string(env_path("ProgramData")?.join("Riot Games\\RiotClientInstalls.json"))
        .ok()?;
    let v: serde_json::Value = serde_json::from_str(&t).ok()?;
    Some(PathBuf::from(v["rc_default"].as_str()?.replace('/', "\\"))).filter(|p| p.is_file())
}

/// "valorant.live" -> ("valorant", "live").
pub fn riot_product(key_rest: &str) -> (&str, &str) {
    key_rest.rsplit_once('.').unwrap_or((key_rest, "live"))
}

/// Riot products the client knows (a Metadata\<product>.live folder) but
/// that aren't installed: sealed records. Starting the product through the
/// client opens its install page.
fn riot_sealed(s: &mut Scan) {
    let (Some(client), Some(meta)) = (
        riot_client(),
        env_path("ProgramData").map(|p| p.join("Riot Games\\Metadata")),
    ) else {
        return;
    };
    for e in fs::read_dir(meta).into_iter().flatten().flatten() {
        let folder = e.file_name().to_string_lossy().into_owned();
        let Some(product) = folder.strip_suffix(".live") else { continue };
        let id = format!("riot:Riot Game {folder}");
        if s.games.iter().any(|g| g.id == id) {
            continue;
        }
        let icon = e.path().join(format!("{folder}.ico"));
        s.games.push(Game {
            id,
            name: riot_name(product),
            launcher: "riot".into(),
            target: client.to_string_lossy().into_owned(),
            args: format!("--launch-product={product} --launch-patchline=live"),
            art: Art {
                icon: icon.is_file().then_some(icon),
                ..Default::default()
            },
            state: "sealed".into(),
            ..Default::default()
        });
    }
}

/// Xbox games the account has played and the Game Pass catalogue (both from
/// the Xbox app's cache) that aren't installed: sealed records, downloaded
/// through the Store's install API.
fn xbox_sealed(s: &mut Scan) {
    if !s.launchers.iter().any(|l| l.id == "xbox") {
        return;
    }
    for p in crate::xbox::played() {
        // Same id an installed copy gets: the package identity.
        let id = match p.pfn.as_deref().and_then(|f| f.split('_').next()) {
            Some(identity) => format!("xbox:{identity}"),
            None => format!("xbox:store:{}", p.product),
        };
        if let Some(g) = s.games.iter_mut().find(|g| g.id == id || g.store_id.as_deref() == Some(&p.product)) {
            g.pass |= p.pass;
            continue;
        }
        s.games.push(Game {
            id,
            name: p.title,
            launcher: "xbox".into(),
            target: format!("ms-windows-store://pdp/?productid={}", p.product),
            art: Art {
                web_cover: p.cover,
                web_hero: p.hero,
                ..Default::default()
            },
            store_id: Some(p.product),
            pass: p.pass,
            state: "sealed".into(),
            ..Default::default()
        });
    }
}

/// Riot's product ids -> the names it shows ("bacon" is Legends of Runeterra).
pub fn riot_name(product: &str) -> String {
    match product {
        "league_of_legends" => "League of Legends".into(),
        "teamfighttactics" => "Teamfight Tactics".into(),
        "valorant" => "VALORANT".into(),
        "bacon" => "Legends of Runeterra".into(),
        "lion" => "2XKO".into(),
        p => p
            .split('_')
            .map(|w| {
                let mut c = w.chars();
                c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn registry(s: &mut Scan) {
    let riot = riot_client();
    for e in uninstall_entries() {
        let pubr = e.publisher.to_lowercase();
        let un = e.uninstall.to_lowercase();
        if let Some(&(id, name, _)) = LAUNCHERS.iter().find(|(_, _, dn)| e.name.starts_with(dn)) {
            let open = match id {
                "riot" => riot.clone(),
                // Its uninstall entry only knows the installer.
                "ea" => RegKey::predef(HKEY_LOCAL_MACHINE)
                    .open_subkey("SOFTWARE\\Electronic Arts\\EA Desktop")
                    .and_then(|k| k.get_value::<String, _>("LauncherAppPath"))
                    .ok()
                    .map(PathBuf::from)
                    .filter(|p| p.is_file()),
                _ => e.exe.clone().or_else(|| e.dir.as_deref().and_then(largest_exe)),
            };
            if let Some(open) = open {
                s.add_launcher(id, name, open.to_string_lossy().into_owned());
            }
            continue;
        }
        // Steam's and Epic's games came from their own files already.
        if e.key.starts_with("Steam App ")
            || un.contains("com.epicgames.launcher")
            || matches!(e.name.as_str(), "Steam" | "Epic Games Launcher" | "Epic Online Services")
        {
            continue;
        }
        let (launcher, target, args) = if let Some(rest) = e.key.strip_prefix("Riot Game ") {
            let (Some(client), false) = (&riot, rest.starts_with("Riot_Client")) else {
                continue;
            };
            let (product, patch) = riot_product(rest);
            (
                "riot",
                client.to_string_lossy().into_owned(),
                format!("--launch-product={product} --launch-patchline={patch}"),
            )
        } else if let Some(id) = e.key.strip_prefix("Uplay Install ") {
            ("ubisoft", format!("uplay://launch/{id}/0"), String::new())
        } else {
            let launcher = if pubr.contains("blizzard") {
                "battlenet"
            } else if un.contains("eainstaller") || pubr.contains("electronic arts") {
                "ea"
            } else if pubr.contains("rockstar games") {
                "rockstar"
            } else if e.key.starts_with("AmazonGames/") {
                "amazon"
            } else if pubr.contains("gog.com") {
                "gog"
            } else if looks_like_game(&e.name, &pubr, e.dir.as_deref()) {
                "other"
            } else {
                if let Some(exe) = &e.exe {
                    s.programs.push(Game {
                        id: format!("prog:{}", e.key),
                        name: clean(&e.name),
                        launcher: "custom".into(),
                        target: exe.to_string_lossy().into_owned(),
                        art: Art {
                            icon: Some(exe.clone()),
                            ..Default::default()
                        },
                        dir: exe.parent().map(Path::to_path_buf),
                        exe: Some(exe.clone()),
                        ..Default::default()
                    });
                }
                continue;
            };
            let Some(exe) = e.exe.clone().or_else(|| e.dir.as_deref().and_then(largest_exe)) else {
                continue;
            };
            (launcher, exe.to_string_lossy().into_owned(), String::new())
        };
        let exe = e.exe.clone().or_else(|| e.dir.as_deref().and_then(largest_exe));
        s.games.push(Game {
            id: format!("{launcher}:{}", e.key),
            name: e.name,
            launcher: launcher.into(),
            target,
            args,
            art: Art {
                icon: e.icon.or_else(|| exe.clone()),
                ..Default::default()
            },
            dir: e.dir,
            exe,
            ..Default::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vdf_lines() {
        assert_eq!(
            vdf_strings("\t\t\"path\"\t\t\"D:\\\\SteamLibrary\""),
            vec!["path".to_string(), "D:\\SteamLibrary".to_string()]
        );
        let acf = "\"AppState\"\n{\n\"appid\" \"570\"\n\"name\" \"Dota 2\"\n\"installdir\" \"dota 2 beta\"\n}";
        assert_eq!(vdf_value(acf, "name").as_deref(), Some("Dota 2"));
        assert_eq!(vdf_value(acf, "installdir").as_deref(), Some("dota 2 beta"));
    }

    #[test]
    fn parses_xbox_metadata() {
        let cfg = "<Game>\n<Identity Name=\"Microsoft.ForteBaseGame\" Version=\"1.0\" />\n<ExecutableList>\n<Executable Name=\"forza.exe\" Id=\"Game\" />\n</ExecutableList>\n<ShellVisuals\n  DefaultDisplayName=\"Forza\"\n  BackgroundColor=\"#000040\" /></Game>";
        assert_eq!(xml_attr(cfg, "Identity", "Name").as_deref(), Some("Microsoft.ForteBaseGame"));
        // <ExecutableList> must not be taken for <Executable ...>.
        assert_eq!(xml_attr(cfg, "Executable", "Name").as_deref(), Some("forza.exe"));
        assert_eq!(xml_attr(cfg, "ShellVisuals", "BackgroundColor").as_deref(), Some("#000040"));
        assert_eq!(xml_attr(cfg, "ShellVisuals", "Missing"), None);
        let manifest = "<Applications>\n<Application Id=\"Forzahorizon6\" Executable=\"x\">";
        assert_eq!(xml_attr(manifest, "Application", "Id").as_deref(), Some("Forzahorizon6"));

        let mut gr = b"RGBX\x01\x00\x00\x00".to_vec();
        for c in "XboxGames\0".encode_utf16() {
            gr.extend_from_slice(&c.to_le_bytes());
        }
        assert_eq!(gaming_roots(&gr), vec!["XboxGames"]);
        assert!(gaming_roots(b"nope").is_empty());
    }

    #[test]
    fn classifies_names_and_keys() {
        assert_eq!(riot_product("valorant.live"), ("valorant", "live"));
        assert_eq!(riot_product("league_of_legends.pbe"), ("league_of_legends", "pbe"));
        assert_eq!(riot_name("bacon"), "Legends of Runeterra");
        assert_eq!(base_name("VALORANT PC"), base_name("VALORANT"));
        assert_eq!(base_name("Forza Horizon 5 Deluxe Edition"), "forza horizon 5");
        assert_eq!(base_name("Call of Duty®: Black Ops 6 - Standard Edition (Windows)"), "call of duty black ops 6");
        assert_eq!(base_name("PowerWash Simulator – Ultimate Satisfaction Bundle"), "powerwash simulator");
        assert_eq!(base_name("Assassin's Creed® Odyssey"), base_name("Assassin's Creed Odyssey"));
        assert_eq!(xml_text("<a><StoreId> 9N201KQXS5BM </StoreId></a>", "StoreId").as_deref(), Some("9N201KQXS5BM"));
        assert_eq!(riot_name("new_game_x"), "New Game X");
        assert_eq!(clean("Call of Duty® "), "Call of Duty");
        assert_eq!(key(Path::new("C:/Riot Games/VALORANT/live/")), "c:\\riot games\\valorant\\live");
        assert!(looks_like_game("VALORANT", "Riot Games, Inc", None));
        assert!(!looks_like_game("Riot Client", "Riot Games, Inc", None));
        assert!(!looks_like_game("7-Zip", "Igor Pavlov", None));
        assert!(uninstaller(Path::new("C:\\Game\\unins000.exe")));
        assert!(!uninstaller(Path::new("C:\\Game\\game.exe")));
    }
}
