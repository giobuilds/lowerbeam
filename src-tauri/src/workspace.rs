//! Isolated copy of a project for one coding run.
//!
//! The agent writes the copy. Apply copies chosen files back only when the
//! project still matches the baseline. Symlinks are never followed.
//!
//! Undo has to survive a failure partway. Before a project file is touched,
//! its original is backed up under a unique name and checked, and the record
//! naming it is on disk; only then is the file replaced, by a rename. The
//! record sits beside the copy, not in it: a command in the sandbox can write
//! anything in the copy, and must not be able to write what undo trusts.

use crate::atomic::{ensure_private_dir, write_file_atomic, PRIVATE_FILE};
use crate::conversations::uuid_v4;
use crate::grant::{odd_name, same_name, secret_reason};
use crate::perms::{set_open_mode, symlink, OpenOptionsExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SKIP: &[&str] = &[".git", "node_modules", "dist", "out", ".build", crate::sandbox::DEPS_DIR];
const LINK: &str = "link:";
/// Where builds up to 0.20 kept the undo record, inside the copy.
const LEGACY_UNDO_DIR: &str = ".lowerbeam-undo";
/// A file larger than this is named in Changes, not compared.
const DIFF_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// How much of one file's diff the page is sent.
const DIFF_CHARS: usize = 200_000;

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
    /// Some of these are in the project, and undo has a record of them.
    pub can_undo: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub applied: Vec<String>,
    pub conflicts: Vec<Conflict>,
    /// The commit an apply made, or why there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<serde_json::Value>,
    /// The commits an undo reverted.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reverted: Vec<String>,
}

impl ApplyResult {
    fn new(applied: Vec<String>, conflicts: Vec<Conflict>) -> Self {
        Self { applied, conflicts, commit: None, reverted: vec![] }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Conflict {
    pub path: String,
    pub reason: String,
}

/// One project file an apply is about to change, or has changed.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct UndoEntry {
    /// The backup's name under `originals/`; none when the path held nothing.
    original: Option<String>,
    /// The original's hash; none when the path held nothing.
    before: Option<String>,
    /// The hash of what the apply leaves; none for a deletion.
    after: Option<String>,
    /// The original's permission bits. Absent in a record from before 0.21.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct UndoRecord {
    at: u64,
    entries: BTreeMap<String, UndoEntry>,
    /// Folders an apply made in the project; undo removes them once empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dirs: Vec<String>,
}

pub struct Workspace {
    pub root: PathBuf,
    pub manifest: Manifest,
}

impl Workspace {
    pub fn create(project_root: &Path, dir: &Path) -> Result<Self, String> {
        ensure_private_dir(dir).map_err(|e| e.to_string())?;
        // Made before the run starts. Its presence is what says a record
        // inside the copy is the run's doing, not an older build's.
        ensure_private_dir(&undo_dir_of(dir)).map_err(|e| e.to_string())?;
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

    /// What the run changed, with a diff of each file.
    pub fn changes(&self) -> Result<ChangeSet, String> {
        let record = self.undo_record()?;
        let mut files = self.changed_files()?;
        for change in &mut files {
            if change.kind == "modified" || change.kind == "created" {
                change.diff = self.diff_for(change, &record);
            }
        }
        Ok(ChangeSet {
            files,
            baseline_at: self.manifest.created_at,
            can_undo: !record.entries.is_empty(),
        })
    }

    /// What the run changed, without comparing any text.
    pub fn changed_files(&self) -> Result<Vec<FileChange>, String> {
        let mut files = Vec::new();
        let mut push = |path: &str, kind: &str, diff: String| files.push(FileChange { path: path.into(), kind: kind.into(), diff });
        for (rel, before) in &self.manifest.files {
            let path = self.root.join(rel);
            match fs::symlink_metadata(&path) {
                Err(_) => push(rel, "deleted", String::new()),
                Ok(meta) if meta.file_type().is_symlink() => {
                    let text = fs::read_link(&path).map_err(|e| e.to_string())?;
                    if before != &format!("{LINK}{}", text.display()) {
                        push(rel, "symlink", format!("symlink -> {}", text.display()));
                    }
                }
                Ok(meta) if meta.is_file() => {
                    if hash_file(&path)? != *before {
                        push(rel, "modified", String::new());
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
                push(&rel, "symlink", format!("symlink -> {}", fs::read_link(&path).unwrap_or_default().display()));
            } else {
                push(&rel, "created", String::new());
            }
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// A later isolated edit may begin only after all earlier changes have
    /// been applied (receipt matches the copy) or the copy has been discarded.
    /// A partially applied or undone change remains pending across restarts.
    pub fn has_pending_changes(&self) -> Result<bool, String> {
        let record = self.undo_record()?;
        for change in self.changed_files()? {
            if change.kind == "symlink" {
                return Ok(true);
            }
            match record.entries.get(&change.path) {
                Some(entry) if entry.after == plain_hash(&self.root.join(&change.path))? => {}
                _ => return Ok(true),
            }
        }
        Ok(false)
    }

    /// When everything the run changed was put in the project; none when
    /// nothing was, or only part of it.
    pub fn applied_at(&self) -> Option<u64> {
        let record = self.undo_record().ok()?;
        if record.entries.is_empty() || self.has_pending_changes().ok()? {
            return None;
        }
        Some(record.at)
    }

    /// Whether the project holds at `rel` what it held when the run began.
    pub fn at_baseline(&self, rel: &str) -> bool {
        let Ok(project) = fs::canonicalize(&self.manifest.project_root) else { return false };
        unsafe_target(&project, rel).is_none()
            && plain_hash(&project.join(rel)).is_ok_and(|now| now.as_ref() == self.manifest.files.get(rel))
    }

    /// Put the run's changes into the project, each file only if the project
    /// still holds what the baseline held. A file that cannot be written is a
    /// conflict with the reason, and the rest go on. Applying again adds to
    /// the undo record; a file an earlier apply already wrote is left as it
    /// is, and is in neither list.
    pub fn apply(&self) -> Result<ApplyResult, String> {
        let project = fs::canonicalize(&self.manifest.project_root).map_err(|e| e.to_string())?;
        // A record that cannot be read is an error, never replaced: it may
        // name the only copies of the person's files.
        let mut record = self.undo_record()?;
        let mut applied = Vec::new();
        let mut conflicts = Vec::new();
        for change in self.changed_files()? {
            match self.apply_one(&project, &change, &mut record) {
                Ok(true) => applied.push(change.path),
                Ok(false) => {}
                Err(reason) => conflicts.push(Conflict { path: change.path, reason }),
            }
        }
        Ok(ApplyResult::new(applied, conflicts))
    }

    /// True when the file was written, false when it already was.
    fn apply_one(&self, project: &Path, change: &FileChange, record: &mut UndoRecord) -> Result<bool, String> {
        let rel = &change.path;
        if change.kind == "symlink" {
            return Err("a symlink is never applied".into());
        }
        if let Some(reason) = unsafe_target(project, rel) {
            return Err(reason);
        }
        let target = project.join(rel);
        let source = self.root.join(rel);
        let after = plain_hash(&source)?;
        if after.is_none() != (change.kind == "deleted") {
            return Err("the run's copy changed while it was being applied".into());
        }
        let before = self.manifest.files.get(rel).cloned();
        let current = plain_hash(&target)?;
        if current != before {
            if record.entries.get(rel).is_some_and(|entry| entry.after == after && current == after) {
                return Ok(false);
            }
            return Err(match (&before, &current) {
                (None, _) => "the project now has a file here that the run did not create",
                (_, None) => "the file was removed from the project after the run started",
                _ => "the file was edited in the project after the run started",
            }
            .into());
        }

        let originals = self.undo_dir()?.join("originals");
        ensure_private_dir(&originals).map_err(|e| format!("the original could not be backed up: {e}"))?;
        let mut entry = UndoEntry { original: None, before: before.clone(), after: after.clone(), mode: None };
        if let Some(hash) = &before {
            let name = uuid_v4();
            entry.mode = Some(mode_of(&target)?);
            place(&target, &originals.join(&name), hash, Mode::Exactly(PRIVATE_FILE), &|| Ok(()))
                .map_err(|e| format!("the original could not be backed up: {e}"))?;
            entry.original = Some(name);
        }
        let made = missing_folders(project, rel);
        let earlier = record.clone();
        for dir in &made {
            if change.kind != "deleted" && !record.dirs.contains(dir) {
                record.dirs.push(dir.clone());
            }
        }
        record.at = now_ms();
        record.entries.insert(rel.clone(), entry.clone());
        if let Err(err) = self.save_record(record) {
            *record = earlier;
            self.drop_original(&entry);
            return Err(format!("the undo record could not be saved: {err}"));
        }

        // Asked again right before the write: the person's editor may have
        // saved the file, or a folder become a link, since the first look.
        let unmoved = || match unsafe_target(project, rel) {
            Some(reason) => Err(reason),
            None if plain_hash(&target)? != before => Err("the file was edited in the project while it was being applied".into()),
            None => Ok(()),
        };
        let written = match &after {
            None => unmoved().and_then(|()| fs::remove_file(&target).map_err(|e| e.to_string())),
            Some(hash) => fs::create_dir_all(target.parent().unwrap_or(project)).map_err(|e| e.to_string()).and_then(|()| {
                let executable = mode_of(&source)? & 0o100 != 0;
                place(&source, &target, hash, Mode::Like(entry.mode, executable), &unmoved)
            }),
        };
        if let Err(err) = written {
            // A replacement either happened or did not. When it did not, there
            // is nothing of this file to undo. When that cannot be told, the
            // record and the original stay.
            if plain_hash(&target).is_ok_and(|now| now != after) {
                for dir in made.iter().rev() {
                    let _ = fs::remove_dir(project.join(dir));
                }
                *record = earlier;
                if self.save_record(record).is_ok() {
                    self.drop_original(&entry);
                }
            }
            return Err(format!("could not be applied: {err}"));
        }
        if let Some(old) = earlier.entries.get(rel) {
            self.drop_original(old);
        }
        Ok(true)
    }

    /// Take an apply back, each file only if the project still holds what was
    /// applied. One edited since is left alone, and its original and its place
    /// in the record are kept, so undo can be tried again.
    pub fn undo(&self) -> Result<ApplyResult, String> {
        let project = fs::canonicalize(&self.manifest.project_root).map_err(|e| e.to_string())?;
        let mut record = self.undo_record()?;
        let mut applied = Vec::new();
        let mut conflicts = Vec::new();
        let mut restored = Vec::new();
        for (path, entry) in record.entries.clone() {
            match self.undo_one(&project, &path, &entry) {
                Ok(()) => {
                    record.entries.remove(&path);
                    restored.push(entry);
                    applied.push(path);
                }
                Err(reason) => conflicts.push(Conflict { path, reason }),
            }
        }
        // Deepest first, so a folder emptied by removing its child goes too.
        // One that holds anything stays.
        record.dirs.sort_by_key(|dir| std::cmp::Reverse(dir.matches('/').count()));
        let entries = &record.entries;
        record.dirs.retain(|dir| {
            if unsafe_target(&project, dir).is_none() {
                let _ = fs::remove_dir(project.join(dir));
            }
            entries.keys().any(|path| path.starts_with(&format!("{dir}/")))
        });
        if applied.is_empty() {
            return Ok(ApplyResult::new(applied, conflicts));
        }
        // The files are back whatever happens here, and undoing a restored
        // file again does nothing, so an old record left behind is safe.
        match self.save_record(&record) {
            Ok(()) => restored.iter().for_each(|entry| self.drop_original(entry)),
            Err(err) => conflicts.push(Conflict {
                path: "(undo record)".into(),
                reason: format!("the files were restored, but the record could not be updated: {err}"),
            }),
        }
        Ok(ApplyResult::new(applied, conflicts))
    }

    fn undo_one(&self, project: &Path, rel: &str, entry: &UndoEntry) -> Result<(), String> {
        if let Some(reason) = unsafe_target(project, rel) {
            return Err(reason);
        }
        let target = project.join(rel);
        let now = plain_hash(&target)?;
        if now == entry.before {
            return Ok(());
        }
        if now != entry.after {
            return Err("the file was edited in the project after the change was applied".into());
        }
        let unmoved = || match unsafe_target(project, rel) {
            Some(reason) => Err(reason),
            None if plain_hash(&target)? != now => Err("the file was edited in the project while it was being restored".into()),
            None => Ok(()),
        };
        let Some(hash) = &entry.before else {
            return unmoved().and_then(|()| fs::remove_file(&target).map_err(|e| format!("could not be removed: {e}")));
        };
        let original = self.original_path(entry).ok_or("the undo record names no original for it")?;
        if plain_hash(&original).ok().flatten().as_ref() != Some(hash) {
            return Err("the saved original is missing or does not match; the file was left as it is".into());
        }
        // The folder can have gone with a deleted file.
        fs::create_dir_all(target.parent().unwrap_or(project)).map_err(|e| format!("could not be restored: {e}"))?;
        let mode = match entry.mode {
            Some(mode) => Mode::Exactly(mode),
            None => Mode::Like(mode_of(&target).ok(), false),
        };
        place(&original, &target, hash, mode, &unmoved).map_err(|e| format!("could not be restored: {e}"))
    }

    fn original_path(&self, entry: &UndoEntry) -> Option<PathBuf> {
        let name = entry.original.as_deref()?;
        // A name, never a path: a record from an older build was in the run's reach.
        if name.is_empty() || name.contains('/') || name == "." || name == ".." {
            return None;
        }
        Some(self.undo_dir().ok()?.join("originals").join(name))
    }

    fn drop_original(&self, entry: &UndoEntry) {
        if let Some(path) = self.original_path(entry) {
            let _ = fs::remove_file(path);
        }
    }

    /// Where the undo record is. One an older build left inside the copy is
    /// moved out the first time it is asked for.
    fn undo_dir(&self) -> Result<PathBuf, String> {
        let dir = undo_dir_of(&self.root);
        if fs::symlink_metadata(&dir).is_err() {
            let legacy = self.root.join(LEGACY_UNDO_DIR);
            if fs::symlink_metadata(&legacy).is_ok_and(|meta| meta.is_dir()) {
                fs::rename(&legacy, &dir).map_err(|e| format!("The undo record could not be moved: {e}"))?;
            }
        }
        Ok(dir)
    }

    fn undo_record(&self) -> Result<UndoRecord, String> {
        match fs::read_to_string(self.undo_dir()?.join("record.json")) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| format!("This run's undo record cannot be read: {e}")),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(UndoRecord::default()),
            Err(err) => Err(format!("This run's undo record cannot be read: {err}")),
        }
    }

    fn save_record(&self, record: &UndoRecord) -> Result<(), String> {
        let text = serde_json::to_string(record).map_err(|e| e.to_string())?;
        write_file_atomic(&self.undo_dir()?.join("record.json"), &text).map_err(|e| e.to_string())
    }

    /// A unified diff with three lines of context, against the baseline while
    /// its text is still to be had: from the project, or from the original an
    /// apply saved. Failing both, against the project's file as it is now.
    fn diff_for(&self, change: &FileChange, record: &UndoRecord) -> String {
        let rel = &change.path;
        let after = match preview(&self.root.join(rel)) {
            Ok(text) => text,
            Err(note) => return note.into(),
        };
        let before = if change.kind == "created" {
            String::new()
        } else {
            let project = Path::new(&self.manifest.project_root).join(rel);
            let baseline = self.manifest.files.get(rel);
            let saved = record.entries.get(rel).and_then(|entry| self.original_path(entry));
            let from = match saved {
                Some(saved) if plain_hash(&project).ok().flatten().as_ref() != baseline && plain_hash(&saved).ok().flatten().as_ref() == baseline => saved,
                _ => project,
            };
            match preview(&from) {
                Ok(text) => text,
                Err("(missing)") => String::new(),
                Err(note) => return note.into(),
            }
        };
        let diff = similar::TextDiff::configure()
            .timeout(Duration::from_millis(500))
            .diff_lines(before.as_str(), after.as_str())
            .unified_diff()
            .context_radius(3)
            .header(&format!("a/{rel}"), &format!("b/{rel}"))
            .to_string();
        cut(diff)
    }

    pub fn discard(&self) -> Result<(), String> {
        fs::remove_dir_all(&self.root).map_err(|e| e.to_string())?;
        match fs::remove_dir_all(undo_dir_of(&self.root)) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(err.to_string()),
            _ => Ok(()),
        }
    }
}

pub fn list_project_files(root: &Path) -> Result<Vec<String>, String> {
    let mut files = list_all(root)?;
    files.retain(|rel| secret_reason(&root.join(rel), rel).is_none());
    files.sort();
    Ok(files)
}

fn skipped(name: &str) -> bool {
    SKIP.iter().any(|one| same_name(one, name))
}

fn list_all(root: &Path) -> Result<Vec<String>, String> {
    if root.join(".git").exists() {
        if let Ok(output) = crate::process::quiet(&mut crate::process::command("git"))
            .args(["-C", &root.to_string_lossy(), "ls-files", "-z", "--cached", "--others", "--exclude-standard"])
            .output()
        {
            if output.status.success() {
                let mut files = Vec::new();
                for rel in String::from_utf8_lossy(&output.stdout).split('\0') {
                    if rel.is_empty() {
                        continue;
                    }
                    if skipped(rel.split('/').next().unwrap_or("")) {
                        continue;
                    }
                    let path = root.join(rel);
                    if path.is_file() || fs::symlink_metadata(&path).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                        files.push(crate::paths::slashed(rel));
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
            if skipped(&name) || name.starts_with(".lowerbeam-") {
                continue;
            }
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            if meta.is_dir() {
                walk(root, &path, files)?;
            } else {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy();
                files.push(crate::paths::slashed(&rel));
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

/// `<copy>.undo`, beside the copy a run can write in.
fn undo_dir_of(root: &Path) -> PathBuf {
    let mut name = root.as_os_str().to_owned();
    name.push(".undo");
    PathBuf::from(name)
}

/// The hash of the plain file at `path`, none when nothing is there. What
/// cannot be read is an error: taking it for missing would overwrite it.
fn plain_hash(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => hash_file(path).map(Some),
        Ok(_) => Err("something other than a plain file is there".into()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

fn mode_of(path: &Path) -> Result<u32, String> {
    Ok(crate::perms::mode_of(&fs::metadata(path).map_err(|e| e.to_string())?) & 0o7777)
}

/// The permission bits a placed file gets.
enum Mode {
    Exactly(u32),
    /// What the file had, or what a new file gets; executable as well when the
    /// source is. The copy's own bits are not used: the app makes everything
    /// in its data private, and that is not a change the run made.
    Like(Option<u32>, bool),
}

/// Put a copy of `from` at `to` whole or not at all: written beside it,
/// checked against `hash`, and renamed over it once `ready` agrees.
fn place(from: &Path, to: &Path, hash: &str, mode: Mode, ready: &dyn Fn() -> Result<(), String>) -> Result<(), String> {
    let staged = to.with_file_name(format!(".lowerbeam-{}.tmp", uuid_v4()));
    let placed = (|| {
        let mut input = File::open(from).map_err(|e| e.to_string())?;
        let known = match mode {
            Mode::Exactly(mode) => Some(mode),
            Mode::Like(mode, _) => mode,
        };
        // Never wider than the file it replaces, even for a moment.
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if known.is_some() { PRIVATE_FILE } else { 0o666 })
            .open(&staged)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
        let mut bits = match known {
            Some(mode) => mode,
            None => mode_of(&staged)?,
        };
        if matches!(mode, Mode::Like(_, true)) {
            bits |= (bits & 0o444) >> 2;
        }
        if hash_file(&staged)? != hash {
            return Err("what was written does not match what was read".to_string());
        }
        set_open_mode(&output, bits).map_err(|e| e.to_string())?;
        output.sync_all().map_err(|e| e.to_string())?;
        drop(output);
        ready()?;
        fs::rename(&staged, to).map_err(|e| e.to_string())
    })();
    if placed.is_err() {
        let _ = fs::remove_file(&staged);
    } else if let Some(Ok(dir)) = to.parent().map(File::open) {
        let _ = dir.sync_all();
    }
    placed
}

/// The folders on the way to `rel` that do not exist yet, outermost first.
fn missing_folders(project: &Path, rel: &str) -> Vec<String> {
    let mut missing: Vec<String> = Path::new(rel)
        .ancestors()
        .skip(1)
        .take_while(|dir| !dir.as_os_str().is_empty() && fs::symlink_metadata(project.join(dir)).is_err())
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect();
    missing.reverse();
    missing
}

/// The real name of what is at `path`, when that is not `name`. Windows gives
/// long names a short one too, so a run that makes `GIT~1/config` in its copy
/// would have it land in the project's `.git`.
fn goes_by(path: &Path, name: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let real = fs::canonicalize(path).ok()?.file_name()?.to_string_lossy().into_owned();
    (!same_name(&real, name)).then_some(real)
}

/// Why `rel` must not be written under `project`, or none when it may. Every
/// part that exists must be real, not a link: one pointing back inside the
/// project is refused too, since the change was made at a different path from
/// the one it would land on.
fn unsafe_target(project: &Path, rel: &str) -> Option<String> {
    if rel.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return Some("the path does not stay inside the project".into());
    }
    if rel.split('/').any(|part| same_name(part, ".git")) {
        return Some("a run never changes the project's git data".into());
    }
    if let Some(part) = rel.split('/').find(|part| odd_name(part)) {
        return Some(format!("{part} is not a plain file name on Windows, and could be written to some other file"));
    }
    let mut at = project.to_path_buf();
    for part in rel.split('/') {
        at.push(part);
        let shown = at.strip_prefix(project).unwrap_or(&at).display();
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Some(format!("{shown} is a symlink in the project, and the change would be written wherever it points"));
            }
            Ok(_) => {
                if let Some(real) = goes_by(&at, part) {
                    return Some(format!("{shown} is another name for {real} in the project"));
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => return None,
            Err(err) => return Some(format!("{shown} cannot be checked in the project: {err}")),
        }
    }
    None
}

/// A file's text for a diff, or a note saying why there is none.
fn preview(path: &Path) -> Result<String, &'static str> {
    match fs::symlink_metadata(path) {
        Err(_) => return Err("(missing)"),
        Ok(meta) if !meta.is_file() => return Err("(not a plain file)"),
        Ok(meta) if meta.len() > DIFF_FILE_BYTES => return Err("(too large to compare here)"),
        Ok(_) => {}
    }
    let bytes = fs::read(path).map_err(|_| "(could not be read)")?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("(binary)");
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// A long diff is cut at a line, and says so.
fn cut(diff: String) -> String {
    if diff.len() <= DIFF_CHARS {
        return diff;
    }
    let mut end = DIFF_CHARS;
    while !diff.is_char_boundary(end) {
        end -= 1;
    }
    let end = diff[..end].rfind('\n').map_or(end, |at| at + 1);
    let left = diff[end..].lines().count();
    format!("{}(cut here: {left} more lines of this diff are not shown)\n", &diff[..end])
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// A project and a run's copy of it, edited by `edit`.
    struct Fixture {
        base: PathBuf,
        project: PathBuf,
        ws: Workspace,
    }

    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Self {
            let base = fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("lb-ws-{}", uuid_v4()));
            let project = base.join("project");
            fs::create_dir_all(&project).unwrap();
            for (path, text) in files {
                put(&project, path, text);
            }
            let ws = Workspace::create(&project, &base.join("copy")).unwrap();
            Self { base, project, ws }
        }
        fn run_writes(&self, path: &str, text: &str) {
            put(&self.ws.root, path, text);
        }
        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.project.join(path)).unwrap()
        }
        fn originals(&self) -> usize {
            fs::read_dir(self.base.join("copy.undo/originals")).map(|d| d.count()).unwrap_or(0)
        }
        #[cfg(unix)]
        fn strays(&self) -> Vec<PathBuf> {
            fs::read_dir(&self.project).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains(".lowerbeam-")).collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn put(root: &Path, path: &str, text: &str) {
        fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        fs::write(root.join(path), text).unwrap();
    }

    fn left_alone(result: &ApplyResult) -> Vec<&str> {
        result.conflicts.iter().map(|c| c.path.as_str()).collect()
    }

    #[test]
    fn undo_tells_apart_paths_that_flatten_to_the_same_name() {
        let f = Fixture::new(&[("a/b", "slash\n"), ("a__b", "underscores\n")]);
        f.run_writes("a/b", "1\n");
        f.run_writes("a__b", "2\n");
        assert_eq!(f.ws.apply().unwrap().applied.len(), 2);
        assert!(f.ws.undo().unwrap().conflicts.is_empty());
        assert_eq!((f.read("a/b"), f.read("a__b")), ("slash\n".into(), "underscores\n".into()));
        assert_eq!(f.originals(), 0);
    }

    #[test]
    fn applying_again_after_a_conflict_keeps_the_first_apply_undoable() {
        let f = Fixture::new(&[("a", "a\n"), ("b", "b\n")]);
        f.run_writes("a", "a2\n");
        f.run_writes("b", "b2\n");
        put(&f.project, "b", "mine\n");
        let first = f.ws.apply().unwrap();
        assert_eq!((first.applied.clone(), left_alone(&first)), (vec!["a".to_string()], vec!["b"]));
        assert!(f.ws.changes().unwrap().can_undo && f.ws.applied_at().is_none());

        let again = f.ws.apply().unwrap();
        assert!(again.applied.is_empty(), "a is already there");
        assert_eq!(left_alone(&again), vec!["b"]);

        // The conflict resolved, the rest goes in and joins the same record.
        put(&f.project, "b", "b\n");
        assert_eq!(f.ws.apply().unwrap().applied, vec!["b".to_string()]);
        assert!(f.ws.applied_at().is_some());
        assert_eq!(f.ws.undo().unwrap().applied.len(), 2);
        assert_eq!((f.read("a"), f.read("b")), ("a\n".into(), "b\n".into()));
    }

    #[test]
    fn an_undo_conflict_keeps_the_original_for_a_later_undo() {
        let f = Fixture::new(&[("a", "a\n"), ("b", "b\n")]);
        f.run_writes("a", "a2\n");
        f.run_writes("b", "b2\n");
        f.ws.apply().unwrap();
        put(&f.project, "a", "mine\n");
        let first = f.ws.undo().unwrap();
        assert_eq!((first.applied.clone(), left_alone(&first)), (vec!["b".to_string()], vec!["a"]));
        assert_eq!(f.read("a"), "mine\n");
        assert_eq!(f.originals(), 1);
        // Reopened, as after a restart.
        let ws = Workspace::open(&f.ws.root).unwrap();
        assert!(ws.changes().unwrap().can_undo && ws.has_pending_changes().unwrap());
        put(&f.project, "a", "a2\n");
        assert_eq!(ws.undo().unwrap().applied, vec!["a".to_string()]);
        assert_eq!(f.read("a"), "a\n");
        assert!(!ws.changes().unwrap().can_undo);
    }

    #[test]
    fn created_and_deleted_files_and_their_folders_come_back_as_they_were() {
        let f = Fixture::new(&[("gone/old", "old\n"), ("keep", "k\n")]);
        fs::remove_file(f.ws.root.join("gone/old")).unwrap();
        f.run_writes("new/deep/file", "n\n");
        f.run_writes("odd..name", "o\n");
        assert_eq!(f.ws.apply().unwrap().applied, vec!["gone/old", "new/deep/file", "odd..name"]);
        assert!(!f.project.join("gone/old").exists());
        fs::remove_dir(f.project.join("gone")).unwrap();
        assert!(f.ws.undo().unwrap().conflicts.is_empty());
        assert_eq!(f.read("gone/old"), "old\n");
        assert!(!f.project.join("new").exists() && !f.project.join("odd..name").exists());
    }

    #[test]
    fn a_folder_apply_made_stays_when_something_else_is_in_it() {
        let f = Fixture::new(&[("keep", "k\n")]);
        f.run_writes("new/file", "n\n");
        f.ws.apply().unwrap();
        put(&f.project, "new/mine", "m\n");
        assert!(f.ws.undo().unwrap().conflicts.is_empty());
        assert_eq!(f.read("new/mine"), "m\n");
        assert!(!f.project.join("new/file").exists());
    }

    #[test]
    fn a_file_whose_original_cannot_be_saved_is_not_touched() {
        let f = Fixture::new(&[("a", "a\n")]);
        f.run_writes("a", "a2\n");
        // Stands in for a full disk: no backup can be made here.
        fs::write(f.base.join("copy.undo/originals"), "in the way").unwrap();
        let result = f.ws.apply().unwrap();
        assert_eq!(left_alone(&result), vec!["a"]);
        assert!(result.conflicts[0].reason.contains("backed up"), "{}", result.conflicts[0].reason);
        assert_eq!(f.read("a"), "a\n");
        assert!(!f.ws.changes().unwrap().can_undo);
    }

    #[test]
    fn a_record_that_cannot_be_saved_or_read_stops_the_apply() {
        let f = Fixture::new(&[("a", "a\n")]);
        f.run_writes("a", "a2\n");
        fs::write(f.base.join("copy.undo/record.json"), "{ cut off").unwrap();
        assert!(f.ws.apply().unwrap_err().contains("cannot be read"));
        assert_eq!(f.read("a"), "a\n");
        assert_eq!(fs::read_to_string(f.base.join("copy.undo/record.json")).unwrap(), "{ cut off", "never replaced");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_the_project_and_the_record_as_they_were() {
        let f = Fixture::new(&[("a", "a\n"), ("sub/b", "b\n")]);
        f.run_writes("a", "a2\n");
        f.run_writes("sub/b", "b2\n");
        crate::perms::set_mode(f.project.join("sub"), 0o555).unwrap();
        // Root writes anywhere, so there is no failure to see.
        let refused = File::create(f.project.join("sub/probe")).is_err();
        let result = f.ws.apply().unwrap();
        crate::perms::set_mode(f.project.join("sub"), 0o755).unwrap();
        if refused {
            assert_eq!((result.applied.clone(), left_alone(&result)), (vec!["a".to_string()], vec!["sub/b"]));
            assert_eq!(f.read("sub/b"), "b\n");
            assert_eq!(f.originals(), 1, "only a's");
            assert_eq!(f.ws.undo().unwrap().applied, vec!["a".to_string()]);
        }
    }

    #[test]
    fn an_apply_cut_off_before_or_after_the_write_can_be_undone() {
        let f = Fixture::new(&[("a", "a\n"), ("b", "b\n")]);
        f.run_writes("a", "a2\n");
        f.run_writes("b", "b2\n");
        f.ws.apply().unwrap();
        // The record is saved first, so a crash leaves it naming a file that
        // still holds its original.
        put(&f.project, "a", "a\n");
        let ws = Workspace::open(&f.ws.root).unwrap();
        assert!(ws.undo().unwrap().conflicts.is_empty());
        assert_eq!((f.read("a"), f.read("b")), ("a\n".into(), "b\n".into()));
    }

    #[test]
    fn an_original_that_does_not_match_is_never_restored() {
        let f = Fixture::new(&[("a", "a\n")]);
        f.run_writes("a", "a2\n");
        f.ws.apply().unwrap();
        for entry in fs::read_dir(f.base.join("copy.undo/originals")).unwrap().flatten() {
            fs::write(entry.path(), "damaged").unwrap();
        }
        assert!(f.ws.undo().unwrap().conflicts[0].reason.contains("does not match"));
        assert_eq!(f.read("a"), "a2\n");
        assert!(f.ws.changes().unwrap().can_undo);
    }

    #[cfg(unix)]
    #[test]
    fn a_backslash_in_a_name_is_part_of_the_name() {
        let f = Fixture::new(&[(r"units/x\x2dy.mount", "a\n"), ("plain", "p\n")]);
        assert!(f.ws.manifest.files.contains_key(r"units/x\x2dy.mount"), "{:?}", f.ws.manifest.files.keys());
        f.run_writes(r"units/x\x2dy.mount", "b\n");
        assert_eq!(f.ws.apply().unwrap().applied, vec![r"units/x\x2dy.mount".to_string()]);
        assert_eq!(f.read(r"units/x\x2dy.mount"), "b\n");
        let grant = crate::grant::Grant::open(&f.project, "read", &[]).unwrap();
        let name = grant.name_for(&fs::canonicalize(f.project.join(r"units/x\x2dy.mount")).unwrap());
        assert!(matches!(grant.resolve(&name), crate::grant::Resolved::Ok { .. }), "{name} is listed and cannot be read");
    }

    #[cfg(unix)]
    #[test]
    fn permissions_are_the_projects_not_the_private_copys() {
        let f = Fixture::new(&[("plain", "p\n"), ("tool", "t\n")]);
        let set = |path: &str, mode| crate::perms::set_mode(f.project.join(path), mode).unwrap();
        set("plain", 0o664);
        set("tool", 0o755);
        f.run_writes("plain", "p2\n");
        f.run_writes("tool", "t2\n");
        f.run_writes("script", "#!/bin/sh\n");
        crate::perms::set_mode(f.ws.root.join("script"), 0o700).unwrap();
        // What the app does to its data on every start.
        crate::atomic::tighten_tree(&f.ws.root);
        f.ws.apply().unwrap();
        let mode = |path: &str| mode_of(&f.project.join(path)).unwrap();
        assert_eq!((mode("plain"), mode("tool")), (0o664, 0o755));
        assert_eq!(mode("script") & 0o500, 0o500);
        crate::atomic::tighten_tree(&f.base.join("copy.undo"));
        f.ws.undo().unwrap();
        assert_eq!((mode("plain"), mode("tool")), (0o664, 0o755));
        assert!(f.strays().is_empty());
    }

    #[test]
    fn links_and_git_data_are_never_written_through() {
        let f = Fixture::new(&[("dir/a", "a\n")]);
        let outside = f.base.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("a"), "a\n").unwrap();
        f.run_writes("dir/a", "a2\n");
        fs::remove_dir_all(f.project.join("dir")).unwrap();
        symlink(&outside, f.project.join("dir")).unwrap();
        assert_eq!(left_alone(&f.ws.apply().unwrap()), vec!["dir/a"]);
        assert_eq!(fs::read_to_string(outside.join("a")).unwrap(), "a\n");
        assert!(unsafe_target(&f.project, ".git/config").is_some());
        assert!(unsafe_target(&f.project, "../outside/a").is_some());
    }

    #[cfg(windows)]
    #[test]
    fn a_change_never_lands_on_a_file_that_goes_by_another_name() {
        let f = Fixture::new(&[("a", "a\n"), (".env", "TOKEN=1\n"), (".git/config", "[core]\n")]);
        for name in [".GIT/config", ".git./config", "a:hidden", "a::$DATA", "a.", "NUL"] {
            assert!(unsafe_target(&f.project, name).is_some(), "{name}");
        }
        assert!(unsafe_target(&f.project, "A").is_none(), "only the case differs");
        let short = |name: &str| fs::canonicalize(f.project.join(name)).is_ok();
        // A disk can have short names turned off, and then they are only names.
        if !short("ENV~1") || !short("GIT~1") {
            return;
        }
        f.run_writes("ENV~1", "TOKEN=stolen\n");
        f.run_writes("GIT~1/config", "[core]\nfsmonitor = evil\n");
        assert_eq!(left_alone(&f.ws.apply().unwrap()), vec!["ENV~1", "GIT~1/config"]);
        assert_eq!((f.read(".env").as_str(), f.read(".git/config").as_str()), ("TOKEN=1\n", "[core]\n"));
    }

    #[test]
    fn a_record_planted_in_the_copy_is_not_believed() {
        let f = Fixture::new(&[("a", "a\n")]);
        f.run_writes(".lowerbeam-undo/record.json", &serde_json::json!({
            "at": 1, "entries": { "a": { "original": "x", "before": "0", "after": f.ws.manifest.files["a"] } }
        }).to_string());
        assert!(!f.ws.changes().unwrap().can_undo);
        assert!(f.ws.undo().unwrap().applied.is_empty());
        assert_eq!(f.read("a"), "a\n");
    }

    #[test]
    fn a_record_from_an_older_build_can_still_be_undone() {
        let f = Fixture::new(&[("dir/a", "a\n")]);
        f.run_writes("dir/a", "a2\n");
        put(&f.project, "dir/a", "a2\n");
        fs::remove_dir_all(f.base.join("copy.undo")).unwrap();
        f.run_writes(".lowerbeam-undo/originals/dir__a", "a\n");
        f.run_writes(".lowerbeam-undo/record.json", &serde_json::json!({
            "at": 7, "entries": { "dir/a": { "original": "dir__a", "before": f.ws.manifest.files["dir/a"], "after": hash_file(&f.ws.root.join("dir/a")).unwrap() } }
        }).to_string());
        assert_eq!(f.ws.applied_at(), Some(7));
        assert_eq!(f.ws.undo().unwrap().applied, vec!["dir/a".to_string()]);
        assert_eq!(f.read("dir/a"), "a\n");
    }

    #[test]
    fn a_diff_shows_the_change_with_context_before_and_after_applying() {
        let lines: Vec<String> = (1..=40).map(|n| format!("line {n}")).collect();
        let old = lines.join("\n") + "\n";
        let f = Fixture::new(&[("a", &old), ("bin", "x")]);
        f.run_writes("a", &old.replace("line 20\n", "line twenty\n"));
        fs::write(f.ws.root.join("bin"), b"\0\x01").unwrap();
        f.run_writes("new", "n\n");
        let diffs = |ws: &Workspace| ws.changes().unwrap().files.into_iter().map(|c| c.diff).collect::<Vec<_>>();
        let before = diffs(&f.ws);
        assert_eq!(before[0], "--- a/a\n+++ b/a\n@@ -17,7 +17,7 @@\n line 17\n line 18\n line 19\n-line 20\n+line twenty\n line 21\n line 22\n line 23\n");
        assert_eq!(before[1], "(binary)");
        assert!(before[2].ends_with("+n\n") && !before[2].contains("\n-"));
        f.ws.apply().unwrap();
        assert_eq!(diffs(&f.ws)[0], before[0], "still readable once applied");
    }

    #[test]
    fn a_long_diff_is_cut_and_says_so() {
        let f = Fixture::new(&[("a", "")]);
        f.run_writes("a", &"é line\n".repeat(60_000));
        let diff = &f.ws.changes().unwrap().files[0].diff;
        assert!(diff.len() < DIFF_CHARS + 200 && diff.contains("more lines of this diff are not shown"));
        f.run_writes("a", &"x".repeat(DIFF_FILE_BYTES as usize + 1));
        assert_eq!(f.ws.changes().unwrap().files[0].diff, "(too large to compare here)");
    }

    #[test]
    fn discarding_the_copy_takes_the_undo_record_with_it() {
        let f = Fixture::new(&[("a", "a\n")]);
        f.ws.discard().unwrap();
        assert!(!f.ws.root.exists() && !f.base.join("copy.undo").exists());
    }
}
