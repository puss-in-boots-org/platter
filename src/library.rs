//! What Platter remembers: games added by hand, play time, favourites,
//! hidden records, UI preferences and where the mini player sits.
//! Stored as `library.json` in Platter's app data folder.

use crate::scan::Game;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stat {
    /// Seconds played (counted while one of its processes runs).
    pub secs: u64,
    /// Last played or launched, Unix seconds.
    pub last: u64,
    pub plays: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mini {
    pub open: bool,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub custom: Vec<Game>,
    pub stats: BTreeMap<String, Stat>,
    pub fav: BTreeSet<String>,
    pub hidden: BTreeSet<String>,
    /// Tools the user brought back from B-sides.
    pub unhidden: BTreeSet<String>,
    /// The front end's own settings (view, sort, sounds), stored as given.
    pub prefs: serde_json::Value,
    pub mini: Mini,
}

impl Library {
    pub fn load(path: &Path) -> Library {
        let Ok(text) = fs::read_to_string(path) else {
            return Library::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            // Keep an unreadable file rather than overwrite it with nothing.
            let _ = fs::copy(path, path.with_extension("json.bad"));
            Library::default()
        })
    }

    /// Written to a temp file first so a crash mid-write can't eat it.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)
    }

    pub fn is_hidden(&self, g: &Game) -> bool {
        self.hidden.contains(&g.id) || (g.tool && !self.unhidden.contains(&g.id))
    }

    pub fn set_hidden(&mut self, id: &str, on: bool) {
        if on {
            self.hidden.insert(id.into());
            self.unhidden.remove(id);
        } else {
            self.hidden.remove(id);
            self.unhidden.insert(id.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_keeps_bad_files() {
        let dir = std::env::temp_dir().join(format!("platter-test-{}", std::process::id()));
        let path = dir.join("library.json");
        let mut lib = Library::default();
        lib.fav.insert("steam:1".into());
        lib.stats.entry("steam:1".into()).or_default().secs = 90;
        lib.save(&path).unwrap();
        let back = Library::load(&path);
        assert!(back.fav.contains("steam:1"));
        assert_eq!(back.stats["steam:1"].secs, 90);

        let tool = Game { id: "steam:431960".into(), tool: true, ..Default::default() };
        let mut lib = back;
        assert!(lib.is_hidden(&tool));
        lib.set_hidden(&tool.id, false);
        assert!(!lib.is_hidden(&tool));

        fs::write(&path, "{not json").unwrap();
        assert!(Library::load(&path).fav.is_empty());
        assert!(path.with_extension("json.bad").is_file());
        let _ = fs::remove_dir_all(dir);
    }
}
