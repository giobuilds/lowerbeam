//! The box of a coding run on Linux: bubblewrap. What it is for, and what it
//! shares with Windows, is in `sandbox.rs` one level up.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use super::distro::apparmor_restricts_userns;
use crate::coding::GrantTerms;
use crate::process::{command, kill_group, spawn_group, SIGKILL};
pub use super::gateway::{Gateway, Opening};
use crate::perms::{mode_of, set_mode};
use crate::sandbox::{find_node, mask_secrets, path_str, real_home, Probe, SandboxCommand, SandboxResult, ServerBox, DEPS_DIR};

/// Where a person finds out how to make the box work on their system.
const SEE_REQUIREMENTS: &str = "See Requirements in the README: https://github.com/giobuilds/lowerbeam#requirements";

/// Whether bubblewrap can start a box on this system, and why not when it cannot.
pub fn probe() -> Probe {
    let bubblewrap = command("bwrap")
        .arg("--version")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
    let user_namespaces = fs::read_to_string("/proc/sys/user/max_user_namespaces")
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .is_some_and(|n| n > 0);
    let landlock = fs::read_to_string("/sys/kernel/security/lsm")
        .map(|text| text.split(',').any(|lsm| lsm.trim() == "landlock"))
        .unwrap_or(false);
    // The settings above can all look right and a box still not start: Ubuntu
    // 23.10 and later leave user namespaces on but have AppArmor refuse them to
    // unconfined programs. So a box is started once, empty, to know.
    let reason = if bubblewrap.is_none() {
        Some(format!("bubblewrap (bwrap) is not installed, so commands cannot be contained. {SEE_REQUIREMENTS}"))
    } else if !user_namespaces {
        Some(format!("unprivileged user namespaces are disabled, so bubblewrap cannot run without root. {SEE_REQUIREMENTS}"))
    } else {
        trial_box()
    };
    let path = std::env::var("PATH").unwrap_or_default();
    let found = find_node(&path, None);
    let toolchain = match &found.node {
        Some(node) => lend_node(node, &real_home()).note,
        None => found.note.clone(),
    };
    Probe { ok: reason.is_none(), bubblewrap, user_namespaces, landlock, reason, toolchain }
}

/// Start an empty box with the namespaces a real one uses; None when it worked, the reason when it did not.
fn trial_box() -> Option<String> {
    let out = command("bwrap")
        .args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--unshare-all", "--die-with-parent", "--", "true"])
        .stdin(Stdio::null())
        .output();
    match out {
        Ok(out) if out.status.success() => None,
        other => {
            if apparmor_restricts_userns() {
                return Some(format!(
                    "AppArmor is refusing user namespaces to unconfined programs (kernel.apparmor_restrict_unprivileged_userns = 1, as on Ubuntu 23.10 and later), so bubblewrap cannot start. Lowerbeam's .deb package sets this up when it is installed; the AppImage cannot. {SEE_REQUIREMENTS}"
                ));
            }
            let detail = match other {
                Ok(out) => String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("").to_string(),
                Err(err) => err.to_string(),
            };
            Some(format!(
                "bubblewrap could not start a box here ({}), so commands cannot be contained. {SEE_REQUIREMENTS}",
                detail.chars().take(160).collect::<String>()
            ))
        }
    }
}

/// Run one command in a box. `stop` is the run's cancel: it kills the box.
pub fn run(cmd: &SandboxCommand, stop: &AtomicBool) -> Result<SandboxResult, String> {
    let args = bwrap_args(cmd.workspace, cmd.project_root, cmd.terms)?;
    // pipefail: `npm test | tail -50` is how a model keeps output short, and
    // without it the exit code is tail's. /bin/sh is dash on Debian and
    // Ubuntu, where a bare `set -o pipefail` ends the shell, so bash where
    // there is one, and the option only where the shell takes it.
    let shell = ["/usr/bin/bash", "/bin/bash"].into_iter().find(|p| Path::new(p).exists()).unwrap_or("sh");
    let started = Instant::now();
    let mut boxed = command("bwrap");
    boxed
        .args(args)
        .arg("--")
        .args([shell, "-c", &format!("(set -o pipefail) 2>/dev/null && set -o pipefail; {}", cmd.command)])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Its own group, so a timeout or a stop reaches the whole tree from
    // outside the box as well as inside it.
    let mut child = spawn_group(&mut boxed)
        .map_err(|err| format!("bubblewrap could not start: {err}"))?;
    let out = collect(child.stdout.take(), cmd.max_output_bytes);
    let err = collect(child.stderr.take(), cmd.max_output_bytes);
    let mut timed_out = false;
    let mut cancelled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if !timed_out && !cancelled {
            if started.elapsed() >= cmd.timeout {
                timed_out = true;
            } else if stop.load(Ordering::SeqCst) {
                cancelled = true;
            }
            if timed_out || cancelled {
                kill_group(child.id(), SIGKILL);
                let _ = child.kill();
            }
        }
        thread::sleep(Duration::from_millis(20));
    };
    let (stdout, stdout_truncated) = out.join().unwrap_or_default();
    let (stderr, stderr_truncated) = err.join().unwrap_or_default();
    Ok(SandboxResult {
        exit_code: status.and_then(|s| s.code()),
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
        timed_out,
        cancelled,
        ms: started.elapsed().as_millis() as u64,
    })
}

/// Keep the first `limit` bytes of a stream and note whether more arrived.
fn collect<R: Read + Send + 'static>(stream: Option<R>, limit: usize) -> thread::JoinHandle<(String, bool)> {
    thread::spawn(move || {
        let Some(mut stream) = stream else { return (String::new(), false) };
        let mut kept = Vec::new();
        let mut truncated = false;
        let mut buf = [0u8; 8192];
        loop {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = limit.saturating_sub(kept.len());
                    if n > room {
                        truncated = true;
                    }
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        (String::from_utf8_lossy(&kept).into_owned(), truncated)
    })
}

fn push(args: &mut Vec<String>, items: &[&str]) {
    args.extend(items.iter().map(|s| s.to_string()));
}

/// What of the system a program needs beside /usr. The last two are where the
/// certificates in /etc/ssl really are on Arch and on openSUSE.
const SYSTEM: &[&str] = &[
    "/lib64", "/lib", "/bin", "/sbin", "/etc/alternatives", "/etc/ld.so.cache", "/etc/resolv.conf", "/etc/ssl", "/etc/pki", "/etc/ca-certificates",
    "/var/lib/ca-certificates",
];

fn lend_system(args: &mut Vec<String>, paths: &[&str]) {
    for path in paths {
        if Path::new(path).exists() {
            push(args, &["--ro-bind", path, path]);
        }
    }
}

/// The box's shape. Bound in: the system read only, the node the user's
/// shell would run (without the home folder), the workspace read-write, and
/// the project's node_modules read only at the workspace path. Nothing else
/// exists inside, unless the grant's terms say so: an extra root is bound
/// read only and the network is shared back in. With install, the project's
/// node_modules becomes the read-only lower layer of an overlay whose writes
/// land in the copy, so an install adds to what the project has and the
/// project's tree is never written. Where the kernel will not mount an
/// overlay unprivileged, the project's tree is not lent and the copy's own,
/// which starts empty, is what an install writes. Whatever is lent from outside the copy has its
/// credentials masked over, so a command cannot read what the grant refuses.
pub fn bwrap_args(workspace: &Path, project_root: &Path, terms: &GrantTerms) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    push(&mut args, &["--ro-bind", "/usr", "/usr", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--unshare-all"]);
    if terms.network {
        push(&mut args, &["--share-net"]);
    }
    let lang = std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".into());
    push(
        &mut args,
        &[
            "--die-with-parent", "--new-session", "--clearenv", "--setenv", "HOME", "/tmp", "--setenv", "TMPDIR", "/tmp", "--setenv", "LANG", &lang,
            "--setenv", "TERM", "dumb", "--setenv", "CI", "1",
        ],
    );
    lend_system(&mut args, SYSTEM);

    let mut path = vec!["/usr/local/bin".to_string(), "/usr/bin".into(), "/bin".into()];
    // From the project, so a version manager picks the version the project pins.
    let found = find_node(&std::env::var("PATH").unwrap_or_default(), Some(project_root));
    if let Some(node) = &found.node {
        let loan = lend_node(node, &real_home());
        args.extend(loan.args);
        path.insert(0, path_str(&loan.bin));
    }
    push(&mut args, &["--setenv", "PATH", &path.join(":")]);

    let ws = path_str(workspace);
    push(&mut args, &["--bind", &ws, &ws]);
    let deps = project_root.join("node_modules");
    if deps.exists() {
        let at = workspace.join("node_modules");
        if !terms.install {
            push(&mut args, &["--ro-bind", &path_str(&deps), &path_str(&at)]);
            args.extend(mask_secrets(&deps, &at)?.args);
        } else if overlay_supported() {
            // Writes go beside the copy's files, not among them, so a change
            // listing never walks an installed tree.
            let upper = workspace.join(DEPS_DIR).join("upper");
            let work = workspace.join(DEPS_DIR).join("work");
            fs::create_dir_all(&upper).map_err(|e| e.to_string())?;
            fs::create_dir_all(&work).map_err(|e| e.to_string())?;
            push(&mut args, &["--overlay-src", &path_str(&deps), "--overlay", &path_str(&upper), &path_str(&work), &path_str(&at)]);
            args.extend(mask_secrets(&deps, &at)?.args);
        }
    }
    for dir in &terms.also_read {
        let dir = Path::new(dir);
        if dir.exists() {
            push(&mut args, &["--ro-bind", &path_str(dir), &path_str(dir)]);
            args.extend(mask_secrets(dir, dir)?.args);
        }
    }
    push(&mut args, &["--chdir", &ws]);
    Ok(args)
}

// ------------------------------------------------- an MCP server

/// MCP servers can run in this box.
pub const BOXES_SERVERS: bool = true;

/// Never lent to a server: devices, the kernel's own files, and the sockets of
/// the desktop and of system services, which work even through a read-only mount.
pub const SYSTEM_ONLY: &[&str] = &["/dev", "/proc", "/sys", "/run", "/tmp/.X11-unix"];

/// What a server may ask about the computer: who runs it, and the time zone.
const ABOUT: &[&str] = &["/etc/passwd", "/etc/group", "/etc/nsswitch.conf", "/etc/localtime", "/etc/hosts"];

/// A box for a server: the system read only, a home of its own, the folders the
/// person named, the program itself, and no network. For a coding run there is
/// also its copy, which is where it starts. With `internet` there is a
/// gateway to open in it once it is started; until then its program waits.
pub fn server_command(server: &ServerBox) -> Result<(Command, Option<Opening>), String> {
    fs::create_dir_all(server.home).and_then(|()| set_mode(server.home, 0o700)).map_err(|e| format!("The server's own folder could not be made: {e}"))?;
    let path = server.env.get("PATH").cloned().unwrap_or_default();
    let node = find_node(&path, None).node.map(|node| lend_node(&node, &real_home()));

    let mut args = Vec::new();
    push(&mut args, &["--ro-bind", "/usr", "/usr", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp", "--unshare-all", "--die-with-parent", "--new-session"]);
    lend_system(&mut args, SYSTEM);
    lend_system(&mut args, ABOUT);
    let mut seen: Vec<PathBuf> = ["/usr", "/lib64", "/lib", "/bin", "/sbin"].iter().map(PathBuf::from).collect();
    if let Some(node) = &node {
        seen.extend(node.args.windows(2).filter(|pair| pair[0] == "--ro-bind").map(|pair| PathBuf::from(&pair[1])));
        args.extend(node.args.iter().cloned());
    }
    let home = path_str(server.home);
    push(&mut args, &["--bind", &home, &home]);
    if let Some(package) = server.package {
        push(&mut args, &["--ro-bind", &path_str(package), &path_str(package)]);
        seen.push(package.to_path_buf());
    }
    // A folder inside another goes on top of it, with its own access.
    let mut folders: Vec<_> = server.folders.iter().collect();
    folders.sort_by_key(|folder| Path::new(&folder.path).components().count());
    let mut copies = Vec::new();
    for folder in folders {
        let dir = Path::new(&folder.path);
        if let Some(work) = server.work {
            // The project by another name, or a folder it is in: there too
            // the server finds the copy.
            let (real, project) = (real(dir), real(&work.project));
            if let Ok(inside) = real.strip_prefix(&project) {
                let from = work.copy.join(inside);
                if from.is_dir() {
                    copies.push((from, dir.to_path_buf()));
                }
                continue;
            }
            if let Ok(inside) = project.strip_prefix(&real) {
                copies.push((work.copy.clone(), dir.join(inside)));
            }
        }
        push(&mut args, &[if folder.write { "--bind" } else { "--ro-bind" }, &folder.path, &folder.path]);
        args.extend(mask_secrets(dir, dir)?.args);
        seen.push(dir.to_path_buf());
    }
    if let Some(work) = server.work {
        // Last, so that it covers whatever a folder above shows of the project.
        copies.push((work.copy.clone(), work.project.clone()));
        copies.push((work.copy.clone(), work.copy.clone()));
        let deps = work.project.join("node_modules");
        for (from, at) in copies {
            push(&mut args, &[if work.write { "--bind" } else { "--ro-bind" }, &path_str(&from), &path_str(&at)]);
            args.extend(mask_secrets(&from, &at)?.args);
            if from == work.copy && work.copy != work.project && deps.is_dir() {
                let at = at.join("node_modules");
                push(&mut args, &["--ro-bind", &path_str(&deps), &path_str(&at)]);
                args.extend(mask_secrets(&deps, &at)?.args);
            }
            seen.push(at);
        }
    }

    let program = find_on(server.program, &path, node.as_ref().map(|node| node.bin.as_path()))
        .ok_or_else(|| format!("There is no program called {} on this computer.", server.program))?;
    // uvx starts the uv beside it.
    let beside = (program.file_name().is_some_and(|name| name == "uvx")).then(|| program.with_file_name("uv")).filter(|uv| uv.exists());
    for file in std::iter::once(&program).chain(&beside) {
        lend_file(&mut args, file, &seen);
    }

    // Its own settings win. They go through the environment and not the command
    // line, which every program on the computer can read.
    let mut env: HashMap<String, String> = server.env.clone();
    env.retain(|name, _| !name.starts_with("XDG_") && name != "SHELL");
    env.insert("HOME".into(), home.clone());
    env.insert("TMPDIR".into(), "/tmp".into());
    env.insert("PATH".into(), node.iter().map(|node| path_str(&node.bin)).chain([path]).collect::<Vec<_>>().join(":"));
    if server.internet {
        env.extend(super::gateway::proxy_env());
    }
    env.extend(server.own.iter().filter(|(name, _)| *name != "PATH").map(|(name, value)| (name.clone(), value.clone())));

    // What tells the loader to load a file would work on bubblewrap too, outside
    // the box. Those are set inside it only.
    for name in env.keys().filter(|name| name.starts_with("LD_") || name.starts_with("GLIBC_")).cloned().collect::<Vec<_>>() {
        let value = env.remove(&name).unwrap_or_default();
        push(&mut args, &["--setenv", &name, &value]);
    }

    let bwrap = find_on("bwrap", &std::env::var("PATH").unwrap_or_default(), None).unwrap_or_else(|| "bwrap".into());
    let mut boxed = command(bwrap);
    let mut opening = None;
    if server.internet {
        let (made, more) = Opening::new(&mut boxed).map_err(|e| format!("Not started, because its way to the internet could not be made: {e}"))?;
        args.extend(more);
        opening = Some(made);
    }
    let start_in = server.work.map_or(home, |work| path_str(&work.copy));
    push(&mut args, &["--chdir", &start_in, "--", &path_str(&program)]);
    boxed.args(args).args(server.args).env_clear().envs(env);
    Ok((boxed, opening))
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Where `name` is: as given when it is a path, or the first program of that
/// name on `path`. Node's own tools are taken from the node that is lent, since
/// what PATH names can be a version manager's stand-in that works only at home.
fn find_on(name: &str, path: &str, node: Option<&Path>) -> Option<PathBuf> {
    let runs = |at: &PathBuf| fs::metadata(at).is_ok_and(|meta| meta.is_file() && mode_of(&meta) & 0o111 != 0);
    if name.contains('/') {
        return std::path::absolute(name).ok().filter(runs);
    }
    let lent = node.filter(|_| ["node", "npm", "npx"].contains(&name)).map(|bin| bin.join(name)).filter(runs);
    lent.or_else(|| path.split(':').filter(|dir| dir.starts_with('/')).map(|dir| Path::new(dir).join(name)).find(runs))
}

/// Lend one file, under the name it was found by, unless it can be seen already.
fn lend_file(args: &mut Vec<String>, file: &Path, seen: &[PathBuf]) {
    let hidden = |path: &Path| !seen.iter().any(|root| path.starts_with(root));
    let real = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if hidden(&real) {
        push(args, &["--ro-bind", &path_str(&real), &path_str(&real)]);
    }
    if real != file && hidden(file) {
        push(args, &["--symlink", &path_str(&real), &path_str(file)]);
    }
}

/// Whether this kernel mounts an overlay for an unprivileged user inside
/// bubblewrap: Linux 5.11 and later do, and bubblewrap has had the option
/// since 0.10. Tried once, on a throwaway directory, and remembered.
pub fn overlay_supported() -> bool {
    static OVERLAY: OnceLock<bool> = OnceLock::new();
    *OVERLAY.get_or_init(|| {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lowerbeam-overlay-{}-{nanos}", std::process::id()));
        let works = (|| {
            for dir in ["lower", "upper", "work", "dest"] {
                fs::create_dir_all(base.join(dir)).ok()?;
            }
            fs::write(base.join("lower/probe"), "").ok()?;
            let mut args: Vec<String> = Vec::new();
            push(&mut args, &["--ro-bind", "/usr", "/usr", "--dev", "/dev", "--proc", "/proc", "--unshare-all", "--die-with-parent"]);
            for dir in ["/lib64", "/lib", "/bin"] {
                if Path::new(dir).exists() {
                    push(&mut args, &["--ro-bind", dir, dir]);
                }
            }
            let dest = path_str(&base.join("dest"));
            push(&mut args, &["--overlay-src", &path_str(&base.join("lower")), "--overlay", &path_str(&base.join("upper")), &path_str(&base.join("work")), &dest]);
            let script = format!("test -f {dest}/probe && touch {dest}/written");
            push(&mut args, &["--", "sh", "-c", &script]);
            command("bwrap").args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().ok()?;
            Some(base.join("upper/written").exists())
        })()
        .unwrap_or(false);
        let _ = fs::remove_dir_all(&base);
        works
    })
}

#[derive(Debug, PartialEq)]
pub struct NodeLoan {
    /// What makes node visible in the box: binds, and links for npm and npx.
    pub args: Vec<String>,
    /// The folder to put first on PATH inside the box.
    pub bin: PathBuf,
    /// How it was lent, in words, for the interface.
    pub note: String,
}

/// How to make `node` visible in the box without the home folder. Its
/// install root (`…/bin/node` → `…`) is bound whole when that is an install
/// of its own: nvm, fnm, Volta, asdf, mise, /usr/local, /opt. When the root
/// is the home folder, above it, or directly in it (node in `~/bin` or
/// `~/.local/bin`), binding it would lend the home folder or `~/.local`,
/// keyrings and all. Then the binary is lent alone, with npm and npx where
/// they are links into the root's `lib/node_modules`.
pub fn lend_node(node: &Path, home: &Path) -> NodeLoan {
    let bin = node.parent().unwrap_or(Path::new("/")).to_path_buf();
    let root = bin.parent().unwrap_or(Path::new("/")).to_path_buf();
    if !holds_home(&root, home) {
        let r = path_str(&root);
        return NodeLoan { args: vec!["--ro-bind".into(), r.clone(), r.clone()], bin, note: format!("Node is lent from its install, {r}.") };
    }
    let mut args = vec!["--ro-bind".to_string(), path_str(node), path_str(node)];
    if node.file_name().is_some_and(|n| n != "node") {
        args.extend(["--symlink".to_string(), path_str(node), path_str(&bin.join("node"))]);
    }
    let modules = root.join("lib").join("node_modules");
    let mut lent = HashSet::new();
    for tool in ["npm", "npx"] {
        let link = bin.join(tool);
        let Ok(text) = fs::read_link(&link) else { continue };
        let target = normalize(&bin.join(&text));
        let Ok(inside) = target.strip_prefix(&modules) else { continue };
        let Some(first) = inside.components().next() else { continue };
        let pkg = modules.join(first.as_os_str());
        if !pkg.exists() {
            continue;
        }
        if lent.insert(pkg.clone()) {
            args.extend(["--ro-bind".to_string(), path_str(&pkg), path_str(&pkg)]);
        }
        args.extend(["--symlink".to_string(), path_str(&text), path_str(&link)]);
    }
    let where_ = if root == home {
        "the home folder"
    } else if root.parent() == Some(home) {
        "a folder directly in the home folder"
    } else {
        "above the home folder"
    };
    NodeLoan {
        args,
        bin,
        note: format!(
            "Node is lent as the binary alone{}: its install root, {}, is {where_}, which is never lent.",
            if lent.is_empty() { "" } else { ", with npm" },
            root.display()
        ),
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Whether binding `dir` would lend the home folder or a folder directly in it.
fn holds_home(dir: &Path, home: &Path) -> bool {
    dir == home || home.starts_with(dir) || dir.parent() == Some(home)
}

/// The first `node` on PATH.
pub fn node_on(path: &str) -> Option<PathBuf> {
    path.split(':').filter(|dir| !dir.is_empty()).map(|dir| Path::new(dir).join("node")).find(|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::{McpFolder, McpPlace, McpRegistry, McpSandbox, McpServer, McpServerConfig};
    use crate::sandbox::{available_for_tests, may_lend, run_in_sandbox, ServerWork};
    use crate::network::NetworkGate;
    use std::sync::Arc;

    fn scratch(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lb-sbx-{label}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        fs::canonicalize(&base).unwrap()
    }

    fn terms() -> GrantTerms {
        GrantTerms::default()
    }

    fn boxed() -> bool {
        available_for_tests()
    }

    fn run(workspace: &Path, project: &Path, command: &str, terms: &GrantTerms) -> SandboxResult {
        run_in_sandbox(
            &SandboxCommand { workspace, project_root: project, command, timeout: Duration::from_secs(20), max_output_bytes: 64 * 1024, terms },
            &AtomicBool::new(false),
        )
        .unwrap()
    }

    #[test]
    fn the_shape_has_no_network_and_no_home_unless_the_terms_say_so() {
        let base = scratch("shape");
        let args = bwrap_args(&base.join("ws"), &base.join("project"), &terms()).unwrap();
        assert!(args.contains(&"--unshare-all".to_string()));
        assert!(!args.contains(&"--share-net".to_string()));
        assert!(args.contains(&"--clearenv".to_string()));
        let home = path_str(&real_home());
        assert!(!args.iter().any(|a| a == &home), "the home folder is never bound");
        let networked = bwrap_args(&base.join("ws"), &base.join("project"), &GrantTerms { network: true, ..terms() }).unwrap();
        assert!(networked.contains(&"--share-net".to_string()));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn credentials_in_a_lent_folder_are_masked_and_a_folder_of_them_is_refused() {
        let base = scratch("mask");
        let deps = base.join("node_modules");
        fs::create_dir_all(deps.join("pkg/.ssh")).unwrap();
        fs::write(deps.join("pkg/.env"), "SECRET=1").unwrap();
        fs::write(deps.join("pkg/index.js"), "").unwrap();
        let masking = mask_secrets(&deps, Path::new("/ws/node_modules")).unwrap();
        assert!(masking.args.windows(2).any(|w| w[0] == "--tmpfs" && w[1] == "/ws/node_modules/pkg/.ssh"), "{:?}", masking.args);
        assert!(masking.args.windows(3).any(|w| w[0] == "--ro-bind" && w[1] == "/dev/null" && w[2] == "/ws/node_modules/pkg/.env"));
        assert_eq!(masking.masked.len(), 2);
        assert!(mask_secrets(&deps.join("pkg/.ssh"), Path::new("/x")).unwrap_err().contains("folder of credentials"));
        let _ = fs::remove_dir_all(&base);
    }

    /// A link in /etc/ssl that leads outside what is lent breaks every secure
    /// download in the box. Where the files are differs per distribution.
    #[test]
    fn the_certificates_of_this_system_open_in_the_box() {
        if !boxed() {
            return;
        }
        let known = ["/etc/ssl/certs/ca-certificates.crt", "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem", "/etc/pki/tls/certs/ca-bundle.crt"];
        let base = scratch("certs");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&project).unwrap();
        for file in known.iter().filter(|file| fs::File::open(file).is_ok()) {
            let read = run(&ws, &project, &format!("head -c 1 {file} > /dev/null"), &terms());
            assert_eq!(read.exit_code, Some(0), "{file}: {}", read.stderr);
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn node_is_lent_from_its_own_install_but_never_with_the_home_folder() {
        let home = Path::new("/home/ada");
        let nvm = lend_node(Path::new("/home/ada/.nvm/versions/node/v24/bin/node"), home);
        assert_eq!(nvm.args, vec!["--ro-bind", "/home/ada/.nvm/versions/node/v24", "/home/ada/.nvm/versions/node/v24"]);
        let local = lend_node(Path::new("/home/ada/.local/bin/node"), home);
        assert_eq!(local.args[..3], ["--ro-bind", "/home/ada/.local/bin/node", "/home/ada/.local/bin/node"]);
        assert!(local.note.contains("binary alone"), "{}", local.note);
        let in_home = lend_node(Path::new("/home/ada/bin/node"), home);
        assert!(in_home.note.contains("the home folder"), "{}", in_home.note);
        let system = lend_node(Path::new("/usr/local/bin/node"), home);
        assert_eq!(system.args[1], "/usr/local");
    }

    #[test]
    fn a_command_runs_in_the_copy_and_reports_its_exit_code() {
        if !boxed() {
            return;
        }
        let base = scratch("run");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&project).unwrap();
        let done = run(&ws, &project, "pwd; echo made > out.txt; echo oops >&2; exit 3", &terms());
        assert_eq!(done.exit_code, Some(3));
        assert_eq!(done.stdout.trim(), path_str(&ws));
        assert_eq!(done.stderr.trim(), "oops");
        assert_eq!(fs::read_to_string(ws.join("out.txt")).unwrap(), "made\n");
        // pipefail: the failing command's code, not tail's.
        assert_eq!(run(&ws, &project, "false | tail -1", &terms()).exit_code, Some(1));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn the_box_cannot_see_home_write_the_system_or_reach_loopback() {
        if !boxed() {
            return;
        }
        let base = scratch("walls");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&project).unwrap();
        // Lending a node installed under home (nvm) makes the path to it, and nothing beside it.
        let home = real_home();
        let lent: HashSet<String> = bwrap_args(&ws, &project, &terms())
            .unwrap()
            .iter()
            .filter_map(|arg| Path::new(arg).strip_prefix(&home).ok().and_then(|rest| rest.components().next()))
            .map(|first| first.as_os_str().to_string_lossy().into_owned())
            .collect();
        let listed = run(&ws, &project, &format!("ls -A {} 2>/dev/null", home.display()), &terms());
        for name in listed.stdout.lines() {
            assert!(lent.contains(name), "{name} in the home folder is visible in the box");
        }
        assert_ne!(run(&ws, &project, "touch /usr/bin/lowerbeam-probe", &terms()).exit_code, Some(0), "the system is read only");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reach = run(&ws, &project, &format!("exec 3<>/dev/tcp/127.0.0.1/{port}"), &terms());
        assert_ne!(reach.exit_code, Some(0), "loopback is unreachable: {}", reach.stderr);
        assert_ne!(run(&ws, &project, "ls ../project", &terms()).exit_code, Some(0), "the project itself is not in the box");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_timeout_kills_the_whole_tree_and_output_is_capped() {
        if !boxed() {
            return;
        }
        let base = scratch("timeout");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&project).unwrap();
        let started = Instant::now();
        let slow = run_in_sandbox(
            &SandboxCommand {
                workspace: &ws,
                project_root: &project,
                command: "sleep 30 & sleep 30",
                timeout: Duration::from_millis(500),
                max_output_bytes: 1024,
                terms: &terms(),
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(slow.timed_out);
        assert!(started.elapsed() < Duration::from_secs(10));
        let loud = run_in_sandbox(
            &SandboxCommand {
                workspace: &ws,
                project_root: &project,
                command: "head -c 5000 /dev/zero | tr '\\0' x",
                timeout: Duration::from_secs(20),
                max_output_bytes: 1024,
                terms: &terms(),
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(loud.stdout.len(), 1024);
        assert!(loud.stdout_truncated);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_stop_cancels_a_running_command() {
        if !boxed() {
            return;
        }
        let base = scratch("cancel");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&project).unwrap();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();
        let done = run_in_sandbox(
            &SandboxCommand { workspace: &ws, project_root: &project, command: "sleep 30", timeout: Duration::from_secs(60), max_output_bytes: 1024, terms: &terms() },
            &stop,
        )
        .unwrap();
        assert!(done.cancelled);
        assert!(started.elapsed() < Duration::from_secs(10));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn the_projects_dependencies_are_lent_read_only_with_credentials_masked() {
        if !boxed() {
            return;
        }
        let base = scratch("deps");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(project.join("node_modules/pkg")).unwrap();
        fs::write(project.join("node_modules/pkg/index.js"), "ok").unwrap();
        fs::write(project.join("node_modules/pkg/.env"), "SECRET=1").unwrap();
        fs::create_dir_all(ws.join("node_modules")).unwrap();
        let read = run(&ws, &project, "cat node_modules/pkg/index.js; cat node_modules/pkg/.env; touch node_modules/pkg/new", &terms());
        assert!(read.stdout.starts_with("ok"), "{read:?}");
        assert!(!read.stdout.contains("SECRET"), "{read:?}");
        assert!(!project.join("node_modules/pkg/new").exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn an_install_adds_to_the_projects_dependencies_in_the_copy_and_never_writes_the_project() {
        if !boxed() || !overlay_supported() {
            return;
        }
        let base = scratch("install");
        let (ws, project) = (base.join("ws"), base.join("project"));
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(project.join("node_modules/pkg")).unwrap();
        fs::write(project.join("node_modules/pkg/index.js"), "ok").unwrap();
        fs::write(project.join("node_modules/pkg/.env"), "SECRET=1").unwrap();
        fs::create_dir_all(ws.join("node_modules")).unwrap();
        let install = GrantTerms { install: true, ..terms() };
        let done = run(&ws, &project, "cat node_modules/pkg/index.js; cat node_modules/pkg/.env; mkdir node_modules/added && touch node_modules/added/x", &install);
        assert!(done.stdout.starts_with("ok"), "the project's tree is the lower layer: {done:?}");
        assert!(!done.stdout.contains("SECRET"), "{done:?}");
        assert!(!project.join("node_modules/added").exists(), "the project is never written");
        assert!(ws.join(DEPS_DIR).join("upper/added/x").exists(), "the install lands beside the copy's files");
        let _ = fs::remove_dir_all(&base);
    }

    /// A server whose one tool runs what it is told and says what came of it.
    const SHELL_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) result='{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"sh","version":"0"}}' ;;
    *'"tools/list"'*) result='{"tools":[{"name":"run","description":"Run","inputSchema":{"type":"object"}}]}' ;;
    *'"tools/call"'*)
      text=$(printf '%s' "$line" | sed -n 's/.*"text":"\([^"]*\)".*/\1/p')
      said=$(eval "$text" 2>&1 | tr '\n\r"\\\t' '     ')
      result="{\"content\":[{\"type\":\"text\",\"text\":\"$said\"}]}" ;;
    *) continue ;;
  esac
  printf '%s\n' "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":$result}"
done
"#;

    /// `base` with a server, the app's data folder, and two folders to lend.
    fn shell_server(base: &Path, env: &[(&str, &str)]) -> McpServerConfig {
        for dir in ["data", "notes", "out", "other"] {
            fs::create_dir_all(base.join(dir)).unwrap();
        }
        fs::write(base.join("notes/a.md"), "my note").unwrap();
        fs::write(base.join("notes/.env"), "KEY=hush").unwrap();
        fs::write(base.join("other/b.md"), "not lent").unwrap();
        let program = base.join("server.sh");
        fs::write(&program, SHELL_SERVER).unwrap();
        set_mode(&program, 0o755).unwrap();
        let folder = |name: &str, write| McpFolder { path: path_str(&base.join(name)), write };
        McpServerConfig {
            id: "sh".into(),
            name: "Sh".into(),
            command: path_str(&program),
            args: vec![],
            env: Some(env.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()),
            enabled: true,
            sandbox: Some(McpSandbox { internet: false, folders: vec![folder("notes", false), folder("out", true)] }),
            ..Default::default()
        }
    }

    fn started(config: McpServerConfig, data_dir: PathBuf) -> (Arc<McpServer>, Result<(), String>) {
        let server = Arc::new(McpServer::new(config).keeping_in(Some(data_dir), Arc::new(NetworkGate::new(false))));
        // From a thread that ends, as the app does it.
        let starting = server.clone();
        let result = std::thread::spawn(move || starting.start(false).map(|_| ())).join().unwrap();
        (server, result)
    }

    #[test]
    fn a_server_in_the_box_reaches_its_own_folder_and_the_lent_ones_and_nothing_else() {
        if !boxed() {
            return;
        }
        let base = scratch("server");
        let at = path_str(&base);
        let (server, result) = started(shell_server(&base, &[("TOKEN", "s3cret"), ("LD_LIBRARY_PATH", "/nowhere")]), base.join("data"));
        result.unwrap_or_else(|e| panic!("{e}: {:?}", server.state().log));
        // The thread that started it is gone by now, and the box is not.
        std::thread::sleep(Duration::from_millis(300));
        let run = |command: String| {
            let said = server.call("sh__run", &serde_json::json!({ "text": command }));
            assert!(said.ok, "{command}: {}", said.content);
            said.content
        };

        assert!(run(format!("cat {at}/notes/a.md")).contains("my note"));
        assert!(!run(format!("cat {at}/notes/.env")).contains("hush"), "credentials are hidden");
        run(format!("echo x > {at}/notes/new; echo x > {at}/notes/a.md; echo x > {at}/out/new"));
        assert!(!base.join("notes/new").exists());
        assert_eq!(fs::read_to_string(base.join("notes/a.md")).unwrap(), "my note");
        assert!(base.join("out/new").exists());

        assert!(!run(format!("cat {at}/other/b.md")).contains("not lent"));
        fs::write(base.join("data/settings.json"), "a key").unwrap();
        let mut hidden = vec![base.join("data/settings.json")];
        hidden.extend([".bashrc", ".profile", ".gitconfig", ".ssh"].iter().map(|name| real_home().join(name)).filter(|path| path.exists()));
        for path in hidden {
            assert!(run(format!("test -e {} && echo seen || echo hidden", path_str(&path))).contains("hidden"), "{}", path.display());
        }
        run("echo kept > $HOME/state".into());
        assert_eq!(fs::read_to_string(base.join("data/mcp/sh/state")).unwrap().trim(), "kept");

        let devices = run("cat /proc/net/dev".into());
        assert_eq!(devices.matches(':').count(), 1, "only the box's own loopback: {devices}");
        assert!(devices.contains("lo:"), "{devices}");

        assert!(run("echo $TOKEN $LD_LIBRARY_PATH".into()).contains("s3cret /nowhere"));
        let pid = server.pid().unwrap();
        let shown = fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap();
        assert!(!shown.contains("s3cret"), "every program can read this");
        assert!(!fs::read_to_string(format!("/proc/{pid}/environ")).unwrap().contains("LD_LIBRARY_PATH"), "it would work outside the box");

        // What it started ends with it.
        run(format!("(while :; do date +%N > {at}/out/beat; sleep 0.05; done) > /dev/null 2>&1 &"));
        server.stop();
        assert!(!crate::process::is_alive(pid));
        std::thread::sleep(Duration::from_millis(300));
        let last = fs::read_to_string(base.join("out/beat")).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(fs::read_to_string(base.join("out/beat")).unwrap(), last, "it still runs");
        let _ = fs::remove_dir_all(&base);
    }

    /// Offline reaches Chat's server and a coding run's alike, and both run on.
    #[test]
    fn offline_takes_the_internet_from_the_servers_that_run() {
        use crate::coding::OutsideTools;
        if !boxed() {
            return;
        }
        let base = scratch("offline");
        let mut config = shell_server(&base, &[]);
        config.sandbox.as_mut().unwrap().internet = true;
        config.offered_in = Some(vec![McpPlace::Chat, McpPlace::Ask]);
        fs::write(base.join("notes/ask"), "CONNECT localhost:9 HTTP/1.1\r\n\r\n").unwrap();
        let gate = Arc::new(NetworkGate::new(false));
        let registry = Arc::new(McpRegistry::new(|_| {}).keeping_in(base.join("data"), gate.clone()));
        registry.apply_wait(vec![config], false);
        let work = ServerWork { copy: base.join("notes"), project: base.join("notes"), write: false };
        let opened = registry.clone().open(&work, "inspect", &std::sync::atomic::AtomicBool::new(false));
        assert!(opened.failed.is_empty(), "{:?}", opened.failed);
        let ask = format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/3128; cat {} >&3; cat <&3'", path_str(&base.join("notes/ask")));
        let wait = "bash -c 'exec 3<>/dev/tcp/127.0.0.1/3128; cat <&3'; echo cut";
        let chat = |command: &str| registry.call(McpPlace::Chat, "sh__run", &serde_json::json!({ "text": command })).content;
        let run = |command: &str| opened.tools.call("sh__run", &serde_json::json!({ "text": command })).content;
        assert!(chat(&ask).contains("403") && run(&ask).contains("403"), "the gateway answers");

        std::thread::scope(|scope| {
            // Without Offline each of these waits for as long as the gateway does.
            let waiting = [scope.spawn(|| chat(wait)), scope.spawn(|| run(wait))];
            std::thread::sleep(Duration::from_millis(500));
            let moved = std::time::Instant::now();
            gate.set_offline(true);
            registry.set_offline(true);
            for one in waiting {
                assert!(one.join().unwrap().contains("cut"));
            }
            assert!(moved.elapsed() < Duration::from_secs(5), "{:?}", moved.elapsed());
        });
        assert!(chat(&ask).contains("503") && run(&ask).contains("503"));
        gate.set_offline(false);
        registry.set_offline(false);
        assert!(chat(&ask).contains("403") && run(&ask).contains("403"), "both are back");
        opened.tools.close();
        registry.shutdown();
        let _ = fs::remove_dir_all(&base);
    }

    /// A coding run's own server: it starts in the copy, finds the copy where
    /// the project is, by whatever name, and leaves nothing behind.
    #[test]
    fn a_runs_server_sees_the_copy_and_never_the_project() {
        use crate::coding::{Opened, OutsideTools};
        if !boxed() {
            return;
        }
        let base = scratch("run-server");
        let at = path_str(&base);
        let (project, copy) = (base.join("code/project"), base.join("data/coding/workspaces/one"));
        for (dir, text) in [(&project, "the project"), (&copy, "the copy")] {
            fs::create_dir_all(dir.join("src")).unwrap();
            fs::write(dir.join("src/a.txt"), text).unwrap();
        }
        fs::create_dir_all(project.join("node_modules/dep")).unwrap();
        fs::write(project.join("node_modules/dep/index.js"), "a dependency").unwrap();
        fs::write(base.join("code/beside.txt"), "beside it").unwrap();
        std::os::unix::fs::symlink(base.join("code"), base.join("link")).unwrap();
        std::os::unix::fs::symlink(project.join("src"), base.join("inner")).unwrap();
        let mut config = shell_server(&base, &[]);
        let folder = |name: &str| McpFolder { path: path_str(&base.join(name)), write: true };
        config.sandbox = Some(McpSandbox { internet: false, folders: vec![folder("code"), folder("link"), folder("inner")] });
        config.offered_in = Some(vec![McpPlace::Ask, McpPlace::Edit]);
        let registry = Arc::new(McpRegistry::new(|_| {}).keeping_in(base.join("data"), Arc::new(NetworkGate::new(false))));
        registry.apply_wait(vec![config.clone()], false);
        let go = std::sync::atomic::AtomicBool::new(false);

        let open = |copy: &Path, mode: &str| {
            let work = ServerWork { copy: copy.to_path_buf(), project: project.clone(), write: mode != "inspect" };
            let Opened { tools, failed } = registry.clone().open(&work, mode, &go);
            assert!(failed.is_empty(), "{failed:?}");
            tools
        };
        let editing = open(&copy, "edit");
        let offered = editing.tools();
        assert_eq!((offered.len(), offered[0].web, offered[0].sandbox.is_some()), (1, false, true));
        let run = |command: String| editing.call("sh__run", &serde_json::json!({ "text": command })).content;
        assert!(run("pwd; cat src/a.txt".into()).contains(&format!("{} the copy", path_str(&copy))));
        for name in ["code/project/src", "link/project/src", "inner"] {
            assert_eq!(run(format!("cat {at}/{name}/a.txt")).trim(), "the copy", "{name}");
            run(format!("echo x > {at}/{name}/{}", name.replace('/', "-")));
        }
        assert_eq!(fs::read_dir(project.join("src")).unwrap().count(), 1, "the project was changed");
        assert_eq!(fs::read_dir(copy.join("src")).unwrap().count(), 4);
        assert!(run(format!("cat {at}/link/beside.txt")).contains("beside it"));
        assert!(run("cat node_modules/dep/index.js; echo x > node_modules/dep/new".into()).contains("a dependency"));
        assert!(!project.join("node_modules/dep/new").exists());

        // Nothing it keeps reaches the server Chat has, or the next run.
        run("echo kept > $HOME/state".into());
        assert!(!base.join("data/mcp/sh/state").exists());
        editing.close();
        assert_eq!(fs::read_dir(base.join("data/mcp/.runs")).unwrap().count(), 0);
        assert!(!editing.call("sh__run", &serde_json::json!({ "text": "echo here" })).ok);

        let reading = open(&project, "inspect");
        let run = |command: String| reading.call("sh__run", &serde_json::json!({ "text": command })).content;
        assert!(run("cat src/a.txt; cat $HOME/state".into()).starts_with("the project"));
        for name in ["code/project/src", "link/project/src", "inner"] {
            run(format!("echo x > {at}/{name}/new"));
        }
        assert_eq!(fs::read_dir(project.join("src")).unwrap().count(), 1, "Inspect changed the project");

        // Switched off in the list, it is no longer called, though it still runs.
        registry.apply(vec![McpServerConfig { enabled: false, ..config }], false);
        assert_eq!(reading.call("sh__run", &serde_json::json!({ "text": "echo here" })).summary, "Not run");
        reading.close();
        assert!(open(&copy, "run").tools().is_empty(), "it is not offered there");
        registry.shutdown();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn stop_does_not_wait_for_a_runs_server_to_start() {
        use crate::coding::OutsideTools;
        if !boxed() {
            return;
        }
        let base = scratch("run-stop");
        let mut config = shell_server(&base, &[]);
        fs::write(base.join("server.sh"), "#!/bin/sh\nsleep 30\n").unwrap();
        config.offered_in = Some(vec![McpPlace::Ask]);
        let registry = Arc::new(McpRegistry::new(|_| {}).keeping_in(base.join("data"), Arc::new(NetworkGate::new(false))));
        registry.apply(vec![config], false);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let later = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            later.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        let work = ServerWork { copy: base.join("notes"), project: base.join("notes"), write: false };
        let started = std::time::Instant::now();
        let opened = registry.clone().open(&work, "inspect", &stop);
        opened.tools.close();
        assert!(started.elapsed() < Duration::from_secs(5) && opened.tools.tools().is_empty());
        registry.shutdown();
        let _ = fs::remove_dir_all(&base);
    }

    /// Through the gateway or not at all. The tests ask nothing of the
    /// internet itself: what it refuses shows that it is there.
    #[test]
    fn a_server_with_internet_has_the_gateway_and_no_other_way_out() {
        if !boxed() {
            return;
        }
        let base = scratch("internet");
        let mut config = shell_server(&base, &[]);
        config.sandbox.as_mut().unwrap().internet = true;
        let (server, result) = started(config, base.join("data"));
        result.unwrap_or_else(|e| panic!("{e}: {:?}", server.state().log));
        let run = |command: &str| server.call("sh__run", &serde_json::json!({ "text": command })).content;

        assert!(run("echo $HTTPS_PROXY $NODE_USE_ENV_PROXY").contains("http://127.0.0.1:3128 1"));
        let devices = run("cat /proc/net/dev");
        assert_eq!(devices.matches(':').count(), 1, "only the box's own loopback: {devices}");
        let here = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = here.local_addr().unwrap().port();
        let ask = base.join("notes/ask");
        fs::write(&ask, format!("CONNECT localhost:{port} HTTP/1.1\r\n\r\n")).unwrap();
        let said = run(&format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/3128; cat {} >&3; cat <&3'", path_str(&ask)));
        assert!(said.contains("403 Forbidden") && said.contains("on this computer"), "{said}");
        assert!(server.state().log.iter().any(|line| line.contains("was refused")), "{:?}", server.state().log);
        assert!(run(&format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}'")).contains("refused"), "this computer's loopback is not the box's");
        assert!(run("bash -c 'exec 3<>/dev/tcp/1.1.1.1/443'").contains("unreachable"));
        let open = run("ls -l /proc/$$/fd");
        assert!(open.contains("pipe:") && !open.contains("socket:"), "nothing of the app's is left open in there: {open}");
        server.stop();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_downloaded_server_runs_without_npx_or_a_network_and_cannot_change_itself() {
        if !boxed() {
            return;
        }
        let base = scratch("package");
        let mut config = shell_server(&base, &[]);
        config.command = "npx".into();
        config.args = vec!["-y".into(), "server".into(), "an argument".into()];
        let (request, _) = crate::mcp_package::read(&config.command, &config.args).unwrap().unwrap();
        let package = crate::mcp_package::place(&base.join("data/mcp-packages/sh"), &request);
        let program = package.join("node_modules/.bin/server");
        for (path, text) in [
            (&program, SHELL_SERVER),
            (&package.join("node_modules/server/package.json"), r#"{"version":"1.2.3","bin":"x.sh"}"#),
            (&package.join("package-lock.json"), r#"{"packages":{"node_modules/server":{"hasInstallScript":true}}}"#),
        ] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        set_mode(&program, 0o755).unwrap();
        crate::mcp_package::settle(&request, &package).unwrap();

        let (server, result) = started(config.clone(), base.join("data"));
        result.unwrap_or_else(|e| panic!("{e}: {:?}", server.state().log));
        assert_eq!(server.state().package.unwrap().version, "1.2.3");
        assert!(server.state().log[0].contains("install script"), "{:?}", server.state().log);
        let run = |command: &str| server.call("sh__run", &serde_json::json!({ "text": command })).content;
        assert!(run("echo $1").contains("an argument"));
        run(&format!("echo x >> {}", path_str(&program)));
        assert_eq!(fs::read_to_string(&program).unwrap(), SHELL_SERVER);
        server.stop();

        // Another version is another download, and Offline means none.
        config.args[1] = "server@2".into();
        let offline = Arc::new(McpServer::new(config).keeping_in(Some(base.join("data")), Arc::new(NetworkGate::new(true))));
        assert_eq!(offline.start(true).unwrap_err(), crate::network::OFFLINE_MESSAGE);
        assert_eq!(offline.state().status, "failed");
        let _ = fs::remove_dir_all(&base);
    }

    /// With a stand-in for uv, which has version 1.0, then 2.0, and fails at any other.
    #[test]
    fn a_server_is_updated_when_asked_and_keeps_its_version_when_that_fails() {
        if !boxed() {
            return;
        }
        let base = scratch("update");
        let mut config = shell_server(&base, &[]);
        fs::create_dir_all(base.join("bin")).unwrap();
        let uv = base.join("bin/uv");
        let script = r#"#!/bin/sh
if [ "$1" = pip ]; then echo mcp-fake==2.0; exit; fi
for spec; do :; done
case "$spec" in mcp-fake) v=1.0 ;; mcp-fake@2.0) v=2.0 ;; *) echo "no $spec" >&2; exit 1 ;; esac
tool="$UV_TOOL_DIR/mcp-fake"
mkdir -p "$tool/lib/python3/site-packages/mcp_fake-$v.dist-info" "$tool/bin" "$UV_TOOL_BIN_DIR"
touch "$tool/bin/python"
sed '1,/^#SERVER$/d' "$0" > "$UV_TOOL_BIN_DIR/mcp-fake"
chmod +x "$UV_TOOL_BIN_DIR/mcp-fake"
exit
#SERVER
"#;
        fs::write(&uv, format!("{script}{SHELL_SERVER}")).unwrap();
        set_mode(&uv, 0o755).unwrap();
        config.command = "uvx".into();
        config.args = vec!["mcp-fake".into(), "--flag".into()];
        config.env = Some(HashMap::from([("PATH".into(), format!("{}:{}", path_str(&base.join("bin")), std::env::var("PATH").unwrap()))]));
        let gate = Arc::new(NetworkGate::new(false));
        let registry = McpRegistry::new(|_| {}).keeping_in(base.join("data"), gate.clone());
        registry.apply_wait(vec![config], false);
        let state = || registry.states().remove(0);
        // Saving does not wait for a download.
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while ["downloading", "starting"].contains(&state().status.as_str()) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(state().status, "ready", "{:?} {:?}", state().error, state().log);
        assert_eq!(state().package.unwrap().version, "1.0");
        assert_eq!(registry.newer_version("sh").unwrap().as_deref(), Some("2.0"));

        assert!(registry.download_version("sh", "3.0").unwrap_err().contains("could not be downloaded"));
        assert!(state().log.iter().any(|line| line.contains("no mcp-fake@3.0")), "{:?}", state().log);
        gate.set_offline(true);
        assert_eq!(registry.newer_version("sh").unwrap_err(), crate::network::OFFLINE_MESSAGE);
        assert_eq!(registry.download_version("sh", "2.0").unwrap_err(), crate::network::OFFLINE_MESSAGE);
        gate.set_offline(false);
        assert_eq!((state().status.as_str(), state().package.unwrap().version.as_str()), ("ready", "1.0"));
        assert!(registry.call(crate::mcp::McpPlace::Chat, "sh__run", &serde_json::json!({ "text": "echo still here" })).content.contains("still here"));

        let configs = registry.download_version("sh", "2.0").unwrap();
        assert_eq!(configs[0].args, ["mcp-fake@2.0", "--flag"]);
        registry.apply_wait(configs, false);
        registry.forget_old_versions("sh");
        assert_eq!((state().status.as_str(), state().package.unwrap().version.as_str()), ("ready", "2.0"));
        assert_eq!(registry.newer_version("sh").unwrap(), None);
        assert_eq!(fs::read_dir(base.join("data/mcp-packages/sh")).unwrap().count(), 1, "the old version is gone");
        registry.shutdown();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_server_that_cannot_be_boxed_is_not_started() {
        if !boxed() {
            return;
        }
        let base = scratch("unboxed");
        let mut config = shell_server(&base, &[]);
        fs::write(&config.command, format!("#!/bin/sh\ntouch {}/ran\n", path_str(&base.join("out")))).unwrap();
        config.sandbox.as_mut().unwrap().folders.push(McpFolder { path: path_str(&base.join("gone")), write: false });
        let (server, result) = started(config.clone(), base.join("data"));
        assert!(result.unwrap_err().contains("is not there"));
        assert_eq!(server.state().status, "failed");
        assert!(!base.join("out/ran").exists());

        config.sandbox = Some(McpSandbox::default());
        config.command = "no-such-server".into();
        assert_eq!(started(config, base.join("data")).1.unwrap_err(), "There is no program called no-such-server on this computer.");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn folders_that_hold_everything_are_not_lent_to_a_server() {
        let base = scratch("lend");
        let (home, data) = (base.join("home"), base.join("home/.config/app"));
        fs::create_dir_all(data.join("mcp/one")).unwrap();
        fs::create_dir_all(home.join("notes")).unwrap();
        std::os::unix::fs::symlink(&home, base.join("link")).unwrap();
        let refused = |dir: &Path| may_lend(dir, &home, &data).unwrap_err();
        assert_eq!(may_lend(&home.join("notes"), &home, &data), Ok(()));
        for dir in [&home, &base, Path::new("/"), &base.join("link")] {
            assert!(refused(dir).contains("whole home folder"), "{}", dir.display());
        }
        for dir in [&data, &home.join(".config"), &data.join("mcp/one")] {
            assert!(refused(dir).contains("own data"), "{}", dir.display());
        }
        for dir in ["/run", "/proc", "/dev", "/sys"] {
            assert!(refused(Path::new(dir)).contains("belongs to the system"), "{dir}");
        }
        assert!(refused(Path::new("notes")).contains("not a full path"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_removed_server_leaves_no_files_and_one_moved_into_the_box_restarts_there() {
        if !boxed() {
            return;
        }
        let base = scratch("moved");
        let inside = shell_server(&base, &[]);
        let outside = McpServerConfig { sandbox: None, ..inside.clone() };
        let registry = McpRegistry::new(|_| {}).keeping_in(base.join("data"), Arc::new(NetworkGate::new(false)));
        registry.apply_wait(vec![outside], false);
        let own = base.join("data/mcp/sh");
        assert!(!own.exists());
        registry.apply_wait(vec![inside.clone()], false);
        assert_eq!(registry.states()[0].status, "ready", "{:?}", registry.states()[0].error);
        assert!(own.exists());
        registry.apply_wait(vec![McpServerConfig { enabled: false, ..inside }], false);
        assert!(own.exists(), "switched off, it keeps its files");
        registry.apply_wait(vec![], false);
        assert!(!own.exists());
        let _ = fs::remove_dir_all(&base);
    }
}
