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
use std::io;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus};
use std::sync::{Mutex, MutexGuard};

pub use platform::{exit_signal, find_program, has_ended, is_alive, kill_group, quiet, spawn_group, SIGKILL, SIGTERM};
#[cfg(windows)]
pub use platform::hold_in_job;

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

#[cfg(unix)]
mod platform {
    use super::*;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;
    use std::os::unix::process::{CommandExt, ExitStatusExt};

    pub use libc::{SIGKILL, SIGTERM};

    /// Nothing to hide: a program run here never opens a window for its output.
    pub fn quiet(cmd: &mut Command) -> &mut Command {
        cmd
    }

    /// An AppImage starts the app with variables that lead into the image:
    /// where to find libraries, Python, GTK's parts. A program of the system
    /// that follows them loads the wrong files or does not start, so the parts
    /// of each value that are inside the image go, and the rest stays.
    pub fn without_package(vars: Vec<(OsString, OsString)>) -> Vec<(OsString, Option<OsString>)> {
        let image = vars.iter().find(|(name, _)| name == "APPDIR").map(|(_, dir)| PathBuf::from(dir));
        let Some(image) = image.filter(|dir| dir.is_absolute() && dir.parent().is_some()) else { return Vec::new() };
        let inside = |part: &[u8]| Path::new(OsStr::from_bytes(part)).starts_with(&image);
        vars.into_iter()
            .filter(|(_, value)| value.as_bytes().split(|b| *b == b':').any(inside))
            .map(|(name, value)| {
                // An empty part means the current folder to some programs, and
                // the image's start script leaves one at the end.
                let kept: Vec<&[u8]> = value.as_bytes().split(|b| *b == b':').filter(|part| !part.is_empty() && !inside(part)).collect();
                (name, (!kept.is_empty()).then(|| OsString::from_vec(kept.join(&b':'))))
            })
            .collect()
    }

    /// The system finds a program by its name.
    pub fn find_program(name: &str, _path: Option<&str>) -> PathBuf {
        PathBuf::from(name)
    }

    /// Start `cmd` as the leader of its own group.
    pub fn spawn_group(cmd: &mut Command) -> io::Result<Child> {
        cmd.process_group(0).spawn()
    }

    pub fn is_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        let rc = unsafe { libc::kill(pid as i32, 0) };
        if rc == 0 {
            return true;
        }
        io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }

    pub fn kill_group(pid: u32, signal: i32) {
        let group = unsafe { libc::kill(-(pid as i32), signal) };
        if group != 0 {
            unsafe {
                libc::kill(pid as i32, signal);
            }
        }
    }

    /// Whether `child` has ended. Looked at without collecting it, so its
    /// number stays its own until the group has been told to end.
    pub fn has_ended(child: &Child) -> bool {
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            libc::waitid(libc::P_PID, child.id(), &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 && info.si_pid() != 0
        }
    }

    /// The signal that ended a program, when one did.
    pub fn exit_signal(status: &ExitStatus) -> Option<i32> {
        status.signal()
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::sync::{LazyLock, Mutex, MutexGuard};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE, WAIT_TIMEOUT};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, PROCESS_ACCESS_RIGHTS, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    };

    pub const SIGTERM: i32 = 15;
    pub const SIGKILL: i32 = 9;

    /// The job of each program started here, by its process id. Closing a
    /// job's handle ends what is in it, so they are held until then.
    static JOBS: LazyLock<Mutex<HashMap<u32, OwnedHandle>>> = LazyLock::new(Default::default);

    fn jobs() -> MutexGuard<'static, HashMap<u32, OwnedHandle>> {
        JOBS.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn raw(handle: &impl AsRawHandle) -> HANDLE {
        HANDLE(handle.as_raw_handle())
    }

    /// No package on Windows changes the environment.
    pub fn without_package(_: Vec<(OsString, OsString)>) -> Vec<(OsString, Option<OsString>)> {
        Vec::new()
    }

    /// Keep a console program from flashing a window up over the app.
    pub fn quiet(cmd: &mut Command) -> &mut Command {
        cmd.creation_flags(CREATE_NO_WINDOW.0)
    }

    /// The file a name on `path` stands for. Windows itself only looks for
    /// `npx.exe`, and `npx`, `uvx` and most of their kind are `.cmd` files that
    /// a terminal finds. A name that is not found is handed back as it is.
    pub fn find_program(name: &str, path: Option<&str>) -> PathBuf {
        let given = Path::new(name);
        let found = |base: PathBuf| {
            if given.extension().is_some() && base.is_file() {
                return Some(base);
            }
            ["exe", "com", "cmd", "bat"].iter().map(|end| PathBuf::from(format!("{}.{end}", base.display()))).find(|file| file.is_file())
        };
        if given.components().count() != 1 {
            return found(given.to_path_buf()).unwrap_or_else(|| given.to_path_buf());
        }
        // A folder that is not named in full would be one inside wherever the app happens to run.
        let dirs = std::env::split_paths(path.unwrap_or_default()).filter(|dir| dir.is_absolute());
        dirs.map(|dir| dir.join(name)).find_map(found).unwrap_or_else(|| given.to_path_buf())
    }

    /// Start `cmd` in a job of its own, with no console window.
    pub fn spawn_group(cmd: &mut Command) -> io::Result<Child> {
        let job = new_job()?;
        let child = quiet(cmd).spawn()?;
        // Refused for a program that has already ended, which needs no job.
        let _ = hold(job, &child, child.id());
        Ok(child)
    }

    /// Put a program in a job of its own, for `kill_group` to find by its process id.
    pub fn hold_in_job(process: &OwnedHandle, pid: u32) -> io::Result<()> {
        hold(new_job()?, process, pid)
    }

    fn hold(job: OwnedHandle, process: &impl AsRawHandle, pid: u32) -> io::Result<()> {
        let mut held = jobs();
        // A job whose programs have all ended has nothing left to hold.
        held.retain(|_, job| has_programs(job));
        // SAFETY: both handles are open for the length of the call.
        unsafe { AssignProcessToJobObject(raw(&job), raw(process)) }?;
        held.insert(pid, job);
        Ok(())
    }

    fn new_job() -> io::Result<OwnedHandle> {
        // SAFETY: a new handle that nothing else owns.
        let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null())?.0) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is the structure this class of information takes.
        unsafe {
            SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, (&raw const limits).cast::<c_void>(), size_of_val(&limits) as u32)?;
        }
        Ok(job)
    }

    fn has_programs(job: &OwnedHandle) -> bool {
        let mut counts = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: `counts` is the structure this class of information fills.
        let asked = unsafe {
            QueryInformationJobObject(
                Some(raw(job)),
                JobObjectBasicAccountingInformation,
                (&raw mut counts).cast::<c_void>(),
                size_of_val(&counts) as u32,
                None,
            )
        };
        asked.is_err() || counts.ActiveProcesses > 0
    }

    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> windows::core::Result<OwnedHandle> {
        // SAFETY: a new handle that nothing else owns.
        unsafe { OpenProcess(access, false, pid).map(|handle| OwnedHandle::from_raw_handle(handle.0)) }
    }

    pub fn is_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        match open(pid, PROCESS_SYNCHRONIZE) {
            // An ended process can still be opened while someone holds it.
            // SAFETY: the handle is open for the length of the call.
            Ok(process) => unsafe { WaitForSingleObject(raw(&process), 0) == WAIT_TIMEOUT },
            // There, and not ours to look at.
            Err(err) => err.code() == E_ACCESSDENIED,
        }
    }

    pub fn kill_group(pid: u32, _signal: i32) {
        if pid == 0 {
            return;
        }
        let job = jobs().remove(&pid);
        // SAFETY: the handles are open for the length of the calls.
        let ended = job.is_some_and(|job| unsafe { TerminateJobObject(raw(&job), 1) }.is_ok());
        if !ended {
            if let Ok(process) = open(pid, PROCESS_TERMINATE) {
                let _ = unsafe { TerminateProcess(raw(&process), 1) };
            }
        }
    }

    /// Whether `child` has ended. Its number stays its own while `child` is held.
    pub fn has_ended(child: &Child) -> bool {
        !is_alive(child.id())
    }

    pub fn exit_signal(_: &ExitStatus) -> Option<i32> {
        None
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

    #[cfg(unix)]
    #[test]
    fn a_program_outside_the_app_does_not_get_the_appimages_paths() {
        let image = "/tmp/.mount_LowerbXYZ";
        let vars = |list: &[(&str, &str)]| list.iter().map(|(n, v)| (OsString::from(n), OsString::from(v))).collect::<Vec<_>>();
        let changed = platform::without_package(vars(&[
            ("APPDIR", image),
            ("PATH", &format!("{image}/usr/bin/:{image}/bin/:/usr/local/bin:/usr/bin")),
            ("LD_LIBRARY_PATH", &format!("{image}/usr/lib/:{image}/lib64/:")),
            ("PYTHONHOME", &format!("{image}/usr/")),
            ("XDG_DATA_DIRS", &format!("{image}/usr/share:/usr/share:")),
            ("HOME", "/home/ada"),
            ("BESIDE", "/tmp/.mount_LowerbXYZ2/lib"),
        ]));
        let expected: Vec<(OsString, Option<OsString>)> =
            [("APPDIR", None), ("PATH", Some("/usr/local/bin:/usr/bin")), ("LD_LIBRARY_PATH", None), ("PYTHONHOME", None), ("XDG_DATA_DIRS", Some("/usr/share"))]
                .map(|(n, v)| (n.into(), v.map(Into::into)))
                .into();
        assert_eq!(changed, expected);
        assert!(platform::without_package(vars(&[("LD_LIBRARY_PATH", "/opt/rocm/lib:")])).is_empty(), "not an AppImage: nothing changes");
        assert!(platform::without_package(vars(&[("APPDIR", "/"), ("PATH", "/usr/bin")])).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn what_a_benchmark_or_a_check_started_ends_with_the_app() {
        let helpers = Helpers::new();
        let sleep = || spawn_group(command("sleep").arg("30")).unwrap();
        let (mut first, mut finished) = (sleep(), sleep());
        let _listing = helpers.list(&first);
        drop(helpers.list(&finished));
        helpers.end();
        assert_eq!(exit_signal(&first.wait().unwrap()), Some(SIGKILL));
        assert!(is_alive(finished.id()), "it had left the list");
        let mut late = sleep();
        let _late = helpers.list(&late);
        assert_eq!(exit_signal(&late.wait().unwrap()), Some(SIGKILL), "started after the quit");
        kill_group(finished.id(), SIGKILL);
        let _ = finished.wait();
    }

    #[cfg(windows)]
    #[test]
    fn a_name_finds_the_script_a_terminal_would_run() {
        let dir = std::env::temp_dir().join(format!("lb-find-{}", crate::conversations::uuid_v4()));
        let (one, two) = (dir.join("one"), dir.join("two dir"));
        for dir in [&one, &two] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for file in [one.join("tool"), one.join("tool.cmd"), two.join("tool.exe"), two.join("other.bat")] {
            std::fs::write(file, "@echo said %1\r\n").unwrap();
        }
        let path = format!("{};relative;{}", one.display(), two.display());
        let find = |name: &str| find_program(name, Some(&path));
        assert_eq!(find("tool"), one.join("tool.cmd"), "the first folder wins, and the shell script beside it does not");
        assert_eq!(find("tool.exe"), two.join("tool.exe"));
        assert_eq!(find("other"), two.join("other.bat"));
        assert_eq!(find("nothing"), PathBuf::from("nothing"));
        assert_eq!(find(two.join("other").to_str().unwrap()), two.join("other.bat"));
        let out = spawn_group(Command::new(find("other")).arg("a & whoami").stdout(Stdio::piped())).unwrap().wait_with_output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "said \"a & whoami\"", "an argument stays one argument");
        let _ = std::fs::remove_dir_all(&dir);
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
