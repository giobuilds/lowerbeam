//! Isolated copy of a project for one coding run.
//!
//! The agent writes the copy. Apply copies chosen files back only when the
//! project still matches the baseline. Symlinks are never followed.

use crate::atomic::{ensure_private_dir, write_file_atomic, PRIVATE_FILE};
use crate::grant::secret_reason;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

const SKIP: &[&str] = &[".git", "node_modules", "dist", "out", ".build", ".lowerbeam-deps"];
const LINK: &str = "link:";
const UNDO_DIR: &str = ".lowerbeam-undo";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub project_root: String,
    pub files: BTreeMap<String, String>,
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    pub kind: String,
    pub diff: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSet {
    pub files: Vec<FileChange>,
    pub baseline_at: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub applied: Vec<String>,
    pub conflicts: Vec<Conflict>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Conflict {
    pub path: String,
    pub reason: String,
}

pub struct Workspace {
    pub root: PathBuf,
    pub manifest: Manifest,
}

impl Workspace {
    pub fn create(project_root: &Path, dir: &Path) -> Result<Self, String> {
        ensure_private_dir(dir).map_err(|e| e.to_string())?;
        let mut files = BTreeMap::new();
        for rel in list_project_files(project_root)? {
            let from = project_root.join(&rel);
            let to = dir.join(&rel);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            copy_nofollow(&from, &to)?;
            let meta = fs::symlink_metadata(&to).map_err(|e| e.to_string())?;
            files.insert(
                rel,
                if meta.file_type().is_symlink() {
                    format!("{LINK}{}", fs::read_link(&to).map_err(|e| e.to_string())?.display())
                } else {
                    hash_file(&from)?
                },
            );
        }
        let manifest = Manifest {
            project_root: project_root.to_string_lossy().into_owned(),
            files,
            created_at: now_ms(),
        };
        write_file_atomic(
            &dir.join(".lowerbeam-baseline.json"),
            &serde_json::to_string(&manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            root: dir.to_path_buf(),
            manifest,
        })
    }

    pub fn open(dir: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(dir.join(".lowerbeam-baseline.json")).map_err(|e| e.to_string())?;
        let manifest: Manifest = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        Ok(Self {
            root: dir.to_path_buf(),
            manifest,
        })
    }

    pub fn changes(&self) -> Result<ChangeSet, String> {
        let mut files = Vec::new();
        for (rel, before) in &self.manifest.files {
            let path = self.root.join(rel);
            match fs::symlink_metadata(&path) {
                Err(_) => files.push(FileChange {
                    path: rel.clone(),
                    kind: "deleted".into(),
                    diff: String::new(),
                }),
                Ok(meta) if meta.file_type().is_symlink() => {
                    let text = fs::read_link(&path).map_err(|e| e.to_string())?;
                    if before != &format!("{LINK}{}", text.display()) {
                        files.push(FileChange {
                            path: rel.clone(),
                            kind: "symlink".into(),
                            diff: format!("symlink -> {}", text.display()),
                        });
                    }
                }
                Ok(meta) if meta.is_file() => {
                    if hash_file(&path)? != *before {
                        files.push(FileChange {
                            path: rel.clone(),
                            kind: "modified".into(),
                            diff: diff_for(&self.manifest.project_root, &self.root, rel, true)?,
                        });
                    }
                }
                _ => {}
            }
        }
        for rel in walk_copy(&self.root)? {
            if self.manifest.files.contains_key(&rel) || rel.starts_with(".lowerbeam-") {
                continue;
            }
            let path = self.root.join(&rel);
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                files.push(FileChange {
                    path: rel.clone(),
                    kind: "symlink".into(),
                    diff: format!("symlink -> {}", fs::read_link(&path).unwrap_or_default().display()),
                });
            } else {
                files.push(FileChange {
                    path: rel.clone(),
                    kind: "created".into(),
                    diff: diff_for(&self.manifest.project_root, &self.root, &rel, false)?,
                });
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(ChangeSet {
            files,
            baseline_at: self.manifest.created_at,
        })
    }

    pub fn apply(&self) -> Result<ApplyResult, String> {
        let project = fs::canonicalize(&self.manifest.project_root).map_err(|e| e.to_string())?;
        let changes = self.changes()?;
        let mut applied = Vec::new();
        let mut conflicts = Vec::new();
        let undo_dir = self.root.join(UNDO_DIR);
        ensure_private_dir(&undo_dir.join("originals")).map_err(|e| e.to_string())?;
        let mut record = serde_json::json!({ "at": now_ms(), "entries": {} });
        for change in changes.files {
            if change.kind == "symlink" {
                conflicts.push(Conflict {
                    path: change.path,
                    reason: "a symlink is never applied".into(),
                });
                continue;
            }
            if let Some(reason) = unsafe_target(&project, &change.path) {
                conflicts.push(Conflict {
                    path: change.path,
                    reason,
                });
                continue;
            }
            let target = project.join(&change.path);
            let before = self.manifest.files.get(&change.path).cloned();
            let now = hash_file_or_null(&target);
            if now != before && !(before.is_none() && now.is_none()) {
                if change.kind != "created" || now.is_some() {
                    conflicts.push(Conflict {
                        path: change.path.clone(),
                        reason: "the file was edited in the project after the run started".into(),
                    });
                    continue;
                }
            }
            if change.kind == "deleted" {
                if target.exists() {
                    let original = undo_dir.join("originals").join(change.path.replace('/', "__"));
                    if let Some(parent) = original.parent() {
                        fs::create_dir_all(parent).ok();
                    }
                    fs::copy(&target, &original).ok();
                    fs::remove_file(&target).map_err(|e| e.to_string())?;
                }
            } else {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                if let Some(reason) = unsafe_target(&project, &change.path) {
                    conflicts.push(Conflict {
                        path: change.path,
                        reason,
                    });
                    continue;
                }
                if target.exists() {
                    let original = undo_dir.join("originals").join(change.path.replace('/', "__"));
                    fs::copy(&target, &original).ok();
                }
                fs::copy(self.root.join(&change.path), &target).map_err(|e| e.to_string())?;
            }
            record["entries"][&change.path] = serde_json::json!({
                "original": change.path.replace('/', "__"),
                "before": before,
                "after": hash_file_or_null(&target)
            });
            applied.push(change.path);
        }
        let _ = fs::write(
            undo_dir.join("record.json"),
            serde_json::to_vec_pretty(&record).unwrap_or_default(),
        );
        let _ = fs::set_permissions(undo_dir.join("record.json"), std::os::unix::fs::PermissionsExt::from_mode(PRIVATE_FILE));
        Ok(ApplyResult { applied, conflicts })
    }

    pub fn undo(&self) -> Result<ApplyResult, String> {
        let project = fs::canonicalize(&self.manifest.project_root).map_err(|e| e.to_string())?;
        let record_path = self.root.join(UNDO_DIR).join("record.json");
        let Ok(text) = fs::read_to_string(&record_path) else {
            return Ok(ApplyResult {
                applied: vec![],
                conflicts: vec![],
            });
        };
        let record: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut applied = Vec::new();
        let mut conflicts = Vec::new();
        if let Some(entries) = record.get("entries").and_then(|v| v.as_object()) {
            for (path, entry) in entries {
                if let Some(reason) = unsafe_target(&project, path) {
                    conflicts.push(Conflict {
                        path: path.clone(),
                        reason,
                    });
                    continue;
                }
                let target = project.join(path);
                let before = entry.get("before").and_then(|v| v.as_str()).map(str::to_string);
                let after = entry.get("after").and_then(|v| v.as_str()).map(str::to_string);
                let now = hash_file_or_null(&target);
                if now != after && now != before {
                    conflicts.push(Conflict {
                        path: path.clone(),
                        reason: "the file was edited in the project after the change was applied".into(),
                    });
                    continue;
                }
                if now != before {
                    if before.is_none() {
                        let _ = fs::remove_file(&target);
                    } else {
                        let original = self
                            .root
                            .join(UNDO_DIR)
                            .join("originals")
                            .join(path.replace('/', "__"));
                        if original.exists() {
                            fs::copy(&original, &target).map_err(|e| e.to_string())?;
                        }
                    }
                }
                applied.push(path.clone());
            }
        }
        let _ = fs::remove_dir_all(self.root.join(UNDO_DIR));
        Ok(ApplyResult { applied, conflicts })
    }

    pub fn discard(&self) -> Result<(), String> {
        fs::remove_dir_all(&self.root).map_err(|e| e.to_string())
    }
}

pub fn list_project_files(root: &Path) -> Result<Vec<String>, String> {
    let mut files = list_all(root)?;
    files.retain(|rel| secret_reason(&root.join(rel), rel).is_none());
    files.sort();
    Ok(files)
}

fn list_all(root: &Path) -> Result<Vec<String>, String> {
    if root.join(".git").exists() {
        if let Ok(output) = Command::new("git")
            .args(["-C", &root.to_string_lossy(), "ls-files", "-z", "--cached", "--others", "--exclude-standard"])
            .output()
        {
            if output.status.success() {
                let mut files = Vec::new();
                for rel in String::from_utf8_lossy(&output.stdout).split('\0') {
                    if rel.is_empty() {
                        continue;
                    }
                    if SKIP.contains(&rel.split('/').next().unwrap_or("")) {
                        continue;
                    }
                    let path = root.join(rel);
                    if path.is_file() || fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                        files.push(rel.replace('\\', "/"));
                    }
                }
                return Ok(files);
            }
        }
    }
    walk_copy(root)
}

fn walk_copy(root: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    fn walk(root: &Path, dir: &Path, files: &mut Vec<String>) -> Result<(), String> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => return Ok(()),
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if SKIP.contains(&name.as_ref()) || name.starts_with(".lowerbeam-") {
                continue;
            }
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.is_dir() {
                walk(root, &path, files)?;
            } else {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                files.push(rel);
            }
        }
        Ok(())
    }
    walk(root, root, &mut files)?;
    Ok(files)
}

fn copy_nofollow(from: &Path, to: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(from).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(from).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(to);
        symlink(target, to).map_err(|e| e.to_string())?;
        return Ok(());
    }
    fs::copy(from, to).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn hash_file_or_null(path: &Path) -> Option<String> {
    if !path.exists() {
        None
    } else {
        hash_file(path).ok()
    }
}

fn unsafe_target(project: &Path, rel: &str) -> Option<String> {
    if rel.contains("..") || Path::new(rel).is_absolute() {
        return Some("path escapes the project".into());
    }
    let target = project.join(rel);
    if let Ok(real) = fs::canonicalize(target.parent().unwrap_or(project)) {
        if real.strip_prefix(project).is_err() {
            return Some("a parent folder is a link outside the project".into());
        }
    }
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if meta.file_type().is_symlink() {
            return Some("the target is a symlink".into());
        }
    }
    None
}

fn diff_for(project: &str, copy: &Path, rel: &str, had_before: bool) -> Result<String, String> {
    let after = fs::read_to_string(copy.join(rel)).unwrap_or_else(|_| "(binary)".into());
    let before = if had_before {
        fs::read_to_string(Path::new(project).join(rel)).unwrap_or_default()
    } else {
        String::new()
    };
    if after == "(binary)" {
        return Ok("(binary)".into());
    }
    let mut diff = format!("--- a/{rel}\n+++ b/{rel}\n");
    for line in before.lines() {
        diff.push('-');
        diff.push_str(line);
        diff.push('\n');
    }
    for line in after.lines() {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    Ok(diff)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Read a file only when it stays inside `root` after resolving links.
pub fn read_confined(root: &Path, requested: &str) -> Result<String, String> {
    let grant = crate::grant::Grant::open(root, "inspect", &[])?;
    match grant.resolve(requested) {
        crate::grant::Resolved::Ok { path, .. } => fs::read_to_string(path).map_err(|e| e.to_string()),
        crate::grant::Resolved::Err { reason, .. } => Err(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn workspace_copies_and_apply_stays_inside_the_project() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lb-ws-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let project = base.join("project");
        fs::create_dir_all(project.join("src")).unwrap();
        fs::write(project.join("src/a.ts"), "export const a = 1\n").unwrap();
        fs::write(base.join("outside.txt"), "nope\n").unwrap();
        let ws = Workspace::create(&project, &base.join("copy")).unwrap();
        assert!(ws.manifest.files.contains_key("src/a.ts"));
        fs::write(ws.root.join("src/a.ts"), "export const a = 2\n").unwrap();
        let changes = ws.changes().unwrap();
        assert_eq!(changes.files[0].kind, "modified");
        let applied = ws.apply().unwrap();
        assert_eq!(applied.applied, vec!["src/a.ts".to_string()]);
        assert_eq!(fs::read_to_string(project.join("src/a.ts")).unwrap(), "export const a = 2\n");
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn confined_read_rejects_dotdot_and_symlink_escape() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lb-ws-read-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let project = base.join("project");
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("note.txt"), "inside\n").unwrap();
        fs::write(base.join("secret.txt"), "outside\n").unwrap();
        symlink(base.join("secret.txt"), project.join("leak.txt")).unwrap();
        assert_eq!(read_confined(&project, "note.txt").unwrap(), "inside\n");
        assert!(read_confined(&project, "../secret.txt").unwrap_err().contains("Outside"));
        assert!(read_confined(&project, "leak.txt").unwrap_err().contains("link"));
        let _ = fs::remove_dir_all(&base);
    }
}
