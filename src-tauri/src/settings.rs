//! `settings.json`, the same file Electron's SettingsStore reads and writes.
//!
//! A missing or corrupt file falls back to defaults and is not rewritten until
//! something is saved. Unknown keys are dropped, matching the schema Electron
//! parses with, and every field Electron writes is kept so the two shells can
//! share one file without a format change.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::atomic::{write_file_atomic, WriteQueue};

const THEMES: &[&str] = &["system", "light", "dark"];
/// `auto` is the desktop's. The others are `frame::Look`.
const LOOKS: &[&str] = &["auto", "windows", "gnome", "kde", "neutral"];
const DOWNLOAD_STATES: &[&str] = &["queued", "running", "done", "failed", "cancelled"];
const BACKENDS: &[&str] = &["vulkan", "cpu"];

pub struct SettingsStore {
    path: PathBuf,
    cache: Mutex<Value>,
    writes: WriteQueue,
    is_new: bool,
}

impl SettingsStore {
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let store = Self {
            is_new: !path.exists(),
            path,
            cache: Mutex::new(defaults()),
            writes: WriteQueue::new(),
        };
        store.load();
        store
    }

    pub fn load(&self) -> Value {
        let next = match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| normalize_settings(&value).ok())
                .unwrap_or_else(defaults),
            Err(_) => defaults(),
        };
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        *cache = next.clone();
        next
    }

    pub fn current(&self) -> Value {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The app had no settings when it started.
    pub fn is_new(&self) -> bool {
        self.is_new
    }

    pub fn theme(&self) -> String {
        self.current()
            .get("theme")
            .and_then(Value::as_str)
            .unwrap_or("system")
            .to_string()
    }

    pub fn look(&self) -> String {
        self.current().get("look").and_then(Value::as_str).unwrap_or("auto").to_string()
    }

    pub fn offline(&self) -> bool {
        self.current()
            .get("offline")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Merge a top-level patch, validate the result, and write it.
    /// An invalid patch leaves the cache and the file as they were.
    pub fn patch(&self, patch: &Value) -> Result<Value, String> {
        let patch = patch
            .as_object()
            .ok_or_else(|| "settings patch must be an object".to_string())?;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = cache.clone();
        let object = next
            .as_object_mut()
            .ok_or_else(|| "settings cache is not an object".to_string())?;
        for (key, value) in patch {
            // A cleared selection leaves the key out. JSON null is how a
            // caller says the same thing `undefined` says in Electron.
            if ["binaryPath", "lastProject", "documentsFolder"].contains(&key.as_str()) && value.is_null() {
                object.remove(key);
                continue;
            }
            object.insert(key.clone(), value.clone());
        }
        let normalized = normalize_settings(&next)?;
        let text = serde_json::to_string_pretty(&normalized).map_err(|e| e.to_string())?;
        self.writes
            .run(|| write_file_atomic(&self.path, &text))
            .map_err(|e| e.to_string())?;
        *cache = normalized.clone();
        Ok(normalized)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn defaults() -> Value {
    json!({
        "calibration": { "samples": [], "updatedAt": 0 },
        "managedBuild": null,
        "llamaUpdateCheck": false,
        "llamaCheckedAt": null,
        "llamaUpdateOffer": null,
        "llamaRollback": null,
        "graphics": null,
        "mcpServers": [],
        "searxngUrl": "",
        "promptPresets": [],
        "localApi": { "port": null, "apiKey": "", "lan": false },
        "updateChecks": true,
        "offline": false,
        "theme": "system",
        "look": "auto",
        "retentionDays": null,
        "modelDirs": [],
        "downloadHistory": [],
        "setupDone": false,
        "startLastModel": true,
        "modelLoading": false,
        "reasoningEffort": "auto",
        "userNote": "",
        "memoryNote": ""
    })
}

pub fn normalize_settings(value: &Value) -> Result<Value, String> {
    let input = value
        .as_object()
        .ok_or_else(|| "settings must be an object".to_string())?;
    let mut out = Map::new();

    out.insert(
        "calibration".into(),
        normalize_calibration(input.get("calibration"))?,
    );
    if let Some(binary) = optional_string(input.get("binaryPath"), "binaryPath")? {
        out.insert("binaryPath".into(), Value::String(binary));
    }
    out.insert(
        "managedBuild".into(),
        nullable_managed(input.get("managedBuild"), "managedBuild")?,
    );
    out.insert(
        "llamaUpdateCheck".into(),
        Value::Bool(bool_or(input.get("llamaUpdateCheck"), false, "llamaUpdateCheck")?),
    );
    out.insert(
        "llamaCheckedAt".into(),
        nullable_iso(input.get("llamaCheckedAt"), "llamaCheckedAt")?,
    );
    out.insert(
        "llamaUpdateOffer".into(),
        nullable_offer(input.get("llamaUpdateOffer"))?,
    );
    out.insert(
        "llamaRollback".into(),
        nullable_managed(input.get("llamaRollback"), "llamaRollback")?,
    );
    out.insert("graphics".into(), crate::graphics::normalize(input.get("graphics")));
    if let Some(project) = optional_string(input.get("lastProject"), "lastProject")? {
        out.insert("lastProject".into(), Value::String(project));
    }
    if let Some(folder) = optional_string(input.get("documentsFolder"), "documentsFolder")? {
        out.insert("documentsFolder".into(), Value::String(folder));
    }
    out.insert("mcpServers".into(), normalize_mcp(input.get("mcpServers"))?);
    out.insert(
        "searxngUrl".into(),
        Value::String(string_or(input.get("searxngUrl"), "", 300, "searxngUrl")?),
    );
    out.insert(
        "promptPresets".into(),
        normalize_presets(input.get("promptPresets"))?,
    );
    out.insert("localApi".into(), normalize_local_api(input.get("localApi"))?);
    out.insert(
        "updateChecks".into(),
        Value::Bool(bool_or(input.get("updateChecks"), true, "updateChecks")?),
    );
    out.insert(
        "offline".into(),
        Value::Bool(bool_or(input.get("offline"), false, "offline")?),
    );
    out.insert("theme".into(), one_of(input.get("theme"), "theme", THEMES)?);
    out.insert("look".into(), one_of(input.get("look"), "look", LOOKS)?);
    let effort = crate::effort::CHOICE;
    out.insert(effort.into(), one_of(input.get(effort), effort, crate::effort::EFFORTS)?);
    out.insert(
        "retentionDays".into(),
        retention(input.get("retentionDays"))?,
    );
    out.insert("modelDirs".into(), string_array(input.get("modelDirs"), "modelDirs")?);
    out.insert(
        "downloadHistory".into(),
        normalize_downloads(input.get("downloadHistory"))?,
    );
    out.insert(
        "setupDone".into(),
        Value::Bool(bool_or(input.get("setupDone"), false, "setupDone")?),
    );
    for (name, default) in [(crate::start_last::CHOICE, true), (crate::start_last::LOADING, false)] {
        out.insert(name.into(), Value::Bool(bool_or(input.get(name), default, name)?));
    }
    out.insert(
        "userNote".into(),
        Value::String(crate::memory_note::note_from(
            input.get("userNote"),
            crate::memory_note::USER_NOTE_CHARS,
            "userNote",
        )?),
    );
    out.insert(
        "memoryNote".into(),
        Value::String(crate::memory_note::note_from(
            input.get("memoryNote"),
            crate::memory_note::MEMORY_NOTE_CHARS,
            "memoryNote",
        )?),
    );
    Ok(Value::Object(out))
}

fn normalize_calibration(value: Option<&Value>) -> Result<Value, String> {
    let Some(value) = value else {
        return Ok(json!({ "samples": [], "updatedAt": 0 }));
    };
    let object = value
        .as_object()
        .ok_or_else(|| "calibration: expected an object".to_string())?;
    let samples = match object.get("samples") {
        None => Vec::new(),
        Some(Value::Array(items)) => {
            let mut samples = Vec::new();
            for (index, item) in items.iter().enumerate() {
                samples.push(normalize_sample(item, index)?);
            }
            samples
        }
        Some(_) => return Err("calibration.samples: expected an array".into()),
    };
    let updated = match object.get("updatedAt") {
        None => 0.0,
        Some(value) => number(value, "calibration.updatedAt")?,
    };
    Ok(json!({ "samples": samples, "updatedAt": json_number(updated) }))
}

fn normalize_sample(value: &Value, index: usize) -> Result<Value, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("calibration.samples.{index}: expected an object"))?;
    let active = positive(object.get("activeBytes"), &format!("calibration.samples.{index}.activeBytes"))?;
    let seconds = positive(
        object.get("secondsPerToken"),
        &format!("calibration.samples.{index}.secondsPerToken"),
    )?;
    let on_gpu = object
        .get("onGpu")
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("calibration.samples.{index}.onGpu: expected a boolean"))?;
    let at = number(
        object
            .get("at")
            .ok_or_else(|| format!("calibration.samples.{index}.at: required"))?,
        &format!("calibration.samples.{index}.at"),
    )?;
    Ok(json!({
        "activeBytes": json_number(active),
        "secondsPerToken": json_number(seconds),
        "onGpu": on_gpu,
        "at": json_number(at)
    }))
}

fn nullable_managed(value: Option<&Value>, field: &str) -> Result<Value, String> {
    match value {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(value) => normalize_managed(value, field),
    }
}

fn normalize_managed(value: &Value, field: &str) -> Result<Value, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("{field}: expected an object"))?;
    let tag = required_string(object.get("tag"), &format!("{field}.tag"))?;
    if !is_build_tag(&tag) {
        return Err(format!("{field}.tag: expected a build tag like b1234"));
    }
    let backend = required_string(object.get("backend"), &format!("{field}.backend"))?;
    if !BACKENDS.contains(&backend.as_str()) {
        return Err(format!("{field}.backend: expected vulkan or cpu"));
    }
    let path = required_string(object.get("path"), &format!("{field}.path"))?;
    if path.is_empty() || path.len() > 4096 {
        return Err(format!("{field}.path: length"));
    }
    let digest = required_string(object.get("digest"), &format!("{field}.digest"))?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
        return Err(format!("{field}.digest: expected a sha256 hex digest"));
    }
    let installed = required_string(object.get("installedAt"), &format!("{field}.installedAt"))?;
    if !is_iso_z(&installed) {
        return Err(format!("{field}.installedAt: expected an ISO timestamp"));
    }
    Ok(json!({
        "tag": tag,
        "backend": backend,
        "path": path,
        "digest": digest,
        "installedAt": installed
    }))
}

fn nullable_offer(value: Option<&Value>) -> Result<Value, String> {
    match value {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(value) => {
            let object = value
                .as_object()
                .ok_or_else(|| "llamaUpdateOffer: expected an object".to_string())?;
            if object.keys().any(|key| key != "tag" && key != "backend") {
                return Err("llamaUpdateOffer: unexpected field".into());
            }
            let tag = required_string(object.get("tag"), "llamaUpdateOffer.tag")?;
            if !is_build_tag(&tag) {
                return Err("llamaUpdateOffer.tag: expected a build tag like b1234".into());
            }
            let backend = required_string(object.get("backend"), "llamaUpdateOffer.backend")?;
            if !BACKENDS.contains(&backend.as_str()) {
                return Err("llamaUpdateOffer.backend: expected vulkan or cpu".into());
            }
            Ok(json!({ "tag": tag, "backend": backend }))
        }
    }
}

fn normalize_mcp(value: Option<&Value>) -> Result<Value, String> {
    let Some(value) = value else {
        return Ok(Value::Array(Vec::new()));
    };
    let items = value
        .as_array()
        .ok_or_else(|| "mcpServers: expected an array".to_string())?;
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| format!("mcpServers.{index}: expected an object"))?;
        let id = required_string(object.get("id"), &format!("mcpServers.{index}.id"))?;
        if id.is_empty() || id.len() > 40 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            return Err(format!("mcpServers.{index}.id: lowercase letters, digits and dashes only"));
        }
        let name = required_string(object.get("name"), &format!("mcpServers.{index}.name"))?;
        if name.is_empty() || name.len() > 80 {
            return Err(format!("mcpServers.{index}.name: length"));
        }
        let command = required_string(object.get("command"), &format!("mcpServers.{index}.command"))?;
        if command.is_empty() || command.len() > 200 {
            return Err(format!("mcpServers.{index}.command: length"));
        }
        let args = match object.get("args") {
            None => Vec::new(),
            Some(Value::Array(args)) => {
                if args.len() > 40 {
                    return Err(format!("mcpServers.{index}.args: too many"));
                }
                let mut out = Vec::new();
                for arg in args {
                    let text = arg
                        .as_str()
                        .ok_or_else(|| format!("mcpServers.{index}.args: expected strings"))?;
                    if text.len() > 400 {
                        return Err(format!("mcpServers.{index}.args: too long"));
                    }
                    out.push(Value::String(text.to_string()));
                }
                out
            }
            Some(_) => return Err(format!("mcpServers.{index}.args: expected an array")),
        };
        let enabled = bool_or(object.get("enabled"), false, &format!("mcpServers.{index}.enabled"))?;
        let mut server = Map::new();
        server.insert("id".into(), Value::String(id));
        server.insert("name".into(), Value::String(name));
        server.insert("command".into(), Value::String(command));
        server.insert("args".into(), Value::Array(args));
        if let Some(env) = object.get("env") {
            let env = env
                .as_object()
                .ok_or_else(|| format!("mcpServers.{index}.env: expected an object"))?;
            let mut cleaned = Map::new();
            for (key, value) in env {
                let text = value
                    .as_str()
                    .ok_or_else(|| format!("mcpServers.{index}.env.{key}: expected a string"))?;
                cleaned.insert(key.clone(), Value::String(text.to_string()));
            }
            server.insert("env".into(), Value::Object(cleaned));
        }
        server.insert("enabled".into(), Value::Bool(enabled));
        // Checked whole, and an error when it is not understood: a server whose
        // limits are dropped would run without any.
        if let Some(sandbox) = object.get("sandbox").filter(|sandbox| !sandbox.is_null()) {
            let sandbox: crate::mcp::McpSandbox = serde_json::from_value(sandbox.clone()).map_err(|e| format!("mcpServers.{index}.sandbox: {e}"))?;
            server.insert("sandbox".into(), json!(sandbox));
        }
        if let Some(places) = object.get("offeredIn").filter(|places| !places.is_null()) {
            let places: Vec<crate::mcp::McpPlace> = serde_json::from_value(places.clone()).map_err(|e| format!("mcpServers.{index}.offeredIn: {e}"))?;
            server.insert("offeredIn".into(), json!(places));
        }
        if let Some(names) = object.get("toolsOff").filter(|names| !names.is_null()) {
            let names: Vec<String> = serde_json::from_value(names.clone()).map_err(|e| format!("mcpServers.{index}.toolsOff: {e}"))?;
            server.insert("toolsOff".into(), json!(names));
        }
        out.push(Value::Object(server));
    }
    Ok(Value::Array(out))
}

fn normalize_presets(value: Option<&Value>) -> Result<Value, String> {
    let Some(value) = value else {
        return Ok(Value::Array(Vec::new()));
    };
    let items = value
        .as_array()
        .ok_or_else(|| "promptPresets: expected an array".to_string())?;
    if items.len() > 50 {
        return Err("promptPresets: too many".into());
    }
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| format!("promptPresets.{index}: expected an object"))?;
        let id = required_string(object.get("id"), &format!("promptPresets.{index}.id"))?;
        let name = required_string(object.get("name"), &format!("promptPresets.{index}.name"))?;
        let text = required_string(object.get("text"), &format!("promptPresets.{index}.text"))?;
        if id.is_empty() || id.len() > 64 || name.is_empty() || name.len() > 80 || text.len() > 20_000 {
            return Err(format!("promptPresets.{index}: length"));
        }
        out.push(json!({ "id": id, "name": name, "text": text }));
    }
    Ok(Value::Array(out))
}

fn normalize_local_api(value: Option<&Value>) -> Result<Value, String> {
    let Some(value) = value else {
        return Ok(json!({ "port": null, "apiKey": "", "lan": false }));
    };
    let object = value
        .as_object()
        .ok_or_else(|| "localApi: expected an object".to_string())?;
    let port = match object.get("port") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => {
            let port = integer(value, "localApi.port")?;
            if !(1024..=65535).contains(&port) {
                return Err("localApi.port: expected 1024 to 65535".into());
            }
            json!(port)
        }
    };
    let api_key = string_or(object.get("apiKey"), "", 200, "localApi.apiKey")?;
    if !api_key.bytes().all(|b| (0x21..=0x7e).contains(&b)) {
        return Err("localApi.apiKey: printable characters, no spaces".into());
    }
    let lan = bool_or(object.get("lan"), false, "localApi.lan")?;
    Ok(json!({ "port": port, "apiKey": api_key, "lan": lan }))
}

fn normalize_downloads(value: Option<&Value>) -> Result<Value, String> {
    let Some(value) = value else {
        return Ok(Value::Array(Vec::new()));
    };
    let items = value
        .as_array()
        .ok_or_else(|| "downloadHistory: expected an array".to_string())?;
    let mut out = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| format!("downloadHistory.{index}: expected an object"))?;
        let state = required_string(object.get("state"), &format!("downloadHistory.{index}.state"))?;
        if !DOWNLOAD_STATES.contains(&state.as_str()) {
            return Err(format!("downloadHistory.{index}.state: unknown"));
        }
        let error = nullable_string(object.get("error"), &format!("downloadHistory.{index}.error"))?;
        let model_path = nullable_string(
            object.get("modelPath"),
            &format!("downloadHistory.{index}.modelPath"),
        )?;
        let finished = match object.get("finishedAt") {
            Some(Value::Null) => Value::Null,
            Some(value) => json_number(number(value, &format!("downloadHistory.{index}.finishedAt"))?),
            None => return Err(format!("downloadHistory.{index}.finishedAt: required")),
        };
        let mut entry = json!({
            "id": required_string(object.get("id"), &format!("downloadHistory.{index}.id"))?,
            "repo": required_string(object.get("repo"), &format!("downloadHistory.{index}.repo"))?,
            "file": required_string(object.get("file"), &format!("downloadHistory.{index}.file"))?,
            "expectedBytes": json_number(number(required(object.get("expectedBytes"), &format!("downloadHistory.{index}.expectedBytes"))?, &format!("downloadHistory.{index}.expectedBytes"))?),
            "receivedBytes": json_number(number(required(object.get("receivedBytes"), &format!("downloadHistory.{index}.receivedBytes"))?, &format!("downloadHistory.{index}.receivedBytes"))?),
            "state": state,
            "error": error,
            "modelPath": model_path,
            "startedAt": json_number(number(required(object.get("startedAt"), &format!("downloadHistory.{index}.startedAt"))?, &format!("downloadHistory.{index}.startedAt"))?),
            "finishedAt": finished
        });
        // Absent on downloads made before 0.21.
        for key in ["files", "partialFiles"] {
            if let Some(paths) = object.get(key) {
                let field = format!("downloadHistory.{index}.{key}");
                let paths = paths.as_array().ok_or_else(|| format!("{field}: expected an array"))?;
                let paths: Result<Vec<String>, String> = paths.iter().map(|path| required_string(Some(path), &field)).collect();
                entry[key] = json!(paths?);
            }
        }
        if let Some(revision) = object.get("revision") {
            entry["revision"] = json!(required_string(Some(revision), &format!("downloadHistory.{index}.revision"))?);
        }
        out.push(entry);
    }
    Ok(Value::Array(out))
}

fn nullable_iso(value: Option<&Value>, field: &str) -> Result<Value, String> {
    match value {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) if is_iso_z(text) => Ok(Value::String(text.clone())),
        Some(_) => Err(format!("{field}: expected an ISO timestamp or null")),
    }
}

fn retention(value: Option<&Value>) -> Result<Value, String> {
    match value {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(value) => {
            let days = integer(value, "retentionDays")?;
            if !(1..=3650).contains(&days) {
                return Err("retentionDays: expected 1 to 3650, or null".into());
            }
            Ok(json!(days))
        }
    }
}

/// One of the choices there are. The first is the default.
fn one_of(value: Option<&Value>, field: &str, choices: &[&str]) -> Result<Value, String> {
    match value {
        None => Ok(choices[0].into()),
        Some(Value::String(choice)) if choices.contains(&choice.as_str()) => Ok(choice.as_str().into()),
        Some(_) => Err(format!("{field}: expected one of {}", choices.join(", "))),
    }
}

fn string_array(value: Option<&Value>, field: &str) -> Result<Value, String> {
    let Some(value) = value else {
        return Ok(Value::Array(Vec::new()));
    };
    let items = value
        .as_array()
        .ok_or_else(|| format!("{field}: expected an array"))?;
    let mut out = Vec::new();
    for item in items {
        let text = item
            .as_str()
            .ok_or_else(|| format!("{field}: expected strings"))?;
        out.push(Value::String(text.to_string()));
    }
    Ok(Value::Array(out))
}

fn optional_string(value: Option<&Value>, field: &str) -> Result<Option<String>, String> {
    match value {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{field}: expected a string")),
    }
}

fn nullable_string(value: Option<&Value>, field: &str) -> Result<Value, String> {
    match value {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Err(format!("{field}: expected a string or null")),
    }
}

fn required_string(value: Option<&Value>, field: &str) -> Result<String, String> {
    value
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{field}: expected a string"))
}

fn required<'a>(value: Option<&'a Value>, field: &str) -> Result<&'a Value, String> {
    value.ok_or_else(|| format!("{field}: required"))
}

fn bool_or(value: Option<&Value>, default: bool, field: &str) -> Result<bool, String> {
    match value {
        None => Ok(default),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(format!("{field}: expected a boolean")),
    }
}

fn string_or(value: Option<&Value>, default: &str, max: usize, field: &str) -> Result<String, String> {
    match value {
        None => Ok(default.to_string()),
        Some(Value::String(text)) if text.len() <= max => Ok(text.clone()),
        Some(Value::String(_)) => Err(format!("{field}: too long")),
        Some(_) => Err(format!("{field}: expected a string")),
    }
}

fn number(value: &Value, field: &str) -> Result<f64, String> {
    value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{field}: expected a number"))
}

fn positive(value: Option<&Value>, field: &str) -> Result<f64, String> {
    let number = number(
        value.ok_or_else(|| format!("{field}: required"))?,
        field,
    )?;
    if number <= 0.0 {
        return Err(format!("{field}: expected a positive number"));
    }
    Ok(number)
}

fn integer(value: &Value, field: &str) -> Result<i64, String> {
    if let Some(n) = value.as_i64() {
        return Ok(n);
    }
    if let Some(n) = value.as_u64() {
        return i64::try_from(n).map_err(|_| format!("{field}: expected an integer"));
    }
    if let Some(n) = value.as_f64() {
        if n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
            return Ok(n as i64);
        }
    }
    Err(format!("{field}: expected an integer"))
}

/// Whole numbers are written as integers, the way `JSON.stringify` writes them,
/// so a file Electron saved and a file this shell saves look the same.
fn json_number(n: f64) -> Value {
    if n.is_finite() && n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

fn is_build_tag(tag: &str) -> bool {
    let mut chars = tag.chars();
    chars.next() == Some('b') && chars.clone().count() > 0 && chars.all(|c| c.is_ascii_digit())
}

fn is_iso_z(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 20 || bytes.len() > 24 || bytes[bytes.len() - 1] != b'Z' {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| range.clone().all(|i| bytes.get(i).is_some_and(u8::is_ascii_digit));
    if !(digits(0..4) && bytes[4] == b'-' && digits(5..7) && bytes[7] == b'-' && digits(8..10)) {
        return false;
    }
    if !(bytes[10] == b'T' && digits(11..13) && bytes[13] == b':' && digits(14..16) && bytes[16] == b':' && digits(17..19)) {
        return false;
    }
    if bytes.len() == 20 {
        return true;
    }
    // .d, .dd, or .ddd before the trailing Z
    bytes[19] == b'.' && digits(20..bytes.len() - 1) && (1..=3).contains(&(bytes.len() - 21))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atomic::mode_of;
    use std::sync::Arc;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-settings-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    #[test]
    fn missing_file_is_defaults() {
        let path = temp_file("missing");
        let store = SettingsStore::open(&path);
        assert_eq!(store.theme(), "system");
        assert!(!store.offline());
        assert_eq!(store.current()["updateChecks"], true);
        assert_eq!(store.current()["modelDirs"], json!([]));
        assert!(!path.exists());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn empty_object_loads_as_defaults() {
        let path = temp_file("empty");
        fs::write(&path, "{}").unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(store.current()["theme"], "system");
        assert_eq!(store.current()["offline"], false);
        assert_eq!(store.current()["calibration"]["samples"], json!([]));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_or_invalid_file_falls_back_to_defaults() {
        let path = temp_file("corrupt");
        fs::write(&path, "{ this is not json").unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(store.theme(), "system");

        fs::write(&path, r#"{"theme":"blue"}"#).unwrap();
        store.load();
        assert_eq!(store.theme(), "system");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn theme_and_offline_persist_and_reload() {
        let path = temp_file("persist");
        let store = SettingsStore::open(&path);
        store.patch(&json!({ "theme": "light", "offline": true })).unwrap();
        assert_eq!(mode_of(&path).unwrap(), 0o600);

        let reopened = SettingsStore::open(&path);
        assert_eq!(reopened.theme(), "light");
        assert!(reopened.offline());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn the_look_is_the_desktops_until_one_is_chosen() {
        let path = temp_file("look");
        let store = SettingsStore::open(&path);
        assert_eq!(store.look(), "auto");
        store.patch(&json!({ "look": "gnome" })).unwrap();
        assert_eq!(SettingsStore::open(&path).look(), "gnome");
        assert!(store.patch(&json!({ "look": "beos" })).is_err());
        store.patch(&json!({ "look": "auto" })).unwrap();
        assert_eq!(store.look(), "auto");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_from_before_the_theme_choice_follows_the_system() {
        let path = temp_file("pretheme");
        fs::write(&path, r#"{"modelDirs":["/models"]}"#).unwrap();
        let store = SettingsStore::open(&path);
        assert_eq!(store.theme(), "system");
        store.patch(&json!({ "modelDirs": ["/models"] })).unwrap();
        let reopened = SettingsStore::open(&path);
        assert_eq!(reopened.theme(), "system");
        assert_eq!(reopened.current()["modelDirs"], json!(["/models"]));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn fields_electron_writes_are_preserved() {
        let path = temp_file("preserve");
        let written = json!({
            "calibration": {
                "samples": [{ "activeBytes": 1000, "secondsPerToken": 0.5, "onGpu": true, "at": 10 }],
                "updatedAt": 10
            },
            "binaryPath": "/opt/llama/llama-server",
            "managedBuild": {
                "tag": "b1234",
                "backend": "vulkan",
                "path": "/data/llama.cpp/b1234-vulkan/llama",
                "digest": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "installedAt": "2026-12-21T10:00:00.000Z"
            },
            "llamaUpdateCheck": true,
            "llamaCheckedAt": "2026-12-21T10:00:00Z",
            "llamaUpdateOffer": { "tag": "b1300", "backend": "vulkan" },
            "llamaRollback": null,
            "lastProject": "/home/me/project",
            "mcpServers": [{
                "id": "files",
                "name": "Files",
                "command": "mcp-files",
                "args": ["--root", "/tmp"],
                "env": { "TOKEN": "x" },
                "enabled": true,
                "sandbox": { "folders": [{ "path": "/notes", "write": true }] },
                "offeredIn": ["chat", "edit"],
                "toolsOff": ["write"]
            }],
            "searxngUrl": "https://search.example",
            "promptPresets": [{ "id": "p1", "name": "Brief", "text": "Be brief." }],
            "localApi": { "port": 8080, "apiKey": "secret", "lan": false },
            "updateChecks": false,
            "offline": true,
            "theme": "dark",
            "retentionDays": 30,
            "modelDirs": ["/models"],
            "downloadHistory": [{
                "id": "d1",
                "repo": "org/model",
                "file": "model.gguf",
                "expectedBytes": 10,
                "receivedBytes": 10,
                "state": "done",
                "error": null,
                "modelPath": "/models/model.gguf",
                "startedAt": 1,
                "finishedAt": 2
            }],
            "unknownElectronField": "drop me"
        });
        fs::write(&path, serde_json::to_string_pretty(&written).unwrap()).unwrap();
        let store = SettingsStore::open(&path);
        store.patch(&json!({ "theme": "dark" })).unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["binaryPath"], "/opt/llama/llama-server");
        assert_eq!(saved["calibration"]["samples"][0]["activeBytes"], 1000.0);
        assert_eq!(saved["managedBuild"]["tag"], "b1234");
        assert_eq!(saved["llamaUpdateOffer"]["tag"], "b1300");
        assert_eq!(saved["mcpServers"][0]["env"]["TOKEN"], "x");
        assert_eq!(saved["mcpServers"][0]["sandbox"], json!({ "folders": [{ "path": "/notes", "write": true }], "internet": false }));
        assert_eq!(saved["mcpServers"][0]["offeredIn"], json!(["chat", "edit"]));
        assert_eq!(saved["mcpServers"][0]["toolsOff"], json!(["write"]));
        assert_eq!(saved["localApi"]["apiKey"], "secret");
        assert_eq!(saved["downloadHistory"][0]["state"], "done");
        assert_eq!(saved["retentionDays"], 30);
        assert_eq!(saved["lastProject"], "/home/me/project");
        assert!(saved.get("unknownElectronField").is_none());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn invalid_patch_does_not_change_the_file() {
        let path = temp_file("invalid");
        let store = SettingsStore::open(&path);
        store.patch(&json!({ "theme": "light" })).unwrap();
        let before = fs::read_to_string(&path).unwrap();
        assert!(store.patch(&json!({ "theme": "blue" })).is_err());
        assert!(store.patch(&json!({ "retentionDays": 0 })).is_err());
        assert!(store.patch(&json!({ "localApi": { "port": 80, "apiKey": "", "lan": false } })).is_err());
        assert_eq!(store.theme(), "light");
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn clearing_binary_path_removes_the_key() {
        let path = temp_file("binary");
        let store = SettingsStore::open(&path);
        store.patch(&json!({ "binaryPath": "/opt/llama" })).unwrap();
        store.patch(&json!({ "binaryPath": null })).unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(saved.get("binaryPath").is_none());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn many_concurrent_patches_leave_valid_settings() {
        let path = temp_file("concurrent");
        let store = Arc::new(SettingsStore::open(&path));
        let mut handles = Vec::new();
        for i in 0..25 {
            let store = store.clone();
            handles.push(thread::spawn(move || {
                let dirs: Vec<String> = (0..(25 - i)).map(|k| format!("/models/{k}")).collect();
                store.patch(&json!({ "modelDirs": dirs })).unwrap();
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        let raw = fs::read_to_string(&path).unwrap();
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed["modelDirs"].is_array());
        assert!(raw.trim_end().ends_with('}'));
        let reopened = SettingsStore::open(&path);
        assert_eq!(reopened.theme(), "system");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn saved_numbers_match_electron_json() {
        let path = temp_file("numbers");
        fs::write(&path, r#"{"calibration":{"samples":[{"activeBytes":1000,"secondsPerToken":0.5,"onGpu":true,"at":10}],"updatedAt":10},"binaryPath":"/opt/llama/llama-server","theme":"dark","offline":true,"modelDirs":["/models"]}"#).unwrap();
        let store = SettingsStore::open(&path);
        store.patch(&json!({ "theme": "dark" })).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("1000.0"), "{raw}");
        assert!(!raw.contains("10.0"), "{raw}");
        let saved: Value = serde_json::from_str(&raw).unwrap();
        let electron = json!({
            "calibration": {"samples": [{"activeBytes": 1000, "secondsPerToken": 0.5, "onGpu": true, "at": 10}], "updatedAt": 10},
            "binaryPath": "/opt/llama/llama-server",
            "managedBuild": null,
            "llamaUpdateCheck": false,
            "llamaCheckedAt": null,
            "llamaUpdateOffer": null,
            "llamaRollback": null,
            "graphics": null,
            "mcpServers": [],
            "searxngUrl": "",
            "promptPresets": [],
            "localApi": {"port": null, "apiKey": "", "lan": false},
            "updateChecks": true,
            "offline": true,
            "theme": "dark",
            "look": "auto",
            "retentionDays": null,
            "modelDirs": ["/models"],
            "downloadHistory": [],
            "setupDone": false,
            "startLastModel": true,
            "modelLoading": false,
            "reasoningEffort": "auto",
            "userNote": "",
            "memoryNote": ""
        });
        assert_eq!(saved, electron);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn memory_notes_persist_reload_and_stay_capped() {
        let path = temp_file("notes");
        let store = SettingsStore::open(&path);
        assert_eq!(store.current()["userNote"], "");
        assert_eq!(store.current()["memoryNote"], "");

        store
            .patch(&json!({
                "userNote": "Prefers short answers.",
                "memoryNote": "The project is Lowerbeam."
            }))
            .unwrap();
        let reopened = SettingsStore::open(&path);
        assert_eq!(reopened.current()["userNote"], "Prefers short answers.");
        assert_eq!(reopened.current()["memoryNote"], "The project is Lowerbeam.");

        let too_long_user = "u".repeat(crate::memory_note::USER_NOTE_CHARS + 25);
        let too_long_memory = "m".repeat(crate::memory_note::MEMORY_NOTE_CHARS + 25);
        store
            .patch(&json!({ "userNote": too_long_user, "memoryNote": too_long_memory }))
            .unwrap();
        let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            saved["userNote"].as_str().unwrap().chars().count(),
            crate::memory_note::USER_NOTE_CHARS
        );
        assert_eq!(
            saved["memoryNote"].as_str().unwrap().chars().count(),
            crate::memory_note::MEMORY_NOTE_CHARS
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn iso_timestamps_match_the_electron_pattern() {
        assert!(is_iso_z("2026-12-21T10:00:00Z"));
        assert!(is_iso_z("2026-12-21T10:00:00.1Z"));
        assert!(is_iso_z("2026-12-21T10:00:00.000Z"));
        assert!(!is_iso_z("2026-12-21T10:00:00"));
        assert!(!is_iso_z("2026-12-21 10:00:00Z"));
    }
}
