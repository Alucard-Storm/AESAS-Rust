//! Small preferences kept between runs: the output folder and the window size.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub out_dir: Option<PathBuf>,
    /// Window width and height in logical pixels.
    pub window: Option<(f32, f32)>,
    pub dark: bool,
}

fn path() -> Option<PathBuf> {
    if cfg!(test) {
        return None; // tests must not read or write the user's real settings
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("aesas").join("settings.json"))
}

/// A missing or unreadable file gives the defaults: preferences are never worth a crash.
pub fn load_from(path: &Path) -> Settings {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_to(path: &Path, settings: &Settings) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(path, text);
    }
}

pub fn load() -> Settings {
    path().map(|p| load_from(&p)).unwrap_or_default()
}

/// Read, change and write back, so two fields saved at different times do not erase each other.
pub fn update(change: impl FnOnce(&mut Settings)) {
    if let Some(p) = path() {
        let mut s = load_from(&p);
        change(&mut s);
        save_to(&p, &s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub").join("s.json");
        assert_eq!(load_from(&p), Settings::default());
        let s = Settings { out_dir: Some("/tmp/x".into()), window: Some((1000.0, 700.0)), dark: true };
        save_to(&p, &s);
        assert_eq!(load_from(&p), s);
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load_from(&p), Settings::default());
    }
}
