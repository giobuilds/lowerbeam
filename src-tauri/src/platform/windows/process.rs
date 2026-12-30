//! Starting and ending programs: job objects.

use std::collections::HashMap;
use std::ffi::{c_void, OsString};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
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

/// No signals here: a program ends with a number.
pub fn signal_name(_: &ExitStatus) -> Option<String> {
    None
}

/// Whether the app may start `program` by that name. `/usr/bin` here is a
/// folder anyone on the computer may make.
pub fn may_start(program: &str) -> bool {
    !program.contains('/')
}

/// What a program on Windows cannot do without, and nothing that could hold a
/// key: the list the MCP project's own clients pass on, with what finds and
/// runs a `.cmd` file.
pub fn inherited(name: &str) -> bool {
    [
        "PATH", "PATHEXT", "COMSPEC", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "OS", "PROCESSOR_ARCHITECTURE", "NUMBER_OF_PROCESSORS", "TEMP", "TMP",
        "USERNAME", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PROGRAMFILES", "PROGRAMFILES(X86)",
        "PROGRAMW6432", "COMMONPROGRAMFILES", "LANG", "TZ",
    ]
    .iter()
    .any(|one| one.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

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
}
