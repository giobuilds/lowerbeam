//! What the tests of the shared code need from this system: programs that
//! stand in for real ones, and a file that cannot be replaced.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ};
use windows::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(r"tests\fixtures").join(name)
}

/// Acts as llama.cpp: starts, loads, answers. Needs Node on PATH, as building the app does.
pub fn fake_llama() -> PathBuf {
    fixture("fake-llama.cmd")
}

/// Acts as an MCP server with one tool, which repeats what it is told.
pub fn mock_mcp() -> PathBuf {
    fixture("mock-mcp.cmd")
}

/// Makes a program at `at`. It is given in both systems' words, and each takes its own.
pub fn script(at: &Path, _sh: &str, cmd: &str) -> PathBuf {
    let at = PathBuf::from(format!("{}.cmd", at.display()));
    std::fs::write(&at, format!("@echo off\r\n{}\r\n", cmd.replace('\n', "\r\n"))).unwrap();
    at
}

/// A program that does nothing for longer than a test takes.
pub fn waits() -> Command {
    let mut cmd = crate::process::command("ping");
    cmd.args(["-n", "60", "127.0.0.1"]).stdout(std::process::Stdio::null());
    cmd
}

/// A program, and its arguments, that is there and will never say anything.
/// It is this one: Node, cmd and PowerShell all keep their output open.
pub fn silent() -> (String, Vec<String>) {
    let args = ["--exact", "platform::windows::testing::says_nothing", "--ignored", "--nocapture"];
    (std::env::current_exe().unwrap().display().to_string(), args.map(String::from).to_vec())
}

#[test]
#[ignore = "started by the tests that need a silent program"]
fn says_nothing() {
    // SAFETY: nothing is printed after this, so nothing uses the closed handle.
    unsafe { CloseHandle(GetStdHandle(STD_OUTPUT_HANDLE).unwrap()) }.unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

/// While this is held, the file or folder at `path` cannot be replaced or
/// deleted, as while another program has it open.
pub struct Held(#[allow(dead_code)] File);

pub fn hold(path: &Path) -> Option<Held> {
    Some(Held(OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path).unwrap()))
}
