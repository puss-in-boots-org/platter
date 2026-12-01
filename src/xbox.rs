//! Xbox and the Microsoft Store: which games the account has played (from
//! the Xbox app's own cache, so the uninstalled ones can be offered), and
//! installing, updating and update checks through Windows' AppInstallManager
//! (the Store's install API), driven by a small PowerShell bridge because
//! the windows crate doesn't carry that namespace.

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;

/// A Store game the account has played, or one in the Game Pass catalogue.
#[derive(Debug, Clone)]
pub struct Played {
    pub product: String,
    pub title: String,
    pub pfn: Option<String>,
    pub cover: Option<String>,
    pub hero: Option<String>,
    /// In the Game Pass for PC catalogue.
    pub pass: bool,
}

fn cache_db() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("Packages\\Microsoft.GamingApp_8wekyb3d8bbwe\\LocalState\\AsyncCache.db");
    p.is_file().then_some(p)
}

/// PC games the account has played, read again only when the cache changes.
pub fn played() -> Vec<Played> {
    static MEMO: Mutex<Option<(SystemTime, Vec<Played>)>> = Mutex::new(None);
    let Some(db) = cache_db() else { return Vec::new() };
    let Ok(stamp) = db.metadata().and_then(|m| m.modified()) else { return Vec::new() };
    let mut memo = MEMO.lock().unwrap();
    if let Some((t, v)) = memo.as_ref() {
        if *t == stamp {
            return v.clone();
        }
    }
    let v = read_played(&db).unwrap_or_default();
    *memo = Some((stamp, v.clone()));
    v
}

/// Cache rows wrap their payload as {"data": <object or JSON string>}.
fn data(v: &Value) -> Value {
    match &v["data"] {
        Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
        d => d.clone(),
    }
}

fn read_played(db: &std::path::Path) -> rusqlite::Result<Vec<Played>> {
    // immutable: no locks, so the Xbox app keeps working (the db isn't WAL).
    let uri = format!(
        "file:{}?immutable=1",
        db.to_string_lossy().replace('\\', "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23")
    );
    let c = Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    let rows = |sql: &str| -> rusqlite::Result<Vec<(String, Value)>> {
        let mut st = c.prepare(sql)?;
        let v = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .filter_map(Result::ok)
            .filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?)))
            .collect();
        Ok(v)
    };
    let titles: HashSet<String> = rows("select key, value from AsyncCache where scope = 'achievements' and key like 'titleInfo_%'")?
        .iter()
        .filter_map(|(_, v)| v["titleId"].as_str().map(str::to_string))
        .collect();
    let ids_of = |list: &Value| -> Vec<String> {
        data(list)["productIds"]
            .as_array()
            .map(|a| a.iter().filter_map(|i| i.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let (mut pc, mut pass) = (HashSet::new(), HashSet::new());
    for (_, v) in rows("select key, value from AsyncCache where scope = 'collections'")? {
        for list in ["allPCGAProducts", "allMsixvcGames"] {
            pc.extend(ids_of(&v[list]));
        }
        // Game Pass for PC lists ("...|PC"): "All games" is by far the
        // biggest; the others (coming soon, leaving soon, picks) are slices.
        if let Some(obj) = v.as_object() {
            let all = obj
                .iter()
                .filter(|(k, _)| k.starts_with("SiglV3Editorial_") && k.ends_with("|PC"))
                .map(|(_, l)| ids_of(l))
                .max_by_key(Vec::len)
                .unwrap_or_default();
            pass.extend(all);
        }
    }
    // Several products share a title (editions, bundles, Fortnite's modes,
    // Call of Duty's packs): one per title, the base game where it's clear.
    let mut by_title: std::collections::HashMap<String, Played> = Default::default();
    for (product, v) in rows("select key, value from AsyncCache where scope = 'product_summary'")? {
        let d = data(&v);
        let in_pass = pass.contains(&product);
        if d["productKind"] != "GAME" || !(in_pass || pc.contains(&product)) {
            continue;
        }
        let alt = |kind: &str| {
            d["alternateIds"]
                .as_array()?
                .iter()
                .find(|a| a["idType"] == kind)
                .and_then(|a| a["id"].as_str().map(str::to_string))
        };
        let title_id = alt("XBOXTITLEID");
        if !in_pass && !title_id.as_ref().is_some_and(|t| titles.contains(t)) {
            continue;
        }
        let title_id = title_id.unwrap_or_else(|| product.clone());
        let art = |purpose: &str, w: u32| {
            d["artwork"]
                .as_array()?
                .iter()
                .find(|a| a["purpose"] == purpose)
                .and_then(|a| a["uri"].as_str())
                .map(|u| web_image(u, w))
        };
        let p = Played {
            title: d["title"].as_str().unwrap_or_default().to_string(),
            pfn: alt("PACKAGEFAMILYNAME"),
            cover: art("BOXART", 480),
            hero: art("SUPERHEROART", 1280).or_else(|| art("TITLEDHEROART", 1280)),
            pass: in_pass,
            product,
        };
        match by_title.get_mut(&title_id) {
            Some(old) if !better(&p, old) => old.pass |= p.pass,
            Some(old) => {
                let pass = old.pass || p.pass;
                *old = Played { pass, ..p };
            }
            None => {
                by_title.insert(title_id, p);
            }
        }
    }
    let mut out: Vec<Played> = by_title.into_values().collect();
    out.sort_by(|a, b| a.product.cmp(&b.product));
    Ok(out)
}

/// The base game over an edition: it has a package of its own, or a shorter name.
fn better(new: &Played, old: &Played) -> bool {
    (new.pfn.is_some(), std::cmp::Reverse(new.title.len())) > (old.pfn.is_some(), std::cmp::Reverse(old.title.len()))
}

/// A Store image at a given width ("//store-images..." URIs lack a scheme).
fn web_image(uri: &str, w: u32) -> String {
    let u = if uri.starts_with("//") { format!("https:{uri}") } else { uri.to_string() };
    format!("{u}{}w={w}", if u.contains('?') { '&' } else { '?' })
}

/// The Store bridge. PL_MODE: check (update search, never installs),
/// update (search and install if found), install (a product by id). Then it
/// follows its products' Store downloads until they finish, printing
///   UPDATE|<id>   STATUS|<id>|<state>|<bytes done>|<bytes total>
///   ERR|<id>|<message>   NONE (update mode, nothing to update)
const BRIDGE: &str = r#"
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | ? { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function Await($op, [type]$t) { $task = $asTask.MakeGenericMethod($t).Invoke($null, @($op)); [void]$task.Wait(-1); $task.Result }
$null = [Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallManager, Windows.ApplicationModel.Store.Preview.InstallControl, ContentType = WindowsRuntime]
$m = [Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallManager]::new()
$item = [Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallItem]
$ids = @($env:PL_IDS -split ',' | ? { $_ })
switch ($env:PL_MODE) {
  'check' {
    foreach ($id in $ids) {
      # The flag defaults to true: a plain search would start the download.
      $o = [Windows.ApplicationModel.Store.Preview.InstallControl.AppUpdateOptions]::new()
      $o.AutomaticallyDownloadAndInstallUpdateIfFound = $false
      try { if (Await ($m.SearchForUpdatesAsync($id, '', '', '', $o)) $item) { "UPDATE|$id" } } catch { }
    }
  }
  'update' {
    $o = [Windows.ApplicationModel.Store.Preview.InstallControl.AppUpdateOptions]::new()
    $o.AutomaticallyDownloadAndInstallUpdateIfFound = $true
    if (-not (Await ($m.SearchForUpdatesAsync($ids[0], '', '', '', $o)) $item)) { 'NONE'; exit 0 }
  }
  'install' {
    $o = [Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallOptions]::new()
    $null = Await ($m.StartProductInstallAsync($ids[0], '', '', '', $o)) ([System.Collections.Generic.IReadOnlyList[Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallItem]])
  }
}
$end = 'Completed', 'Canceled', 'Error'
while ($true) {
  $busy = $false
  foreach ($i in @($m.AppInstallItems | ? { $ids -contains $_.ProductId })) {
    $s = $i.GetCurrentStatus()
    $state = "$($s.InstallState)"
    "STATUS|$($i.ProductId)|$state|$($s.BytesDownloaded)|$($s.DownloadSizeInBytes)"
    if ($end -notcontains $state) { $busy = $true }
    elseif ($state -eq 'Error' -and $env:PL_MODE -ne 'check') { "ERR|$($i.ProductId)|$($s.ErrorCode.Message)" }
  }
  if (-not $busy) { break }
  Start-Sleep -Seconds 2
}
"#;

/// One line from the bridge.
#[derive(Debug, PartialEq)]
pub enum Event {
    Update(String),
    Status { product: String, state: String, done: u64, total: u64 },
    Error(String),
    UpToDate,
}

pub fn parse(line: &str) -> Option<Event> {
    let mut f = line.split('|');
    Some(match f.next()? {
        "UPDATE" => Event::Update(f.next()?.to_string()),
        "STATUS" => Event::Status {
            product: f.next()?.to_string(),
            state: f.next()?.to_string(),
            done: f.next()?.parse().unwrap_or(0),
            total: f.next()?.parse().unwrap_or(0),
        },
        "ERR" => Event::Error(f.nth(1).unwrap_or("the Store refused").trim().to_string()),
        "NONE" => Event::UpToDate,
        l => Event::Error(l.strip_prefix("ERR: ")?.to_string()),
    })
}

/// Run a bridge job; blocks until the Store is done with its products.
pub fn run(mode: &str, ids: &[String], mut on: impl FnMut(Event)) -> Result<(), String> {
    crate::win::powershell_lines(BRIDGE, &[("PL_MODE", mode), ("PL_IDS", &ids.join(","))], |l| {
        if let Some(e) = parse(l) {
            on(e)
        }
    })
}

/// A Store install state that is still going.
pub fn busy(state: &str) -> bool {
    !matches!(state, "Completed" | "Canceled" | "Error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bridge_lines() {
        assert_eq!(parse("UPDATE|9MWR1NC6VQ6L"), Some(Event::Update("9MWR1NC6VQ6L".into())));
        assert_eq!(
            parse("STATUS|9P1|Downloading|1024|4096"),
            Some(Event::Status { product: "9P1".into(), state: "Downloading".into(), done: 1024, total: 4096 })
        );
        assert_eq!(parse("ERR|9P1|Not entitled"), Some(Event::Error("Not entitled".into())));
        assert_eq!(parse("ERR: Exception calling X"), Some(Event::Error("Exception calling X".into())));
        assert_eq!(parse("NONE"), Some(Event::UpToDate));
        assert_eq!(parse("noise"), None);
        assert!(busy("Downloading") && busy("Pending") && !busy("Completed") && !busy("Error"));
        assert_eq!(web_image("//store-images.s-microsoft.com/a.png", 480), "https://store-images.s-microsoft.com/a.png?w=480");
        assert_eq!(web_image("https://x/a?b=1", 9), "https://x/a?b=1&w=9");
        let p = |title: &str, pfn: Option<&str>| Played { product: title.into(), title: title.into(), pfn: pfn.map(Into::into), cover: None, hero: None, pass: false };
        assert!(better(&p("Forza Horizon 5", Some("x_y")), &p("Forza Horizon 5 Premium Edition", None)));
        assert!(!better(&p("Bundle with everything", None), &p("Fortnite", Some("f_g"))));
        assert!(better(&p("Ori", None), &p("Ori: The Collection", None)));
    }
}
