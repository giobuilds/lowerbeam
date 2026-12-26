//! Carry a previous installation's data across a rename.
//!
//! The copy happens once, only when the new location has none of our files,
//! and the old directory is left untouched so the previous version keeps
//! working.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use crate::atomic::{write_file_atomic, PRIVATE_FILE};

const LEGACY_DIRECTORY_NAMES: &[&str] = &["llama-gui"];
pub const MIGRATION_MARKER: &str = ".migrated-from";

/// Files this app owns. Emptiness is not a usable test: a brand-new profile
/// may already hold caches, and still have none of our data.
const OUR_FILES: &[&str] = &["settings.json", "profiles.json", "conversations"];

pub fn migrate_legacy_user_data(user_data: &Path) -> Option<PathBuf> {
    if has_our_data(user_data) || has_marker(user_data) {
        return None;
    }
    let parent = user_data.parent()?;
    for legacy_name in LEGACY_DIRECTORY_NAMES {
        let legacy = parent.join(legacy_name);
        if legacy == user_data {
            continue;
        }
        if !has_our_data(&legacy) {
            continue;
        }
        // Copy, don't move: an interrupted migration costs nothing, and the
        // previous version still runs. Only our own files come across.
        for name in OUR_FILES {
            let _ = copy_if_absent(&legacy.join(name), &user_data.join(name));
        }
        let marker = user_data.join(MIGRATION_MARKER);
        let _ = write_file_atomic(&marker, &legacy.to_string_lossy());
        let _ = fs::set_permissions(&marker, std::fs::Permissions::from_mode(PRIVATE_FILE));
        return Some(legacy);
    }
    None
}

/// Leave an older app's data where it is from now on.
pub fn do_not_carry_across(user_data: &Path) {
    if has_marker(user_data) {
        return;
    }
    let legacy = LEGACY_DIRECTORY_NAMES.iter().filter_map(|name| Some(user_data.parent()?.join(name)));
    if let Some(legacy) = legacy.into_iter().find(|dir| has_our_data(dir)) {
        let _ = write_file_atomic(&user_data.join(MIGRATION_MARKER), &legacy.to_string_lossy());
    }
}

fn has_marker(path: &Path) -> bool {
    fs::read_dir(path)
        .map(|entries| {
            entries.flatten().any(|entry| entry.file_name() == MIGRATION_MARKER)
        })
        .unwrap_or(false)
}

fn has_our_data(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    let names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
    OUR_FILES.iter().any(|name| names.iter().any(|n| n == name))
}

fn copy_if_absent(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() || !from.exists() {
        return Ok(());
    }
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        return Ok(());
    }
    if meta.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_if_absent(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(from, to)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-migrate-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_rename_carries_the_old_data_across() {
        let root = temp_root("carry");
        let legacy = root.join("llama-gui");
        let fresh = root.join("Lowerbeam");
        fs::create_dir_all(legacy.join("conversations")).unwrap();
        fs::write(
            legacy.join("settings.json"),
            r#"{"calibration":{"samples":[{"activeBytes":1,"secondsPerToken":1,"onGpu":true,"at":1}]}}"#,
        )
        .unwrap();
        fs::write(legacy.join("profiles.json"), r#"{"version":1,"profiles":{"a":{}}}"#).unwrap();
        fs::write(legacy.join("conversations").join("c1.json"), r#"{"id":"c1"}"#).unwrap();

        let from = migrate_legacy_user_data(&fresh);
        assert_eq!(from.as_deref(), Some(legacy.as_path()));
        let mut names: Vec<_> = fs::read_dir(&fresh)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                ".migrated-from",
                "conversations",
                "profiles.json",
                "settings.json"
            ]
        );
        assert_eq!(
            fs::read_to_string(fresh.join("conversations").join("c1.json")).unwrap(),
            r#"{"id":"c1"}"#
        );
        assert_eq!(fs::read_dir(&legacy).unwrap().count(), 3);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrates_into_a_directory_that_already_has_caches() {
        let root = temp_root("busy");
        let legacy = root.join("llama-gui");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("settings.json"), "{}").unwrap();
        let busy = root.join("Busy");
        fs::create_dir_all(busy.join("Cache")).unwrap();
        fs::write(busy.join("Preferences"), "{}").unwrap();
        assert_eq!(migrate_legacy_user_data(&busy).as_deref(), Some(legacy.as_path()));
        assert!(busy.join("settings.json").exists());
        assert!(!busy.join("Crashpad").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn never_runs_twice_or_overwrites() {
        let root = temp_root("once");
        let legacy = root.join("llama-gui");
        let fresh = root.join("Lowerbeam");
        fs::create_dir_all(&legacy).unwrap();
        fs::write(legacy.join("settings.json"), r#"{"old":true}"#).unwrap();
        assert!(migrate_legacy_user_data(&fresh).is_some());
        fs::write(fresh.join("settings.json"), r#"{"mine":true}"#).unwrap();
        assert!(migrate_legacy_user_data(&fresh).is_none());
        assert_eq!(
            fs::read_to_string(fresh.join("settings.json")).unwrap(),
            r#"{"mine":true}"#
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn nothing_to_migrate_is_not_an_error() {
        let root = temp_root("bare");
        assert!(migrate_legacy_user_data(&root.join("Lowerbeam")).is_none());
        fs::create_dir_all(root.join("llama-gui")).unwrap();
        assert!(migrate_legacy_user_data(&root.join("Lowerbeam2")).is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
