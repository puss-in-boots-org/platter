//! Steam's own records: where Steam and its libraries are, what an app
//! manifest says about updates and downloads, the names and types cached in
//! appcache\appinfo.vdf, and which games the signed-in account has played
//! (so the uninstalled ones can be offered for download).

use crate::scan::{key, vdf_strings, vdf_value};
use std::collections::HashMap;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

pub fn root() -> Option<PathBuf> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"))
        .ok()
        .map(|p| PathBuf::from(p.replace('/', "\\")))
        .filter(|p| p.is_dir())
}

/// Every library folder (from libraryfolders.vdf), Steam's own first.
pub fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut libs: Vec<PathBuf> = fs::read_to_string(root.join("steamapps\\libraryfolders.vdf"))
        .map(|t| {
            t.lines()
                .filter_map(|l| {
                    let v = vdf_strings(l);
                    (v.len() == 2 && v[0] == "path").then(|| PathBuf::from(&v[1]))
                })
                .collect()
        })
        .unwrap_or_default();
    if !libs.iter().any(|l| key(l) == key(root)) {
        libs.insert(0, root.to_path_buf());
    }
    libs
}

/// Changes whenever an app manifest appears, goes or is rewritten (Steam
/// rewrites them as installs and updates move along).
pub fn manifests_stamp(libs: &[PathBuf]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for lib in libs {
        let Ok(rd) = fs::read_dir(lib.join("steamapps")) else { continue };
        for e in rd.flatten() {
            let name = e.file_name();
            if !name.to_string_lossy().starts_with("appmanifest_") {
                continue;
            }
            name.hash(&mut h);
            if let Ok(m) = e.metadata() {
                m.len().hash(&mut h);
                m.modified().ok().hash(&mut h);
            }
        }
    }
    h.finish()
}

/// What an appmanifest says: fully installed, an update waiting or running,
/// and [bytes downloaded, bytes to download] for the current download.
/// StateFlags bit 4 = fully installed, bit 2 = update required (seen on a
/// real CS2 manifest: 6 with 36 MB to fetch and 0 fetched).
pub fn manifest_state(acf: &str) -> (bool, bool, Option<[u64; 2]>) {
    let num = |k: &str| vdf_value(acf, k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let flags = num("StateFlags");
    let (done, total) = (num("BytesDownloaded"), num("BytesToDownload"));
    let unfinished = total > 0 && done < total;
    (flags & 4 != 0, flags & 2 != 0 || unfinished, (total > 0).then_some([done.min(total), total]))
}

/// The signed-in account's localconfig.vdf: the active user, else the one
/// Steam wrote to last.
pub fn localconfig(root: &Path) -> Option<String> {
    let users = root.join("userdata");
    let active = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Valve\\Steam\\ActiveProcess")
        .and_then(|k| k.get_value::<u32, _>("ActiveUser"))
        .ok()
        .filter(|u| *u != 0)
        .map(|u| users.join(u.to_string()).join("config\\localconfig.vdf"))
        .filter(|p| p.is_file());
    let newest = || {
        fs::read_dir(&users)
            .ok()?
            .flatten()
            .map(|e| e.path().join("config\\localconfig.vdf"))
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .max_by_key(|(t, _)| *t)
            .map(|(_, p)| p)
    };
    fs::read_to_string(active.or_else(newest)?).ok()
}

/// App ids with a LastPlayed time under Software\Valve\Steam\apps.
pub fn played_apps(localconfig: &str) -> Vec<u32> {
    let mut path: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut out = Vec::new();
    for line in localconfig.lines() {
        match line.trim() {
            "{" => path.extend(pending.take()),
            "}" => {
                path.pop();
            }
            _ => {
                let s = vdf_strings(line);
                let n = path.len();
                if s.len() == 1 {
                    pending = Some(s[0].to_lowercase());
                } else if s.len() == 2
                    && s[0].eq_ignore_ascii_case("LastPlayed")
                    && s[1] != "0"
                    && n >= 4
                    && path[n - 4..n - 1] == ["valve", "steam", "apps"]
                {
                    out.extend(path[n - 1].parse::<u32>().ok());
                }
            }
        }
    }
    out
}

/// Name and type ("Game", "Application", "Tool", ...) of every app in
/// appinfo.vdf, by app id.
pub fn app_info(path: &Path) -> HashMap<u32, (String, String)> {
    fs::read(path).map(|b| parse_app_info(&b)).unwrap_or_default()
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let v = self.b.get(self.pos..self.pos + N)?.try_into().ok()?;
        self.pos += N;
        Some(v)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
    fn cstr(&mut self) -> Option<String> {
        let len = self.b.get(self.pos..)?.iter().position(|&c| c == 0)?;
        let s = String::from_utf8_lossy(&self.b[self.pos..self.pos + len]).into_owned();
        self.pos += len + 1;
        Some(s)
    }
}

/// appinfo.vdf, versions 27-29: a header, then per app its id, size, some
/// fixed fields and a binary KeyValues tree; v29 keys index a string table.
pub fn parse_app_info(b: &[u8]) -> HashMap<u32, (String, String)> {
    let mut out = HashMap::new();
    let mut r = Reader { b, pos: 0 };
    let Some(magic) = r.u32() else { return out };
    let version = magic & 0xFF;
    if magic >> 8 != 0x07_5644 || !(0x27..=0x29).contains(&version) || r.u32().is_none() {
        return out;
    }
    let strings = if version >= 0x29 {
        match r.u64().and_then(|off| string_table(b, off as usize)) {
            Some(s) => Some(s),
            None => return out,
        }
    } else {
        None
    };
    // info state, last updated, PICS token, SHA-1, change number (+ binary SHA-1 from v28)
    let fixed = 4 + 4 + 8 + 20 + 4 + if version >= 0x28 { 20 } else { 0 };
    while let (Some(appid), Some(size)) = (r.u32(), r.u32()) {
        let end = r.pos + size as usize;
        if appid == 0 || end > b.len() || size < fixed as u32 {
            break;
        }
        if let Some(v) = name_and_type(&b[r.pos + fixed..end], strings.as_deref()) {
            out.insert(appid, v);
        }
        r.pos = end;
    }
    out
}

fn string_table(b: &[u8], off: usize) -> Option<Vec<String>> {
    let mut r = Reader { b, pos: off };
    let n = r.u32()?;
    (0..n).map(|_| r.cstr()).collect()
}

/// appinfo > common > name and type, from one app's binary KeyValues.
fn name_and_type(kv: &[u8], strings: Option<&[String]>) -> Option<(String, String)> {
    let mut r = Reader { b: kv, pos: 0 };
    let mut path: Vec<String> = Vec::new();
    let (mut name, mut kind) = (None, None);
    while name.is_none() || kind.is_none() {
        let t = r.u8()?;
        if t == 0x08 || t == 0x0B {
            if path.pop().is_none() {
                break;
            }
            continue;
        }
        let k = match strings {
            Some(s) => s.get(r.u32()? as usize)?.clone(),
            None => r.cstr()?,
        };
        let in_common = path.len() == 2 && path[0].eq_ignore_ascii_case("appinfo") && path[1] == "common";
        match t {
            0x00 => path.push(k),
            0x01 => {
                let v = r.cstr()?;
                if in_common && k == "name" {
                    name = Some(v);
                } else if in_common && k == "type" {
                    kind = Some(v);
                }
            }
            0x02 | 0x03 | 0x04 | 0x06 => r.pos += 4,
            0x07 | 0x0A => r.pos += 8,
            0x05 => while r.take::<2>()? != [0, 0] {},
            _ => return None,
        }
    }
    Some((name?, kind.unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_appinfo_v29() {
        let strings = ["appinfo", "common", "name", "type", "appid", "extended"];
        let mut kv = Vec::new();
        let key = |kv: &mut Vec<u8>, t: u8, i: u32| {
            kv.push(t);
            kv.extend_from_slice(&i.to_le_bytes());
        };
        key(&mut kv, 0x00, 0); // appinfo {
        key(&mut kv, 0x02, 4); // appid = 105600
        kv.extend_from_slice(&105600u32.to_le_bytes());
        key(&mut kv, 0x00, 1); // common {
        key(&mut kv, 0x01, 2);
        kv.extend_from_slice("Terraria\0".as_bytes());
        key(&mut kv, 0x01, 3);
        kv.extend_from_slice(b"Game\0");
        kv.push(0x08); // }
        key(&mut kv, 0x00, 5); // extended {}
        kv.push(0x08);
        kv.extend_from_slice(&[0x08, 0x08]);
        let mut entry = vec![0u8; 60];
        entry.extend_from_slice(&kv);
        let mut b = Vec::new();
        b.extend_from_slice(&0x0756_4429u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        let table_at = 16 + 8 + entry.len() + 4;
        b.extend_from_slice(&(table_at as u64).to_le_bytes());
        b.extend_from_slice(&105600u32.to_le_bytes());
        b.extend_from_slice(&(entry.len() as u32).to_le_bytes());
        b.extend_from_slice(&entry);
        b.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(b.len(), table_at);
        b.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        for s in strings {
            b.extend_from_slice(s.as_bytes());
            b.push(0);
        }
        let info = parse_app_info(&b);
        assert_eq!(info[&105600], ("Terraria".to_string(), "Game".to_string()));
        assert!(parse_app_info(b"junk").is_empty());
        assert!(parse_app_info(&b[..30]).is_empty());
    }

    #[test]
    fn reads_played_apps_and_manifest_state() {
        let lc = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"7\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"cloud\"\n\t\t\t\t\t\t{\n\t\t\t\t\t\t\t\"x\"\t\"y\"\n\t\t\t\t\t\t}\n\t\t\t\t\t}\n\t\t\t\t\t\"105600\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1743444262\"\n\t\t\t\t\t}\n\t\t\t\t\t\"9\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"0\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t\t\"Other\"\n\t\t{\n\t\t\t\"apps\"\n\t\t\t{\n\t\t\t\t\"42\"\n\t\t\t\t{\n\t\t\t\t\t\"LastPlayed\"\t\"5\"\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}";
        assert_eq!(played_apps(lc), vec![105600]);

        let acf = |flags: u32, done: u64, total: u64| {
            format!("\"AppState\"\n{{\n\"StateFlags\" \"{flags}\"\n\"BytesToDownload\" \"{total}\"\n\"BytesDownloaded\" \"{done}\"\n}}")
        };
        assert_eq!(manifest_state(&acf(4, 150, 150)), (true, false, Some([150, 150])));
        assert_eq!(manifest_state(&acf(6, 0, 36_084_880)), (true, true, Some([0, 36_084_880])));
        assert_eq!(manifest_state(&acf(1026, 500, 2000)), (false, true, Some([500, 2000])));
        assert_eq!(manifest_state("\"AppState\"\n{\n\"StateFlags\" \"4\"\n}"), (true, false, None));
    }
}
