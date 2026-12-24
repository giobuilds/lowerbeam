//! `profiles.json`: the launch settings that last worked for each model.
//!
//! Identity is the file's name and size, not its path, so moving a model
//! between directories does not lose its settings. A corrupt file falls back
//! to empty rather than stopping the app.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::atomic::{write_file_atomic, WriteQueue};

const KV: &[&str] = &["f32", "f16", "bf16", "q8_0", "q5_1", "q5_0", "iq4_nl", "q4_1", "q4_0"];
const SPECULATIVE: &[&str] = &["auto", "off", "mtp", "ngram", "draft"];

pub struct ProfileStore {
    path: PathBuf,
    cache: Mutex<Value>,
    writes: WriteQueue,
}

impl ProfileStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let store = Self {
            path: path.into(),
            cache: Mutex::new(empty_file()),
            writes: WriteQueue::new(),
        };
        store.load();
        store
    }

    pub fn load(&self) {
        let next = match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| normalize_file(&value).ok())
                .unwrap_or_else(empty_file),
            Err(_) => empty_file(),
        };
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub fn list(&self) -> Vec<Value> {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut profiles: Vec<Value> = cache
            .get("profiles")
            .and_then(Value::as_object)
            .map(|map| map.values().cloned().collect())
            .unwrap_or_default();
        profiles.sort_by(|a, b| {
            let left = b.get("lastUsedAt").and_then(Value::as_f64).unwrap_or(0.0);
            let right = a.get("lastUsedAt").and_then(Value::as_f64).unwrap_or(0.0);
            left.partial_cmp(&right).unwrap_or(std::cmp::Ordering::Equal)
        });
        profiles
    }

    pub fn get(&self, model_path: &str) -> Option<Value> {
        let key = model_key(model_path);
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get("profiles")
            .and_then(Value::as_object)
            .and_then(|map| map.get(&key).cloned())
    }

    pub fn put(&self, profile: &Value) -> Result<Value, String> {
        let parsed = normalize_profile(profile)?;
        let key = parsed
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "profile.key: expected a string".to_string())?
            .to_string();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .get_mut("profiles")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| "profiles cache is not an object".to_string())?
            .insert(key, parsed.clone());
        self.flush(&cache)?;
        Ok(parsed)
    }

    pub fn forget(&self, model_path: &str) -> Result<(), String> {
        self.forget_key(&model_key(model_path))
    }

    /// Drop the profile stored under a key `model_key` already returned.
    /// Used once a model file is gone: asking for the key again would miss it
    /// and fall back to the path.
    pub fn forget_key(&self, key: &str) -> Result<(), String> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(map) = cache.get_mut("profiles").and_then(Value::as_object_mut) {
            map.remove(key);
        }
        self.flush(&cache)
    }

    fn flush(&self, cache: &Value) -> Result<(), String> {
        let text = serde_json::to_string_pretty(cache).map_err(|e| e.to_string())?;
        self.writes
            .run(|| write_file_atomic(&self.path, &text))
            .map_err(|e| e.to_string())
    }
}

fn empty_file() -> Value {
    json!({ "version": 1, "profiles": {} })
}

/// Name and size, or the path when the file cannot be read.
pub fn model_key(model_path: &str) -> String {
    let path = Path::new(model_path);
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| model_path.to_string());
            format!("{name}:{}", meta.len())
        }
        _ => model_path.to_string(),
    }
}

fn normalize_file(value: &Value) -> Result<Value, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "profiles file must be an object".to_string())?;
    let version = match object.get("version") {
        None => 1,
        Some(value) if value.as_i64() == Some(1) || value.as_u64() == Some(1) => 1,
        Some(_) => return Err("profiles.version: expected 1".into()),
    };
    let profiles = match object.get("profiles") {
        None => Map::new(),
        Some(Value::Object(map)) => {
            let mut out = Map::new();
            for (key, profile) in map {
                let parsed = normalize_profile(profile)?;
                // The map key is the identity Electron stored. Keep it even if
                // the profile's own key field differs, the way a record does.
                out.insert(key.clone(), parsed);
            }
            out
        }
        Some(_) => return Err("profiles: expected an object".into()),
    };
    Ok(json!({ "version": version, "profiles": profiles }))
}

fn normalize_profile(value: &Value) -> Result<Value, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "profile: expected an object".to_string())?;
    let key = required_string(object.get("key"), "profile.key")?;
    let model_path = required_string(object.get("modelPath"), "profile.modelPath")?;
    let model_name = required_string(object.get("modelName"), "profile.modelName")?;
    let config = normalize_config(
        object
            .get("config")
            .ok_or_else(|| "profile.config: required".to_string())?,
    )?;
    let last_used = number(
        object
            .get("lastUsedAt")
            .ok_or_else(|| "profile.lastUsedAt: required".to_string())?,
        "profile.lastUsedAt",
    )?;
    let load_ms = match object.get("loadMs") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => json_number(number(value, "profile.loadMs")?),
    };
    let actual = match object.get("actualContext") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => json_number(number(value, "profile.actualContext")?),
    };
    Ok(json!({
        "key": key,
        "modelPath": model_path,
        "modelName": model_name,
        "config": config,
        "lastUsedAt": json_number(last_used),
        "loadMs": load_ms,
        "actualContext": actual
    }))
}

/// Launch settings without `modelPath`, which the profile key already identifies.
fn normalize_config(value: &Value) -> Result<Value, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "config: expected an object".to_string())?;
    let mut out = Map::new();
    out.insert("autoFit".into(), Value::Bool(required_bool(object.get("autoFit"), "config.autoFit")?));
    out.insert(
        "gpuLayers".into(),
        json!(ranged_int(object.get("gpuLayers"), 0, 9999, "config.gpuLayers")?),
    );
    out.insert(
        "contextSize".into(),
        json!(ranged_int(object.get("contextSize"), 0, 1 << 22, "config.contextSize")?),
    );
    out.insert(
        "flashAttn".into(),
        Value::Bool(required_bool(object.get("flashAttn"), "config.flashAttn")?),
    );
    out.insert(
        "noWarmup".into(),
        Value::Bool(required_bool(object.get("noWarmup"), "config.noWarmup")?),
    );
    out.insert("cacheTypeK".into(), Value::String(kv(object.get("cacheTypeK"), "config.cacheTypeK")?));
    out.insert("cacheTypeV".into(), Value::String(kv(object.get("cacheTypeV"), "config.cacheTypeV")?));
    out.insert(
        "parallel".into(),
        json!(ranged_int(object.get("parallel"), 1, 64, "config.parallel")?),
    );
    out.insert(
        "threads".into(),
        json!(ranged_int(object.get("threads"), -1, 1024, "config.threads")?),
    );
    let cpu_moe = match object.get("cpuMoeLayers") {
        None => 0,
        Some(value) => ranged_int(Some(value), -1, 9999, "config.cpuMoeLayers")?,
    };
    out.insert("cpuMoeLayers".into(), json!(cpu_moe));
    match object.get("mmprojPath") {
        Some(Value::Null) => {
            out.insert("mmprojPath".into(), Value::Null);
        }
        Some(Value::String(path)) => {
            out.insert("mmprojPath".into(), Value::String(path.clone()));
        }
        _ => return Err("config.mmprojPath: expected a string or null".into()),
    }
    if let Some(alias) = object.get("alias") {
        let alias = alias
            .as_str()
            .ok_or_else(|| "config.alias: expected a string".to_string())?;
        if alias.len() > 200 {
            return Err("config.alias: too long".into());
        }
        out.insert("alias".into(), Value::String(alias.to_string()));
    }
    let extra = required_string(object.get("extraArgs"), "config.extraArgs")?;
    if extra.len() > 4000 {
        return Err("config.extraArgs: too long".into());
    }
    out.insert("extraArgs".into(), Value::String(extra));
    if let Some(spec) = object.get("speculative") {
        let spec = spec
            .as_str()
            .ok_or_else(|| "config.speculative: expected a string".to_string())?;
        if !SPECULATIVE.contains(&spec) {
            return Err("config.speculative: unknown mode".into());
        }
        out.insert("speculative".into(), Value::String(spec.to_string()));
    }
    if let Some(draft) = object.get("draftModelPath") {
        match draft {
            Value::Null => {
                out.insert("draftModelPath".into(), Value::Null);
            }
            Value::String(path) if !path.is_empty() => {
                out.insert("draftModelPath".into(), Value::String(path.clone()));
            }
            _ => return Err("config.draftModelPath: expected a path or null".into()),
        }
    }
    if let Some(offload) = object.get("mmprojOffload") {
        let flag = offload
            .as_bool()
            .ok_or_else(|| "config.mmprojOffload: expected a boolean".to_string())?;
        out.insert("mmprojOffload".into(), Value::Bool(flag));
    }
    let embed = match object.get("embed") {
        None => false,
        Some(value) => value
            .as_bool()
            .ok_or_else(|| "config.embed: expected a boolean".to_string())?,
    };
    out.insert("embed".into(), Value::Bool(embed));
    Ok(Value::Object(out))
}

fn json_number(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn kv(value: Option<&Value>, field: &str) -> Result<String, String> {
    let text = value
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{field}: expected a cache type"))?;
    if !KV.contains(&text) {
        return Err(format!("{field}: unknown cache type"));
    }
    Ok(text.to_string())
}

fn required_string(value: Option<&Value>, field: &str) -> Result<String, String> {
    value
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{field}: expected a string"))
}

fn required_bool(value: Option<&Value>, field: &str) -> Result<bool, String> {
    value
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{field}: expected a boolean"))
}

fn number(value: &Value, field: &str) -> Result<f64, String> {
    value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{field}: expected a number"))
}

fn ranged_int(value: Option<&Value>, min: i64, max: i64, field: &str) -> Result<i64, String> {
    let value = value.ok_or_else(|| format!("{field}: required"))?;
    let number = if let Some(n) = value.as_i64() {
        n
    } else if let Some(n) = value.as_f64() {
        if n.is_finite() && n.fract() == 0.0 {
            n as i64
        } else {
            return Err(format!("{field}: expected an integer"));
        }
    } else {
        return Err(format!("{field}: expected an integer"));
    };
    if number < min || number > max {
        return Err(format!("{field}: out of range"));
    }
    Ok(number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atomic::mode_of;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-profiles-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn config() -> Value {
        json!({
            "autoFit": false,
            "gpuLayers": 17,
            "contextSize": 8192,
            "flashAttn": true,
            "noWarmup": false,
            "cacheTypeK": "f16",
            "cacheTypeV": "f16",
            "parallel": 4,
            "threads": -1,
            "cpuMoeLayers": 0,
            "mmprojPath": null,
            "extraArgs": "",
            "embed": false
        })
    }

    #[test]
    fn identity_is_name_and_size() {
        let dir = temp_dir("key");
        let path = dir.join("my-model.gguf");
        fs::write(&path, vec![0u8; 4096]).unwrap();
        let key = model_key(path.to_str().unwrap());
        assert!(key.contains("my-model.gguf") && key.contains("4096"), "{key}");
        assert_eq!(model_key("/nope/absent.gguf"), "/nope/absent.gguf");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn round_trip_move_and_forget() {
        let dir = temp_dir("round");
        let models_a = dir.join("a");
        let models_b = dir.join("b");
        fs::create_dir_all(&models_a).unwrap();
        fs::create_dir_all(&models_b).unwrap();
        let path_a = models_a.join("my-model.gguf");
        fs::write(&path_a, vec![0u8; 4096]).unwrap();
        let store = ProfileStore::open(dir.join("profiles.json"));
        assert!(store.get(path_a.to_str().unwrap()).is_none());

        let key = model_key(path_a.to_str().unwrap());
        store
            .put(&json!({
                "key": key,
                "modelPath": path_a,
                "modelName": "my-model.gguf",
                "config": config(),
                "lastUsedAt": 1,
                "loadMs": 1234,
                "actualContext": 8192
            }))
            .unwrap();
        let got = store.get(path_a.to_str().unwrap()).unwrap();
        assert_eq!(got["config"]["contextSize"], 8192);
        assert_eq!(got["config"]["gpuLayers"], 17);
        assert_eq!(got["actualContext"], 8192.0);
        assert_eq!(mode_of(&dir.join("profiles.json")).unwrap(), 0o600);

        let path_b = models_b.join("my-model.gguf");
        fs::rename(&path_a, &path_b).unwrap();
        let moved = store.get(path_b.to_str().unwrap()).unwrap();
        assert_eq!(moved["config"]["gpuLayers"], 17);

        let other = models_b.join("other-model.gguf");
        fs::write(&other, vec![0u8; 4096]).unwrap();
        assert!(store.get(other.to_str().unwrap()).is_none());
        let same_name = models_a.join("my-model.gguf");
        fs::write(&same_name, vec![0u8; 8192]).unwrap();
        assert!(store.get(same_name.to_str().unwrap()).is_none());

        let reopened = ProfileStore::open(dir.join("profiles.json"));
        assert_eq!(
            reopened.get(path_b.to_str().unwrap()).unwrap()["config"]["contextSize"],
            8192
        );
        assert_eq!(reopened.list().len(), 1);

        reopened.forget(path_b.to_str().unwrap()).unwrap();
        assert!(reopened.get(path_b.to_str().unwrap()).is_none());
        let again = ProfileStore::open(dir.join("profiles.json"));
        assert!(again.get(path_b.to_str().unwrap()).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn forget_after_the_file_is_gone() {
        let dir = temp_dir("gone");
        let path = dir.join("my-model.gguf");
        fs::write(&path, vec![0u8; 4096]).unwrap();
        let store = ProfileStore::open(dir.join("profiles.json"));
        let key = model_key(path.to_str().unwrap());
        store
            .put(&json!({
                "key": key,
                "modelPath": path,
                "modelName": "my-model.gguf",
                "config": config(),
                "lastUsedAt": 1,
                "loadMs": null,
                "actualContext": null
            }))
            .unwrap();
        fs::remove_file(&path).unwrap();
        store.forget(path.to_str().unwrap()).unwrap();
        fs::write(&path, vec![0u8; 4096]).unwrap();
        assert_eq!(store.get(path.to_str().unwrap()).unwrap()["key"], key);
        fs::remove_file(&path).unwrap();
        store.forget_key(&key).unwrap();
        fs::write(&path, vec![0u8; 4096]).unwrap();
        assert!(store.get(path.to_str().unwrap()).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_file_falls_back_to_empty() {
        let dir = temp_dir("corrupt");
        fs::write(dir.join("profiles.json"), "{ this is not json").unwrap();
        let store = ProfileStore::open(dir.join("profiles.json"));
        assert!(store.list().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_embed_defaults_and_invalid_profile_is_rejected() {
        let dir = temp_dir("embed");
        let store = ProfileStore::open(dir.join("profiles.json"));
        let mut cfg = config();
        cfg.as_object_mut().unwrap().remove("embed");
        let saved = store
            .put(&json!({
                "key": "m:1",
                "modelPath": "/m.gguf",
                "modelName": "m.gguf",
                "config": cfg,
                "lastUsedAt": 1
            }))
            .unwrap();
        assert_eq!(saved["config"]["embed"], false);
        assert_eq!(saved["loadMs"], Value::Null);
        assert!(store
            .put(&json!({
                "key": "m:1",
                "modelPath": "/m.gguf",
                "modelName": "m.gguf",
                "config": { "autoFit": true },
                "lastUsedAt": 1
            }))
            .is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
