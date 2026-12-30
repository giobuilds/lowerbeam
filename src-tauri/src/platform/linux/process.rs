//! Starting and ending programs: process groups and signals.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};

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

/// The name of the signal that ended a program, when one did.
pub fn signal_name(status: &ExitStatus) -> Option<String> {
    status.signal().map(|sig| match sig {
        libc::SIGTERM => "SIGTERM".into(),
        libc::SIGKILL => "SIGKILL".into(),
        libc::SIGSEGV => "SIGSEGV".into(),
        other => format!("SIG{other}"),
    })
}

/// Whether the app may start `program` by that name.
pub fn may_start(_: &str) -> bool {
    true
}

/// What of the app's environment an MCP server gets: nothing that could hold a key.
pub fn inherited(name: &str) -> bool {
    matches!(
        name,
        "PATH" | "HOME" | "USER" | "LOGNAME" | "SHELL" | "LANG" | "TZ" | "TERM" | "TMPDIR"
    ) || name.starts_with("LC_")
        || name.starts_with("XDG_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_outside_the_app_does_not_get_the_appimages_paths() {
        let image = "/tmp/.mount_LowerbXYZ";
        let vars = |list: &[(&str, &str)]| list.iter().map(|(n, v)| (OsString::from(n), OsString::from(v))).collect::<Vec<_>>();
        let changed = without_package(vars(&[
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
        assert!(without_package(vars(&[("LD_LIBRARY_PATH", "/opt/rocm/lib:")])).is_empty(), "not an AppImage: nothing changes");
        assert!(without_package(vars(&[("APPDIR", "/"), ("PATH", "/usr/bin")])).is_empty());
    }
}
