//! Delete all app data.
//!
//! Deleting under a running app is not enough: a chat that ends, a setting
//! that is saved or the window's own storage writes some of it back. So the
//! button only leaves a note and restarts, and the deletion happens on the way
//! up, before anything has been opened. A note left by a crash still counts.
//!
//! Only what the app or its Electron version made is deleted, by name. A model
//! folder or a file of the person's own that sits in the data folder stays.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::atomic::write_file_atomic;
use crate::perms::{mode_of, set_mode};

const NOTE: &str = ".delete-all-data";

/// What the app writes in its data folder. The note and the instance lock are
/// left out, and so is the marker that says an older app's data has been
/// carried across: without it that data would come back on this very start.
const OURS: &[&str] = &[
    "coding", "conversations", "slots", "settings.json", "settings.json.corrupt.bak", "profiles.json",
    "profiles.json.corrupt.bak", "shared-profiles", "profile-hashes.json", "server.json", "router-presets.ini",
    "router-cache", "llama.cpp",
];

/// What the Electron version left in the same folder.
const ELECTRON: &[&str] = &[
    ".updaterId", "blob_storage", "Cache", "Code Cache", "Cookies", "Cookies-journal", "Crashpad", "DawnCache",
    "DawnGraphiteCache", "DawnWebGPUCache", "declarative_performance_observer.db",
    "declarative_performance_observer.db-journal", "DevToolsActivePort", "Dictionaries", "DIPS", "DIPS-shm", "DIPS-wal",
    "GPUCache", "GPUPersistentCache", "IndexedDB", "Local State", "Local Storage", "Network Persistent State",
    "Partitions", "Preferences", "Service Worker", "Session Storage", "Shared Dictionary", "SharedStorage",
    "SharedStorage-shm", "SharedStorage-wal", "TransportSecurity", "Trust Tokens", "Trust Tokens-journal",
    "VideoDecodeStats", "WebStorage",
];

/// The folders the app keeps things in besides its data folder.
pub fn outside_data_dir() -> Vec<PathBuf> {
    let mut dirs = vec![crate::paths::webview_dir(), std::env::temp_dir().join("lowerbeam-conversations")];
    // The Electron version's updater kept what it had downloaded here.
    dirs.extend(crate::paths::cache_home().map(|cache| cache.join("lowerbeam-updater")));
    dirs
}

/// Ask for everything to be deleted when the app next starts.
pub fn ask(data_dir: &Path) -> Result<(), String> {
    write_file_atomic(&data_dir.join(NOTE), "").map_err(|e| format!("Nothing was deleted: {} cannot be changed ({e}).", data_dir.display()))
}

/// Delete everything if that was asked for, and return what is still there.
/// None when it was not. Runs once: what is made after it is new data.
pub fn if_asked(data_dir: &Path, outside: &[PathBuf]) -> Option<Vec<String>> {
    let note = data_dir.join(NOTE);
    fs::symlink_metadata(&note).ok()?;
    #[cfg(unix)]
    crate::migrate::do_not_carry_across(data_dir);
    let mut left = Vec::new();
    // Helpers of the window that just closed may still be writing.
    let deadline = Instant::now() + Duration::from_secs(3);
    let named = fs::read_dir(data_dir).into_iter().flatten().flatten().filter(|entry| entry.file_name().to_str().is_some_and(is_ours));
    for path in named.map(|entry| entry.path()).chain(outside.iter().cloned()) {
        if path == data_dir.join("server.json") && server_is_running(&path) {
            // It is how the app finds that server again, and stops it.
            continue;
        }
        // Someone who keeps a folder on another disk: the link goes, and they
        // are told where the rest is.
        let target = fs::symlink_metadata(&path).ok().filter(|meta| meta.file_type().is_symlink()).and_then(|_| fs::canonicalize(&path).ok());
        if let Err(err) = remove(&path, deadline) {
            left.push(format!("{} ({err})", path.display()));
        } else if let Some(target) = target {
            left.push(format!("{} (linked from {})", crate::paths::shown(&target).display(), path.display()));
        }
    }
    if let Err(err) = remove(&note, deadline) {
        left.push(format!("{} ({err})", note.display()));
    }
    Some(left)
}

fn is_ours(name: &str) -> bool {
    // `.settings.json.<pid>.<n>.tmp`: a save that a crash cut short.
    let unfinished = |ours: &str| name.strip_prefix('.').and_then(|n| n.strip_prefix(ours)).is_some_and(|n| n.starts_with('.') && n.ends_with(".tmp"));
    OURS.contains(&name) || ELECTRON.contains(&name) || OURS.iter().any(|ours| unfinished(ours))
}

fn server_is_running(handoff: &Path) -> bool {
    let saved = fs::read_to_string(handoff).ok().and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok());
    let pid = saved.and_then(|value| value.get("pid")?.as_u64());
    pid.is_some_and(|pid| crate::process::is_alive(pid as u32))
}

/// Remove a file, a link or a whole folder. Links inside are not followed.
fn remove(path: &Path, deadline: Instant) -> io::Result<()> {
    loop {
        let gone = match fs::symlink_metadata(path) {
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
            Err(err) => Err(err),
            Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
            // Windows removes a link to a folder the way it does a folder.
            Ok(meta) if cfg!(windows) && meta.is_symlink() => fs::remove_file(path).or_else(|_| fs::remove_dir(path)),
            Ok(_) => fs::remove_file(path),
        };
        match gone {
            // A copy of a project can hold folders it made read-only. Windows
            // says the same of a file that is still open, so there it waits.
            Err(err) if cfg!(unix) && err.kind() == ErrorKind::PermissionDenied => {
                if !open_up(path) {
                    return Err(err);
                }
            }
            Err(err) if Instant::now() >= deadline => return Err(err),
            Err(_) => thread::sleep(Duration::from_millis(50)),
            // Looked at again: it must be gone, not just removed.
            Ok(()) => {}
        }
    }
}

/// Give the owner access to every folder under `path`. Says whether that
/// changed anything, so there is a reason to try again.
fn open_up(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else { return false };
    if !meta.is_dir() {
        return false;
    }
    let mode = mode_of(&meta);
    let mut changed = mode & 0o700 != 0o700 && set_mode(path, mode | 0o700).is_ok();
    for entry in fs::read_dir(path).into_iter().flatten().flatten() {
        changed |= open_up(&entry.path());
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perms::symlink;

    struct Home(PathBuf);

    impl Home {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("lb-erase-{}", crate::conversations::uuid_v4()));
            fs::create_dir_all(root.join("Lowerbeam")).unwrap();
            Self(root)
        }

        fn data(&self) -> PathBuf {
            self.0.join("Lowerbeam")
        }

        fn put(&self, path: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "private").unwrap();
            path
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.data()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            open_up(&self.0);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn everything_the_app_made_goes_and_nothing_else() {
        let home = Home::new();
        for name in OURS.iter().chain(ELECTRON) {
            home.put(&format!("Lowerbeam/{name}"));
        }
        for path in ["coding", "Cache"] {
            fs::remove_file(home.data().join(path)).unwrap();
            home.put(&format!("Lowerbeam/{path}/deep/file"));
        }
        home.put("Lowerbeam/.settings.json.12.3.tmp");
        home.put("Lowerbeam/my-models/a.gguf");
        home.put("Lowerbeam/notes.tmp");
        home.put("web/localstorage/x");
        assert_eq!(if_asked(&home.data(), &[home.0.join("web")]), None, "nobody asked");
        assert!(home.data().join("settings.json").exists());

        ask(&home.data()).unwrap();
        assert_eq!(if_asked(&home.data(), &[home.0.join("web"), home.0.join("never-there")]), Some(vec![]));
        assert_eq!(home.names(), ["my-models", "notes.tmp"]);
        assert!(!home.0.join("web").exists());

        // Once: what the app writes from here on is kept.
        home.put("Lowerbeam/settings.json");
        assert_eq!(if_asked(&home.data(), &[]), None);
        assert!(home.data().join("settings.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_read_only_folder_in_a_copy_of_a_project_goes_too() {
        let home = Home::new();
        let file = home.put("Lowerbeam/coding/workspaces/run/vendor/lib/a.go");
        for dir in [file.parent().unwrap(), file.parent().unwrap().parent().unwrap()] {
            set_mode(dir, 0o500).unwrap();
        }
        ask(&home.data()).unwrap();
        assert_eq!(if_asked(&home.data(), &[]), Some(vec![]));
        assert!(home.names().is_empty());
    }

    #[test]
    fn a_link_goes_and_what_it_points_to_is_named() {
        let home = Home::new();
        let outside = home.put("other-disk/chat.json");
        let project = home.put("project/main.rs");
        symlink(outside.parent().unwrap(), home.data().join("conversations")).unwrap();
        fs::create_dir_all(home.data().join("coding")).unwrap();
        symlink(project.parent().unwrap(), home.data().join("coding/link")).unwrap();
        ask(&home.data()).unwrap();
        let left = if_asked(&home.data(), &[]).unwrap();
        assert!(left.len() == 1 && left[0].contains("other-disk"), "{left:?}");
        assert!(outside.exists() && project.exists() && home.names().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn what_cannot_be_deleted_is_named_and_the_rest_still_goes() {
        // SAFETY: only reads the user id. Root may delete anything.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let home = Home::new();
        home.put("Lowerbeam/settings.json");
        let stuck = home.put("locked/web/x");
        set_mode(home.0.join("locked"), 0o500).unwrap();
        ask(&home.data()).unwrap();
        let left = if_asked(&home.data(), &[stuck.parent().unwrap().to_path_buf()]).unwrap();
        assert!(left.len() == 1 && left[0].contains("locked/web"), "{left:?}");
        assert!(home.names().is_empty());

        set_mode(home.data(), 0o500).unwrap();
        assert!(ask(&home.data()).unwrap_err().contains("Nothing was deleted"));
    }

    #[cfg(unix)]
    #[test]
    fn data_of_the_app_s_old_name_does_not_come_back() {
        let home = Home::new();
        home.put("llama-gui/settings.json");
        home.put("Lowerbeam/settings.json");
        ask(&home.data()).unwrap();
        assert_eq!(if_asked(&home.data(), &[]), Some(vec![]));
        assert_eq!(crate::migrate::migrate_legacy_user_data(&home.data()), None);
        assert!(!home.data().join("settings.json").exists());
        assert!(home.0.join("llama-gui/settings.json").exists());
    }

    #[test]
    fn a_server_that_is_still_running_can_be_found_again() {
        let home = Home::new();
        let handoff = home.put("Lowerbeam/server.json");
        fs::write(&handoff, format!(r#"{{"pid":{}}}"#, std::process::id())).unwrap();
        ask(&home.data()).unwrap();
        assert_eq!(if_asked(&home.data(), &[]), Some(vec![]));
        assert!(handoff.exists());
        fs::write(&handoff, r#"{"pid":0}"#).unwrap();
        ask(&home.data()).unwrap();
        if_asked(&home.data(), &[]);
        assert!(!handoff.exists());
    }
}
