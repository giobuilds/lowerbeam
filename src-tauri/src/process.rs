//! Starting a program so that it can be ended with everything it started.
//!
//! On Unix the program leads its own process group, and a signal to the group
//! reaches the whole tree. On Windows it is put in a job object, which ends
//! every process in it at once. Windows has no polite request that reaches a
//! program without a window or a shared console, so there SIGTERM ends the
//! tree too. Windows also ends a job when the app does, even in a crash, so
//! no llama-server is left holding VRAM.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::process::{Child, Command};
use std::sync::{Mutex, MutexGuard};

pub use platform::{exit_signal, find_program, has_ended, is_alive, kill_group, quiet, spawn_group, SIGKILL, SIGTERM};

use crate::platform::process as platform;

/// Start describing a program that is not part of the app. All of them begin
/// here, so none is handed what only the app's own package needs.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    for (name, value) in outside_env() {
        match value {
            Some(value) => cmd.env(name, value),
            None => cmd.env_remove(name),
        };
    }
    cmd
}

/// What to change in the app's environment for a program outside it: a new
/// value, or None to take the variable away.
pub fn outside_env() -> Vec<(OsString, Option<OsString>)> {
    platform::without_package(std::env::vars_os().collect())
}

/// Programs that only the code waiting for them would stop: a benchmark, a
/// health check, a measurement. Quitting cuts that code short, so they are
/// listed here and ended with the app.
pub struct Helpers(Mutex<Listed>);

struct Listed {
    quitting: bool,
    pids: BTreeSet<u32>,
}

/// Keeps a program on the list until it is dropped.
pub struct Listing<'a> {
    helpers: &'a Helpers,
    pid: u32,
}

pub static HELPERS: Helpers = Helpers::new();

impl Helpers {
    const fn new() -> Self {
        Self(Mutex::new(Listed { quitting: false, pids: BTreeSet::new() }))
    }

    fn listed(&self) -> MutexGuard<'_, Listed> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// List a program just started. One that comes after the quit is ended at once.
    pub fn list(&self, child: &Child) -> Listing<'_> {
        let mut listed = self.listed();
        listed.pids.insert(child.id());
        if listed.quitting {
            kill_group(child.id(), SIGKILL);
        }
        Listing { helpers: self, pid: child.id() }
    }

    /// The app is quitting: end what is listed, and what is still to come.
    pub fn end(&self) {
        let mut listed = self.listed();
        listed.quitting = true;
        for pid in &listed.pids {
            kill_group(*pid, SIGKILL);
        }
    }
}

impl Drop for Listing<'_> {
    fn drop(&mut self) {
        self.helpers.listed().pids.remove(&self.pid);
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    fn within(limit: Duration, done: impl Fn() -> bool) -> bool {
        let until = Instant::now() + limit;
        while !done() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        done()
    }

    #[test]
    fn what_a_benchmark_or_a_check_started_ends_with_the_app() {
        let helpers = Helpers::new();
        let wait = || spawn_group(&mut crate::platform::testing::waits()).unwrap();
        let ends = |child: &Child| within(Duration::from_secs(5), || has_ended(child));
        let (mut first, mut finished) = (wait(), wait());
        let _listing = helpers.list(&first);
        drop(helpers.list(&finished));
        helpers.end();
        assert!(ends(&first));
        assert!(is_alive(finished.id()), "it had left the list");
        let mut late = wait();
        let _late = helpers.list(&late);
        assert!(ends(&late), "started after the quit");
        kill_group(finished.id(), SIGKILL);
        for child in [&mut first, &mut finished, &mut late] {
            child.wait().unwrap();
        }
    }

    /// A program that starts another, says its process id, and waits for it.
    fn parent_of_one() -> Command {
        #[cfg(unix)]
        let (program, args) = ("sh", ["-c", "sleep 60 & echo $!; wait"]);
        #[cfg(windows)]
        let (program, args) = (
            "powershell",
            ["-NoProfile", "-Command", "$p = Start-Process ping -ArgumentList '-n','60','127.0.0.1' -NoNewWindow -PassThru -RedirectStandardOutput NUL; $p.Id; $p.WaitForExit()"],
        );
        let mut cmd = Command::new(program);
        cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        cmd
    }

    #[test]
    fn ending_a_group_ends_what_it_started() {
        let mut child = spawn_group(&mut parent_of_one()).unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut line).unwrap();
        let grandchild: u32 = line.trim().parse().unwrap_or_else(|_| panic!("not a process id: {line:?}"));
        assert!(is_alive(child.id()) && is_alive(grandchild) && !has_ended(&child));

        kill_group(child.id(), SIGKILL);
        assert!(within(Duration::from_secs(5), || has_ended(&child)));
        child.wait().unwrap();
        assert!(within(Duration::from_secs(5), || !is_alive(grandchild)), "the program it started was left running");
    }

    #[test]
    fn a_program_that_ended_by_itself_is_not_alive() {
        let mut child = spawn_group(Command::new(if cfg!(windows) { "whoami" } else { "true" }).stdout(Stdio::null())).unwrap();
        assert!(within(Duration::from_secs(5), || has_ended(&child)));
        assert!(child.wait().unwrap().success());
        assert!(!is_alive(child.id()));
        assert!(!is_alive(0));
        assert!(is_alive(std::process::id()));
    }
}
