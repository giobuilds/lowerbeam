//! The box of a coding run on Linux: bubblewrap. What it is for, and what it
//! shares with Windows, is in `sandbox.rs` one level up.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use super::distro::apparmor_restricts_userns;
use crate::coding::GrantTerms;
use crate::process::{command, kill_group, spawn_group, SIGKILL};
use crate::sandbox::{find_node, mask_secrets, path_str, real_home, Probe, SandboxCommand, SandboxResult, DEPS_DIR};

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
    // The last two are where the certificates in /etc/ssl really are on Arch and on openSUSE.
    for dir in ["/lib64", "/lib", "/bin", "/sbin", "/etc/alternatives", "/etc/ld.so.cache", "/etc/resolv.conf", "/etc/ssl", "/etc/pki", "/etc/ca-certificates", "/var/lib/ca-certificates"] {
        if Path::new(dir).exists() {
            push(&mut args, &["--ro-bind", dir, dir]);
        }
    }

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
    use crate::sandbox::{available_for_tests, run_in_sandbox};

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
}
