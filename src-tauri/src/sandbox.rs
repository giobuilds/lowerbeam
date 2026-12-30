//! Running a command from a coding run, inside a box.
//!
//! On Linux the box is bubblewrap: a mount namespace with the system toolchain read
//! only, the workspace copy read-write, the project's dependency tree read
//! only at the workspace path, a private /tmp, and no network at all — the
//! model server on loopback is unreachable from inside. A pid namespace so
//! the tree is the whole tree, and --die-with-parent so nothing outlives the
//! run. On Windows it is Windows' own, in `platform/windows/sandbox.rs`; what
//! the two share is here.
//!
//! What it is not: a VM. Kernel and hardware are shared. It is the second
//! layer, for a process that bypasses the tool API; the grant is the first.

use crate::coding::GrantTerms;
use crate::grant::secret_reason;
use crate::platform::sandbox as platform;
use crate::process::command;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Probe {
    pub ok: bool,
    pub bubblewrap: Option<String>,
    pub user_namespaces: bool,
    pub landlock: bool,
    /// Why execution is unavailable, in words, when it is.
    pub reason: Option<String>,
    /// How Node is lent to the box, in words.
    pub toolchain: String,
}

impl Probe {
    pub fn to_json(&self) -> Value {
        json!({
            "ok": self.ok,
            "bubblewrap": self.bubblewrap,
            "userNamespaces": self.user_namespaces,
            "landlock": self.landlock,
            "reason": self.reason,
            "toolchain": self.toolchain,
            "servers": platform::BOXES_SERVERS
        })
    }
}

/// Whether this machine can run anything in a box. Cached: it does not change while the app runs.
pub fn probe() -> &'static Probe {
    static PROBE: OnceLock<Probe> = OnceLock::new();
    PROBE.get_or_init(platform::probe)
}




pub struct SandboxCommand<'a> {
    /// The workspace copy: the only place the command may write.
    pub workspace: &'a Path,
    /// The project the copy was taken from; its dependency tree is lent, read only.
    pub project_root: &'a Path,
    /// Run by a shell, PowerShell on Windows; the model gives a line, not an argv.
    pub command: &'a str,
    pub timeout: Duration,
    /// Kept per stream; anything past it is dropped, and the drop is reported.
    pub max_output_bytes: usize,
    pub terms: &'a GrantTerms,
}

#[derive(Debug, Default)]
pub struct SandboxResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub timed_out: bool,
    pub cancelled: bool,
    pub ms: u64,
}

impl SandboxResult {
    /// Both streams, stdout first, as the model and the artifact see them.
    pub fn output(&self) -> String {
        match (self.stdout.is_empty(), self.stderr.is_empty()) {
            (_, true) => self.stdout.clone(),
            (true, false) => self.stderr.clone(),
            (false, false) => format!("{}\n{}", self.stdout, self.stderr),
        }
    }

    pub fn truncated(&self) -> bool {
        self.stdout_truncated || self.stderr_truncated
    }
}

/// Run one command in a box. `stop` is the run's cancel: it kills the box.
pub fn run_in_sandbox(cmd: &SandboxCommand, stop: &AtomicBool) -> Result<SandboxResult, String> {
    let probe = probe();
    if !probe.ok {
        return Err(probe.reason.clone().unwrap_or_else(|| "no sandbox".into()));
    }
    let mut done = platform::run(cmd, stop)?;
    if done.exit_code != Some(0) && [&done.stdout, &done.stderr].iter().any(|text| text.contains(".vite-temp")) {
        done.stderr.push_str(VITE_NOTE);
    }
    Ok(done)
}

pub use platform::{Gateway, Opening};

/// An MCP server to be started in a box of its own, for as long as it runs.
pub struct ServerBox<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    /// Everything it gets, and those of them the person gave it.
    pub env: &'a HashMap<String, String>,
    pub own: &'a HashMap<String, String>,
    /// The server's own folder, its home in there. The one place it can always write.
    pub home: &'a Path,
    /// The app's data folder, which no server is lent.
    pub data_dir: &'a Path,
    pub folders: &'a [crate::mcp::McpFolder],
    pub internet: bool,
    /// The package the program is in, which it can read and not change.
    pub package: Option<&'a Path>,
    /// The project it works on, when it is started for a coding run.
    pub work: Option<&'a ServerWork>,
}

/// What a coding run gives a server: the files it works on itself.
#[derive(Clone, Debug)]
pub struct ServerWork {
    /// The run's copy, or the project where the run only reads.
    pub copy: PathBuf,
    /// The copy is seen in its place too, so the project itself never is.
    pub project: PathBuf,
    pub write: bool,
}

/// The command that starts a server in its box, to be given pipes and started
/// by a thread that outlives it, and the way to the internet to open in it if it
/// is to have one. There is no way from here to a server outside
/// one: what cannot be boxed is an error.
pub fn server_command(server: &ServerBox) -> Result<(std::process::Command, Option<Opening>), String> {
    let probe = probe();
    if !probe.ok {
        return Err(format!("Not started, because the sandbox does not work here: {}", probe.reason.as_deref().unwrap_or("no sandbox")));
    }
    for folder in server.folders {
        may_lend(Path::new(&folder.path), &real_home(), server.data_dir)?;
    }
    if let Some(work) = server.work {
        may_lend(&work.project, &real_home(), server.data_dir)?;
    }
    platform::server_command(server)
}

/// Whether a server may be given `dir`. Not the home folder or one it is in,
/// since that is every file of the person's; not the app's own data, with its
/// keys and chats; and not where the system keeps the sockets of programs.
pub fn may_lend(dir: &Path, home: &Path, data_dir: &Path) -> Result<(), String> {
    let shown = dir.display();
    if !dir.is_absolute() {
        return Err(format!("{shown} is not a full path, so it cannot be given to a server."));
    }
    let real = fs::canonicalize(dir).map_err(|_| format!("The folder {shown} is not there. Remove it from the server's folders, or put it back."))?;
    if !real.is_dir() {
        return Err(format!("{shown} is not a folder."));
    }
    if home.starts_with(&real) {
        return Err(format!("{shown} holds your whole home folder. Give the server only the folders it needs."));
    }
    let data = fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    if data.starts_with(&real) || real.starts_with(&data) {
        return Err(format!("{shown} holds Lowerbeam's own data, which no server is given."));
    }
    if platform::SYSTEM_ONLY.iter().any(|root| real.starts_with(root)) || std::env::temp_dir() == real {
        return Err(format!("{shown} belongs to the system, and cannot be given to a server."));
    }
    Ok(())
}

/// Vite puts its config in node_modules to load it, unless told not to.
const VITE_NOTE: &str = "\nNote from Lowerbeam: node_modules is read-only here, and Vite and Vitest write to it to load their config. With `--configLoader runner` they do not.\n";




pub fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}


/// Where an install's writes are kept, beside the copy's own files. Never a change.
pub const DEPS_DIR: &str = ".lowerbeam-deps";


/// How far a walk for credentials goes before it gives up and refuses the folder.
pub const MASK_ENTRIES: usize = 250_000;
pub const MASK_DEPTH: usize = 32;

#[derive(Debug, Default)]
pub struct Masking {
    /// bubblewrap's mounts that hide each credential, to follow the folder's own bind.
    #[allow(dead_code)] // Windows hides them another way, from `masked`.
    pub args: Vec<String>,
    /// What they hide, as paths outside the box.
    pub masked: Vec<PathBuf>,
}

/// What hides the credentials under `root` once it is bound at `at`: by the
/// grant's own rules, a folder of them becomes an empty tmpfs and a file
/// becomes /dev/null. A link is left alone. A folder too large or too deep
/// to walk is refused rather than lent with whatever the walk did not reach.
pub fn mask_secrets(root: &Path, at: &Path) -> Result<Masking, String> {
    let real = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if secret_reason(&real, &real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).is_some() {
        return Err(format!("{} cannot be lent to a command: it is a folder of credentials.", root.display()));
    }
    let too_much = || {
        format!(
            "{} is too large to check for credentials (over {MASK_ENTRIES} entries or {MASK_DEPTH} levels deep), so it is not lent to commands.",
            root.display()
        )
    };
    let mut out = Masking::default();
    let mut seen = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = vec![(PathBuf::new(), 0)];
    while let Some((rel, depth)) = stack.pop() {
        if depth > MASK_DEPTH {
            return Err(too_much());
        }
        let Ok(entries) = fs::read_dir(root.join(&rel)) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MASK_ENTRIES {
                return Err(too_much());
            }
            let inner = rel.join(entry.file_name());
            let Ok(kind) = entry.file_type() else { continue };
            let rel_text = inner.to_string_lossy().into_owned();
            if secret_reason(&real.join(&inner), &rel_text).is_some() {
                let target = path_str(&at.join(&inner));
                if kind.is_dir() {
                    out.args.extend(["--tmpfs".to_string(), target]);
                } else if kind.is_file() {
                    out.args.extend(["--ro-bind".to_string(), "/dev/null".into(), target]);
                } else {
                    continue;
                }
                out.masked.push(root.join(&inner));
            } else if kind.is_dir() {
                stack.push((inner, depth + 1));
            }
        }
    }
    Ok(out)
}




pub fn real_home() -> PathBuf {
    let home = crate::paths::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    fs::canonicalize(&home).unwrap_or(home)
}

#[derive(Clone, Debug)]
pub struct FoundNode {
    /// The node binary itself, resolved, or None when there is none to lend.
    pub node: Option<PathBuf>,
    /// Why there is none, in words, when there is none.
    pub note: String,
}

/// The node the user's shell would run, and the binary itself, not what PATH
/// names. Version managers put a shim there (Volta, asdf, mise); lending the
/// shim lends nothing that runs. So the first `node` on PATH is asked where
/// it really is, run from `cwd` so a shim resolves the version pinned there.
/// Remembered per folder: the answer does not change while the app runs.
pub fn find_node(path: &str, cwd: Option<&Path>) -> FoundNode {
    static CACHE: OnceLock<Mutex<HashMap<String, FoundNode>>> = OnceLock::new();
    let key = format!("{path}\0{}", cwd.map(path_str).unwrap_or_default());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(found) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return found.clone();
    }
    let found = locate_node(path, cwd);
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, found.clone());
    found
}


fn locate_node(path: &str, cwd: Option<&Path>) -> FoundNode {
    let Some(candidate) = platform::node_on(path) else {
        return FoundNode { node: None, note: "No node was found on PATH, so commands run with the system's tools only.".into() };
    };
    let output = crate::process::quiet(&mut command(&candidate))
        .args(["-p", "process.execPath"])
        .current_dir(cwd.map(Path::to_path_buf).unwrap_or_else(real_home))
        .env("PATH", path)
        .stdin(Stdio::null())
        .output();
    match output {
        Ok(out) if out.status.success() => {
            let reported = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
            FoundNode { node: Some(fs::canonicalize(&reported).unwrap_or(reported)), note: String::new() }
        }
        other => {
            let target = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
            let shim = if target != candidate && target.file_name().is_some_and(|n| n != "node") {
                format!(" (a link to {}, a version manager's shim)", target.file_name().unwrap().to_string_lossy())
            } else {
                String::new()
            };
            let why = match other {
                Ok(out) => String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("no answer").to_string(),
                Err(err) => err.to_string(),
            };
            FoundNode {
                node: None,
                note: format!(
                    "The node on PATH, {}{shim}, did not say which node it runs ({why}), so none is lent: commands run with the system's tools only.",
                    candidate.display()
                ),
            }
        }
    }
}

/// Whether the box tests can run here. Bubblewrap may be missing on a
/// developer's machine, and those tests then say so and pass; CI sets
/// LOWERBEAM_REQUIRE_SANDBOX so a box that will not start fails instead.
#[cfg(test)]
pub fn available_for_tests() -> bool {
    if probe().ok {
        return true;
    }
    let reason = probe().reason.clone().unwrap_or_default();
    if std::env::var_os("LOWERBEAM_REQUIRE_SANDBOX").is_some() {
        panic!("the sandbox is required here: {reason}");
    }
    eprintln!("skipping: {reason}");
    false
}

