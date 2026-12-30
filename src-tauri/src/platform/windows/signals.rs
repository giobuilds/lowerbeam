//! Being told to end from outside, on Windows: Ctrl+C or a closed window of
//! the console the app was started from, a logout, a shutdown.
//!
//! A release build has no console, so there this only matters for one started
//! from a terminal in development. llama-server ends with the app either way:
//! see `process.rs`.

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use windows::core::BOOL;
use windows::Win32::System::Console::SetConsoleCtrlHandler;

/// How long quitting may take before the app is ended. Windows itself waits
/// only about five seconds when the console closes.
const LIMIT: Duration = Duration::from_secs(20);

type Quit = Box<dyn FnOnce() + Send>;
static QUIT: Mutex<Option<Quit>> = Mutex::new(None);

/// Windows calls this on a thread of its own, so it may do ordinary work. The
/// app ends when it returns, for all but Ctrl+C, so it waits for the quitting.
unsafe extern "system" fn on_event(_: u32) -> BOOL {
    let quit = QUIT.lock().unwrap_or_else(|e| e.into_inner()).take();
    // A second event while the first is being dealt with is ignored.
    if let Some(quit) = quit {
        quit();
        thread::sleep(LIMIT);
        std::process::exit(1);
    }
    true.into()
}

/// Call `quit` when the first of these arrives.
pub fn quit_on_signal(quit: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    *QUIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(quit));
    // SAFETY: `on_event` has the signature this takes and is never unloaded.
    unsafe { SetConsoleCtrlHandler(Some(on_event), true) }?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};

    /// An app that is told twice to end. Run in a process of its own by the
    /// test below, because the events go to every program on a console.
    #[test]
    #[ignore = "started by what_ends_a_console_quits_the_app_once"]
    fn told_twice() {
        quit_on_signal(|| {
            println!("quitting");
            // SAFETY: takes no pointers. 0 is every program on this console, which is this one.
            unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, 0) }.unwrap();
            thread::sleep(Duration::from_millis(300));
            std::process::exit(7);
        })
        .unwrap();
        // SAFETY: as above.
        unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, 0) }.unwrap();
        thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn what_ends_a_console_quits_the_app_once() {
        // With no window it gets a console of its own, which nobody else is on.
        let out = crate::process::quiet(&mut crate::process::command(std::env::current_exe().unwrap()))
            .args(["--exact", "platform::windows::signals::tests::told_twice", "--ignored", "--nocapture"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!((out.status.code(), said.matches("quitting").count()), (Some(7), 1), "{said}");
    }
}
