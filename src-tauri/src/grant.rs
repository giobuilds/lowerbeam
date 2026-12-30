//! Path confinement for a coding run.
//!
//! Every path a tool receives comes from the model. A path is resolved to
//! what it really names, including symlinks, and only then compared with the
//! project root. `../`, a symlink out, and a root that is itself a symlink
//! all fail a prefix check on the spelling alone.
//!
//! Windows has more spellings. `.ENV`, `.env.`, `.env::$DATA` and the short
//! name `ENV~1` can all open `.env`. Resolving gives back the real name of what
//! exists, names are compared without case there, and a name that could mean
//! some other file is refused.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

const EXCLUDED: &[&str] = &[".git", "node_modules", "dist", "out", ".build"];
const SECRET_DIRS: &[&str] = &[".ssh", ".gnupg", ".aws", ".azure", ".kube", ".password-store", ".docker"];
const SECRET_NESTED: &[&str] = &[".config/gh", ".config/gcloud"];
/// `secrets.*` is kept out for data formats only: a `secrets.ts` that loads them is code a task may need.
const SECRET_DATA: &[&str] = &["json", "yaml", "yml", "toml", "ini", "env", "txt", "conf", "cfg", "properties", "xml"];
const SECRET_FILES: &[&str] = &[".npmrc", ".yarnrc.yml", ".netrc", ".git-credentials", ".pypirc"];

#[cfg(unix)]
const KEYRINGS: &str = ".local/share/keyrings";
/// Where Windows and programs on it keep passwords and keys, in `AppData`.
#[cfg(windows)]
const KEYRINGS: &[&str] = &[
    "Roaming/Microsoft/Credentials", "Roaming/Microsoft/Protect", "Roaming/Microsoft/Vault", "Roaming/Microsoft/Crypto",
    "Local/Microsoft/Credentials", "Local/Microsoft/Vault", "Roaming/gcloud", "Roaming/GitHub CLI", "Roaming/gnupg",
];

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
            let text = crate::paths::slashed(&rel.to_string_lossy());
            if text.is_empty() {
                ".".into()
            } else {
                text
            }
        } else {
            crate::paths::shown(real).to_string_lossy().into_owned()
        }
    }

    /// Whether a path names another computer or a device. Only looking for such
    /// a file makes Windows sign in to that computer as the person, so it is
    /// refused before anything looks. A project on a share is still read.
    fn names_elsewhere(&self, requested: &str) -> bool {
        let path = Path::new(requested);
        let Some(Component::Prefix(prefix)) = path.components().next() else { return false };
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return false;
        }
        let path = normalize(path);
        let mut roots = [&self.root, &self.real_root].into_iter().chain(self.also_read.iter().flat_map(|(given, real)| [given, real]));
        !roots.any(|root| path.starts_with(root))
    }

    pub fn resolve(&self, requested: &str) -> Resolved {
        if self.names_elsewhere(requested) {
            return Resolved::Err {
                denied: true,
                reason: format!("{requested} is on another computer or is a device, and cannot be read. Only files inside the project can be."),
            };
        }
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
            return self.finish_inside(&real, &rel);
        }
        for (given, extra_real) in &self.also_read {
            if let Some(rel) = inside(extra_real, &real) {
                let first = rel.split('/').next().unwrap_or("");
                if !visible(first) {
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
                    relative: crate::paths::shown(&real).to_string_lossy().into_owned(),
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
        if self.names_elsewhere(requested) {
            return Resolved::Err {
                denied: true,
                reason: format!("{requested} is outside the project and cannot be written."),
            };
        }
        // `..` is flattened first, so a path through a folder that does not
        // exist lands where it says and is checked there.
        let candidate = normalize(&self.root.join(requested));
        let outside = || Resolved::Err {
            denied: true,
            reason: format!("{requested} is outside the project and cannot be written."),
        };
        let link_out = || Resolved::Err {
            denied: true,
            reason: format!("{requested} is a link to somewhere outside the project and cannot be written."),
        };
        // Walk up to the nearest name that is there. A link counts as there
        // even when what it points to is not: writing through it would make it.
        let mut ancestor = candidate.clone();
        let mut remainder = Vec::new();
        while fs::symlink_metadata(&ancestor).is_err() {
            let (Some(name), Some(up)) = (ancestor.file_name(), ancestor.parent()) else {
                return Resolved::Err {
                    denied: true,
                    reason: format!("Cannot place {requested} anywhere."),
                };
            };
            remainder.insert(0, name.to_os_string());
            ancestor = up.to_path_buf();
        }
        let Ok(mut path) = fs::canonicalize(&ancestor) else {
            return link_out();
        };
        path.extend(&remainder);
        // Only the project is written. An extra folder is lent to be read.
        let Some(rel) = inside(&self.real_root, &path) else {
            let spelled_inside = inside(&self.root, &candidate).or_else(|| inside(&self.real_root, &candidate)).is_some();
            return if spelled_inside { link_out() } else { outside() };
        };
        if rel.is_empty() {
            return Resolved::Err {
                denied: true,
                reason: format!("Not a file path: {requested}"),
            };
        }
        self.finish_inside(&path, &rel)
    }

    fn finish_inside(&self, real: &Path, rel: &str) -> Resolved {
        let first = rel.split('/').next().unwrap_or("");
        if !rel.is_empty() && !visible(first) {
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
        Resolved::Ok {
            path: real.to_path_buf(),
            relative: if rel.is_empty() { ".".into() } else { rel.to_string() },
        }
    }
}

pub fn visible(name: &str) -> bool {
    !EXCLUDED.iter().any(|one| same_name(one, name))
}

/// Whether two names are one file in the same folder.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || (cfg!(windows) && a.to_lowercase() == b.to_lowercase())
}

/// Whether Windows could take `name` for some other file or for a device:
/// `a:b` is a hidden part of `a`, dots and spaces at the end are dropped, and
/// `NUL.txt` is not a file.
pub fn odd_name(name: &str) -> bool {
    if !cfg!(windows) || name == "." || name == ".." {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|port| {
        stem.strip_prefix(port).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)))
    });
    name.contains(|c: char| c.is_control() || ":<>\"|?*".contains(c))
        || name.ends_with(['.', ' '])
        || numbered
        || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
}

pub fn visible_at(abs: &Path) -> bool {
    let name = abs.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let parent = abs
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str());
    visible(name) && secret_name(name, parent).is_none() && !in_keyrings(abs)
}

pub fn secret_reason(abs: &Path, rel: &str) -> Option<String> {
    let parts: Vec<&str> = rel.split(['/', '\\']).collect();
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if odd_name(part) {
            return Some(format!("Not part of the grant: {part} is not a plain file name on Windows."));
        }
        let parent = if i > 0 { Some(parts[i - 1]) } else { None };
        if let Some(why) = secret_name(part, parent) {
            return Some(format!("Not part of the grant: {why}."));
        }
    }
    in_keyrings(abs).then(|| format!("Not part of the grant: {} holds credentials.", crate::paths::shown(abs).display()))
}

/// Where the desktop keeps its passwords.
#[cfg(windows)]
fn in_keyrings(abs: &Path) -> bool {
    if !abs.components().any(|part| part.as_os_str().eq_ignore_ascii_case("AppData")) {
        return false;
    }
    let Some(home) = crate::paths::home_dir() else { return false };
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let abs = lower(abs);
    // Paths arrive resolved, and the home folder can itself be a link.
    [fs::canonicalize(&home).unwrap_or_default(), home].iter().any(|home| KEYRINGS.iter().any(|dir| abs.starts_with(lower(&home.join("AppData").join(dir)))))
}

/// Where the desktop keeps its passwords.
#[cfg(unix)]
fn in_keyrings(abs: &Path) -> bool {
    let Some(home) = crate::paths::home_dir() else { return false };
    // Paths arrive resolved, and the home folder can itself be a link.
    abs.ancestors().any(|dir| dir.ends_with(KEYRINGS)) && [fs::canonicalize(&home).unwrap_or_default(), home].iter().any(|home| abs.starts_with(home.join(KEYRINGS)))
}

fn secret_name(name: &str, parent: Option<&str>) -> Option<String> {
    if cfg!(windows) {
        // Shown as it is spelled, compared as Windows compares it.
        let lower = name.to_lowercase();
        let named = secret_spelled(&lower, parent.map(str::to_lowercase).as_deref()).map(|why| match why.strip_prefix(&lower) {
            Some(rest) => format!("{name}{rest}"),
            None => why,
        });
        // Git for Windows and curl read `_netrc`, and PuTTY keeps keys in `.ppk`.
        return named.or_else(|| (lower == "_netrc" || lower.ends_with(".ppk")).then(|| format!("{name} holds credentials")));
    }
    secret_spelled(name, parent)
}

fn secret_spelled(name: &str, parent: Option<&str>) -> Option<String> {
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
    if lower.strip_prefix("secrets.").is_some_and(|ext| SECRET_DATA.contains(&ext)) {
        return Some(format!("{name} is named like a key or credentials file (secrets.*) and is kept out by name, test fixtures included"));
    }
    None
}

/// `.env.example`, `secrets.sample.json`: a whole part of the name, so `server.example-corp.key` is still a key.
fn template(name: &str) -> bool {
    name.split('.').skip(1).any(|part| ["example", "sample", "template"].iter().any(|word| part.eq_ignore_ascii_case(word)))
}

fn inside(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root).ok().map(|rel| crate::paths::slashed(&rel.to_string_lossy()))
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
    use crate::perms::symlink;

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

    fn put(root: &Path, rel: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "needle\n").unwrap();
    }

    fn denied(result: Resolved, what: &str) -> String {
        match result {
            Resolved::Err { denied: true, reason } => reason,
            other => panic!("{what} was not refused: {other:?}"),
        }
    }

    fn allowed(result: Resolved, what: &str) -> (PathBuf, String) {
        match result {
            Resolved::Ok { path, relative } => (path, relative),
            other => panic!("{what} was refused: {other:?}"),
        }
    }

    #[test]
    fn a_path_inside_resolves_by_any_spelling_and_a_missing_one_is_not_a_denial() {
        let dir = temp("inside");
        let project = dir.join("project");
        symlink(&project, dir.join("alias")).unwrap();
        let grant = Grant::open(&dir.join("alias"), "inspect", &[]).unwrap();
        for spelled in ["src/a.ts".to_string(), "./src/../src/a.ts".into(), project.join("src/a.ts").display().to_string(), dir.join("alias/src/a.ts").display().to_string()] {
            assert_eq!(allowed(grant.resolve(&spelled), &spelled).1, "src/a.ts");
        }
        assert_eq!(allowed(grant.resolve("."), ".").1, ".");
        assert!(matches!(grant.resolve("src/nope.ts"), Resolved::Err { denied: false, .. }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_way_out_of_the_project_is_refused() {
        let dir = temp("ways-out");
        let project = dir.join("project");
        put(&dir, "outside/secret.txt");
        put(&dir, "project-two/a.txt");
        put(&project, ".git/HEAD");
        put(&project, "node_modules/dep/index.js");
        symlink(dir.join("outside"), project.join("src/dir")).unwrap();
        let grant = Grant::open(&project, "edit", &[]).unwrap();
        let absolute = dir.join("outside/secret.txt").display().to_string();
        let sibling = dir.join("project-two/a.txt").display().to_string();
        for path in ["../outside/secret.txt", &absolute, &sibling, "src/dir/secret.txt", ".git/HEAD", "node_modules/dep/index.js"] {
            denied(grant.resolve(path), path);
            denied(grant.resolve_for_write(path), path);
        }
        for path in ["../outside/new.txt", "src/dir/new.txt", "src/dir/deep/new.txt", ".git/hooks/pre-commit", "nope/../.git/config", "nope/../../outside/new.txt", ".."] {
            denied(grant.resolve_for_write(path), path);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn credentials_are_refused_by_name_and_templates_are_not() {
        let dir = temp("names");
        let project = dir.join("project");
        let secrets = [
            ".ssh/id_ed25519", ".env", ".envrc", "sub/.env.local", ".env.example-corp", "config/.aws/credentials", ".npmrc", ".yarnrc.yml", ".netrc",
            ".git-credentials", ".pypirc", ".docker/config.json", "home/.config/gh/hosts.yml", "home/.config/gcloud/credentials.db", "keys/id_rsa",
            "keys/id_ed25519.pub", "keys/id_ecdsa", "tls/server.pem", "tls/server.KEY", "tls/server.example-corp.key", "tls/client.p12", "tls/client.pfx",
            "gcp-credentials.json", "config/secrets.json", "config/secrets.yaml", "config/secrets.yml", "Secrets.toml", "secrets.env",
        ];
        let open = [
            ".env.example", ".env.sample", ".env.template", "config/secrets.example.json", "src/secrets.ts", "src/secrets.py", "home/.config/other/settings.json",
        ];
        for rel in secrets.iter().chain(&open) {
            put(&project, rel);
        }
        let grant = Grant::open(&project, "edit", &[]).unwrap();
        for rel in secrets {
            denied(grant.resolve(rel), rel);
            denied(grant.resolve_for_write(rel), rel);
        }
        for rel in open {
            assert_eq!(allowed(grant.resolve(rel), rel).1, rel);
        }
        assert!(denied(grant.resolve(".ssh/id_ed25519"), "key").contains(".ssh holds credentials"));
        assert!(denied(grant.resolve("tls/server.pem"), "pem").contains("test fixtures included"));
        assert!(!visible_at(&project.join("home/.config/gh")));
        assert!(!visible_at(&project.join("config/secrets.json")));
        assert!(visible_at(&project.join("home/.config/other")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_is_written_only_where_it_may_be() {
        let dir = temp("links");
        let project = dir.join("project");
        put(&project, ".env");
        put(&project, ".git/config");
        fs::create_dir_all(dir.join("outside")).unwrap();
        // A link to something that does not exist yet: writing to it would make it.
        symlink(dir.join("outside/new.txt"), project.join("src/dangling")).unwrap();
        symlink(dir.join("outside/newdir"), project.join("src/dangling-dir")).unwrap();
        symlink(project.join(".env"), project.join("src/settings")).unwrap();
        symlink(project.join(".git/config"), project.join("src/gitconfig")).unwrap();
        symlink(project.join("src/a.ts"), project.join("src/alias.ts")).unwrap();
        let grant = Grant::open(&project, "edit", &[]).unwrap();
        for path in ["src/dangling", "src/dangling-dir/x.txt", "src/settings", "src/gitconfig"] {
            denied(grant.resolve_for_write(path), path);
        }
        for path in ["src/settings", "src/gitconfig"] {
            denied(grant.resolve(path), path);
        }
        assert_eq!(allowed(grant.resolve_for_write("src/alias.ts"), "alias").1, "src/a.ts");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_file_goes_where_its_path_says() {
        let dir = temp("new-file");
        let project = fs::canonicalize(dir.join("project")).unwrap();
        let grant = Grant::open(&project, "edit", &[]).unwrap();
        for (asked, lands) in [("src/new.ts", "src/new.ts"), ("deep/er/new.ts", "deep/er/new.ts"), ("nope/../b.txt", "b.txt")] {
            let (path, relative) = allowed(grant.resolve_for_write(asked), asked);
            assert_eq!((path, relative.as_str()), (project.join(lands), lands));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_extra_folder_is_read_and_never_written() {
        let dir = temp("extra");
        let project = dir.join("project");
        let also = crate::paths::shown(&fs::canonicalize(&dir).unwrap()).join("also");
        for rel in ["lib/shared.ts", "node_modules/x.js", ".env"] {
            put(&also, rel);
        }
        let grant = Grant::open(&project, "edit", &[also.clone()]).unwrap();
        let shared = also.join("lib").join("shared.ts").display().to_string();
        assert_eq!(allowed(grant.resolve(&shared), "shared").1, shared);
        assert_eq!(grant.name_for(&also.join("lib").join("shared.ts")), shared);
        denied(grant.resolve(&also.join("node_modules/x.js").display().to_string()), "its dependencies");
        denied(grant.resolve(&also.join(".env").display().to_string()), "its credentials");
        assert!(denied(grant.resolve("../outside.txt"), "outside").contains("folders the grant names"));
        for rel in ["lib/shared.ts", "lib/new.ts", "new/new.ts"] {
            denied(grant.resolve_for_write(&also.join(rel).display().to_string()), rel);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn windows_own_passwords_are_not_listed_or_searched() {
        let home = crate::paths::home_dir().unwrap();
        for dir in ["AppData/Roaming/Microsoft/Credentials", "appdata/local/microsoft/vault/x", "AppData/Roaming/GitHub CLI/hosts.yml"] {
            assert!(!visible_at(&home.join(dir)), "{dir}");
            assert!(!visible_at(&fs::canonicalize(&home).unwrap().join(dir)), "{dir}");
        }
        assert!(visible_at(&home.join("AppData/Roaming/Microsoft/Windows")));
        assert!(visible_at(Path::new(r"C:\work\AppData\Roaming\Microsoft\Vault")));
    }

    /// Every way Windows has of spelling a name that is kept out.
    #[cfg(windows)]
    #[test]
    fn another_spelling_of_a_kept_out_name_is_refused_too() {
        let dir = temp("spelling");
        let project = dir.join("project");
        for rel in [".env", ".git/config", "node_modules/dep/index.js", ".ssh/known", "src/_netrc", "src/login.PPK"] {
            put(&project, rel);
        }
        let grant = Grant::open(&project, "edit", &[]).unwrap();
        for path in [
            ".ENV", ".env.", ".env ", ".env::$DATA", ".env:hidden", "ENV~1", ".GIT/config", ".Git\\config", ".git./config", ".git::$INDEX_ALLOCATION/config",
            "GIT~1/config", "NODE_MODULES/dep/index.js", ".SSH/known", "src/../.ENV", "src/_netrc", "src/login.PPK",
        ] {
            for resolved in [grant.resolve(path), grant.resolve_for_write(path)] {
                // A disk can have short names turned off, and then there is no such file.
                let what = match resolved {
                    Resolved::Ok { path, .. } => path,
                    Resolved::Err { .. } => continue,
                };
                assert!(path.contains('~') && !what.exists(), "{path} gave {}", what.display());
            }
        }
        for path in [".ENV", ".Env.local", ".GIT/hooks/pre-commit", ".Ssh/id", "sub/.NPMRC", "Dist/x", "src/a.ts:hidden", "src/new.ts::$DATA", "src/new.ts.", "src/new.ts ", "NUL", "src/aux.txt", "com1", "LPT¹.log"] {
            denied(grant.resolve_for_write(path), path);
        }
        assert!(denied(grant.resolve(".ENV"), ".ENV").to_lowercase().contains(".env holds credentials"));
        for path in ["src/console.ts", "src/common.ts", "src/auxiliary.ts", "src/com10.ts"] {
            allowed(grant.resolve_for_write(path), path);
        }
        // What is there is known by its real name, however it was asked for.
        for path in ["SRC/A.TS", "src/a.ts::$DATA"] {
            assert_eq!(allowed(grant.resolve_for_write(path), path).1, "src/a.ts");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    /// Looking would sign in to the other computer, so the answer has to come
    /// at once and has to be a refusal, not "no such path".
    #[cfg(windows)]
    #[test]
    fn a_path_on_another_computer_is_refused_without_looking() {
        let dir = temp("unc");
        let grant = Grant::open(&dir.join("project"), "edit", &[]).unwrap();
        let started = std::time::Instant::now();
        for path in [r"\\192.0.2.1\share\a", "//192.0.2.1/share/a", r"\\?\UNC\192.0.2.1\share\a", r"\\.\PhysicalDrive0", r"\\.\pipe\x"] {
            denied(grant.resolve(path), path);
            denied(grant.resolve_for_write(path), path);
        }
        assert!(started.elapsed().as_millis() < 500, "{:?}", started.elapsed());
        let inside = fs::canonicalize(dir.join("project/src/a.ts")).unwrap().display().to_string();
        allowed(grant.resolve(&inside), &inside);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_desktops_passwords_are_not_listed_or_searched() {
        let home = crate::paths::home_dir().unwrap();
        assert!(!visible_at(&home.join(".local/share/keyrings")));
        assert!(!visible_at(&home.join(".local/share/keyrings/login.keyring")));
        assert!(visible_at(Path::new("/srv/project/keyrings")));
        assert!(visible_at(Path::new("/srv/project/.local/share/keyrings")));
    }
}
