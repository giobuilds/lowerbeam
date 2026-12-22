//! `lowerbeam serve` and `lowerbeam run`: the app without its window.
//!
//! Nothing here touches Tauri. The supervisor, the settings and the profile
//! store are the ones the window uses, so a launch saved in the app is the
//! launch served here, and a launch started here is saved for the app.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::cli::{pick_profile, serve_refusal, serve_status_lines, RunCommand, ServeCommand};
use crate::gguf::{read_gguf_metadata, GgufMetadata};
use crate::hybrid::{unfit_launch, with_hybrid_experts};
use crate::llama_manage::choose_binary;
use crate::memory::total_ram_bytes;
use crate::probe::read_devices;
use crate::profiles::ProfileStore;
use crate::recorder::Recorder;
use crate::settings::SettingsStore;
use crate::supervisor::Supervisor;
use crate::types::{local_api_from_settings, BinaryInfo, LaunchConfig, ServerStatus};
use crate::vram_planner::ComputeProfile;

/// How long a model gets to load. A large one from a slow disk takes minutes.
pub const READY_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Set by SIGINT and SIGTERM. The wait loops poll it, because a signal handler
/// can do nothing else safely.
static SIGNALLED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    SIGNALLED.store(true, Ordering::SeqCst);
}

fn install_signal_handlers() {
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGINT, handler);
        libc::signal(libc::SIGTERM, handler);
    }
}

/// Everything `serve` reads from outside, so a test can hand it a fake
/// llama.cpp and its own stop button.
pub struct ServeEnv<'a> {
    pub data_dir: PathBuf,
    /// None takes the binary the app would choose from its settings.
    pub binary: Option<BinaryInfo>,
    pub stop: &'a AtomicBool,
    pub ready_timeout: Duration,
    /// Where the progress lines go. The terminal's stderr, in production.
    pub say: &'a (dyn Fn(&str) + Sync),
    /// Total system RAM, for the hybrid decision.
    pub ram_bytes: u64,
}

/// `lowerbeam serve`. The exit code the process should end with.
pub fn serve_main(command: &ServeCommand, data_dir: &Path) -> i32 {
    install_signal_handlers();
    let say = |line: &str| eprintln!("{line}");
    let env = ServeEnv {
        data_dir: data_dir.to_path_buf(),
        binary: None,
        stop: &SIGNALLED,
        ready_timeout: READY_TIMEOUT,
        say: &say,
        ram_bytes: total_ram_bytes(),
    };
    match serve(command, &env) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

/// `lowerbeam run`. Not in this build yet; the Coding tab does the same job.
pub fn run_main(_command: &RunCommand, _data_dir: &Path) -> i32 {
    eprintln!("lowerbeam run is not in this build yet. Use the Coding tab in the app.");
    1
}

pub fn serve(command: &ServeCommand, env: &ServeEnv) -> Result<(), String> {
    let settings = SettingsStore::open(crate::paths::settings_path(&env.data_dir));
    let profiles = Arc::new(ProfileStore::open(crate::paths::profiles_path(&env.data_dir)));
    let binary = match &env.binary {
        Some(binary) => binary.clone(),
        None => choose_binary(&settings.current()).1,
    };
    if binary.path.is_empty() {
        return Err("No llama.cpp binary found. Download one in the app, set one there, or put llama on PATH.".into());
    }
    let api = local_api_from_settings(&settings.current());
    if let Some(refused) = serve_refusal(&api) {
        return Err(refused);
    }

    let recorder = Recorder::new(profiles.clone());
    let supervisor = Supervisor::new(
        binary.clone(),
        env.data_dir.join("server.json"),
        Arc::new(move |status| recorder.observe(&status)),
        Arc::new(|| {}),
    );
    let result: Result<(), String> = (|| {
        supervisor.adopt_or_reap();
        let status = supervisor.status();
        if status.phase != "ready" {
            let profile = pick_profile(&profiles.list(), command.model.as_deref()).ok_or_else(|| match &command.model {
                Some(model) => format!("No saved launch matches {model}. Launch that model in the app once."),
                None => "No model has been launched from the app yet. Launch one there once, then run this again.".to_string(),
            })?;
            let saved = launch_config_of(&profile)?;
            let config = prepare_launch(saved, &binary, env.ram_bytes, env.say)?;
            let name = profile.get("modelName").and_then(Value::as_str).unwrap_or("the model");
            (env.say)(&format!("loading {name}"));
            supervisor.start(config, api.clone())?;
            wait_until_ready(&supervisor, env.stop, env.ready_timeout)?;
        } else if let Some(model) = &command.model {
            if !model_matches(&status, model) {
                let loaded = status
                    .config
                    .as_ref()
                    .map(|c| basename(&c.model_path))
                    .unwrap_or_else(|| "the running server".into());
                return Err(format!("{loaded} is already loaded. Stop it before serving {model}."));
            }
        }
        if env.stop.load(Ordering::SeqCst) {
            (env.say)("stopping");
            return Ok(());
        }
        let port = supervisor.status().port.unwrap_or(0);
        (env.say)(&format!("serving at http://127.0.0.1:{port}/v1"));
        for line in serve_status_lines(&api) {
            (env.say)(&line);
        }
        stay_up(&supervisor, env)
    })();
    supervisor.shutdown();
    result
}

/// Hold until asked to stop. A server that dies on its own ends the command
/// with its reason, rather than leaving a process that serves nothing.
fn stay_up(supervisor: &Supervisor, env: &ServeEnv) -> Result<(), String> {
    loop {
        if env.stop.load(Ordering::SeqCst) {
            (env.say)("stopping");
            return Ok(());
        }
        let status = supervisor.status();
        if matches!(status.phase.as_str(), "crashed" | "stopped") {
            return Err(status.error.unwrap_or_else(|| "The server stopped.".into()));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn wait_until_ready(supervisor: &Supervisor, stop: &AtomicBool, timeout: Duration) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err("Stopped.".into());
        }
        let status = supervisor.status();
        match status.phase.as_str() {
            "ready" => return Ok(()),
            "crashed" | "stopped" => {
                return Err(status.error.unwrap_or_else(|| "The model stopped before it was ready.".into()));
            }
            _ => {}
        }
        if Instant::now() >= deadline {
            return Err("The model did not become ready in time.".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The saved launch with its path back in it, which is where the profile keeps it.
fn launch_config_of(profile: &Value) -> Result<LaunchConfig, String> {
    let mut config = profile.get("config").cloned().unwrap_or(Value::Null);
    let path = profile.get("modelPath").cloned().unwrap_or(Value::Null);
    let object = config.as_object_mut().ok_or_else(|| "The saved launch is unreadable.".to_string())?;
    object.insert("modelPath".into(), path);
    serde_json::from_value(config).map_err(|err| format!("The saved launch is unreadable: {err}"))
}

/// Hybrid expert placement, then the refusal of a launch that cannot fit. A
/// model file that cannot be read leaves the launch as saved; llama.cpp
/// reports that better than an estimate does.
fn prepare_launch(
    saved: LaunchConfig,
    binary: &BinaryInfo,
    ram_bytes: u64,
    say: &(dyn Fn(&str) + Sync),
) -> Result<LaunchConfig, String> {
    let Ok(meta) = read_gguf_metadata(Path::new(&saved.model_path)) else {
        return Ok(saved);
    };
    prepare_with(saved, &meta, free_vram_mib(binary), ram_bytes, binary, say)
}

fn prepare_with(
    saved: LaunchConfig,
    meta: &GgufMetadata,
    free_mib: Option<f64>,
    ram_bytes: u64,
    binary: &BinaryInfo,
    say: &(dyn Fn(&str) + Sync),
) -> Result<LaunchConfig, String> {
    let compute = if binary.kind == "unified" { ComputeProfile::Modern } else { ComputeProfile::Classic };
    let choice = with_hybrid_experts(&saved, meta, free_mib, ram_bytes, &binary.flags, compute);
    if let Some(note) = &choice.note {
        say(note);
    }
    if let Some(reason) = unfit_launch(&choice.config, meta, free_mib, compute) {
        return Err(reason);
    }
    Ok(choice.config)
}

fn free_vram_mib(binary: &BinaryInfo) -> Option<f64> {
    read_devices(binary).first().map(|device| device.free_mi_b)
}

fn model_matches(status: &ServerStatus, model: &str) -> bool {
    let Some(config) = &status.config else { return status.router.is_some() };
    let needle = model.to_lowercase();
    config.model_path == model
        || config.model_path.to_lowercase().ends_with(&format!("/{needle}"))
        || basename(&config.model_path).to_lowercase() == needle
}

fn basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::BinaryInfo;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    fn fake_llama() -> PathBuf {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/fixtures/fake-llama.sh");
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }

    fn binary() -> BinaryInfo {
        BinaryInfo {
            path: fake_llama().to_string_lossy().into_owned(),
            kind: "unified".into(),
            argv_prefix: vec!["serve".into()],
            version: "test".into(),
            flags: vec!["--flash-attn".into(), "--fit".into(), "--cpu-moe".into()],
            flag_docs: vec![],
            flash_attn_style: "value".into(),
            devices: vec![],
            label: "test".into(),
        }
    }

    fn data_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lb-serve-{label}-{}-{}", std::process::id(), crate::logs::now_ms()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn save_profile(dir: &Path, model: &Path, last_used: u64) {
        let store = ProfileStore::open(crate::paths::profiles_path(dir));
        let profile = serde_json::json!({
            "key": crate::profiles::model_key(&model.to_string_lossy()),
            "modelPath": model, "modelName": model.file_name().unwrap().to_string_lossy(),
            "config": {
                "autoFit": false, "gpuLayers": 0, "contextSize": 256, "flashAttn": false, "noWarmup": true,
                "cacheTypeK": "f16", "cacheTypeV": "f16", "parallel": 1, "threads": -1, "mmprojPath": null,
                "extraArgs": ""
            },
            "lastUsedAt": last_used, "loadMs": null, "actualContext": null
        });
        store.put(&profile).unwrap();
        // The store writes behind; wait for the file so a fresh open sees it.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !fs::read_to_string(crate::paths::profiles_path(dir)).unwrap_or_default().contains(&*model.to_string_lossy()) {
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn model(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, b"not a real gguf").unwrap();
        path
    }

    /// Run serve on a thread, with a stop button, and collect what it says.
    struct Served {
        said: Arc<Mutex<Vec<String>>>,
        stop: Arc<AtomicBool>,
        handle: thread::JoinHandle<Result<(), String>>,
    }

    fn start_serve(dir: &Path, model: Option<&str>, ready_timeout: Duration) -> Served {
        let said = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let handle = thread::spawn({
            let (said, stop, dir) = (said.clone(), stop.clone(), dir.to_path_buf());
            let command = ServeCommand { model: model.map(str::to_string) };
            move || {
                let say = |line: &str| said.lock().unwrap().push(line.to_string());
                let env = ServeEnv {
                    data_dir: dir,
                    binary: Some(binary()),
                    stop: &stop,
                    ready_timeout,
                    say: &say,
                    ram_bytes: 32 * 1024 * 1024 * 1024,
                };
                serve(&command, &env)
            }
        });
        Served { said, stop, handle }
    }

    impl Served {
        fn wait_for_line(&self, needle: &str) -> bool {
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline {
                if self.said.lock().unwrap().iter().any(|line| line.contains(needle)) {
                    return true;
                }
                if self.handle.is_finished() {
                    return false;
                }
                thread::sleep(Duration::from_millis(50));
            }
            false
        }

        /// Wait for serve to end on its own, without pressing stop.
        fn join(self) -> Result<(), String> {
            self.handle.join().unwrap()
        }

        fn finish(self) -> (Result<(), String>, Vec<String>) {
            self.stop.store(true, Ordering::SeqCst);
            let result = self.handle.join().unwrap();
            let said = self.said.lock().unwrap().clone();
            (result, said)
        }
    }

    #[test]
    fn serve_starts_the_latest_saved_launch_stays_up_and_stops_on_request() {
        let dir = data_dir("latest");
        save_profile(&dir, &model(&dir, "older.gguf"), 1);
        save_profile(&dir, &model(&dir, "newer.gguf"), 2);
        let served = start_serve(&dir, None, READY_TIMEOUT);
        assert!(served.wait_for_line("serving at http://127.0.0.1:"), "{:?}", served.said.lock().unwrap());
        let (result, said) = served.finish();
        assert_eq!(result, Ok(()));
        assert_eq!(said[0], "loading newer.gguf");
        assert!(said.iter().any(|line| line.contains("Only this machine can reach it")), "{said:?}");
        assert_eq!(said.last().unwrap(), "stopping");
        // Nothing is left behind to be adopted.
        assert!(!dir.join("server.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn serve_takes_a_named_launch() {
        let dir = data_dir("named");
        save_profile(&dir, &model(&dir, "older.gguf"), 1);
        save_profile(&dir, &model(&dir, "newer.gguf"), 2);
        let served = start_serve(&dir, Some("older.gguf"), READY_TIMEOUT);
        assert!(served.wait_for_line("serving at"));
        let (result, said) = served.finish();
        assert_eq!(result, Ok(()));
        assert_eq!(said[0], "loading older.gguf");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn serve_records_the_launch_it_made_so_the_next_one_resumes_it() {
        let dir = data_dir("records");
        save_profile(&dir, &model(&dir, "older.gguf"), 1);
        let newer = model(&dir, "newer.gguf");
        save_profile(&dir, &newer, 2);
        let before = ProfileStore::open(crate::paths::profiles_path(&dir)).get(&newer.to_string_lossy()).unwrap();
        let served = start_serve(&dir, Some("older.gguf"), READY_TIMEOUT);
        assert!(served.wait_for_line("serving at"));
        let deadline = Instant::now() + Duration::from_secs(10);
        let older = dir.join("older.gguf");
        let latest = loop {
            let store = ProfileStore::open(crate::paths::profiles_path(&dir));
            let used = store.get(&older.to_string_lossy()).and_then(|p| p["lastUsedAt"].as_u64()).unwrap_or(0);
            if used > before["lastUsedAt"].as_u64().unwrap() || Instant::now() > deadline {
                break used;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let (result, _) = served.finish();
        assert_eq!(result, Ok(()));
        assert!(latest > 2, "the launch was not recorded as the latest");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn serve_says_why_when_there_is_nothing_to_start() {
        let dir = data_dir("empty");
        let served = start_serve(&dir, None, READY_TIMEOUT);
        let (result, _) = served.finish();
        assert_eq!(
            result.unwrap_err(),
            "No model has been launched from the app yet. Launch one there once, then run this again."
        );
        save_profile(&dir, &model(&dir, "only.gguf"), 1);
        let served = start_serve(&dir, Some("nope.gguf"), READY_TIMEOUT);
        let (result, _) = served.finish();
        assert_eq!(result.unwrap_err(), "No saved launch matches nope.gguf. Launch that model in the app once.");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn serve_refuses_the_network_without_a_key_before_loading_anything() {
        let dir = data_dir("lan");
        save_profile(&dir, &model(&dir, "m.gguf"), 1);
        fs::write(crate::paths::settings_path(&dir), r#"{"localApi":{"lan":true,"apiKey":""}}"#).unwrap();
        let served = start_serve(&dir, None, READY_TIMEOUT);
        let (result, said) = served.finish();
        assert!(result.unwrap_err().contains("needs an API key"));
        assert!(said.is_empty(), "nothing was loaded: {said:?}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn serve_without_a_binary_says_where_to_get_one() {
        let dir = data_dir("nobin");
        let stop = AtomicBool::new(false);
        let say = |_: &str| {};
        let env = ServeEnv {
            data_dir: dir.clone(),
            binary: Some(BinaryInfo::missing()),
            stop: &stop,
            ready_timeout: READY_TIMEOUT,
            say: &say,
            ram_bytes: 0,
        };
        let err = serve(&ServeCommand { model: None }, &env).unwrap_err();
        assert!(err.starts_with("No llama.cpp binary found."), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_model_that_never_gets_ready_gives_up_and_leaves_no_server() {
        let dir = data_dir("slow");
        save_profile(&dir, &model(&dir, "slow.gguf"), 1);
        // Less time than a process takes to start, let alone load a model.
        let result = start_serve(&dir, None, Duration::from_millis(1)).join();
        assert_eq!(result.unwrap_err(), "The model did not become ready in time.");
        assert!(!dir.join("server.json").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_launch_that_cannot_fit_is_not_started() {
        let big = GgufMetadata {
            file_name: "big.gguf".into(),
            file_size: 20 * 1024 * 1024 * 1024,
            block_count: Some(40),
            context_length: Some(8192),
            embedding_length: Some(2048),
            head_count: Some(16),
            head_count_kv: Some(4),
            ..Default::default()
        };
        let config: LaunchConfig = serde_json::from_value(serde_json::json!({
            "modelPath": "/models/big.gguf", "autoFit": false, "gpuLayers": 99, "contextSize": 8192,
            "flashAttn": false, "noWarmup": false, "cacheTypeK": "f16", "cacheTypeV": "f16",
            "parallel": 1, "threads": -1, "mmprojPath": null
        }))
        .unwrap();
        let said = Mutex::new(Vec::<String>::new());
        let say = |line: &str| said.lock().unwrap().push(line.to_string());
        let err = prepare_with(config.clone(), &big, Some(7000.0), 32 << 30, &binary(), &say).unwrap_err();
        assert!(err.starts_with("big.gguf needs about"), "{err}");
        assert!(err.ends_with("so it was not started."), "{err}");
        // The same launch with room is passed through as saved.
        assert_eq!(prepare_with(config.clone(), &big, Some(40_000.0), 32 << 30, &binary(), &say).unwrap(), config);
        // And with no reading of the card there is nothing to refuse it on.
        assert_eq!(prepare_with(config.clone(), &big, None, 32 << 30, &binary(), &say).unwrap(), config);
    }

    #[test]
    fn model_matching_uses_the_file_name_or_the_path() {
        let mut status = ServerStatus::stopped();
        status.phase = "ready".into();
        let config: LaunchConfig = serde_json::from_value(serde_json::json!({
            "modelPath": "/models/Ornith-9B.gguf", "autoFit": false, "gpuLayers": 0, "contextSize": 256,
            "flashAttn": false, "noWarmup": true, "cacheTypeK": "f16", "cacheTypeV": "f16",
            "parallel": 1, "threads": -1, "mmprojPath": null
        }))
        .unwrap();
        status.config = Some(config);
        assert!(model_matches(&status, "Ornith-9B.gguf"));
        assert!(model_matches(&status, "ornith-9b.GGUF"));
        assert!(model_matches(&status, "/models/Ornith-9B.gguf"));
        assert!(!model_matches(&status, "Other.gguf"));
    }
}
