//! The capability record: what has been measured on a model, and what that
//! clears it to do.
//!
//! A model is its file, keyed by SHA-256: a different quantisation is a
//! different entry. The curated record ships with the app (the same JSON the
//! renderer reads); entries the app measured itself on this machine sit in a
//! file beside the runs and are never read for a file the curated record
//! holds. A file neither holds is *unmeasured*, not refused. Hashing six
//! gigabytes takes seconds, so each file is hashed once and remembered
//! against its size and modification time, in the Electron build's format.

use crate::atomic::write_file_atomic;
use crate::types::ServerStatus;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

const CURATED: &str = include_str!("../../src/shared/capability-record.json");

pub fn curated() -> &'static [Value] {
    static RECORD: OnceLock<Vec<Value>> = OnceLock::new();
    RECORD.get_or_init(|| serde_json::from_str(CURATED).unwrap_or_default())
}

pub fn curated_for(sha256: &str) -> Option<&'static Value> {
    curated().iter().find(|entry| entry["sha256"] == sha256)
}

/// A model the running server answers for.
#[derive(Clone, Debug, PartialEq)]
pub struct Served {
    pub id: String,
    pub path: String,
    pub context_per_slot: Option<i64>,
    pub supports_tools: bool,
    pub effort_levels: Option<Vec<String>>,
    loaded: bool,
    embed: bool,
}

/// The model a request would use: the one asked for if the server has it,
/// otherwise a loaded generation model, otherwise the first. An embedding
/// model only when named.
pub fn served_model(status: &ServerStatus, wanted: Option<&str>) -> Option<Served> {
    if status.phase == "stopped" || status.phase == "crashed" {
        return None;
    }
    let models: Vec<Served> = if let Some(router) = &status.router {
        router
            .models
            .iter()
            .map(|m| Served {
                id: m.id.clone(),
                path: m.model_path.clone(),
                context_per_slot: m.context_per_slot,
                supports_tools: m.supports_tools,
                effort_levels: m.effort_levels.clone(),
                loaded: m.state == "loaded",
                embed: m.embed.unwrap_or(false),
            })
            .collect()
    } else if let Some(config) = &status.config {
        let base = crate::paths::file_name(&config.model_path);
        vec![Served {
            id: config.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| strip_gguf(base).to_string()),
            path: config.model_path.clone(),
            context_per_slot: status.context_per_slot,
            supports_tools: status.supports_tools,
            effort_levels: status.effort_levels.clone(),
            loaded: status.phase == "ready" || status.phase == "degraded",
            embed: config.embed,
        }]
    } else {
        return None;
    };
    if let Some(named) = wanted.and_then(|w| models.iter().find(|m| m.id == w)) {
        return Some(named.clone());
    }
    let generation: Vec<&Served> = models.iter().filter(|m| !m.embed).collect();
    generation.iter().find(|m| m.loaded).or(generation.first()).map(|m| (*m).clone())
}

fn strip_gguf(name: &str) -> &str {
    let cut = name.len().saturating_sub(5);
    match name.get(cut..) {
        Some(tail) if cut > 0 && tail.eq_ignore_ascii_case(".gguf") => &name[..cut],
        _ => name,
    }
}

pub struct Identifier {
    hashes: PathBuf,
    local: PathBuf,
    cache: Mutex<Option<Map<String, Value>>>,
}

impl Identifier {
    pub fn new(dir: &Path) -> Self {
        Self { hashes: dir.join("model-hashes.json"), local: dir.join("local-capability.json"), cache: Mutex::new(None) }
    }

    /// What the record says about the model at `path`, hashing it if this is the first time.
    pub fn status(&self, path: Option<&str>) -> Value {
        let Some(path) = path.filter(|p| !p.is_empty()) else { return json!({ "state": "none" }) };
        let Ok(meta) = fs::metadata(path) else { return json!({ "state": "none" }) };
        let bytes = meta.len();
        let mtime_ms = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0);
        let Some(sha256) = self.sha256(path, bytes, mtime_ms) else { return json!({ "state": "none" }) };
        match curated_for(&sha256).cloned().or_else(|| self.local_entry(&sha256)) {
            Some(record) => json!({ "state": "measured", "path": path, "bytes": bytes, "sha256": sha256, "record": record }),
            None => json!({ "state": "unmeasured", "path": path, "bytes": bytes, "sha256": sha256 }),
        }
    }

    fn sha256(&self, path: &str, bytes: u64, mtime_ms: f64) -> Option<String> {
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let cache = guard.get_or_insert_with(|| {
            fs::read_to_string(&self.hashes).ok().and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok()).unwrap_or_default()
        });
        if let Some(held) = cache.get(path) {
            let same_size = held["bytes"].as_u64() == Some(bytes);
            // JavaScript kept mtimeMs as a double; a microsecond either way is the same file.
            let same_time = held["mtimeMs"].as_f64().is_some_and(|t| (t - mtime_ms).abs() < 0.001);
            if let (true, true, Some(sha)) = (same_size, same_time, held["sha256"].as_str()) {
                return Some(sha.to_string());
            }
        }
        let sha256 = crate::workspace::hash_file(Path::new(path)).ok()?;
        cache.insert(path.to_string(), json!({ "bytes": bytes, "mtimeMs": mtime_ms, "sha256": sha256 }));
        let _ = write_file_atomic(&self.hashes, &serde_json::to_string_pretty(cache).unwrap_or_default());
        Some(sha256)
    }

    fn local_entry(&self, sha256: &str) -> Option<Value> {
        let text = fs::read_to_string(&self.local).ok()?;
        serde_json::from_str::<Value>(&text).ok()?.get(sha256).cloned()
    }

    /// Keep an entry the app measured itself. Never for a file the curated record holds.
    pub fn put_local(&self, entry: &Value) -> Result<(), String> {
        let sha256 = entry["sha256"].as_str().ok_or("The entry has no file hash.")?;
        if curated_for(sha256).is_some() {
            return Err("This file is in the curated record; an in-app measurement does not replace it.".into());
        }
        let mut entries = fs::read_to_string(&self.local)
            .ok()
            .and_then(|text| serde_json::from_str::<Map<String, Value>>(&text).ok())
            .unwrap_or_default();
        entries.insert(sha256.to_string(), entry.clone());
        write_file_atomic(&self.local, &serde_json::to_string_pretty(&entries).unwrap_or_default()).map_err(|e| e.to_string())
    }
}

/// The verdict for a mode from a capability status, and the measurement it rests on. Only `refused` stops a run.
pub fn verdict_for(status: &Value, mode: &str) -> (String, String) {
    match status["state"].as_str() {
        Some("measured") => {
            let verdict = &status["record"]["modes"][mode];
            (
                verdict["verdict"].as_str().unwrap_or("unmeasured").to_string(),
                verdict["evidence"].as_str().unwrap_or("").to_string(),
            )
        }
        Some("unmeasured") => (
            "unmeasured".into(),
            "No record for this file: nothing has been measured on it. The journal of each run is the only evidence there is.".into(),
        ),
        _ => ("unmeasured".into(), "No model is loaded.".into()),
    }
}

/// Native unless the record says this model needs the text format.
pub fn tool_format_of(status: &Value) -> &'static str {
    if status["state"] == "measured" && status["record"]["toolFormat"] == "text" {
        "text"
    } else {
        "native"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{LaunchConfig, RouterStatus, ServedModel};

    #[test]
    fn a_name_is_trimmed_of_gguf_without_cutting_a_character_in_half() {
        assert_eq!(strip_gguf("Qwen3-9B-Q4_K_M.GGUF"), "Qwen3-9B-Q4_K_M");
        assert_eq!(strip_gguf("模型abc"), "模型abc");
        assert_eq!(strip_gguf("模型.gguf"), "模型");
        assert_eq!(strip_gguf(".gguf"), ".gguf");
        assert_eq!(strip_gguf("gguf"), "gguf");
    }

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lowerbeam-capability-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_curated_record_loads_and_refuses_what_it_measured_as_broken() {
        assert_eq!(curated().len(), 5);
        let one_bit = curated().iter().find(|e| e["key"] == "qwen38-27b").unwrap();
        let status = json!({ "state": "measured", "record": one_bit });
        assert_eq!(verdict_for(&status, "edit").0, "refused");
        assert!(verdict_for(&status, "edit").1.contains("broken in the format"));
        assert_eq!(verdict_for(&status, "inspect").0, "unmeasured");
        assert_eq!(verdict_for(&json!({ "state": "unmeasured" }), "run").0, "unmeasured");
        assert_eq!(verdict_for(&json!({ "state": "none" }), "run").1, "No model is loaded.");
        assert_eq!(tool_format_of(&status), "native");
        assert_eq!(tool_format_of(&json!({ "state": "measured", "record": { "toolFormat": "text" } })), "text");
    }

    #[test]
    fn a_file_is_hashed_once_and_again_only_when_it_changes() {
        let dir = scratch("hash");
        let model = dir.join("m.gguf");
        fs::write(&model, b"weights").unwrap();
        let id = Identifier::new(&dir);
        let first = id.status(Some(model.to_str().unwrap()));
        assert_eq!(first["state"], "unmeasured");
        assert_eq!(first["sha256"], crate::workspace::hash_file(&model).unwrap());
        let cached: Value = serde_json::from_str(&fs::read_to_string(dir.join("model-hashes.json")).unwrap()).unwrap();
        assert!(cached[model.to_str().unwrap()]["mtimeMs"].as_f64().unwrap() > 0.0);

        // A remembered hash is believed while size and time match.
        let mut forged = cached.clone();
        forged[model.to_str().unwrap()]["sha256"] = json!("remembered");
        fs::write(dir.join("model-hashes.json"), forged.to_string()).unwrap();
        assert_eq!(Identifier::new(&dir).status(Some(model.to_str().unwrap()))["sha256"], "remembered");
        fs::write(&model, b"other weights").unwrap();
        assert_ne!(Identifier::new(&dir).status(Some(model.to_str().unwrap()))["sha256"], "remembered");
        assert_eq!(id.status(None)["state"], "none");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_entry_counts_only_for_a_file_the_curated_record_does_not_hold() {
        let dir = scratch("local");
        let model = dir.join("m.gguf");
        fs::write(&model, b"weights").unwrap();
        let sha = crate::workspace::hash_file(&model).unwrap();
        let id = Identifier::new(&dir);
        id.put_local(&json!({ "sha256": sha, "modes": { "run": { "verdict": "refused", "evidence": "short run" } }, "indicative": {} })).unwrap();
        let status = id.status(Some(model.to_str().unwrap()));
        assert_eq!(status["state"], "measured");
        assert_eq!(verdict_for(&status, "run"), ("refused".to_string(), "short run".to_string()));
        let curated_sha = curated()[0]["sha256"].as_str().unwrap();
        assert!(id.put_local(&json!({ "sha256": curated_sha })).unwrap_err().contains("curated record"));
        let _ = fs::remove_dir_all(&dir);
    }

    fn served(id: &str, state: &str, embed: bool) -> ServedModel {
        ServedModel { id: id.into(), model_path: format!("/m/{id}.gguf"), state: state.into(), context_per_slot: Some(4096), supports_tools: true, effort_levels: None, modalities: None, embed: Some(embed) }
    }

    #[test]
    fn the_served_model_is_the_one_asked_for_or_a_loaded_generation_model() {
        let mut status = ServerStatus::stopped();
        assert!(served_model(&status, None).is_none());
        status.phase = "ready".into();
        status.router = Some(RouterStatus { models_max: 2, models: vec![served("embed", "loaded", true), served("a", "unloaded", false), served("b", "loaded", false)] });
        assert_eq!(served_model(&status, Some("a")).unwrap().path, "/m/a.gguf");
        assert_eq!(served_model(&status, None).unwrap().id, "b");
        assert_eq!(served_model(&status, Some("embed")).unwrap().id, "embed");
        status.router = None;
        status.context_per_slot = Some(8192);
        status.config = Some(LaunchConfig {
            model_path: "/models/Qwen.GGUF".into(),
            auto_fit: true,
            gpu_layers: 999,
            context_size: 4096,
            flash_attn: true,
            no_warmup: false,
            cache_type_k: "f16".into(),
            cache_type_v: "f16".into(),
            parallel: 1,
            threads: -1,
            cpu_moe_layers: 0,
            mmproj_path: None,
            alias: None,
            extra_args: String::new(),
            speculative: None,
            draft_model_path: None,
            mmproj_offload: None,
            embed: false,
        });
        let single = served_model(&status, None).unwrap();
        assert_eq!((single.id.as_str(), single.path.as_str(), single.context_per_slot), ("Qwen", "/models/Qwen.GGUF", Some(8192)));
    }
}
