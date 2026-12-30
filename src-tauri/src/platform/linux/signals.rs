//! Being told to end from outside: `kill`, Ctrl+C, a closed terminal, a logout.
//!
//! Left alone, these end the process on the spot, and llama-server goes on
//! holding its VRAM with no window to stop it from. Here they ask the app to
//! quit instead, so it cleans up the way File > Quit does.

use std::sync::atomic::{AtomicI32, Ordering};
use std::thread;
use std::time::Duration;

/// How long quitting may take before the signal does what it always did, so
/// `kill` still ends an app that is frozen. Longer than the supervisor waits
/// for llama-server.
const LIMIT: Duration = Duration::from_secs(20);

/// Where the handler writes. A signal handler may do almost nothing, but it
/// may write to a pipe, and a thread can wait on the other end.
static PIPE: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_signal(signal: libc::c_int) {
    let byte = signal as u8;
    // SAFETY: write is async-signal-safe, and errno is put back for the code
    // that was interrupted.
    unsafe {
        let errno = *libc::__errno_location();
        libc::write(PIPE.load(Ordering::SeqCst), (&raw const byte).cast(), 1);
        *libc::__errno_location() = errno;
    }
}

/// Call `quit` when the first of these signals arrives. Later ones are
/// ignored: a logout can send SIGTERM and SIGHUP together, and the second must
/// not cut the cleaning up short.
pub fn quit_on_signal(quit: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    listen(&[libc::SIGTERM, libc::SIGINT, libc::SIGHUP], LIMIT, quit)
}

fn listen(signals: &[libc::c_int], limit: Duration, quit: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    let mut ends = [0; 2];
    // SAFETY: `ends` has room for the two descriptors. Close-on-exec keeps
    // them out of llama-server and the other children.
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let [read_end, write_end] = ends;
    PIPE.store(write_end, Ordering::SeqCst);

    thread::Builder::new().name("signals".into()).spawn(move || {
        let mut byte = 0u8;
        // SAFETY: reads one byte into `byte`. Nothing closes the pipe.
        while unsafe { libc::read(read_end, (&raw mut byte).cast(), 1) } != 1 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return;
            }
        }
        quit();
        thread::sleep(limit);
        let signal = libc::c_int::from(byte);
        // SAFETY: back to the default action, which ends the process.
        unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::kill(libc::getpid(), signal);
        }
    })?;

    for &signal in signals {
        // SAFETY: the handler above is async-signal-safe. A handler, unlike an
        // ignored or blocked signal, is not passed on to a child.
        unsafe {
            let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            // Ignored on purpose by whoever started the app, as `nohup` does.
            if libc::signal(signal, handler) == libc::SIG_IGN {
                libc::signal(signal, libc::SIG_IGN);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// One test, because the handler and its pipe belong to the whole process.
    #[test]
    fn the_first_signal_quits_and_an_ignored_one_stays_ignored() {
        let (told, quits) = mpsc::channel();
        // SAFETY: nothing else in the tests uses these two signals.
        unsafe { libc::signal(libc::SIGUSR2, libc::SIG_IGN) };
        listen(&[libc::SIGUSR1, libc::SIGUSR2], Duration::from_secs(3600), move || told.send(()).unwrap()).unwrap();

        unsafe { libc::raise(libc::SIGUSR2) };
        assert!(quits.recv_timeout(Duration::from_millis(200)).is_err(), "an ignored signal quit the app");

        unsafe { libc::raise(libc::SIGUSR1) };
        assert!(quits.recv_timeout(Duration::from_secs(5)).is_ok(), "the signal was not passed on");
        unsafe { libc::raise(libc::SIGUSR1) };
        assert!(quits.recv_timeout(Duration::from_millis(200)).is_err(), "it quit twice");
    }

    /// An app that never gets round to quitting. Run in a process of its own by
    /// the test below, because it ends that process.
    #[test]
    #[ignore = "started by a_frozen_app_still_ends"]
    fn frozen() {
        listen(&[libc::SIGTERM], Duration::from_millis(300), || {}).unwrap();
        println!("listening");
        thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn a_frozen_app_still_ends() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::process::ExitStatusExt;
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "platform::linux::signals::tests::frozen", "--ignored", "--nocapture"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap().contains("listening")));
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGTERM));
    }
}
