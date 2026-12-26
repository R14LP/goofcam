//! User choices, stored as JSON in %APPDATA%.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Device path of the chosen webcam, or the address of a network camera.
    pub camera: Option<String>,
    /// Addresses of the network cameras, with their logins.
    pub network: Vec<String>,
    pub effect: Option<String>,
    pub favorites: Vec<String>,
    /// Mirrors only the preview; other people always see the real orientation.
    pub mirror: bool,
    /// Own key combinations by effect id, such as "Ctrl+Shift+K".
    pub hotkeys: std::collections::BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { camera: None, network: Vec::new(), effect: None, favorites: Vec::new(), mirror: true, hotkeys: Default::default() }
    }
}

pub fn folder() -> PathBuf {
    std::env::var_os("APPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join(crate::APP_NAME)
}

/// Used for both loading and identifying user effects while drawing the gallery.
pub fn effects_folder() -> &'static std::path::Path {
    static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    FOLDER.get_or_init(|| folder().join("effects"))
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read(folder().join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        // Written next to the real file first, so a crash cannot leave half a file.
        let (dir, bytes) = (folder(), serde_json::to_vec_pretty(self).unwrap_or_default());
        let temp = dir.join("settings.json.tmp");
        let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&temp, bytes)).and_then(|()| std::fs::rename(&temp, dir.join("settings.json")));
    }
}

/// Appends a line to goofcam.log next to the settings, for bug reports. Never contains pictures.
pub fn log(text: &str) {
    use std::io::Write as _;
    eprintln!("{text}");
    let path = folder().join("goofcam.log");
    let _ = std::fs::create_dir_all(folder());
    // Keep the file small: start over once it grows past 256 KB.
    let fresh = std::fs::metadata(&path).is_ok_and(|m| m.len() > 256 * 1024);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path) {
        let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "[{seconds}] {text}");
    }
}
