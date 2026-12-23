//! Writes a launch profile once a server has actually reached `ready`.
//!
//! Recording on launch would save configurations that crash, which is the
//! opposite of useful: the point is a known-good starting position for next
//! time, and what `lowerbeam serve` reads to find the model last launched.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::conversations::now_ms;
use crate::profiles::{model_key, ProfileStore};
use crate::types::ServerStatus;

pub struct Recorder {
    profiles: Arc<ProfileStore>,
    last_phase: Mutex<String>,
}

impl Recorder {
    pub fn new(profiles: Arc<ProfileStore>) -> Self {
        Self {
            profiles,
            last_phase: Mutex::new("stopped".into()),
        }
    }

    /// Call with every status the supervisor reports. Only the step into
    /// `ready` of a server this app started records anything.
    pub fn observe(&self, status: &ServerStatus) {
        let entering = {
            let mut last = self.last_phase.lock().unwrap_or_else(|e| e.into_inner());
            let entering = status.phase == "ready" && *last != "ready";
            *last = status.phase.clone();
            entering
        };
        if !entering || status.adopted || status.config.is_none() {
            return;
        }
        // Off the status callback: asking the server for its context is a
        // request, and a failure to save a convenience must never get in the
        // way of a server that is now running.
        let status = status.clone();
        let profiles = Arc::clone(&self.profiles);
        thread::spawn(move || {
            let context = status.port.and_then(|port| actual_context(port, status.api_key.as_deref()));
            if let Some(profile) = profile_for(&status, context, now_ms()) {
                let _ = profiles.put(&profile);
            }
        });
    }
}

/// The profile a ready server earns: its settings without the model path
/// (which is the profile's own field), when it was used, and how long it took.
pub fn profile_for(status: &ServerStatus, actual_context: Option<i64>, now: u64) -> Option<Value> {
    let config = status.config.as_ref()?;
    let mut settings = serde_json::to_value(config).ok()?;
    let fields = settings.as_object_mut()?;
    fields.remove("modelPath");
    // The store takes an optional setting as present or absent, not as null;
    // only these two are allowed to be null.
    fields.retain(|name, value| !value.is_null() || matches!(name.as_str(), "mmprojPath" | "draftModelPath"));
    let name = Path::new(&config.model_path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| config.model_path.clone());
    let load_ms = match (status.started_at, status.ready_at) {
        (Some(started), Some(ready)) => json!(ready.saturating_sub(started)),
        _ => Value::Null,
    };
    Some(json!({
        "key": model_key(&config.model_path),
        "modelPath": config.model_path,
        "modelName": name,
        "config": settings,
        "lastUsedAt": now,
        "loadMs": load_ms,
        "actualContext": actual_context
    }))
}

/// Under auto-fit the requested context is unset, so what llama.cpp chose is
/// only discoverable by asking the running server.
pub fn actual_context(port: u16, api_key: Option<&str>) -> Option<i64> {
    context_at(&format!("http://127.0.0.1:{port}"), api_key)
}

pub fn context_at(base_url: &str, api_key: Option<&str>) -> Option<i64> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .ok()?;
    let mut request = client.get(format!("{base_url}/props"));
    if let Some(key) = api_key.filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let props: Value = request.send().ok()?.error_for_status().ok()?.json().ok()?;
    props.pointer("/default_generation_settings/n_ctx").and_then(Value::as_i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::LaunchConfig;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::Instant;

    fn config(model_path: &str) -> LaunchConfig {
        serde_json::from_value(json!({
            "modelPath": model_path, "autoFit": false, "gpuLayers": 99, "contextSize": 8192,
            "flashAttn": true, "noWarmup": false, "cacheTypeK": "q8_0", "cacheTypeV": "q8_0",
            "parallel": 1, "threads": -1, "mmprojPath": null
        }))
        .unwrap()
    }

    fn ready(model_path: &str) -> ServerStatus {
        let mut status = ServerStatus::stopped();
        status.phase = "ready".into();
        status.config = Some(config(model_path));
        status.started_at = Some(1_000);
        status.ready_at = Some(5_500);
        status
    }

    fn temp_store(label: &str) -> (Arc<ProfileStore>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("lb-recorder-{label}-{}-{}", std::process::id(), now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        (Arc::new(ProfileStore::open(dir.join("profiles.json"))), dir)
    }

    fn wait_for(store: &ProfileStore, model_path: &str) -> Option<Value> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(found) = store.get(model_path) {
                return Some(found);
            }
            thread::sleep(Duration::from_millis(25));
        }
        None
    }

    #[test]
    fn a_profile_holds_the_settings_but_not_the_path_twice() {
        let profile = profile_for(&ready("/models/Ornith-9B-Q4.gguf"), Some(16384), 42).unwrap();
        assert_eq!(profile["modelName"], "Ornith-9B-Q4.gguf");
        assert_eq!(profile["modelPath"], "/models/Ornith-9B-Q4.gguf");
        assert_eq!(profile["lastUsedAt"], 42);
        assert_eq!(profile["loadMs"], 4500);
        assert_eq!(profile["actualContext"], 16384);
        assert!(profile["config"].get("modelPath").is_none());
        assert_eq!(profile["config"]["gpuLayers"], 99);
        // Unset optionals are left out, so the store accepts the whole thing.
        assert!(profile["config"].get("alias").is_none());
        assert!(profile["config"]["mmprojPath"].is_null());
        assert!(ProfileStore::open(std::env::temp_dir().join("lb-recorder-shape.json")).put(&profile).is_ok());
        let unknown = profile_for(&ServerStatus::stopped(), None, 1);
        assert!(unknown.is_none());
        let slow_unknown = {
            let mut status = ready("/m/a.gguf");
            status.ready_at = None;
            profile_for(&status, None, 1).unwrap()
        };
        assert!(slow_unknown["loadMs"].is_null() && slow_unknown["actualContext"].is_null());
    }

    #[test]
    fn a_ready_server_is_recorded_and_the_store_accepts_it() {
        let (store, dir) = temp_store("ready");
        let model = dir.join("model.gguf");
        std::fs::write(&model, vec![0u8; 64]).unwrap();
        let model = model.to_string_lossy().into_owned();
        let recorder = Recorder::new(store.clone());
        let mut starting = ready(&model);
        starting.phase = "starting".into();
        recorder.observe(&starting);
        recorder.observe(&ready(&model));
        let saved = wait_for(&store, &model).expect("the profile was saved");
        assert_eq!(saved["modelName"], "model.gguf");
        assert_eq!(saved["key"], "model.gguf:64");
        assert_eq!(saved["config"]["cacheTypeK"], "q8_0");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_adopted_server_a_crash_and_a_missing_config_record_nothing() {
        let (store, dir) = temp_store("skip");
        let recorder = Recorder::new(store.clone());
        let mut adopted = ready("/models/adopted.gguf");
        adopted.adopted = true;
        recorder.observe(&adopted);
        let mut crashed = ready("/models/crashed.gguf");
        crashed.phase = "crashed".into();
        recorder.observe(&crashed);
        let mut bare = ready("/models/bare.gguf");
        bare.config = None;
        recorder.observe(&bare);
        thread::sleep(Duration::from_millis(300));
        assert!(store.list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn staying_ready_does_not_record_again_but_a_restart_does() {
        let (store, dir) = temp_store("again");
        let model = dir.join("m.gguf");
        std::fs::write(&model, b"x").unwrap();
        let model = model.to_string_lossy().into_owned();
        let recorder = Recorder::new(store.clone());
        recorder.observe(&ready(&model));
        let first = wait_for(&store, &model).expect("recorded");
        thread::sleep(Duration::from_millis(30));
        recorder.observe(&ready(&model));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(store.get(&model).unwrap()["lastUsedAt"], first["lastUsedAt"]);
        let mut stopped = ready(&model);
        stopped.phase = "stopped".into();
        recorder.observe(&stopped);
        recorder.observe(&ready(&model));
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && store.get(&model).unwrap()["lastUsedAt"] == first["lastUsedAt"] {
            thread::sleep(Duration::from_millis(25));
        }
        assert_ne!(store.get(&model).unwrap()["lastUsedAt"], first["lastUsedAt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn serve_props(body: &'static str, status: &'static str) -> (u16, std::sync::mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (sent, seen) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let _ = sent.send(String::from_utf8_lossy(&buf[..n]).to_string());
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        });
        (port, seen)
    }

    #[test]
    fn the_context_the_server_chose_is_read_from_props_with_the_key() {
        let (port, seen) = serve_props(r#"{"default_generation_settings":{"n_ctx":32768}}"#, "200 OK");
        assert_eq!(actual_context(port, Some("sekret")), Some(32768));
        let request = seen.recv().unwrap();
        assert!(request.starts_with("GET /props"));
        assert!(request.to_ascii_lowercase().contains("authorization: bearer sekret"));
    }

    #[test]
    fn a_server_that_will_not_say_gives_no_context_instead_of_an_error() {
        let (port, _) = serve_props("{}", "200 OK");
        assert_eq!(actual_context(port, None), None);
        let (port, _) = serve_props(r#"{"error":"no"}"#, "401 Unauthorized");
        assert_eq!(actual_context(port, None), None);
        assert_eq!(actual_context(1, None), None);
    }
}
