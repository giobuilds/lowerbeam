//! Atomic writes and the private permissions of the app's data.
//!
//! A settings file written in place can be observed half-written, or can keep
//! the tail of a longer previous version. Writing a temporary file, syncing it,
//! and renaming makes the replacement atomic: a reader sees the old file or the
//! new one. Every file the app writes is 0600 and every folder it creates is
//! 0700, so another account on the machine cannot read the Local API key or a
//! conversation.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::perms::{mode_of as mode_bits, set_mode, DirBuilderExt, OpenOptionsExt};

pub const PRIVATE_FILE: u32 = 0o600;
pub const PRIVATE_DIR: u32 = 0o700;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Create `path` and any missing parents, each new directory 0700.
/// Directories that already exist are left as they are; `tighten_tree` on
/// start is what removes group and other access from an older profile.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    if path.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(PRIVATE_DIR);
    builder.create(path)?;
    // `mode` is masked by umask. 0700 has no group or other bits, so a usual
    // umask cannot open it, but set the mode explicitly in case it did.
    set_mode(path, PRIVATE_DIR)?;
    Ok(())
}

/// Rename, waiting out whoever has the file open for a moment. On Windows a
/// virus scanner reading what was just written is enough to refuse a rename.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match fs::rename(from, to) {
            Err(err) if cfg!(windows) && err.kind() == io::ErrorKind::PermissionDenied && std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            done => return done,
        }
    }
}

/// Write `contents` so the file is never observed half-written.
pub fn write_file_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    ensure_private_dir(directory)?;

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let temporary = directory.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));

    let write_result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(PRIVATE_FILE)
            .open(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        set_mode(&temporary, PRIVATE_FILE)?;
        rename(&temporary, path)?;
        // The rename is durable only once the directory entry is on disk.
        if let Ok(dir) = File::open(directory) {
            let _ = dir.sync_all();
        }
        // A rename keeps the temporary file's mode. Set it again on the
        // destination so replacing a 0644 file still leaves 0600.
        set_mode(path, PRIVATE_FILE)?;
        Ok(())
    })();

    if write_result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    write_result
}

/// Serialises writers so one write sees the result of the one before it.
/// A failed write does not stop the next one.
pub struct WriteQueue {
    lock: Mutex<()>,
}

impl WriteQueue {
    pub fn new() -> Self {
        Self {
            lock: Mutex::new(()),
        }
    }

    pub fn run<T>(&self, task: impl FnOnce() -> T) -> T {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        task()
    }
}

impl Default for WriteQueue {
    fn default() -> Self {
        Self::new()
    }
}

/// Take group and other access off everything under `root`, and `root` itself.
/// Owner bits are kept, so a script that was executable stays so. Links are
/// not followed. Returns how many entries were changed.
pub fn tighten_tree(root: &Path) -> u32 {
    let mut changed = 0;
    visit(root, &mut changed);
    changed
}

fn visit(path: &Path, changed: &mut u32) {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(_) => return,
    };
    if info.file_type().is_symlink() {
        return;
    }
    let mode = mode_bits(&info);
    if mode & 0o077 != 0 {
        let next = mode & 0o7700;
        if set_mode(path, next).is_ok() {
            *changed += 1;
        }
    }
    if !info.is_dir() {
        return;
    }
    let entries = match fs::read_dir(path) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        visit(&entry.path(), changed);
    }
}

/// Mode bits of `path`, without the file-type bits.
#[cfg(test)]
pub fn mode_of(path: &Path) -> io::Result<u32> {
    Ok(mode_bits(&fs::metadata(path)?) & 0o777)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::perms::symlink;
    use std::path::PathBuf;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-atomic-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn shorter_write_replaces_the_longer_one() {
        let root = temp_root("replace");
        let path = root.join("file.json");
        write_file_atomic(&path, &format!("{{\"a\":\"{}\"}}", "x".repeat(500))).unwrap();
        write_file_atomic(&path, "{\"b\":1}").unwrap();
        let after = fs::read_to_string(&path).unwrap();
        assert_eq!(after, "{\"b\":1}");
        let names: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("file.json")]);
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_is_private() {
        let root = temp_root("mode");
        let path = root.join("fresh").join("settings.json");
        write_file_atomic(&path, "{}").unwrap();
        assert_eq!(mode_of(&path).unwrap(), 0o600);
        assert_eq!(mode_of(path.parent().unwrap()).unwrap(), 0o700);

        let old = root.join("old.json");
        fs::write(&old, "old").unwrap();
        set_mode(&old, 0o644).unwrap();
        write_file_atomic(&old, "new").unwrap();
        assert_eq!(mode_of(&old).unwrap(), 0o600);
        assert_eq!(fs::read_to_string(&old).unwrap(), "new");
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn tighten_removes_group_and_other_and_does_not_follow_links() {
        let root = temp_root("tighten");
        let data = root.join("userData");
        fs::create_dir_all(data.join("coding").join("ws")).unwrap();
        set_mode(&data, 0o755).unwrap();
        set_mode(data.join("coding"), 0o755).unwrap();
        let settings = data.join("settings.json");
        fs::write(&settings, "{\"localApi\":{\"apiKey\":\"k\"}}").unwrap();
        set_mode(&settings, 0o644).unwrap();
        let script = data.join("coding").join("ws").join("run.sh");
        fs::write(&script, "#!/bin/sh\n").unwrap();
        set_mode(&script, 0o755).unwrap();
        let outside = root.join("outside.txt");
        fs::write(&outside, "not ours").unwrap();
        set_mode(&outside, 0o644).unwrap();
        symlink(&outside, data.join("coding").join("link")).unwrap();

        let changed = tighten_tree(&data);
        assert_eq!(mode_of(&data).unwrap(), 0o700);
        assert_eq!(mode_of(&data.join("coding")).unwrap(), 0o700);
        assert_eq!(mode_of(&settings).unwrap(), 0o600);
        assert_eq!(mode_of(&script).unwrap(), 0o700);
        assert_eq!(mode_of(&outside).unwrap(), 0o644);
        assert!(fs::symlink_metadata(data.join("coding").join("link"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(changed >= 5);
        assert_eq!(tighten_tree(&data), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn write_queue_runs_one_task_at_a_time() {
        let queue = WriteQueue::new();
        let order = Mutex::new(Vec::new());
        thread::scope(|scope| {
            for i in 0..8 {
                let queue = &queue;
                let order = &order;
                scope.spawn(move || {
                    queue.run(|| {
                        order.lock().unwrap().push(i);
                    });
                });
            }
        });
        let seen = order.lock().unwrap().clone();
        assert_eq!(seen.len(), 8);
        let mut sorted = seen.clone();
        sorted.sort();
        assert_eq!(sorted, (0..8).collect::<Vec<_>>());
    }
}
