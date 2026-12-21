//! Local GGUF library scan, matching Electron's `registry.ts`.

use crate::gguf::{is_later_shard, read_gguf_metadata, GgufMetadata};
use crate::types::ModelEntryView;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_DEPTH: u32 = 4;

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
                name: file_name.trim_end_matches(".gguf").to_string(),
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
    path.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("")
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
