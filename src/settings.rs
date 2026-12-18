//! Small preferences kept between runs: the output folder and the window size.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::models::Room;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub out_dir: Option<PathBuf>,
    /// Window width and height in logical pixels.
    pub window: Option<(f32, f32)>,
    pub dark: bool,
    /// The rooms on screen when the app last closed or changed, so they come back next time.
    pub last_rooms: Vec<Room>,
    pub room_presets: Vec<RoomPreset>,
    /// When the saved student list was stored, shown on the Saved Students page.
    pub saved_students_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomPreset {
    pub name: String,
    pub rooms: Vec<Room>,
}

impl Settings {
    /// Save `rooms` under `name`, replacing a preset with the same name (ignoring case).
    pub fn put_preset(&mut self, name: &str, rooms: &[Room]) {
        let name = name.trim().to_string();
        match self.room_presets.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&name)) {
            Some(p) => p.rooms = rooms.to_vec(),
            None => self.room_presets.push(RoomPreset { name, rooms: rooms.to_vec() }),
        }
    }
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

/// Folder for the app's saved data (next to settings.json). `None` under test, like `path`.
pub fn data_dir() -> Option<PathBuf> {
    path()?.parent().map(Path::to_path_buf)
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
        let s = Settings { out_dir: Some("/tmp/x".into()), window: Some((1000.0, 700.0)), dark: true, ..Default::default() };
        save_to(&p, &s);
        assert_eq!(load_from(&p), s);
        let mut s2 = Settings::default();
        s2.put_preset("Block A", &[Room { number: "A1".into(), capacity: 30 }]);
        s2.put_preset("block a", &[Room { number: "A2".into(), capacity: 40 }]);
        assert_eq!(s2.room_presets.len(), 1);
        assert_eq!(s2.room_presets[0].rooms[0].number, "A2");
        std::fs::write(&p, "{ not json").unwrap();
        assert_eq!(load_from(&p), Settings::default());
    }
}
