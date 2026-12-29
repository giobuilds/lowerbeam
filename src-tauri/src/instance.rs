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

use platform::{answer, forget, signal_existing, socket_path, try_bind, Listener};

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
fn hash_of(data_dir: &str) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data_dir.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::fs;
    use std::io::{Read, Write};
    use std::os::unix::net::{UnixListener, UnixStream};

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
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use std::time::Instant;
    use windows::core::HSTRING;
    use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    /// How long a second launch waits for the first to take its message.
    const PATIENCE: Duration = Duration::from_secs(2);

    /// Our end of the pipe. Windows takes the name back when this closes, in a
    /// crash as well, so there is never a stale one.
    pub struct Listener(File);

    pub fn socket_path(data_dir: &Path) -> PathBuf {
        // The same folder can be spelled in more than one case.
        PathBuf::from(format!(r"\\.\pipe\lowerbeam-{:x}", hash_of(&data_dir.to_string_lossy().to_lowercase())))
    }

    pub fn try_bind(path: &Path) -> std::io::Result<Listener> {
        // Only the first to make the name gets it. By default other accounts
        // cannot write to a pipe, and other computers are refused outright.
        // SAFETY: a new handle that nothing else owns, checked before use.
        unsafe {
            let pipe = CreateNamedPipeW(
                &HSTRING::from(path),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64,
                64,
                0,
                None,
            );
            if pipe.is_invalid() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Listener(File::from_raw_handle(pipe.0)))
        }
    }

    pub fn forget(_: &Path) {}

    pub fn signal_existing(path: &Path) -> bool {
        let until = Instant::now() + PATIENCE;
        let mut stream = loop {
            match OpenOptions::new().read(true).write(true).open(path) {
                Ok(stream) => break stream,
                // Talking to another launch just now.
                Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) => {
                    if Instant::now() >= until {
                        return true;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
                Err(_) => return false,
            }
        };
        // Windows lets a program come forward only if the one in front, which
        // is this one just after it was started, says that it may.
        // SAFETY: takes no pointers.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        if stream.write_all(b"focus\n").is_err() {
            return false;
        }
        // A read from a pipe has no time limit of its own.
        let (tell, told) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let _ = stream.read(&mut [0u8; 8]);
            let _ = tell.send(());
        });
        let _ = told.recv_timeout(PATIENCE);
        true
    }

    /// Wait for another launch, do what it asks, and tell it so.
    pub fn answer(listener: &Listener, focus: &dyn Fn()) {
        let pipe = HANDLE(listener.0.as_raw_handle());
        // SAFETY: the handle is open for as long as `listener` is.
        if let Err(err) = unsafe { ConnectNamedPipe(pipe, None) } {
            // It can have connected before we came to wait for it.
            if err.code() != ERROR_PIPE_CONNECTED.to_hresult() {
                let _ = unsafe { DisconnectNamedPipe(pipe) };
                thread::sleep(Duration::from_millis(50));
                return;
            }
        }
        let mut stream = &listener.0;
        let _ = stream.read(&mut [0u8; 16]);
        focus();
        if stream.write_all(b"ok\n").is_ok() {
            // Disconnecting throws away what has not been read yet.
            let _ = listener.0.sync_all();
        }
        let _ = unsafe { DisconnectNamedPipe(pipe) };
    }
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

    #[test]
    fn command_line_second_launch_exits_nonzero() {
        assert_eq!(secondary_exit_code(&["lowerbeam".into(), "serve".into()]), 1);
        assert_eq!(secondary_exit_code(&["lowerbeam".into()]), 0);
    }
}
