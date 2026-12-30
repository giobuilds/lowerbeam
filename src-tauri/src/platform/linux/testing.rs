//! What the tests of the shared code need from this system: programs that
//! stand in for real ones, and a file that cannot be replaced.

use crate::perms::{mode_of, set_mode};
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    set_mode(&path, 0o755).unwrap();
    path
}

/// Acts as llama.cpp: starts, loads, answers.
pub fn fake_llama() -> PathBuf {
    fixture("fake-llama.sh")
}

/// Acts as an MCP server with one tool, which repeats what it is told.
pub fn mock_mcp() -> PathBuf {
    fixture("mock-mcp.sh")
}

/// Makes a program at `at`. It is given in both systems' words, and each takes its own.
pub fn script(at: &Path, sh: &str, _cmd: &str) -> PathBuf {
    std::fs::write(at, format!("#!/bin/sh\n{sh}\n")).unwrap();
    set_mode(at, 0o755).unwrap();
    at.to_path_buf()
}

/// A program that does nothing for longer than a test takes.
pub fn waits() -> Command {
    let mut cmd = crate::process::command("sleep");
    cmd.arg("60");
    cmd
}

/// A program, and its arguments, that is there and will never say anything.
pub fn silent() -> (String, Vec<String>) {
    ("/bin/sh".into(), vec!["-c".into(), "exec >&-; sleep 60".into()])
}

/// While this is held, the file or folder at `path` cannot be replaced or
/// deleted. None for root, whom nothing stops.
pub struct Held(PathBuf, u32);

pub fn hold(path: &Path) -> Option<Held> {
    // SAFETY: only reads the user id.
    if unsafe { libc::geteuid() } == 0 {
        return None;
    }
    let parent = path.parent().unwrap().to_path_buf();
    let mode = mode_of(&std::fs::metadata(&parent).unwrap());
    set_mode(&parent, 0o500).unwrap();
    Some(Held(parent, mode))
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = set_mode(&self.0, self.1);
    }
}
