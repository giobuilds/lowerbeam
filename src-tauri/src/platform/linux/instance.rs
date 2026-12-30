//! One window at a time: a socket in the data folder.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::instance::hash_of;

pub type Listener = UnixListener;

pub fn socket_path(data_dir: &Path) -> PathBuf {
    let candidate = data_dir.join(".instance.sock");
    if candidate.as_os_str().len() < 100 {
        return candidate;
    }
    PathBuf::from(format!("/tmp/lowerbeam-{:x}.sock", hash_of(&data_dir.to_string_lossy())))
}

pub fn try_bind(path: &Path) -> std::io::Result<Listener> {
    let listener = UnixListener::bind(path)?;
    let _ = crate::perms::set_mode(path, 0o600);
    Ok(listener)
}

/// Take the socket away, so the next launch does not see a stale one.
pub fn forget(path: &Path) {
    let _ = fs::remove_file(path);
}

pub fn signal_existing(path: &Path) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if stream.write_all(b"focus\n").is_err() {
        return false;
    }
    let mut buf = [0u8; 8];
    let _ = stream.read(&mut buf);
    true
}

/// Wait for another launch, do what it asks, and tell it so.
pub fn answer(listener: &Listener, focus: &dyn Fn()) {
    let Ok((mut stream, _)) = listener.accept() else { return };
    let mut buf = [0u8; 16];
    let _ = stream.read(&mut buf);
    focus();
    let _ = stream.write_all(b"ok\n");
}
