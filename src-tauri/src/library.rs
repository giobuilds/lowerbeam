//! Safe model-library deletes, matching Electron's `library.ts`.
//!
//! A path the scan did not return is refused. A symlink's target is removed
//! only when nothing else in the library still points at it, and only when
//! that target sits inside a folder the app was already willing to scan.

use crate::gguf::later_shards;
use std::fs;
use std::path::{Path, PathBuf};

/// Unlink one library path. Returns the bytes freed. The app removes through
/// `remove_model_and_projector`; this is the single-file form the tests use.
#[cfg(test)]
pub fn remove_model_file(target: &str, library_paths: &[String], roots: &[PathBuf]) -> Result<u64, String> {
    if !library_paths.iter().any(|path| path == target) {
        return Err("That file is not in the model library.".into());
    }
    unlink_known(target, library_paths, roots)
}

#[derive(Debug, Clone)]
pub struct RemovableModel {
    pub path: String,
    pub projector_path: Option<String>,
}

/// Remove a model and the vision projector paired with it.
pub fn remove_model_and_projector(
    model_path: &str,
    models: &[RemovableModel],
    roots: &[PathBuf],
) -> Result<u64, String> {
    let model = models
        .iter()
        .find(|entry| entry.path == model_path)
        .ok_or_else(|| "That file is not in the model library.".to_string())?;
    let model_paths: Vec<String> = models.iter().map(|entry| entry.path.clone()).collect();
    // A split model is listed by its first part. The others are of no use
    // without it, and are not listed anywhere they could be deleted from.
    let others = later_shards(Path::new(model_path));
    let mut freed = unlink_known(model_path, &model_paths, roots)?;
    if !others.is_empty() {
        // Another copy of the model may link to the same parts.
        let kept: Vec<String> = model_paths
            .iter()
            .filter(|path| *path != model_path)
            .flat_map(|path| later_shards(Path::new(path)))
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        for shard in others {
            freed += unlink_known(&shard.to_string_lossy(), &kept, roots)?;
        }
    }
    let Some(projector) = model.projector_path.as_deref() else {
        return Ok(freed);
    };
    let still_paired = models
        .iter()
        .any(|entry| entry.path != model_path && entry.projector_path.as_deref() == Some(projector));
    if still_paired {
        return Ok(freed);
    }
    let other_projectors: Vec<String> = models
        .iter()
        .filter(|entry| entry.path != model_path)
        .filter_map(|entry| entry.projector_path.clone())
        .collect();
    match unlink_known(projector, &other_projectors, roots) {
        Ok(bytes) => {
            freed += bytes;
            Ok(freed)
        }
        Err(err) if err.contains("No such file") || err.contains("os error 2") => Ok(freed),
        Err(err) => Err(err),
    }
}

fn unlink_known(target: &str, holders: &[String], roots: &[PathBuf]) -> Result<u64, String> {
    let path = Path::new(target);
    let followed = fs::metadata(path).map_err(|e| e.to_string())?;
    let link = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    let resolved = fs::canonicalize(path).map_err(|e| e.to_string())?;
    fs::remove_file(path).map_err(|e| e.to_string())?;
    if !link.file_type().is_symlink() {
        return Ok(followed.len());
    }
    for other in holders {
        if other == target {
            continue;
        }
        if let Ok(real) = fs::canonicalize(other) {
            if real == resolved {
                return Ok(0);
            }
        }
    }
    if !inside_root(&resolved, roots) {
        return Ok(0);
    }
    fs::remove_file(&resolved).map_err(|e| e.to_string())?;
    Ok(followed.len())
}

fn inside_root(resolved: &Path, roots: &[PathBuf]) -> bool {
    for root in roots {
        let Ok(real) = fs::canonicalize(root) else { continue };
        if resolved == real {
            return true;
        }
        let prefix = if real.as_os_str().to_string_lossy().ends_with(std::path::MAIN_SEPARATOR) {
            real.clone()
        } else {
            PathBuf::from(format!("{}{}", real.display(), std::path::MAIN_SEPARATOR))
        };
        if resolved.starts_with(&prefix) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-library-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_normal_file_is_unlinked_and_its_size_is_freed() {
        let root = temp_root("plain");
        let dir = root.join("models");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plain.gguf");
        fs::write(&file, b"abcdefghij").unwrap();
        let path = file.to_string_lossy().into_owned();
        let freed = remove_model_file(&path, &[path.clone()], &[dir.clone()]).unwrap();
        assert_eq!(freed, 10);
        assert!(!file.exists());
        assert!(remove_model_file(&path, &[path.clone()], &[dir]).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shared_blob_stays_until_the_last_link_is_removed() {
        let root = temp_root("shared");
        let dir = root.join("models");
        fs::create_dir_all(&dir).unwrap();
        let blob = dir.join("blob");
        let link = dir.join("linked.gguf");
        let other = dir.join("again.gguf");
        fs::write(&blob, b"0123456789").unwrap();
        symlink(&blob, &link).unwrap();
        symlink(&blob, &other).unwrap();
        let link_s = link.to_string_lossy().into_owned();
        let other_s = other.to_string_lossy().into_owned();
        let kept = remove_model_file(&link_s, &[link_s.clone(), other_s.clone()], &[dir.clone()]).unwrap();
        assert_eq!(kept, 0);
        assert!(blob.exists());
        let gone = remove_model_file(&other_s, &[other_s.clone()], &[dir]).unwrap();
        assert_eq!(gone, 10);
        assert!(!blob.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_link_whose_target_is_outside_the_scanned_folders_does_not_delete_that_target() {
        let root = temp_root("escape");
        let dir = root.join("models");
        let elsewhere = root.join("outside");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        let outside = elsewhere.join("secret");
        let alias = dir.join("alias.gguf");
        fs::write(&outside, b"secret-bytes").unwrap();
        symlink(&outside, &alias).unwrap();
        let alias_s = alias.to_string_lossy().into_owned();
        let skipped = remove_model_file(&alias_s, &[alias_s.clone()], &[dir]).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(fs::read(&outside).unwrap(), b"secret-bytes");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_split_model_is_deleted_whole_unless_another_copy_links_to_it() {
        let root = temp_root("split");
        let dir = root.join("models");
        let part = |copy: &str, i: u32| dir.join(copy).join(format!("m-{i:05}-of-00002.gguf"));
        for copy in ["a", "b"] {
            fs::create_dir_all(dir.join(copy)).unwrap();
        }
        for i in 1..=2 {
            let blob = dir.join(format!("blob{i}"));
            fs::write(&blob, b"12345").unwrap();
            symlink(&blob, part("a", i)).unwrap();
            symlink(&blob, part("b", i)).unwrap();
        }
        let other = dir.join("a").join("other-00002-of-00002.gguf");
        fs::write(&other, b"x").unwrap();
        let paths: Vec<String> = ["a", "b"].iter().map(|copy| part(copy, 1).to_string_lossy().into_owned()).collect();
        let listed: Vec<RemovableModel> = paths.iter().map(|path| RemovableModel { path: path.clone(), projector_path: None }).collect();
        assert_eq!(remove_model_and_projector(&paths[0], &listed, &[dir.clone()]).unwrap(), 0);
        assert!(!part("a", 1).exists() && !part("a", 2).exists() && other.exists());
        assert!(part("b", 1).exists() && part("b", 2).exists());
        assert_eq!(remove_model_and_projector(&paths[1], &listed[1..], &[dir.clone()]).unwrap(), 10);
        assert!(!dir.join("blob1").exists() && !dir.join("blob2").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_path_the_scan_did_not_return_is_refused() {
        let root = temp_root("refuse");
        let dir = root.join("models");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plain.gguf");
        fs::write(&file, b"abc").unwrap();
        let missing = dir.join("missing.gguf").to_string_lossy().into_owned();
        let listed = file.to_string_lossy().into_owned();
        let err = remove_model_file(&missing, &[listed], &[dir]).unwrap_err();
        assert!(err.contains("not in the model library"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_path_outside_the_library_cannot_be_deleted_even_if_it_exists() {
        let root = temp_root("outside-delete");
        let dir = root.join("models");
        fs::create_dir_all(&dir).unwrap();
        let secret = root.join("secret.txt");
        fs::write(&secret, b"nope").unwrap();
        let secret_s = secret.to_string_lossy().into_owned();
        let err = remove_model_file(&secret_s, &[], &[dir]).unwrap_err();
        assert!(err.contains("not in the model library"));
        assert_eq!(fs::read(&secret).unwrap(), b"nope");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_scanned_folder_that_is_itself_a_link_still_counts() {
        let root = temp_root("via-link");
        let storage = root.join("storage");
        let via = root.join("via-link");
        fs::create_dir_all(&storage).unwrap();
        symlink(&storage, &via).unwrap();
        let blob = storage.join("weights");
        let link = via.join("model.gguf");
        fs::write(&blob, b"0123456789").unwrap();
        symlink(&blob, &link).unwrap();
        let link_s = link.to_string_lossy().into_owned();
        let freed = remove_model_file(&link_s, &[link_s.clone()], &[via]).unwrap();
        assert_eq!(freed, 10);
        assert!(!blob.exists());
        let _ = fs::remove_dir_all(&root);
    }
}
