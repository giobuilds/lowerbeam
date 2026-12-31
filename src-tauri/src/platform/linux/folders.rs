//! Where things are, in the folders the XDG rules name.

use std::env;
use std::path::{Path, PathBuf};

use crate::paths::IDENTIFIER;

/// The app's data folder. Does not create it.
pub fn data_dir() -> PathBuf {
    data_dir_from(
        env::var_os("LOWERBEAM_DATA_DIR"),
        env::var_os("XDG_CONFIG_HOME"),
        env::var_os("HOME"),
    )
}

/// The person's home folder.
pub fn home_dir() -> Option<PathBuf> {
    env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

fn data_dir_from(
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
pub fn webview_dir() -> PathBuf {
    xdg_home("XDG_DATA_HOME", ".local/share").unwrap_or_else(|| PathBuf::from("/tmp")).join(IDENTIFIER)
}

pub fn cache_home() -> Option<PathBuf> {
    xdg_home("XDG_CACHE_HOME", ".cache")
}

fn xdg_home(variable: &str, default: &str) -> Option<PathBuf> {
    let set = env::var_os(variable).map(PathBuf::from).filter(|dir| dir.is_absolute());
    set.or_else(|| env::var_os("HOME").filter(|home| !home.is_empty()).map(|home| PathBuf::from(home).join(default)))
}

/// A resolved path as a person writes it: the same.
pub fn shown(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Whether a file is only a name here. Nothing on Linux says so of a file.
pub fn only_online(_: &std::fs::Metadata) -> bool {
    false
}

/// A path inside a project as the app keeps it, with `/` between folders. A
/// backslash is part of a name, and stays.
pub fn slashed(path: &str) -> String {
    path.to_string()
}

/// Where models may already be.
pub fn default_model_dirs() -> Vec<PathBuf> {
    let home = env::var("HOME").unwrap_or_default();
    vec![
        PathBuf::from(format!("{home}/.cache/llama.cpp")),
        PathBuf::from(format!("{home}/.cache/huggingface/hub")),
        PathBuf::from(format!("{home}/models")),
        PathBuf::from(format!("{home}/Models")),
        PathBuf::from(format!("{home}/.local/share/models")),
    ]
}

/// Where a person's own llama.cpp may be, best place first.
pub fn llama_dirs() -> Vec<String> {
    let home = home_dir().map(|home| home.display().to_string()).unwrap_or_default();
    vec![
        format!("{home}/.local/bin"),
        format!("{home}/bin"),
        "/usr/local/bin".into(),
        "/usr/bin".into(),
        "/opt/llama.cpp/bin".into(),
        format!("{home}/llama.cpp/build/bin"),
    ]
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
