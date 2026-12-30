//! Where Lowerbeam keeps its data.
//!
//! Electron's `userData` on Linux is `$XDG_CONFIG_HOME/Lowerbeam`, or
//! `~/.config/Lowerbeam` when that variable is unset. Tauri's default is a
//! directory named after the bundle identifier, which would split the two
//! shells. This resolver uses the same folder, and `LOWERBEAM_DATA_DIR` when
//! a caller needs an explicit one (tests, a portable copy).
//!
//! On Windows it is `%USERPROFILE%\.lowerbeam`, and not in `AppData`. An app from
//! the Microsoft Store gets a private copy of `AppData`: the MCP servers it
//! starts and Explorer do not see what it keeps there, and uninstalling it
//! deletes the chats. The price is that a work network with roaming profiles
//! copies this folder at sign-in.

use std::path::{Path, PathBuf};

use crate::atomic::ensure_private_dir;
pub use crate::platform::folders::{cache_home, data_dir, home_dir, shown, slashed, webview_dir};











/// The identifier in tauri.conf.json.
pub const IDENTIFIER: &str = "dev.lowerbeam.tauri";




/// Whether `path` ends in `wanted`: a file's name, or that with some of the
/// folders it is in.
pub fn ends_in(path: &str, wanted: &str) -> bool {
    let even = |text: &str| slashed(&text.to_lowercase());
    even(path).ends_with(&format!("/{}", even(wanted)))
}

/// The last part of a path on this computer.
pub fn file_name(path: &str) -> &str {
    path.rsplit(std::path::is_separator).next().unwrap_or(path)
}

pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.json")
}

pub fn profiles_path(data_dir: &Path) -> PathBuf {
    data_dir.join("profiles.json")
}

/// Create the data folder as 0700, the same mode Electron's atomic writes use.
pub fn prepare_data_dir(data_dir: &Path) -> std::io::Result<()> {
    ensure_private_dir(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;


    #[test]
    fn the_window_s_storage_is_found_by_the_app_s_identifier() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
        assert!(webview_dir().ends_with(IDENTIFIER));
    }








}
