//! One Lowerbeam window.
//!
//! A second launch focuses the window that is already open and exits. The
//! lock is a Unix socket in the data folder, so it does not depend on a
//! session bus and it follows `LOWERBEAM_DATA_DIR` the same way the settings
//! file does. On Windows it is a named pipe, named after that folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, Manager};

use crate::platform::instance::{answer, forget, signal_existing, socket_path, try_bind, Listener};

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
        forget(&self.path);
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
                forget(&path);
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
        forget(&path);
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

fn spawn_listener(listener: Listener) {
    thread::spawn(move || loop {
        answer(&listener, &focus_window);
    });
}

/// The same short name for the same folder, every time.
pub fn hash_of(data_dir: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data_dir.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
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
        std::fs::create_dir_all(&dir).unwrap();
        let path = socket_path(&dir);
        assert!(!signal_existing(&path), "there is no first yet");
        let listener = try_bind(&path).unwrap();
        // More than once, as every later launch asks.
        for _ in 0..3 {
            assert!(try_bind(&path).is_err(), "only one can hold it");
            let client = thread::spawn({
                let path = path.clone();
                move || signal_existing(&path)
            });
            let focused = AtomicBool::new(false);
            answer(&listener, &|| focused.store(true, Ordering::SeqCst));
            assert!(client.join().unwrap());
            assert!(focused.into_inner());
        }
        drop(listener);
        forget(&path);
        assert!(!signal_existing(&path), "the first is gone");
        assert!(try_bind(&path).is_ok(), "and its place is free");
        forget(&path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// After "Delete all app data" the app starts itself again, and the new one
    /// is there before the old one has ended. It must not take that for a window
    /// that is open, and leave.
    #[test]
    fn a_name_given_back_is_free_while_the_one_that_had_it_still_runs() {
        let dir = std::env::temp_dir().join(format!("lb-given-back-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = socket_path(&dir);
        spawn_listener(try_bind(&path).unwrap());
        forget(&path);
        assert!(!signal_existing(&path), "it still answers");
        let next = try_bind(&path).expect("it still has the name");
        drop(next);
        forget(&path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn command_line_second_launch_exits_nonzero() {
        assert_eq!(secondary_exit_code(&["lowerbeam".into(), "serve".into()]), 1);
        assert_eq!(secondary_exit_code(&["lowerbeam".into()]), 0);
    }
}
