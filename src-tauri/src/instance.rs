//! One Lowerbeam window.
//!
//! A second launch focuses the window that is already open and exits. The
//! lock is a Unix socket in the data folder, so it does not depend on a
//! session bus and it follows `LOWERBEAM_DATA_DIR` the same way the settings
//! file does.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();
static SOCKET: Mutex<Option<PathBuf>> = Mutex::new(None);
/// A `serve` or `run` holds the lock with no window to bring forward.
static HEADLESS: AtomicBool = AtomicBool::new(false);

/// Call before `acquire` when this process will never open a window. A second
/// launch is then answered at once instead of after waiting for a window.
pub fn set_headless() {
    HEADLESS.store(true, Ordering::SeqCst);
}

pub enum Acquire {
    Primary(InstanceLock),
    Secondary { code: i32 },
}

pub struct InstanceLock {
    path: PathBuf,
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn bind_app(app: AppHandle) {
    let _ = APP.set(app);
}

/// Become the only instance, or ask the one already running to come forward.
pub fn acquire(data_dir: &Path, args: &[String]) -> Acquire {
    let path = socket_path(data_dir);
    match try_bind(&path) {
        Ok(listener) => {
            *SOCKET.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
            spawn_listener(listener);
            Acquire::Primary(InstanceLock { path })
        }
        Err(_) => {
            if signal_existing(&path) {
                Acquire::Secondary {
                    code: secondary_exit_code(args),
                }
            } else {
                // The socket was left behind by a crash. Take it over.
                let _ = fs::remove_file(&path);
                match try_bind(&path) {
                    Ok(listener) => {
                        *SOCKET.lock().unwrap_or_else(|e| e.into_inner()) = Some(path.clone());
                        spawn_listener(listener);
                        Acquire::Primary(InstanceLock { path })
                    }
                    Err(_) if signal_existing(&path) => Acquire::Secondary {
                        code: secondary_exit_code(args),
                    },
                    Err(err) => {
                        eprintln!("could not take the single-instance lock: {err}");
                        Acquire::Secondary { code: 1 }
                    }
                }
            }
        }
    }
}

/// Remove the socket on the way out so the next launch does not see a stale one.
pub fn release() {
    if let Some(path) = SOCKET.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = fs::remove_file(path);
    }
}

fn secondary_exit_code(args: &[String]) -> i32 {
    if args.iter().any(|arg| arg == "run" || arg == "serve") {
        eprintln!(
            "Lowerbeam is already open. Quit it before using the command line, so this does not start a second server."
        );
        1
    } else {
        0
    }
}

fn socket_path(data_dir: &Path) -> PathBuf {
    let candidate = data_dir.join(".instance.sock");
    if candidate.as_os_str().len() < 100 {
        return candidate;
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data_dir.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    PathBuf::from(format!("/tmp/lowerbeam-{hash:x}.sock"))
}

fn try_bind(path: &Path) -> std::io::Result<UnixListener> {
    let listener = UnixListener::bind(path)?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(listener)
}

fn signal_existing(path: &Path) -> bool {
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

fn spawn_listener(listener: UnixListener) {
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 16];
            let _ = stream.read(&mut buf);
            focus_window();
            let _ = stream.write_all(b"ok\n");
        }
    });
}

fn focus_window() {
    if HEADLESS.load(Ordering::SeqCst) {
        return;
    }
    // The second launch can arrive before the window exists. Wait briefly.
    for _ in 0..50 {
        if let Some(app) = APP.get() {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
                return;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn a_second_claim_signals_the_first() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-instance-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let path = socket_path(&dir);
        let listener = try_bind(&path).unwrap();
        let client = thread::spawn({
            let path = path.clone();
            move || signal_existing(&path)
        });
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 16];
        let n = stream.read(&mut buf).unwrap();
        assert!(std::str::from_utf8(&buf[..n]).unwrap().starts_with("focus"));
        stream.write_all(b"ok\n").unwrap();
        assert!(client.join().unwrap());
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_line_second_launch_exits_nonzero() {
        assert_eq!(secondary_exit_code(&["lowerbeam".into(), "serve".into()]), 1);
        assert_eq!(secondary_exit_code(&["lowerbeam".into()]), 0);
    }
}
