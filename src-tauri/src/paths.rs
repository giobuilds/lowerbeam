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

use std::env;
use std::path::{Path, PathBuf};

use crate::atomic::ensure_private_dir;

/// The app's data folder. Does not create it.
#[cfg(unix)]
pub fn data_dir() -> PathBuf {
    data_dir_from(
        env::var_os("LOWERBEAM_DATA_DIR"),
        env::var_os("XDG_CONFIG_HOME"),
        env::var_os("HOME"),
    )
}

#[cfg(windows)]
pub fn data_dir() -> PathBuf {
    data_dir_from(env::var_os("LOWERBEAM_DATA_DIR"), home_dir())
}

/// The person's home folder. `HOME` means nothing on Windows: Git's shell sets
/// it, and an app opened from the Start menu does not have it.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(unix)]
    return env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from);
    #[cfg(windows)]
    return env::home_dir().filter(|home| home.is_absolute());
}

#[cfg(windows)]
fn local_app_data(set: Option<std::ffi::OsString>, home: Option<PathBuf>) -> PathBuf {
    let set = set.map(PathBuf::from).filter(|dir| dir.is_absolute());
    set.or_else(|| home.map(|home| home.join("AppData").join("Local"))).unwrap_or_else(env::temp_dir)
}

#[cfg(windows)]
pub fn data_dir_from(lowerbeam: Option<std::ffi::OsString>, home: Option<PathBuf>) -> PathBuf {
    match lowerbeam {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home.unwrap_or_else(env::temp_dir).join(".lowerbeam"),
    }
}

#[cfg(unix)]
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

/// `$XDG_DATA_HOME/<identifier>`, where Tauri has WebKitGTK keep the window's
/// storage: cookies, caches and local storage.
#[cfg(unix)]
pub fn webview_dir() -> PathBuf {
    xdg_home("XDG_DATA_HOME", ".local/share").unwrap_or_else(|| PathBuf::from("/tmp")).join(IDENTIFIER)
}

/// `%LOCALAPPDATA%\<identifier>`, where Tauri has WebView2 keep the same.
#[cfg(windows)]
pub fn webview_dir() -> PathBuf {
    local_app_data(env::var_os("LOCALAPPDATA"), home_dir()).join(IDENTIFIER)
}

/// The Electron version never ran on Windows, so it left nothing there.
#[cfg(windows)]
pub fn cache_home() -> Option<PathBuf> {
    None
}

#[cfg(unix)]
pub fn cache_home() -> Option<PathBuf> {
    xdg_home("XDG_CACHE_HOME", ".cache")
}

/// The identifier in tauri.conf.json.
const IDENTIFIER: &str = "dev.lowerbeam.tauri";

#[cfg(unix)]
fn xdg_home(variable: &str, default: &str) -> Option<PathBuf> {
    let set = env::var_os(variable).map(PathBuf::from).filter(|dir| dir.is_absolute());
    set.or_else(|| env::var_os("HOME").filter(|home| !home.is_empty()).map(|home| PathBuf::from(home).join(default)))
}

/// A resolved path as a person writes it. Windows resolves `C:\code` to
/// `\\?\C:\code`, which opens the same folder and looks broken.
pub fn shown(path: &Path) -> PathBuf {
    let plain = || {
        let text = path.to_str().filter(|_| cfg!(windows))?;
        let (start, rest) = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => (r"\\", rest),
            None => ("", text.strip_prefix(r"\\?\")?),
        };
        // Such a name only means itself with the prefix on.
        let (drive, names) = if start.is_empty() { rest.split_once(r":\")? } else { ("x", rest) };
        let safe = drive.len() == 1 && !names.split('\\').any(crate::grant::odd_name);
        safe.then(|| PathBuf::from(format!("{start}{rest}")))
    };
    plain().unwrap_or_else(|| path.to_path_buf())
}

/// A path inside a project as the app keeps it, with `/` between folders. On
/// Linux a backslash is part of a name, and stays.
pub fn slashed(path: &str) -> String {
    if cfg!(windows) { path.replace('\\', "/") } else { path.to_string() }
}

/// Whether `path` ends in `wanted`: a file's name, or that with some of the
/// folders it is in.
pub fn ends_in(path: &str, wanted: &str) -> bool {
    let even = |text: &str| if cfg!(windows) { text.to_lowercase().replace('\\', "/") } else { text.to_lowercase() };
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
    use std::ffi::OsString;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn the_window_s_storage_is_found_by_the_app_s_identifier() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
        assert!(webview_dir().ends_with(IDENTIFIER));
    }

    #[cfg(windows)]
    #[test]
    fn a_path_is_shown_as_it_is_written() {
        let show = |path: &str| shown(Path::new(path)).display().to_string();
        assert_eq!(show(r"\\?\C:\Users\me\My code"), r"C:\Users\me\My code");
        assert_eq!(show(r"\\?\C:\"), r"C:\");
        assert_eq!(show(r"\\?\UNC\server\share\code"), r"\\server\share\code");
        for kept in [r"C:\code", r"\\?\C:\code\aux", r"\\?\C:\code\dot.", r"\\?\Volume{1}\code", "relative"] {
            assert_eq!(show(kept), kept);
        }
        assert!(ends_in(r"C:\models\Org\a.gguf", "org/A.gguf") && ends_in(r"C:\models\a.gguf", "a.gguf"));
        assert!(!ends_in(r"C:\models\ba.gguf", "a.gguf"));
        assert_eq!((file_name(r"C:\models\a.gguf"), file_name("C:/models/b.gguf")), ("a.gguf", "b.gguf"));
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_data_is_in_the_home_folder_and_not_in_appdata() {
        let home = || Some(PathBuf::from(r"C:\Users\me"));
        for unset in [None, os("")] {
            assert_eq!(data_dir_from(unset, home()), PathBuf::from(r"C:\Users\me\.lowerbeam"));
        }
        assert_eq!(data_dir_from(os(r"D:\lb"), home()), PathBuf::from(r"D:\lb"));
        assert_eq!(data_dir(), home_dir().unwrap().join(".lowerbeam"));
    }

    #[cfg(windows)]
    #[test]
    fn the_window_s_storage_is_in_the_local_folder() {
        let home = || Some(PathBuf::from(r"C:\Users\me"));
        for unset in [None, os(""), os("relative"), os("/no/drive")] {
            assert_eq!(local_app_data(unset, home()), PathBuf::from(r"C:\Users\me\AppData\Local"));
        }
        assert_eq!(local_app_data(os(r"D:\local"), home()), PathBuf::from(r"D:\local"));
    }

    #[cfg(unix)]
    #[test]
    fn lowerbeam_data_dir_wins() {
        let dir = data_dir_from(os("/tmp/lb-data"), os("/tmp/xdg"), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/tmp/lb-data"));
    }

    #[cfg(unix)]
    #[test]
    fn xdg_config_home_is_honoured() {
        let dir = data_dir_from(None, os("/tmp/xdg"), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/tmp/xdg/Lowerbeam"));
    }

    #[cfg(unix)]
    #[test]
    fn relative_xdg_config_home_is_ignored() {
        let dir = data_dir_from(None, os("relative"), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/home/me/.config/Lowerbeam"));
    }

    #[cfg(unix)]
    #[test]
    fn default_is_home_config_lowerbeam() {
        let dir = data_dir_from(None, None, os("/home/me"));
        assert_eq!(dir, PathBuf::from("/home/me/.config/Lowerbeam"));
    }

    #[cfg(unix)]
    #[test]
    fn empty_overrides_are_ignored() {
        let dir = data_dir_from(os(""), os(""), os("/home/me"));
        assert_eq!(dir, PathBuf::from("/home/me/.config/Lowerbeam"));
    }
}
