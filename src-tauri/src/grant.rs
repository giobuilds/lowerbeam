//! Path confinement for a coding run.
//!
//! Every path a tool receives comes from the model. A path is resolved to
//! what it really names, including symlinks, and only then compared with the
//! project root. `../`, a symlink out, and a root that is itself a symlink
//! all fail a prefix check on the spelling alone.

use std::fs;
use std::path::{Component, Path, PathBuf};

const EXCLUDED: &[&str] = &[".git", "node_modules", "dist", "out", ".build"];
const SECRET_DIRS: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".kube", ".password-store", ".docker"];
const SECRET_NESTED: &[&str] = &[".config/gh", ".config/gcloud"];
const SECRET_FILES: &[&str] = &[".npmrc", ".yarnrc.yml", ".netrc", ".git-credentials", ".pypirc"];

#[derive(Clone, Debug)]
pub struct Grant {
    pub root: PathBuf,
    pub real_root: PathBuf,
    pub mode: String,
    pub also_read: Vec<(PathBuf, PathBuf)>,
}

#[derive(Clone, Debug)]
pub enum Resolved {
    Ok { path: PathBuf, relative: String },
    Err { denied: bool, reason: String },
}

impl Grant {
    pub fn open(root: &Path, mode: &str, also_read: &[PathBuf]) -> Result<Self, String> {
        let root = absolutize(root);
        let real_root = fs::canonicalize(&root).map_err(|_| format!("No such project: {}", root.display()))?;
        if !real_root.is_dir() {
            return Err(format!("Not a directory: {}", root.display()));
        }
        let mut extra = Vec::new();
        for dir in also_read {
            let given = absolutize(dir);
            let real = fs::canonicalize(&given).map_err(|_| format!("No such folder: {}", given.display()))?;
            extra.push((given, real));
        }
        Ok(Self {
            root,
            real_root,
            mode: mode.to_string(),
            also_read: extra,
        })
    }

    pub fn name_for(&self, real: &Path) -> String {
        if let Ok(rel) = real.strip_prefix(&self.real_root) {
            let text = rel.to_string_lossy().replace('\\', "/");
            if text.is_empty() {
                ".".into()
            } else {
                text
            }
        } else {
            real.to_string_lossy().into_owned()
        }
    }

    pub fn resolve(&self, requested: &str) -> Resolved {
        let candidate = if Path::new(requested).is_absolute() {
            PathBuf::from(requested)
        } else {
            self.root.join(requested)
        };
        let real = match fs::canonicalize(&candidate) {
            Ok(path) => path,
            Err(_) => {
                return Resolved::Err {
                    denied: false,
                    reason: format!("No such path: {requested}"),
                }
            }
        };
        if let Some(rel) = inside(&self.real_root, &real) {
            return self.finish_inside(&real, &rel, requested, false);
        }
        for (given, extra_real) in &self.also_read {
            if let Some(rel) = inside(extra_real, &real) {
                let first = rel.split('/').next().unwrap_or("");
                if EXCLUDED.contains(&first) {
                    return Resolved::Err {
                        denied: true,
                        reason: format!("Not part of the grant: {first}/"),
                    };
                }
                if let Some(secret) = secret_reason(&real, &rel) {
                    return Resolved::Err {
                        denied: true,
                        reason: secret,
                    };
                }
                let _ = given;
                return Resolved::Ok {
                    path: real.clone(),
                    relative: real.to_string_lossy().into_owned(),
                };
            }
        }
        let spelled_inside = inside(&self.root, &absolutize(&candidate)).is_some()
            || inside(&self.real_root, &absolutize(&candidate)).is_some();
        Resolved::Err {
            denied: true,
            reason: if spelled_inside {
                format!("{requested} is a link to somewhere outside the project and cannot be read. Nothing inside the project is behind it; answer from the project itself.")
            } else {
                format!(
                    "Outside the project: {requested}. Only files inside the project{} can be read; do not ask for it again.",
                    if self.also_read.is_empty() {
                        ""
                    } else {
                        " and the folders the grant names"
                    }
                )
            },
        }
    }

    pub fn resolve_for_write(&self, requested: &str) -> Resolved {
        if self.mode == "inspect" {
            return Resolved::Err {
                denied: true,
                reason: "This run is read-only.".into(),
            };
        }
        let candidate = if Path::new(requested).is_absolute() {
            PathBuf::from(requested)
        } else {
            self.root.join(requested)
        };
        let name = candidate
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if name.is_empty() || name == "." || name == ".." {
            return Resolved::Err {
                denied: true,
                reason: format!("Not a file path: {requested}"),
            };
        }
        let mut ancestor = candidate.parent().unwrap_or(Path::new("/")).to_path_buf();
        let mut remainder = vec![name.to_string()];
        while !ancestor.exists() {
            if let Some(part) = ancestor.file_name().and_then(|n| n.to_str()) {
                remainder.insert(0, part.to_string());
            }
            let up = ancestor.parent().map(Path::to_path_buf).unwrap_or_else(|| ancestor.clone());
            if up == ancestor {
                return Resolved::Err {
                    denied: true,
                    reason: format!("Cannot place {requested} anywhere."),
                };
            }
            ancestor = up;
        }
        let parent = self.resolve(&ancestor.to_string_lossy());
        let parent_path = match parent {
            Resolved::Ok { path, .. } => path,
            other => return other,
        };
        let mut path = parent_path;
        for part in &remainder {
            path.push(part);
        }
        if let Some(rel) = inside(&self.real_root, &path) {
            let first = rel.split('/').next().unwrap_or("");
            if EXCLUDED.contains(&first) {
                return Resolved::Err {
                    denied: true,
                    reason: format!("Not part of the grant: {first}/"),
                };
            }
            if let Some(secret) = secret_reason(&path, &rel) {
                return Resolved::Err {
                    denied: true,
                    reason: secret,
                };
            }
        }
        if path.exists() {
            if let Ok(real) = fs::canonicalize(&path) {
                if inside(&self.real_root, &real).is_none() {
                    return Resolved::Err {
                        denied: true,
                        reason: format!("{requested} is a link to somewhere outside the project and cannot be written."),
                    };
                }
            }
        }
        let relative = inside(&self.real_root, &path).unwrap_or_else(|| path.to_string_lossy().into_owned());
        Resolved::Ok { path, relative }
    }

    fn finish_inside(&self, real: &Path, rel: &str, requested: &str, _write: bool) -> Resolved {
        let first = rel.split('/').next().unwrap_or("");
        if !rel.is_empty() && EXCLUDED.contains(&first) {
            return Resolved::Err {
                denied: true,
                reason: format!("Not part of the grant: {first}/"),
            };
        }
        if let Some(secret) = secret_reason(real, rel) {
            return Resolved::Err {
                denied: true,
                reason: secret,
            };
        }
        let _ = requested;
        Resolved::Ok {
            path: real.to_path_buf(),
            relative: if rel.is_empty() { ".".into() } else { rel.to_string() },
        }
    }
}

pub fn visible(name: &str) -> bool {
    !EXCLUDED.contains(&name)
}

pub fn visible_at(abs: &Path) -> bool {
    let name = abs.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let parent = abs
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    visible(name) && secret_name(name, parent).is_none()
}

pub fn secret_reason(abs: &Path, rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let parent = if i > 0 { Some(parts[i - 1]) } else { None };
        if let Some(why) = secret_name(part, parent) {
            return Some(format!("Not part of the grant: {why}."));
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let root = PathBuf::from(home).join(".local/share/keyrings");
        if abs == root || abs.starts_with(&root) {
            return Some(format!("Not part of the grant: {} holds credentials.", abs.display()));
        }
    }
    None
}

fn secret_name(name: &str, parent: Option<&str>) -> Option<String> {
    if SECRET_DIRS.contains(&name) {
        return Some(format!("{name} holds credentials"));
    }
    if let Some(parent) = parent {
        let nested = format!("{parent}/{name}");
        if SECRET_NESTED.contains(&nested.as_str()) {
            return Some(format!("{name} holds credentials"));
        }
    }
    if template(name) {
        return None;
    }
    if SECRET_FILES.contains(&name) || name == ".env" || name == ".envrc" || name.starts_with(".env.") {
        return Some(format!("{name} holds credentials"));
    }
    if name.starts_with("id_rsa") || name.starts_with("id_ed25519") || name.starts_with("id_ecdsa") || name.starts_with("id_dsa") {
        return Some(format!("{name} is named like a key or credentials file (id_rsa*) and is kept out by name, test fixtures included"));
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".pem") || lower.ends_with(".key") || lower.ends_with(".p12") || lower.ends_with(".pfx") {
        return Some(format!("{name} is named like a key or credentials file (*.pem, *.key, *.p12 or *.pfx) and is kept out by name, test fixtures included"));
    }
    if lower.contains("credentials") && lower.ends_with(".json") {
        return Some(format!("{name} is named like a key or credentials file (*credentials*.json) and is kept out by name, test fixtures included"));
    }
    None
}

fn template(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains(".example") || lower.contains(".sample") || lower.contains(".template")
}

fn inside(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root).ok().map(|rel| rel.to_string_lossy().replace('\\', "/"))
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize(path)
    } else {
        normalize(&std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")).join(path))
    }
}

fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn temp(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("lb-grant-{label}-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("project/src")).unwrap();
        fs::write(dir.join("project/src/a.ts"), "ok\n").unwrap();
        fs::write(dir.join("outside.txt"), "secret\n").unwrap();
        dir
    }

    #[test]
    fn reads_inside_and_rejects_dotdot_and_symlink_escape() {
        let dir = temp("escape");
        let grant = Grant::open(&dir.join("project"), "inspect", &[]).unwrap();
        match grant.resolve("src/a.ts") {
            Resolved::Ok { relative, .. } => assert_eq!(relative, "src/a.ts"),
            Resolved::Err { reason, .. } => panic!("{reason}"),
        }
        match grant.resolve("../outside.txt") {
            Resolved::Err { denied, reason } => {
                assert!(denied);
                assert!(reason.contains("Outside the project"), "{reason}");
            }
            Resolved::Ok { .. } => panic!("dotdot escaped"),
        }
        symlink(dir.join("outside.txt"), dir.join("project/leak.txt")).unwrap();
        match grant.resolve("leak.txt") {
            Resolved::Err { denied, reason } => {
                assert!(denied);
                assert!(reason.contains("link to somewhere outside"), "{reason}");
            }
            Resolved::Ok { .. } => panic!("symlink escaped"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_cannot_write_and_secrets_are_refused() {
        let dir = temp("secrets");
        fs::write(dir.join("project/.env"), "TOKEN=1\n").unwrap();
        let grant = Grant::open(&dir.join("project"), "inspect", &[]).unwrap();
        match grant.resolve_for_write("src/b.ts") {
            Resolved::Err { denied, reason } => {
                assert!(denied);
                assert!(reason.contains("read-only"));
            }
            Resolved::Ok { .. } => panic!("inspect wrote"),
        }
        match grant.resolve(".env") {
            Resolved::Err { denied, .. } => assert!(denied),
            Resolved::Ok { .. } => panic!("secret readable"),
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
