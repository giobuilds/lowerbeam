//! The project's git, for applying a coding run as a commit.
//!
//! Git is run on the project, never on a run's copy, and only for what a
//! person asked for: committing exactly the files an apply wrote, and a commit
//! that undoes that one. Hooks are never run. A run can change any file in the
//! project it was given, `.husky/pre-commit` included, and a commit made right
//! after the apply would run that file at once, outside the box, before anyone
//! had read it.

use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

/// Long enough to type a signing passphrase.
const GIT_TIMEOUT: Duration = Duration::from_secs(120);

/// What git printed, or the first line of why it failed.
fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut child = crate::process::quiet(&mut crate::process::command("git"))
        .arg("-C")
        .arg(root)
        // Paths are names, not patterns: `[id].tsx` is one file.
        .args(["--literal-pathspecs", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("git could not be run: {e}"))?;
    let (stdout, stderr) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > GIT_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git took too long and was stopped".into());
            }
            None => thread::sleep(Duration::from_millis(5)),
        }
    };
    let (stdout, stderr) = (stdout.join().unwrap_or_default(), stderr.join().unwrap_or_default());
    if status.success() {
        return Ok(stdout);
    }
    let said = if stderr.trim().is_empty() { stdout } else { stderr };
    Err(said.trim().lines().next().unwrap_or("git failed").chars().take(200).collect())
}

fn drain(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

fn with_paths<'a>(args: &[&'a str], paths: &'a [String]) -> Vec<&'a str> {
    args.iter().copied().chain(["--"]).chain(paths.iter().map(String::as_str)).collect()
}

pub fn is_repo(root: &Path) -> bool {
    git(root, &["rev-parse", "--show-toplevel"]).is_ok()
}

/// Which of `paths` differ from HEAD in the project, relative to `root`.
pub fn uncommitted(root: &Path, paths: &[String]) -> Result<Vec<String>, String> {
    if paths.is_empty() {
        return Ok(vec![]);
    }
    // Status names files from the repository's top, which can be above the project.
    let prefix = git(root, &["rev-parse", "--show-prefix"])?.trim_end_matches('\n').to_string();
    let out = git(root, &with_paths(&["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all"], paths))?;
    Ok(out
        .split('\0')
        .filter_map(|line| line.get(3..))
        .map(|path| path.strip_prefix(&prefix).unwrap_or(path).to_string())
        .collect())
}

/// Which of `paths` git ignores, and so would refuse to add.
pub fn ignored(root: &Path, paths: &[String]) -> Result<Vec<String>, String> {
    if paths.is_empty() {
        return Ok(vec![]);
    }
    let out = git(root, &with_paths(&["ls-files", "-z", "--others", "--ignored", "--exclude-standard"], paths))?;
    Ok(out.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect())
}

/// Why a branch called `name` cannot be started, or nothing when it can.
pub fn check_new_branch(root: &Path, name: &str) -> Result<(), String> {
    // `@{-1}` is accepted and means another branch, so the answer has to be the name.
    if git(root, &["check-ref-format", "--branch", name]).map(|out| out.trim() != name).unwrap_or(true) {
        return Err(format!("\"{name}\" is not a valid branch name."));
    }
    match git(root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")]) {
        Ok(_) => Err(format!("A branch named \"{name}\" already exists.")),
        Err(_) => Ok(()),
    }
}

/// Start a new branch at HEAD; the working tree comes along unchanged.
pub fn switch_to_new_branch(root: &Path, name: &str) -> Result<(), String> {
    git(root, &["switch", "-c", name]).map(|_| ())
}

pub fn current_branch(root: &Path) -> Option<String> {
    git(root, &["branch", "--show-current"]).ok().map(|out| out.trim().to_string()).filter(|name| !name.is_empty())
}

/// Commit exactly `paths`, whether created, changed or removed. Whatever else
/// the person had staged stays staged and out of the commit.
pub fn commit_paths(root: &Path, paths: &[String], message: &str) -> Result<String, String> {
    git(root, &with_paths(&["add", "--all"], paths))?;
    git(root, &with_paths(&["commit", "--only", "-m", message], paths))?;
    Ok(git(root, &["rev-parse", "HEAD"])?.trim().to_string())
}

/// Why a commit an apply made cannot be undone from where the project is now.
pub fn check_revertable(root: &Path, sha: &str) -> Result<(), String> {
    git(root, &["merge-base", "--is-ancestor", sha, "HEAD"]).map(|_| ()).map_err(|_| {
        format!(
            "the commit {} is not on the branch the project is on now ({}); switch back to undo it",
            short(sha),
            current_branch(root).unwrap_or_else(|| "a detached HEAD".into())
        )
    })
}

pub struct CommitInfo {
    pub sha: String,
    pub subject: String,
    /// Relative to the project.
    pub paths: Vec<String>,
}

pub fn commit_info(root: &Path, sha: &str) -> Result<CommitInfo, String> {
    let names = git(root, &["show", "--name-only", "--no-renames", "--format=", "--relative", "-z", sha])?;
    Ok(CommitInfo {
        sha: sha.to_string(),
        subject: git(root, &["log", "-1", "--format=%s", sha])?.trim().to_string(),
        paths: names.split('\0').map(|p| p.trim_start_matches('\n')).filter(|p| !p.is_empty()).map(str::to_string).collect(),
    })
}

/// The message of the commit that undoes others once their files are back.
/// Not `git revert` itself, which refuses whenever anything is staged, and
/// would be refusing over work that has nothing to do with the run.
pub fn revert_message(reverted: &[&CommitInfo]) -> String {
    if let [one] = reverted {
        return format!("Revert \"{}\"\n\nThis reverts commit {}.", one.subject, one.sha);
    }
    let lines: Vec<String> = reverted.iter().map(|c| format!("This reverts commit {} (\"{}\").", c.sha, c.subject)).collect();
    format!("Revert {} commits applied by Lowerbeam\n\n{}", reverted.len(), lines.join("\n"))
}

fn short(sha: &str) -> &str {
    sha.get(..7).unwrap_or(sha)
}
