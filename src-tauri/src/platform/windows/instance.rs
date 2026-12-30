//! One window at a time: a named pipe, named after the data folder.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

use crate::instance::hash_of;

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
