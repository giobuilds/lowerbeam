//! Where Lowerbeam keeps its data.
//!
//! Electron's `userData` on Linux is `$XDG_CONFIG_HOME/Lowerbeam`, or
//! `~/.config/Lowerbeam` when that variable is unset. Tauri's default is a
//! directory named after the bundle identifier, which would split the two
//! shells. This resolver uses the same folder, and `LOWERBEAM_DATA_DIR` when
//! a caller needs an explicit one (tests, a portable copy).

use std::env;
use std::path::{Path, PathBuf};

use crate::atomic::ensure_private_dir;

/// The app's data folder. Does not create it.
pub fn data_dir() -> PathBuf {
    data_dir_from(
        env::var_os("LOWERBEAM_DATA_DIR"),
        env::var_os("XDG_CONFIG_HOME"),
        env::var_os("HOME"),
    )
}

pub fn data_dir_from(
    lowerbeam: Option<std::ffi::OsString>,
    xdg_config: Option<std::ffi::OsString>,
    home: Option<std::ffi::OsString>,
) -> PathBuf {
    if let Some(dir) = lowerbeam {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    let config_home = match xdg_config {
        // The XDG spec says a relative XDG_CONFIG_HOME is ignored.
        Some(dir) if !dir.is_empty() && Path::new(&dir).is_absolute() => PathBuf::from(dir),
        _ => {
            let home = home
                .filter(|h| !h.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            home.join(".config")
        }
    };
    config_home.join("Lowerbeam")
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
    use std::ffi::OsString;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn lowerbeam_data_dir_wins() {
        let dir = data_dir_from(os("/tmp/lb-data"), os("/tmp/xdg"), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/tmp/lb-data"));
    }

    #[test]
    fn xdg_config_home_is_honoured() {
        let dir = data_dir_from(None, os("/tmp/xdg"), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/tmp/xdg/Lowerbeam"));
    }

    #[test]
    fn relative_xdg_config_home_is_ignored() {
        let dir = data_dir_from(None, os("relative"), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/home/me/.config/Lowerbeam"));
    }

    #[test]
    fn default_is_home_config_lowerbeam() {
        let dir = data_dir_from(None, None, os("/home/me"));
        assert_eq!(dir, PathBuf::from("/home/me/.config/Lowerbeam"));
    }

    #[test]
    fn empty_overrides_are_ignored() {
        let dir = data_dir_from(os(""), os(""), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/home/me/.config/Lowerbeam"));
    }
}
