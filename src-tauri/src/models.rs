//! Local GGUF library scan, matching Electron's `registry.ts`.

use crate::gguf::{is_later_shard, model_display_name, read_gguf_metadata, GgufMetadata};
use crate::types::ModelEntryView;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_DEPTH: u32 = 4;

/// `models` and `Models` are one folder on Windows, and llama.cpp keeps its
/// downloads with the other programs' data there.
#[cfg(windows)]
pub fn default_model_dirs() -> Vec<PathBuf> {
    let Some(home) = crate::paths::home_dir() else { return vec![] };
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|dir| dir.is_absolute());
    vec![
        local.unwrap_or_else(|| home.join("AppData").join("Local")).join("llama.cpp"),
        home.join(".cache").join("huggingface").join("hub"),
        home.join("models"),
    ]
}

#[cfg(unix)]
pub fn default_model_dirs() -> Vec<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_default();
    vec![
        PathBuf::from(format!("{home}/.cache/llama.cpp")),
        PathBuf::from(format!("{home}/.cache/huggingface/hub")),
        PathBuf::from(format!("{home}/models")),
        PathBuf::from(format!("{home}/Models")),
        PathBuf::from(format!("{home}/.local/share/models")),
    ]
}

pub fn scan_models(dirs: &[PathBuf]) -> Vec<ModelEntryView> {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    for dir in dirs {
        let mut found = Vec::new();
        collect(dir, 0, &mut found);
        for path in found {
            if seen.insert(path.clone()) {
                paths.push(path);
            }
        }
    }
    let mut entries: Vec<ModelEntryView> = paths.iter().map(|path| describe(path)).collect();
    entries = pair_projectors(entries);
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    let counts = duplicate_counts(&entries);
    for entry in &mut entries {
        let key = format!("{}:{}", entry.file_name, entry.file_size);
        entry.copies = Some(*counts.get(&key).unwrap_or(&1) as i64);
    }
    entries
}

fn collect(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = match fs::metadata(&path) {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if meta.is_dir() {
            collect(&path, depth + 1, out);
        } else if meta.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.to_ascii_lowercase().ends_with(".gguf") && !is_later_shard(&name) {
                out.push(path);
            }
        }
    }
}

fn describe(path: &Path) -> ModelEntryView {
    let stat = fs::metadata(path).ok();
    let mtime_ms = stat
        .as_ref()
        .and_then(|s| s.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    match read_gguf_metadata(path) {
        Ok(meta) => view_from_meta(meta, mtime_ms, None),
        Err(err) => {
            let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("").to_string();
            ModelEntryView {
                path: path.to_string_lossy().into_owned(),
                file_name: file_name.clone(),
                file_size: stat.map(|s| s.len()).unwrap_or(0),
                architecture: "unknown".into(),
                name: model_display_name(None, &file_name),
                block_count: None,
                context_length: None,
                embedding_length: None,
                head_count: None,
                head_count_kv: None,
                quant: None,
                parameter_count: None,
                has_chat_template: false,
                vocab_size: None,
                nextn_layers: None,
                tokenizer_model: None,
                tokenizer_pre: None,
                mtime_ms,
                error: Some(err),
                is_projector: file_name.to_ascii_lowercase().starts_with("mmproj"),
                last_used_at: None,
                copies: None,
                projector_path: None,
            }
        }
    }
}

pub fn view_from_meta(meta: GgufMetadata, mtime_ms: u64, error: Option<String>) -> ModelEntryView {
    ModelEntryView {
        path: meta.path,
        file_name: meta.file_name,
        file_size: meta.file_size,
        architecture: meta.architecture,
        name: meta.name,
        block_count: meta.block_count,
        context_length: meta.context_length,
        embedding_length: meta.embedding_length,
        head_count: meta.head_count,
        head_count_kv: meta.head_count_kv,
        quant: meta.quant,
        parameter_count: meta.parameter_count,
        has_chat_template: meta.has_chat_template,
        vocab_size: meta.vocab_size,
        nextn_layers: meta.nextn_layers,
        tokenizer_model: meta.tokenizer_model,
        tokenizer_pre: meta.tokenizer_pre,
        mtime_ms,
        error,
        is_projector: meta.is_projector,
        last_used_at: None,
        copies: None,
        projector_path: None,
    }
}

pub fn meta_from_view(view: &ModelEntryView) -> Result<GgufMetadata, String> {
    if let Some(err) = &view.error {
        return Err(format!("Cannot plan for this file: {err}"));
    }
    read_gguf_metadata(Path::new(&view.path))
}

fn pair_projectors(entries: Vec<ModelEntryView>) -> Vec<ModelEntryView> {
    let projectors: Vec<ModelEntryView> = entries.iter().filter(|e| e.is_projector).cloned().collect();
    let mut models: Vec<ModelEntryView> = entries.into_iter().filter(|e| !e.is_projector).collect();
    if projectors.is_empty() {
        return models;
    }
    let model_dirs: Vec<(String, String)> = models.iter().map(|m| (directory_of(&m.path).to_string(), m.path.clone())).collect();
    for model in &mut models {
        let dir = directory_of(&model.path).to_string();
        let siblings: Vec<&ModelEntryView> = projectors.iter().filter(|p| directory_of(&p.path) == dir).collect();
        if siblings.is_empty() {
            continue;
        }
        let base = stripped_name(&model.file_name);
        let related: Vec<&ModelEntryView> = siblings.iter().copied().filter(|p| stripped_name(&p.file_name) == base).collect();
        let same_dir = model_dirs.iter().filter(|(d, _)| d == &dir).count();
        let candidates = if !related.is_empty() {
            related
        } else if same_dir == 1 {
            siblings
        } else {
            continue;
        };
        let quant = model.quant.as_ref().map(|q| q.to_ascii_lowercase());
        let chosen = quant
            .as_ref()
            .and_then(|q| candidates.iter().find(|p| p.file_name.to_ascii_lowercase().contains(q)).copied())
            .or_else(|| candidates.iter().copied().min_by_key(|p| p.file_size));
        if let Some(chosen) = chosen {
            model.projector_path = Some(chosen.path.clone());
        }
    }
    models
}

fn directory_of(path: &str) -> &str {
    path.rsplit_once(std::path::is_separator).map(|(dir, _)| dir).unwrap_or("")
}

fn stripped_name(file_name: &str) -> String {
    let mut name = file_name.to_ascii_lowercase();
    if let Some(stripped) = name.strip_suffix(".gguf") {
        name = stripped.to_string();
    }
    for prefix in ["mmproj-", "mmproj_", "mmproj."] {
        if let Some(stripped) = name.strip_prefix(prefix) {
            name = stripped.to_string();
            break;
        }
    }
    if let Some((stem, _)) = crate::gguf::split_shard_parts(&format!("{name}.gguf")) {
        name = stem;
    }
    name
}

fn duplicate_counts(files: &[ModelEntryView]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for file in files {
        *counts.entry(format!("{}:{}", file.file_name, file.file_size)).or_insert(0) += 1;
    }
    counts
}

pub fn library_roots(settings_dirs: &[String]) -> Vec<PathBuf> {
    let mut dirs = default_model_dirs();
    dirs.extend(settings_dirs.iter().map(PathBuf::from));
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::{write_fixture, FixtureKv};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-scan-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_model(path: &Path, name: &'static str) {
        write_fixture(
            path,
            &[
                ("general.architecture", FixtureKv::Str("llama")),
                ("general.name", FixtureKv::Str(name)),
                ("llama.block_count", FixtureKv::U32(2)),
                ("llama.context_length", FixtureKv::U32(128)),
                ("llama.embedding_length", FixtureKv::U32(32)),
                ("llama.attention.head_count", FixtureKv::U32(4)),
            ],
            &[("token_embd.weight", 16)],
        )
        .unwrap();
    }

    #[test]
    fn scan_lists_first_shard_only_and_reads_header_summary() {
        let root = temp_root("shards");
        let nested = root.join("repo");
        fs::create_dir_all(&nested).unwrap();
        write_model(&nested.join("solo.gguf"), "Solo");
        write_model(&root.join("pack-00001-of-00002.gguf"), "Pack");
        write_model(&root.join("pack-00002-of-00002.gguf"), "Pack");
        let found = scan_models(&[root.clone()]);
        let names: Vec<_> = found.iter().map(|m| m.file_name.clone()).collect();
        assert!(names.iter().any(|n| n == "solo.gguf"));
        assert!(names.iter().any(|n| n == "pack-00001-of-00002.gguf"));
        assert!(!names.iter().any(|n| n == "pack-00002-of-00002.gguf"));
        let solo = found.iter().find(|m| m.file_name == "solo.gguf").unwrap();
        assert_eq!(solo.name, "Solo");
        assert_eq!(solo.architecture, "llama");
        assert!(solo.file_size > 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_uses_filename_for_generic_or_missing_model_names() {
        let root = temp_root("display-name");
        let hf = root.join("hf");
        let models = root.join("Models");
        fs::create_dir_all(&hf).unwrap();
        fs::create_dir_all(&models).unwrap();
        write_model(&hf.join("Ornith-Q4_0.gguf"), "Hf");
        write_model(&models.join("Qwen-Q4_K_M.GGUF"), " MODELS ");
        write_model(&hf.join("with-metadata.gguf"), "Qwen 3.5");
        write_model(&hf.join("blank-name.gguf"), "  ");
        write_fixture(
            &models.join("missing-name.gguf"),
            &[("general.architecture", FixtureKv::Str("llama"))],
            &[("token_embd.weight", 16)],
        )
        .unwrap();
        fs::write(hf.join("unreadable.GGUF"), b"invalid header").unwrap();

        let found = scan_models(&[root.clone()]);
        let name = |file: &str| {
            found.iter().find(|model| model.file_name == file).unwrap().name.as_str()
        };
        assert_eq!(name("Ornith-Q4_0.gguf"), "Ornith-Q4_0");
        assert_eq!(name("Qwen-Q4_K_M.GGUF"), "Qwen-Q4_K_M");
        assert_eq!(name("with-metadata.gguf"), "Qwen 3.5");
        assert_eq!(name("blank-name.gguf"), "blank-name");
        assert_eq!(name("missing-name.gguf"), "missing-name");
        assert_eq!(name("unreadable.GGUF"), "unreadable");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_does_not_walk_past_the_depth_limit() {
        let root = temp_root("depth");
        let mut dir = root.clone();
        for i in 0..6 {
            dir = dir.join(format!("d{i}"));
            fs::create_dir_all(&dir).unwrap();
        }
        write_model(&dir.join("deep.gguf"), "Deep");
        write_model(&root.join("near.gguf"), "Near");
        let found = scan_models(&[root.clone()]);
        assert!(found.iter().any(|m| m.file_name == "near.gguf"));
        assert!(!found.iter().any(|m| m.file_name == "deep.gguf"));
        let _ = fs::remove_dir_all(&root);
    }
}
