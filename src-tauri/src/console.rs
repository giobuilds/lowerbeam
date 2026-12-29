//! Command-line output on Windows.
//!
//! The released program is a window program, so Windows gives it no console and
//! `lowerbeam --help` or `lowerbeam run` would print to nowhere. A command
//! writes to the terminal it was typed in instead. What was sent to a file or
//! another program already goes there and is left alone. The terminal does not
//! wait for a window program, so its next prompt can come before the output.

use std::os::windows::io::IntoRawHandle;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Console::{AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};

pub fn use_the_terminal() {
    let missing: Vec<_> = [(STD_INPUT_HANDLE, "CONIN$"), (STD_OUTPUT_HANDLE, "CONOUT$"), (STD_ERROR_HANDLE, "CONOUT$")]
        .into_iter()
        // SAFETY: only asks for a handle, which stays the process's own.
        .filter(|(which, _)| !unsafe { GetStdHandle(*which) }.is_ok_and(|handle| !handle.is_invalid() && !handle.0.is_null()))
        .collect();
    // Refused when there is a console already, or no terminal at all.
    // SAFETY: takes nothing but the number that means the parent.
    if missing.is_empty() || unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
        return;
    }
    for (which, name) in missing {
        if let Ok(console) = std::fs::OpenOptions::new().read(true).write(true).open(name) {
            // SAFETY: the handle is given up here, so it stays open for good.
            let _ = unsafe { SetStdHandle(which, HANDLE(console.into_raw_handle())) };
        }
    }
}
