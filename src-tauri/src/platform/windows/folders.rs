//! Where things are, in the person's home folder and in `AppData`.

use std::env;
use std::path::{Path, PathBuf};

use crate::paths::IDENTIFIER;

/// The app's data folder. Does not create it.
pub fn data_dir() -> PathBuf {
    data_dir_from(env::var_os("LOWERBEAM_DATA_DIR"), home_dir())
}

/// The person's home folder. `HOME` means nothing here: Git's shell sets it,
/// and an app opened from the Start menu does not have it.
pub fn home_dir() -> Option<PathBuf> {
    env::home_dir().filter(|home| home.is_absolute())
}

fn data_dir_from(lowerbeam: Option<std::ffi::OsString>, home: Option<PathBuf>) -> PathBuf {
    match lowerbeam {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => home.unwrap_or_else(env::temp_dir).join(".lowerbeam"),
    }
}

fn local_app_data(set: Option<std::ffi::OsString>, home: Option<PathBuf>) -> PathBuf {
    let set = set.map(PathBuf::from).filter(|dir| dir.is_absolute());
    set.or_else(|| home.map(|home| home.join("AppData").join("Local"))).unwrap_or_else(env::temp_dir)
}

/// `%LOCALAPPDATA%\<identifier>`, where Tauri has WebView2 keep the same.
pub fn webview_dir() -> PathBuf {
    local_app_data(env::var_os("LOCALAPPDATA"), home_dir()).join(IDENTIFIER)
}

/// The Electron version never ran on Windows, so it left nothing there.
pub fn cache_home() -> Option<PathBuf> {
    None
}

/// A resolved path as a person writes it. Windows resolves `C:\code` to
/// `\\?\C:\code`, which opens the same folder and looks broken.
pub fn shown(path: &Path) -> PathBuf {
    let plain = || {
        let text = path.to_str()?;
        let (start, rest) = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => (r"\\", rest),
            None => ("", text.strip_prefix(r"\\?\")?),
        };
        // Such a name only means itself with the prefix on.
        let (drive, names) = if start.is_empty() { rest.split_once(r":\")? } else { ("x", rest) };
        let safe = drive.len() == 1 && !names.split('\\').any(super::names::odd_name);
        safe.then(|| PathBuf::from(format!("{start}{rest}")))
    };
    plain().unwrap_or_else(|| path.to_path_buf())
}

/// Whether a file is only a name here, as OneDrive leaves them. Opening one downloads it.
pub fn only_online(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN};
    meta.file_attributes() & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN).0 != 0
}

/// A path inside a project as the app keeps it, with `/` between folders.
pub fn slashed(path: &str) -> String {
    path.replace('\\', "/")
}

/// Where models may already be. `models` and `Models` are one folder here, and
/// llama.cpp keeps its downloads with the other programs' data.
pub fn default_model_dirs() -> Vec<PathBuf> {
    let Some(home) = home_dir() else { return vec![] };
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|dir| dir.is_absolute());
    vec![
        local.unwrap_or_else(|| home.join("AppData").join("Local")).join("llama.cpp"),
        home.join(".cache").join("huggingface").join("hub"),
        home.join("models"),
    ]
}

/// Where a person's own llama.cpp may be, best place first.
/// `/usr/bin` is not one: here it is a folder anyone on the computer may make.
pub fn llama_dirs() -> Vec<String> {
    let home = home_dir().map(|home| home.display().to_string()).unwrap_or_default();
    if home.is_empty() {
        return vec![];
    }
    // The second is where `winget install llama.cpp` puts it, and the last where Visual Studio builds it.
    ["bin", r"AppData\Local\Microsoft\WinGet\Links", r"llama.cpp\build\bin", r"llama.cpp\build\bin\Release"].map(|dir| format!(r"{home}\{dir}")).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::{ends_in, file_name};
    use std::ffi::OsString;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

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

    #[test]
    fn on_windows_the_data_is_in_the_home_folder_and_not_in_appdata() {
        let home = || Some(PathBuf::from(r"C:\Users\me"));
        for unset in [None, os("")] {
            assert_eq!(data_dir_from(unset, home()), PathBuf::from(r"C:\Users\me\.lowerbeam"));
        }
        assert_eq!(data_dir_from(os(r"D:\lb"), home()), PathBuf::from(r"D:\lb"));
        assert_eq!(data_dir(), home_dir().unwrap().join(".lowerbeam"));
    }

    #[test]
    fn the_window_s_storage_is_in_the_local_folder() {
        let home = || Some(PathBuf::from(r"C:\Users\me"));
        for unset in [None, os(""), os("relative"), os("/no/drive")] {
            assert_eq!(local_app_data(unset, home()), PathBuf::from(r"C:\Users\me\AppData\Local"));
        }
        assert_eq!(local_app_data(os(r"D:\local"), home()), PathBuf::from(r"D:\local"));
    }
}
