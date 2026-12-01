// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod icon;
mod library;
mod scan;
mod steam;
mod win;
mod xbox;

use library::Library;
use scan::{Game, Launcher, Scan};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::http::Response;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State, WebviewWindow, WindowEvent};

struct Platter {
    scan: Mutex<Scan>,
    scan_lock: Mutex<()>,
    scanned: AtomicBool,
    lib: Mutex<Library>,
    lib_path: PathBuf,
    dirty: AtomicBool,
    playing: Mutex<Option<Playing>>,
    /// Icons already pulled out of exes, by "kind|id".
    art_cache: Mutex<HashMap<String, (&'static str, Vec<u8>)>>,
    /// Microsoft Store downloads and update checks, by Store product id.
    store: Mutex<HashMap<String, Live>>,
    checking: AtomicBool,
}

#[derive(Clone, Default)]
struct Live {
    /// An update check found one.
    update: bool,
    /// A download the Store is working on: (state, bytes done, bytes total).
    run: Option<(String, u64, u64)>,
}

#[derive(Clone, Serialize, PartialEq)]
struct Playing {
    id: String,
    since: u64,
}

#[derive(Serialize)]
struct Snapshot {
    launchers: Vec<Launcher>,
    games: Vec<Game>,
    lib: Library,
    playing: Option<Playing>,
    autostart: bool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Platter {
    /// Detected games plus the ones added by hand.
    fn games(&self) -> Vec<Game> {
        let mut v = self.scan.lock().unwrap().games.clone();
        v.extend(self.lib.lock().unwrap().custom.iter().cloned());
        // Store downloads and update checks ride on top of the scan.
        let live = self.store.lock().unwrap();
        for g in v.iter_mut() {
            let Some(l) = g.store_id.as_ref().and_then(|p| live.get(p)) else { continue };
            if let Some((_, done, total)) = &l.run {
                let fresh = g.state == "sealed" || g.state == "installing";
                g.state = if fresh { "installing" } else { "update" }.into();
                g.progress = (*total > 1).then_some([*done.min(total), *total]);
            } else if l.update && g.state.is_empty() {
                g.state = "update".into();
            }
        }
        v
    }

    fn game(&self, id: &str) -> Option<Game> {
        self.games().into_iter().find(|g| g.id == id).or_else(|| {
            let s = self.scan.lock().unwrap();
            s.programs.iter().find(|g| g.id == id).cloned()
        })
    }

    fn ensure_scanned(&self, rescan: bool) {
        let _one_at_a_time = self.scan_lock.lock().unwrap();
        if rescan || !self.scanned.load(SeqCst) {
            let s = scan::scan();
            let before = self.scan.lock().unwrap().games.len();
            // Rescans run often while Steam downloads: log only when the count moves.
            if before != s.games.len() {
                log(&format!("scan: {} launchers, {} games", s.launchers.len(), s.games.len()));
            }
            *self.scan.lock().unwrap() = s;
            self.scanned.store(true, SeqCst);
        }
    }

    /// The library changed: save soon, and tell both windows.
    fn changed(&self, app: &AppHandle) {
        self.dirty.store(true, SeqCst);
        let _ = app.emit("changed", ());
    }

    fn save(&self) {
        if self.dirty.swap(false, SeqCst) {
            if let Err(e) = self.lib.lock().unwrap().save(&self.lib_path) {
                log(&format!("save failed: {e}"));
                self.dirty.store(true, SeqCst);
            }
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn snapshot(app: AppHandle, rescan: bool) -> Result<Snapshot, String> {
    let a = app.clone();
    blocking(move || a.state::<Platter>().ensure_scanned(rescan)).await?;
    let st = app.state::<Platter>();
    if rescan {
        let _ = app.emit("changed", ());
    }
    let launchers = st.scan.lock().unwrap().launchers.clone();
    let lib = st.lib.lock().unwrap().clone();
    let playing = st.playing.lock().unwrap().clone();
    Ok(Snapshot {
        launchers,
        games: st.games(),
        lib,
        playing,
        autostart: win::autostart(),
    })
}

/// Installed programs that weren't taken for games.
#[tauri::command]
fn programs(st: State<'_, Platter>) -> Vec<Game> {
    st.scan.lock().unwrap().programs.clone()
}

#[tauri::command]
async fn launch(app: AppHandle, id: String) -> Result<(), String> {
    let st = app.state::<Platter>();
    let g = st.game(&id).ok_or("That record is gone. Rescan?")?;
    // Exes start in their own folder; URLs and shell: paths need none.
    let dir = Path::new(&g.target)
        .extension()
        .filter(|x| x.eq_ignore_ascii_case("exe"))
        .and_then(|_| Path::new(&g.target).parent().map(Path::to_path_buf));
    // A sealed Xbox game downloads through the Store's install API.
    if let (true, Some(pid)) = (g.state == "sealed", g.store_id.clone()) {
        st.store.lock().unwrap().entry(pid.clone()).or_default().run = Some(("Pending".into(), 0, 0));
        store_job(&app, "install", vec![pid], Some(g.name.clone()));
        let _ = app.emit("changed", ());
        return Ok(());
    }
    // A sealed record's target is its launcher's install page, not a play.
    let sealed = g.state == "sealed";
    blocking(move || win::shell_open(&g.target, &g.args, dir.as_deref())).await??;
    if !sealed {
        let mut lib = st.lib.lock().unwrap();
        let s = lib.stats.entry(id).or_default();
        s.plays += 1;
        s.last = now();
        drop(lib);
        st.changed(&app);
    }
    Ok(())
}

/// Ask the Store for an update to an Xbox game and start it if there is one.
#[tauri::command]
fn store_update(app: AppHandle, st: State<'_, Platter>, id: String) -> Result<(), String> {
    let g = st.game(&id).ok_or("That record is gone. Rescan?")?;
    let pid = g.store_id.ok_or("The Microsoft Store doesn't know this game.")?;
    store_job(&app, "update", vec![pid], Some(g.name));
    Ok(())
}

/// Run a Store bridge job in the background. Progress goes into `store`,
/// both windows hear "changed" (at most every 1.5 s), messages go out as
/// "notice", and a finished download rescans so the game files itself.
fn store_job(app: &AppHandle, mode: &'static str, ids: Vec<String>, name: Option<String>) {
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<Platter>();
        let tell = |text: String, err: bool| {
            let _ = app.emit("notice", serde_json::json!({ "text": text, "err": err }));
        };
        let title = name.clone().unwrap_or_else(|| "That game".into());
        let (mut finished, mut failed) = (false, None::<String>);
        let mut last = std::time::Instant::now() - Duration::from_secs(5);
        let result = xbox::run(mode, &ids, |e| {
            let mut now = false;
            {
                let mut live = st.store.lock().unwrap();
                match e {
                    xbox::Event::Update(p) => {
                        live.entry(p).or_default().update = true;
                        now = true;
                    }
                    xbox::Event::Status { product, state, done, total } => {
                        let l = live.entry(product).or_default();
                        if xbox::busy(&state) {
                            l.run = Some((state, done, total));
                        } else {
                            now |= l.run.take().is_some();
                            if state == "Completed" {
                                l.update = false;
                                finished = true;
                            }
                        }
                    }
                    xbox::Event::UpToDate => tell(format!("{title} is up to date."), false),
                    xbox::Event::Error(msg) => failed = Some(msg),
                }
            }
            if now || last.elapsed() > Duration::from_millis(1500) {
                last = std::time::Instant::now();
                let _ = app.emit("changed", ());
            }
        });
        let failed = failed.or(result.err());
        if let (Some(msg), true) = (&failed, mode != "check") {
            log(&format!("store {mode} {ids:?}: {msg}"));
            if mode == "install" {
                // Not something the Store will hand over here (an edition, a
                // lapsed Game Pass title...): its Store page can say why.
                let _ = win::shell_open(&format!("ms-windows-store://pdp/?productid={}", ids[0]), "", None);
                tell(format!("The Store wouldn't download {title} from here ({msg}), so its Store page is open instead."), true);
            } else {
                tell(format!("The Store couldn't update {title}: {msg}"), true);
            }
        }
        {
            let mut live = st.store.lock().unwrap();
            for id in &ids {
                if let Some(l) = live.get_mut(id) {
                    l.run = None;
                }
            }
        }
        if finished {
            st.ensure_scanned(true);
            if mode != "check" {
                tell(format!("{title} is ready to play."), false);
            }
        }
        if mode == "check" {
            st.checking.store(false, SeqCst);
        }
        let _ = app.emit("changed", ());
    });
}

/// The launcher's own downloads and updates page. Steam and Xbox queue
/// updates there; Epic shows them in its library.
#[tauri::command]
async fn open_updates(launcher: String) -> Result<(), String> {
    let url = match launcher.as_str() {
        // shortcut: no documentation we could reach confirms steam://open/downloads;
        // an unknown steam:// command just brings Steam up. Check it when Steam changes.
        "steam" => "steam://open/downloads",
        "xbox" => "ms-windows-store://downloadsandupdates",
        "epic" => "com.epicgames.launcher://store/library",
        _ => return Err("That launcher updates its games when you start them.".into()),
    };
    blocking(move || win::shell_open(url, "", None)).await?
}

#[tauri::command]
fn set_flag(app: AppHandle, st: State<'_, Platter>, id: String, flag: String, on: bool) {
    {
        let mut lib = st.lib.lock().unwrap();
        match flag.as_str() {
            "fav" if on => {
                lib.fav.insert(id);
            }
            "fav" => {
                lib.fav.remove(&id);
            }
            "hidden" => lib.set_hidden(&id, on),
            _ => return,
        }
    }
    st.changed(&app);
}

/// Add (or update) a game by hand. Returns its id.
#[tauri::command]
fn add_game(app: AppHandle, st: State<'_, Platter>, mut game: Game) -> Result<String, String> {
    if game.target.trim().is_empty() || game.name.trim().is_empty() {
        return Err("A record needs a name and something to start.".into());
    }
    if !game.id.starts_with("custom:") {
        let base = game.id.strip_prefix("prog:").map(str::to_string).unwrap_or_else(|| now().to_string());
        game.id = format!("custom:{base}");
    }
    game.launcher = "custom".into();
    game.name = game.name.trim().to_string();
    game.dir = game.dir.filter(|d| scan::plausible_dir(d));
    let id = game.id.clone();
    {
        let mut lib = st.lib.lock().unwrap();
        lib.custom.retain(|g| g.id != id);
        lib.custom.push(game);
    }
    st.changed(&app);
    Ok(id)
}

#[tauri::command]
fn remove_game(app: AppHandle, st: State<'_, Platter>, id: String) {
    {
        let mut lib = st.lib.lock().unwrap();
        lib.custom.retain(|g| g.id != id);
        lib.fav.remove(&id);
    }
    st.changed(&app);
}

/// A draft game from a dropped or picked .exe, .lnk or .url (not saved).
fn draft(path: &Path) -> Result<Game, String> {
    let ext = path
        .extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut g = Game {
        name: path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        launcher: "custom".into(),
        target: path.to_string_lossy().into_owned(),
        ..Default::default()
    };
    match ext.as_str() {
        "exe" => {
            g.exe = Some(path.to_path_buf());
            g.dir = path.parent().map(Path::to_path_buf);
        }
        "lnk" => {
            // The link's working folder can be a whole launcher's (Epic
            // Games\), so the exe's own folder marks the game instead.
            let [target, args, _wd, icon] = win::resolve_lnk(path)?;
            let t = PathBuf::from(&target);
            if t.is_file() && t.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                g.target = target;
                g.args = args;
                g.dir = t.parent().map(Path::to_path_buf);
                g.exe = Some(t);
            }
            let icon = PathBuf::from(icon.rsplit_once(',').map_or(icon.as_str(), |(p, _)| p));
            g.art.icon = Some(icon).filter(|p| p.is_file());
        }
        "url" => {
            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
            let field = |k: &str| {
                text.lines()
                    .find_map(|l| l.strip_prefix(k))
                    .map(|v| v.trim().to_string())
                    .filter(|v| !v.is_empty())
            };
            g.target = field("URL=").ok_or("That .url file has no URL in it.")?;
            g.art.icon = field("IconFile=").map(PathBuf::from).filter(|p| p.is_file());
        }
        _ => return Err("Platter can add .exe, .lnk and .url files.".into()),
    }
    if g.art.icon.is_none() {
        g.art.icon = g.exe.clone();
    }
    // A shared folder (System32, Program Files) isn't this game's own: the
    // watcher then matches its exe alone.
    g.dir = g.dir.filter(|d| scan::plausible_dir(d));
    Ok(g)
}

#[tauri::command]
async fn inspect_path(path: String) -> Result<Game, String> {
    blocking(move || draft(Path::new(&path))).await?
}

#[tauri::command]
async fn pick_file(window: WebviewWindow) -> Result<Option<Game>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    // The dialog runs on a fresh thread of its own (it needs COM).
    let picked = blocking(move || {
        std::thread::spawn(move || win::pick_file(owner))
            .join()
            .ok()
            .flatten()
    })
    .await?;
    match picked {
        Some(p) => blocking(move || draft(&p)).await?.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
fn reveal(st: State<'_, Platter>, id: String) -> Result<(), String> {
    let g = st.game(&id).ok_or("unknown game")?;
    let dir = g
        .dir
        .or_else(|| g.exe.and_then(|e| e.parent().map(Path::to_path_buf)))
        .filter(|d| d.is_dir())
        .ok_or("Platter doesn't know where this one is installed.")?;
    std::process::Command::new("explorer.exe")
        .arg(dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Shortcuts for games: "Desktop", or "Programs" (a Start menu folder).
#[tauri::command]
async fn shortcuts(app: AppHandle, ids: Vec<String>, place: String) -> Result<Vec<String>, String> {
    let st = app.state::<Platter>();
    let items: Vec<serde_json::Value> = ids
        .iter()
        .filter_map(|id| st.game(id))
        .map(|g| {
            let icon = g
                .exe
                .clone()
                .or(g.art.icon.clone())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe") || x.eq_ignore_ascii_case("ico")))
                .map(|p| p.to_string_lossy().into_owned());
            if g.target.contains("://") {
                serde_json::json!({ "name": g.name, "url": g.target, "icon": icon })
            } else if g.target.starts_with("shell:") {
                serde_json::json!({ "name": g.name, "target": "explorer.exe", "args": g.target, "icon": icon })
            } else {
                let dir = Path::new(&g.target).parent().map(|d| d.to_string_lossy().into_owned());
                serde_json::json!({ "name": g.name, "target": g.target, "args": g.args, "dir": dir, "icon": icon })
            }
        })
        .collect();
    let (folder, sub) = if place == "Programs" { ("Programs", "Platter") } else { ("Desktop", "") };
    let items = serde_json::Value::Array(items);
    blocking(move || win::make_shortcuts(&items, folder, sub)).await?
}

#[tauri::command]
async fn open_launcher(app: AppHandle, id: String) -> Result<(), String> {
    let open = app
        .state::<Platter>()
        .scan
        .lock()
        .unwrap()
        .launchers
        .iter()
        .find(|l| l.id == id)
        .map(|l| l.open.clone())
        .ok_or("That launcher isn't installed.")?;
    blocking(move || win::shell_open(&open, "", None)).await?
}

#[tauri::command]
fn set_prefs(st: State<'_, Platter>, prefs: serde_json::Value) {
    st.lib.lock().unwrap().prefs = prefs;
    st.dirty.store(true, SeqCst);
}

/// The rice hub's shared theme (accent from the wallpaper, glass), or "" without
/// the hub. The page polls it, so a wallpaper change recolours Platter live.
#[tauri::command]
fn rice_theme() -> String {
    std::env::var_os("USERPROFILE")
        .and_then(|h| std::fs::read_to_string(Path::new(&h).join(".config").join("rice").join("theme.css")).ok())
        .unwrap_or_default()
}

#[tauri::command]
fn set_autostart(on: bool) -> Result<bool, String> {
    win::set_autostart(on)?;
    Ok(win::autostart())
}

/// Bring a window up: "main" (optionally on a game) or "mini". Async on
/// purpose: building a window inside a sync command deadlocks on Windows.
#[tauri::command]
async fn show(app: AppHandle, label: String, game: Option<String>) -> Result<(), String> {
    if label == "mini" {
        return open_mini(&app).map_err(|e| e.to_string());
    }
    show_main(&app);
    if let Some(id) = game {
        let _ = app.emit_to("main", "focus-game", id);
    }
    Ok(())
}

#[tauri::command]
async fn close_mini(app: AppHandle) {
    if let Some(w) = app.get_webview_window("mini") {
        let _ = w.close();
    }
    let st = app.state::<Platter>();
    st.lib.lock().unwrap().mini.open = false;
    st.dirty.store(true, SeqCst);
    st.save();
    let main_visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    if !main_visible {
        app.exit(0);
    }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn open_mini(app: &AppHandle) -> tauri::Result<()> {
    let st = app.state::<Platter>();
    st.lib.lock().unwrap().mini.open = true;
    st.dirty.store(true, SeqCst);
    if let Some(w) = app.get_webview_window("mini") {
        w.show()?;
        tool_window(&w);
        return Ok(());
    }
    let cfg = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "mini")
        .cloned()
        .expect("mini window config");
    let w = tauri::WebviewWindowBuilder::from_config(app, &cfg)?.build()?;
    let saved = {
        let lib = st.lib.lock().unwrap();
        lib.mini.x.zip(lib.mini.y)
    };
    let size = w.outer_size()?;
    let monitors = w.available_monitors()?;
    // A saved spot only counts if some monitor still shows it.
    let on_screen = |x: i32, y: i32| {
        monitors.iter().any(|m| {
            let (p, s) = (m.position(), m.size());
            x >= p.x && y >= p.y && x + 40 < p.x + s.width as i32 && y + 40 < p.y + s.height as i32
        })
    };
    let pos = match saved {
        Some((x, y)) if on_screen(x, y) => PhysicalPosition::new(x, y),
        _ => match w.primary_monitor()? {
            Some(m) => {
                let wa = m.work_area();
                PhysicalPosition::new(
                    wa.position.x + wa.size.width as i32 - size.width as i32 - 24,
                    wa.position.y + wa.size.height as i32 - size.height as i32 - 24,
                )
            }
            None => PhysicalPosition::new(80, 80),
        },
    };
    w.set_position(pos)?;
    w.show()?;
    tool_window(&w);
    Ok(())
}

/// Keep the widget out of Alt+Tab. After show(): tao resets the style there.
fn tool_window(w: &WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    if let Ok(h) = w.hwnd() {
        let h = h.0 as _;
        // SAFETY: a live window handle owned by this process.
        unsafe {
            let s = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(h, GWL_EXSTYLE, (s | WS_EX_TOOLWINDOW as isize) & !(WS_EX_APPWINDOW as isize));
        }
    }
}

// ------------------------------------------------------------ art protocol

/// "%3A" -> ":" (ids come URL-encoded).
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = (b[i] == b'%' && i + 2 < b.len())
            .then(|| std::str::from_utf8(&b[i + 1..i + 3]).ok())
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(b[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// http://art.localhost/<cover|hero|logo|icon>/<game id>
fn art_response(app: &AppHandle, path: &str) -> Response<Vec<u8>> {
    let st = app.state::<Platter>();
    let (kind, id) = path.trim_start_matches('/').split_once('/').unwrap_or(("", ""));
    let id = pct_decode(id);
    let ck = format!("{kind}|{id}");
    let cached = st.art_cache.lock().unwrap().get(&ck).cloned();
    let found = cached.or_else(|| {
        let g = st.game(&id)?;
        let p = match kind {
            "cover" => g.art.cover,
            "hero" => g.art.hero,
            "logo" => g.art.logo,
            "icon" => g.art.icon.or(g.exe),
            _ => None,
        }?;
        let b = icon::bytes(&p)?;
        if kind == "icon" {
            st.art_cache.lock().unwrap().insert(ck, b.clone());
        }
        Some(b)
    });
    let r = Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "max-age=600");
    match found {
        Some((mime, body)) => r.header("Content-Type", mime).body(body),
        None => r.status(404).body(Vec::new()),
    }
    .unwrap()
}

// ---------------------------------------------------------------- watcher

/// Every 3 s: which game is running (a process inside its folder), adding
/// up play time. Saves the library every 30 s when something changed.
fn watch(app: AppHandle) {
    let st = app.state::<Platter>();
    st.ensure_scanned(false);
    let mut cache = HashMap::new();
    let mut last = now();
    let steam_libs = steam::root().map(|r| steam::libraries(&r)).unwrap_or_default();
    let mut stamp = steam::manifests_stamp(&steam_libs);
    for tick in 0u64.. {
        std::thread::sleep(Duration::from_secs(3));
        // Steam rewrites a game's manifest as an install or update moves on
        // (or one starts after a sealed record's install dialog): rescan.
        let now_stamp = steam::manifests_stamp(&steam_libs);
        if now_stamp != stamp {
            stamp = now_stamp;
            st.ensure_scanned(true);
            let _ = app.emit("changed", ());
        }
        // Ask the Store about Xbox updates 30 s after start, then every 2 h
        // (about 2.5 s of network per game, so not more often).
        if tick == 10 || tick % 2400 == 2399 {
            let ids: Vec<String> = st
                .games()
                .into_iter()
                .filter(|g| g.launcher == "xbox" && g.state != "sealed")
                .filter_map(|g| g.store_id)
                .collect();
            if !ids.is_empty() && !st.checking.swap(true, SeqCst) {
                store_job(&app, "check", ids, None);
            }
        }
        let exes = win::running_exes(&mut cache);
        let games = st.games();
        let matches: Vec<String> = {
            let lib = st.lib.lock().unwrap();
            games
                .iter()
                .filter(|g| !lib.is_hidden(g))
                .filter(|g| {
                    let dir = g.dir.as_deref().map(|d| format!("{}\\", scan::key(d)));
                    let exe = g.exe.as_deref().map(scan::key);
                    exes.iter().any(|e| {
                        dir.as_deref().is_some_and(|d| e.starts_with(d)) || exe.as_deref() == Some(e.as_str())
                    })
                })
                .map(|g| g.id.clone())
                .collect()
        };
        let t = now();
        // shortcut: a sleep/hibernate gap counts as at most 30 s of play.
        let dt = t.saturating_sub(last).min(30);
        last = t;
        let current = st.playing.lock().unwrap().clone();
        let next = match &current {
            Some(c) if matches.contains(&c.id) => Some(c.clone()),
            _ => matches.first().map(|id| Playing { id: id.clone(), since: t }),
        };
        if let Some(p) = &next {
            let mut lib = st.lib.lock().unwrap();
            let s = lib.stats.entry(p.id.clone()).or_default();
            if current.as_ref() == Some(p) {
                s.secs += dt;
            }
            s.last = t;
            st.dirty.store(true, SeqCst);
        }
        if next != current {
            log(&format!("playing: {:?}", next.as_ref().map(|p| &p.id)));
            *st.playing.lock().unwrap() = next.clone();
            let _ = app.emit("playing", next);
            let _ = app.emit("changed", ());
            st.save();
        } else if tick % 10 == 9 {
            st.save();
        }
    }
}

// ---------------------------------------------------------------- logging

/// `%LOCALAPPDATA%\org.pussinboots.platter\platter.log`.
fn log(line: &str) {
    use std::io::Write;
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("org.pussinboots.platter")) else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("platter.log")) {
        let _ = writeln!(f, "[{}] {line}", now());
    }
}

/// Tell the user instead of vanishing.
fn fatal(msg: &str) {
    log(&format!("FATAL: {msg}"));
    let text = format!("Platter couldn't start.\n\n{msg}\n\nDetails: %LOCALAPPDATA%\\org.pussinboots.platter\\platter.log");
    let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, c) = (w(&text), w("Platter"));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            t.as_ptr(),
            c.as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // `platter --dump out.json`: what a scan finds, without any window.
    if args.get(1).map(String::as_str) == Some("--dump") {
        let out = args.get(2).cloned().unwrap_or_else(|| "platter-scan.json".into());
        let json = serde_json::to_string_pretty(&scan::scan()).unwrap_or_default();
        std::process::exit(if std::fs::write(out, json).is_ok() { 0 } else { 1 });
    }
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!(" at {}:{}", l.file(), l.line())).unwrap_or_default();
        let what = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        fatal(&format!("{what}{at}"));
    }));
    log(&format!("start {} {:?}", env!("CARGO_PKG_VERSION"), &args[1..]));
    let mini_only = args.iter().any(|a| a == "--mini");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == "--mini") {
                let _ = open_mini(app);
            } else {
                show_main(app);
            }
        }))
        .register_asynchronous_uri_scheme_protocol("art", |ctx, req, responder| {
            let app = ctx.app_handle().clone();
            let path = req.uri().path().to_string();
            std::thread::spawn(move || responder.respond(art_response(&app, &path)));
        })
        .invoke_handler(tauri::generate_handler![
            snapshot,
            programs,
            launch,
            set_flag,
            add_game,
            remove_game,
            inspect_path,
            pick_file,
            reveal,
            shortcuts,
            open_launcher,
            set_prefs,
            set_autostart,
            rice_theme,
            open_updates,
            store_update,
            show,
            close_mini
        ])
        .setup(move |app| {
            let dir = app.path().app_data_dir()?;
            let lib_path = dir.join("library.json");
            let lib = Library::load(&lib_path);
            let reopen_mini = lib.mini.open;
            app.manage(Platter {
                scan: Mutex::new(Scan::default()),
                scan_lock: Mutex::new(()),
                scanned: AtomicBool::new(false),
                lib: Mutex::new(lib),
                lib_path,
                dirty: AtomicBool::new(false),
                playing: Mutex::new(None),
                art_cache: Mutex::new(HashMap::new()),
                store: Mutex::new(HashMap::new()),
                checking: AtomicBool::new(false),
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || watch(handle));
            if !mini_only && std::env::var_os("PLATTER_HIDDEN").is_none() {
                show_main(app.handle());
            }
            if mini_only || reopen_mini {
                open_mini(app.handle())?;
            }
            Ok(())
        })
        .on_window_event(|w, e| {
            let app = w.app_handle();
            // Windows can send events before setup() has managed the state.
            let Some(st) = app.try_state::<Platter>() else { return };
            match (w.label(), e) {
                // With the mini player up, closing the big window only hides it.
                ("main", WindowEvent::CloseRequested { api, .. }) => {
                    if app.get_webview_window("mini").is_some() {
                        api.prevent_close();
                        let _ = w.hide();
                    }
                }
                ("mini", WindowEvent::Moved(p)) => {
                    let mut lib = st.lib.lock().unwrap();
                    lib.mini.x = Some(p.x);
                    lib.mini.y = Some(p.y);
                    st.dirty.store(true, SeqCst);
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, e| {
            if let RunEvent::Exit = e {
                if let Some(st) = app.try_state::<Platter>() {
                    st.save();
                }
                log("closed");
            }
        }),
        Err(e) => fatal(&e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_ids() {
        assert_eq!(pct_decode("steam%3A322170"), "steam:322170");
        assert_eq!(pct_decode("custom%3Aa%20b"), "custom:a b");
        assert_eq!(pct_decode("bad%2"), "bad%2");
        assert_eq!(pct_decode("x%zz"), "x%zz");
    }
}
