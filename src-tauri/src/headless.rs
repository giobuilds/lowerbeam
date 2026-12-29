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

use crate::cli::{exit_code_for, format_event, pick_profile, serve_refusal, serve_status_lines, RunCommand, ServeCommand};
use crate::coding::CodingSupervisor;
use crate::gguf::{read_gguf_metadata, GgufMetadata};
use crate::hybrid::{unfit_launch, with_hybrid_experts};
use crate::llama_manage::choose_binary;
use crate::memory::total_ram_bytes;
use crate::probe::read_devices;
use crate::profiles::ProfileStore;
use crate::recorder::Recorder;
use crate::settings::SettingsStore;
use crate::supervisor::Supervisor;
use crate::types::{local_api_from_settings, BinaryInfo, LaunchConfig, LocalApiSettings, ServerStatus};
use crate::vram_planner::{apply_kv_fallback, kv_fallback_note, wanted_context, ComputeProfile, PlanInput};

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

/// `lowerbeam run`. The exit code the process should end with.
pub fn run_main(command: &RunCommand, data_dir: &Path) -> i32 {
    install_signal_handlers();
    let say = |line: &str| eprintln!("{line}");
    let out = |line: &str| println!("{line}");
    let env = RunEnv {
        data_dir: data_dir.to_path_buf(),
        binary: None,
        stop: &SIGNALLED,
        ready_timeout: READY_TIMEOUT,
        say: &say,
        out: &out,
    };
    match run(command, &env) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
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
            let saved = Saved { profiles: &profiles, model: command.model.as_deref(), api: &api, stop: env.stop, timeout: env.ready_timeout, say: env.say };
            start_saved_launch(&supervisor, &saved, Some((&binary, env.ram_bytes)), &settings, crate::speculation::Task::Chat)?;
        } else {
            if let Some(model) = &command.model {
                if !model_matches(&status, model) {
                    let loaded = status
                        .config
                        .as_ref()
                        .map(|c| basename(&c.model_path))
                        .unwrap_or_else(|| "the running server".into());
                    return Err(format!("{loaded} is already loaded. Stop it before serving {model}."));
                }
            }
            relaunch_if_auto_needs_it(
                &supervisor,
                &settings,
                &api,
                env.stop,
                env.ready_timeout,
                crate::speculation::Task::Chat,
            )?;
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

/// What it takes to start the launch the app saved.
struct Saved<'a> {
    profiles: &'a ProfileStore,
    model: Option<&'a str>,
    api: &'a LocalApiSettings,
    stop: &'a AtomicBool,
    timeout: Duration,
    say: &'a (dyn Fn(&str) + Sync),
}

/// Pick the saved launch, start it and wait for ready. With a binary and the
/// machine's RAM it is first checked the way `serve` does: experts placed in
/// RAM when they do not fit, and a launch that cannot fit refused.
fn start_saved_launch(
    supervisor: &Supervisor,
    saved: &Saved,
    check: Option<(&BinaryInfo, u64)>,
    settings: &SettingsStore,
    task: crate::speculation::Task,
) -> Result<(), String> {
    let profile = pick_profile(&saved.profiles.list(), saved.model).ok_or_else(|| match saved.model {
        Some(model) => format!("No saved launch matches {model}. Launch that model in the app once."),
        None => "No model has been launched from the app yet. Launch one there once, then run this again.".to_string(),
    })?;
    let mut config = launch_config_of(&profile)?;
    if let Some((binary, ram_bytes)) = check {
        config = prepare_launch(config, binary, ram_bytes, saved.say)?;
    }
    let name = profile.get("modelName").and_then(Value::as_str).unwrap_or("the model");
    (saved.say)(&format!("loading {name}"));
    let binary = supervisor.binary_info();
    let resolved = crate::speculation::resolve_for_config(&config, task, &settings.current(), &binary);
    supervisor.set_launch_speculation(resolved);
    supervisor.start(config, saved.api.clone())?;
    wait_until_ready(supervisor, saved.stop, saved.timeout)
}

fn relaunch_if_auto_needs_it(
    supervisor: &Supervisor,
    settings: &SettingsStore,
    api: &crate::types::LocalApiSettings,
    stop: &AtomicBool,
    timeout: Duration,
    task: crate::speculation::Task,
) -> Result<(), String> {
    let status = supervisor.status();
    let Some(config) = status.config.clone() else { return Ok(()) };
    if status.phase != "ready" || !crate::speculation::is_auto(&config.speculative) {
        return Ok(());
    }
    let binary = supervisor.binary_info();
    let wanted = crate::speculation::resolve_for_config(&config, task, &settings.current(), &binary);
    let current = supervisor.launch_speculation().unwrap_or_else(|| "off".into());
    if wanted == current {
        return Ok(());
    }
    supervisor.stop()?;
    supervisor.set_launch_speculation(wanted);
    supervisor.start(config, api.clone())?;
    wait_until_ready(supervisor, stop, timeout)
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
    if binary.devices.is_empty() {
        let compute = if binary.kind == "unified" { ComputeProfile::Modern } else { ComputeProfile::Classic };
        let sized = crate::memory::available_ram_mib().and_then(|available| crate::speculation::size_without_gpu(&saved, &meta, compute, available));
        if let Some((sized, note)) = sized {
            say(&note);
            return Ok(sized);
        }
    }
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
    let input = PlanInput {
        meta: meta.clone(),
        gpu_layers: if choice.config.auto_fit { 999 } else { choice.config.gpu_layers },
        context_size: choice.config.context_size,
        cache_type_k: choice.config.cache_type_k.clone(),
        cache_type_v: choice.config.cache_type_v.clone(),
        ubatch: 512,
        parallel: choice.config.parallel,
        compute_profile: compute,
        has_gpu_backend: free_mib.is_some(),
        cpu_moe_layers: choice.config.cpu_moe_layers,
        speculative: None,
        projector_bytes: None,
    };
    let flash = binary.flags.iter().any(|f| f == "--flash-attn");
    let planned = apply_kv_fallback(&choice.config, &input, free_mib, flash);
    if planned.cache_type_k != choice.config.cache_type_k || planned.cache_type_v != choice.config.cache_type_v {
        say(&kv_fallback_note(wanted_context(meta, planned.context_size, planned.auto_fit)));
    }
    if let Some(reason) = unfit_launch(&planned, meta, free_mib, compute) {
        return Err(reason);
    }
    Ok(planned)
}

/// Everything `run` reads from outside, as for `serve`.
pub struct RunEnv<'a> {
    pub data_dir: PathBuf,
    pub binary: Option<BinaryInfo>,
    pub stop: &'a AtomicBool,
    pub ready_timeout: Duration,
    /// Progress, on stderr.
    pub say: &'a (dyn Fn(&str) + Sync),
    /// The run's own lines and its answer, on stdout.
    pub out: &'a (dyn Fn(&str) + Sync),
}

/// One coding run, then exit. The window is not opened. The model is the one
/// last launched, or a server that launch left behind. An edit lands in a
/// copy; this command does not apply it.
pub fn run(command: &RunCommand, env: &RunEnv) -> Result<i32, String> {
    let settings = SettingsStore::open(crate::paths::settings_path(&env.data_dir));
    let project = command
        .project
        .clone()
        .or_else(|| settings.current().get("lastProject").and_then(Value::as_str).map(str::to_string))
        .ok_or("Pass --project, or open a project in the Coding tab once so this command can reuse it.")?;
    let project = std::fs::canonicalize(&project).map_err(|_| format!("Not a folder: {project}"))?;
    let project = crate::paths::shown(&project)
        .to_string_lossy()
        .into_owned();
    // What this build cannot do is refused before a model is loaded for it.
    let request: crate::coding::CodingStartRequest = serde_json::from_value(serde_json::json!({
        "projectRoot": project, "task": command.task, "mode": command.mode.as_str()
    }))
    .map_err(|e| e.to_string())?;
    crate::coding::check_supported(&request)?;
    let profiles = Arc::new(ProfileStore::open(crate::paths::profiles_path(&env.data_dir)));
    let binary = match &env.binary {
        Some(binary) => binary.clone(),
        None => choose_binary(&settings.current()).1,
    };
    if binary.path.is_empty() {
        return Err("No llama.cpp binary found. Download one in the app, set one there, or put llama on PATH.".into());
    }
    let api = local_api_from_settings(&settings.current());

    let recorder = Recorder::new(profiles.clone());
    let supervisor = Supervisor::new(
        binary,
        env.data_dir.join("server.json"),
        Arc::new(move |status| recorder.observe(&status)),
        Arc::new(|| {}),
    );
    // The run's events arrive on its own thread. They cross to this one.
    let (events, lines) = std::sync::mpsc::channel::<Value>();
    let events = std::sync::Mutex::new(events);
    let coding = Arc::new(CodingSupervisor::open(env.data_dir.join("coding")));
    coding.set_memory(crate::memory_note::prompt_from_settings(&settings.current()));
    coding.set_hooks(
        Arc::new(move |event| {
            let _ = events.lock().unwrap_or_else(|e| e.into_inner()).send(event);
        }),
        Arc::new(|_| {}),
        Arc::new(|_| {}),
    );

    let result = (|| -> Result<i32, String> {
        supervisor.adopt_or_reap();
        let status = supervisor.status();
        if status.phase != "ready" {
            let saved = Saved { profiles: &profiles, model: command.model.as_deref(), api: &api, stop: env.stop, timeout: env.ready_timeout, say: env.say };
            start_saved_launch(
                &supervisor,
                &saved,
                None,
                &settings,
                crate::speculation::Task::for_coding_mode(command.mode.as_str()),
            )?;
        } else if let Some(model) = command.model.as_deref().filter(|model| !model_matches(&status, model)) {
            let loaded = status.config.as_ref().map(|c| basename(&c.model_path)).unwrap_or_else(|| "the running server".into());
            return Err(format!("{loaded} is already loaded. Quit and stop it before asking for {model}."));
        } else {
            (env.say)(&format!("using the model already running on port {}", status.port.unwrap_or(0)));
            relaunch_if_auto_needs_it(
                &supervisor,
                &settings,
                &api,
                env.stop,
                env.ready_timeout,
                crate::speculation::Task::for_coding_mode(command.mode.as_str()),
            )?;
        }
        if env.stop.load(Ordering::SeqCst) {
            return Ok(1);
        }
        let status = supervisor.status();
        if status.router.is_some() {
            return Err("The running server is a router launch, which this build's coding runs cannot address yet. Start a single model.".into());
        }
        let port = status.port.ok_or("The server has no port.")?;
        let model = status.config.as_ref().map(|c| basename(&c.model_path)).unwrap_or_else(|| "model".into());

        (env.say)(&format!("{} {project}", command.mode.as_str()));
        let mut request = request;
        request.context_window = status.context_per_slot;
        let (run, _identity) = coding.start(
            request,
            format!("http://127.0.0.1:{port}"),
            status.api_key.clone(),
            model,
            status.config.as_ref().map(|c| c.model_path.as_str()),
        )?;
        let _ = settings.patch(&serde_json::json!({ "lastProject": project }));

        let finished = loop {
            while let Ok(event) = lines.try_recv() {
                if let Some(line) = format_event(&event) {
                    (env.out)(&line);
                }
            }
            if env.stop.load(Ordering::SeqCst) {
                (env.say)("stopping");
                coding.cancel(&run.id);
            }
            if let Some(done) = coding.list().into_iter().find(|r| r.id == run.id && r.outcome != "running") {
                break done;
            }
            thread::sleep(Duration::from_millis(50));
        };
        // The last events were sent before the run was marked finished.
        while let Ok(event) = lines.try_recv() {
            if let Some(line) = format_event(&event) {
                (env.out)(&line);
            }
        }
        if !finished.answer.is_empty() {
            (env.out)("---");
            (env.out)(&finished.answer);
        }
        if command.mode != crate::cli::Mode::Inspect {
            let files: Vec<(String, String)> = coding
                .changes(&run.id)?
                .and_then(|changes| changes.get("files").and_then(Value::as_array).cloned())
                .unwrap_or_default()
                .iter()
                .map(|file| (text_of(file, "kind"), text_of(file, "path")))
                .collect();
            if files.is_empty() {
                (env.say)("the copy has no changes");
            } else {
                (env.say)("copy left unapplied:");
                for (kind, path) in files {
                    (env.say)(&format!("  {kind} {path}"));
                }
            }
        }
        Ok(exit_code_for(&finished.outcome))
    })();
    coding.shutdown();
    supervisor.shutdown();
    result
}

fn text_of(value: &Value, key: &str) -> String {
    value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn free_vram_mib(binary: &BinaryInfo) -> Option<f64> {
    read_devices(binary).first().map(|device| device.free_mi_b)
}

fn model_matches(status: &ServerStatus, model: &str) -> bool {
    let Some(config) = &status.config else { return status.router.is_some() };
    let needle = model.to_lowercase();
    config.model_path == model
        || crate::paths::ends_in(&config.model_path, model)
        || basename(&config.model_path).to_lowercase() == needle
}

fn basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string())
}

#[cfg(all(test, unix))]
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

    struct Ran {
        result: Result<i32, String>,
        said: Vec<String>,
        out: Vec<String>,
    }

    fn run_once(dir: &Path, command: RunCommand) -> Ran {
        let said = Mutex::new(Vec::<String>::new());
        let out = Mutex::new(Vec::<String>::new());
        let stop = AtomicBool::new(false);
        let say = |line: &str| said.lock().unwrap().push(line.to_string());
        let print = |line: &str| out.lock().unwrap().push(line.to_string());
        let env = RunEnv {
            data_dir: dir.to_path_buf(),
            binary: Some(binary()),
            stop: &stop,
            ready_timeout: READY_TIMEOUT,
            say: &say,
            out: &print,
        };
        let result = run(&command, &env);
        let (said, out) = (said.lock().unwrap().clone(), out.lock().unwrap().clone());
        Ran { result, said, out }
    }

    /// A project beside the data folder, not in it: the app refuses its own
    /// data folder as a project.
    fn project(dir: &Path) -> PathBuf {
        let project = PathBuf::from(format!("{}-project", dir.display()));
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join("note.txt"), "the note\n").unwrap();
        project
    }

    fn command(project: Option<&Path>, mode: crate::cli::Mode) -> RunCommand {
        RunCommand {
            project: project.map(|p| p.to_string_lossy().into_owned()),
            task: "What is in note.txt?".into(),
            mode,
            model: None,
        }
    }

    #[test]
    fn run_asks_the_model_prints_what_happens_then_the_answer_and_exits_zero() {
        let dir = data_dir("run-inspect");
        save_profile(&dir, &model(&dir, "m.gguf"), 1);
        let project = project(&dir);
        let ran = run_once(&dir, command(Some(&project), crate::cli::Mode::Inspect));
        assert_eq!(ran.result, Ok(0), "{:?} {:?}", ran.said, ran.out);
        assert_eq!(ran.said[0], "loading m.gguf");
        assert!(ran.said[1].starts_with("inspect "), "{:?}", ran.said);
        assert!(ran.out.iter().any(|line| line.starts_with("started inspect on m.gguf")), "{:?}", ran.out);
        assert!(ran.out.iter().any(|line| line == "round 1"), "{:?}", ran.out);
        assert!(ran.out.iter().any(|line| line.starts_with("tool ")), "{:?}", ran.out);
        let dashes = ran.out.iter().position(|line| line == "---").expect("the answer follows a rule");
        assert!(ran.out.len() == dashes + 2 && !ran.out[dashes + 1].is_empty(), "{:?}", ran.out);
        // Inspect makes no copy, so it says nothing about one.
        assert!(!ran.said.iter().any(|line| line.contains("copy")), "{:?}", ran.said);
        // The project is remembered for the next run, and nothing is left running.
        let settings = SettingsStore::open(crate::paths::settings_path(&dir));
        assert_eq!(
            settings.current()["lastProject"].as_str().map(Path::new),
            Some(fs::canonicalize(&project).unwrap().as_path())
        );
        assert!(!dir.join("server.json").exists());
        let _ = fs::remove_dir_all(project.clone());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_reuses_the_last_project_when_none_is_given() {
        let dir = data_dir("run-last");
        save_profile(&dir, &model(&dir, "m.gguf"), 1);
        let project = project(&dir);
        fs::write(
            crate::paths::settings_path(&dir),
            serde_json::json!({ "lastProject": project }).to_string(),
        )
        .unwrap();
        let ran = run_once(&dir, command(None, crate::cli::Mode::Inspect));
        assert_eq!(ran.result, Ok(0), "{:?}", ran.said);
        let _ = fs::remove_dir_all(project.clone());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_edit_run_reports_the_copy_it_left_and_never_touches_the_project() {
        let dir = data_dir("run-edit");
        save_profile(&dir, &model(&dir, "m.gguf"), 1);
        let project = project(&dir);
        let ran = run_once(&dir, command(Some(&project), crate::cli::Mode::Edit));
        assert_eq!(ran.result, Ok(0), "{:?} {:?}", ran.said, ran.out);
        assert!(ran.said.iter().any(|line| line == "the copy has no changes"), "{:?}", ran.said);
        assert_eq!(fs::read_to_string(project.join("note.txt")).unwrap(), "the note\n");
        let _ = fs::remove_dir_all(project.clone());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_says_what_is_missing_before_it_starts_anything() {
        let dir = data_dir("run-missing");
        let ran = run_once(&dir, command(None, crate::cli::Mode::Inspect));
        assert!(ran.result.unwrap_err().starts_with("Pass --project"));
        let gone = dir.join("nowhere");
        let ran = run_once(&dir, command(Some(&gone), crate::cli::Mode::Inspect));
        assert!(ran.result.unwrap_err().starts_with("Not a folder:"));
        let project = project(&dir);
        let ran = run_once(&dir, command(Some(&project), crate::cli::Mode::Inspect));
        assert_eq!(
            ran.result.unwrap_err(),
            "No model has been launched from the app yet. Launch one there once, then run this again."
        );
        assert!(ran.said.is_empty());
        let _ = fs::remove_dir_all(project.clone());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_mode_without_a_sandbox_is_refused_and_leaves_no_server() {
        if crate::sandbox::probe().ok {
            eprintln!("skipping: this machine can run commands in a box");
            return;
        }
        let dir = data_dir("run-commands");
        save_profile(&dir, &model(&dir, "m.gguf"), 1);
        let project = project(&dir);
        let ran = run_once(&dir, command(Some(&project), crate::cli::Mode::Run));
        assert_eq!(Some(ran.result.unwrap_err()), crate::sandbox::probe().reason.clone());
        // Refused before a model was loaded for it.
        assert!(ran.said.is_empty(), "{:?}", ran.said);
        assert!(!dir.join("server.json").exists());
        let _ = fs::remove_dir_all(project.clone());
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
    fn serve_falls_back_to_q8_0_when_f16_misses_the_wanted_context() {
        let eight_b = GgufMetadata {
            file_name: "llama-8b-q4.gguf".into(),
            file_size: 4_920_000_000,
            block_count: Some(32),
            context_length: Some(32768),
            embedding_length: Some(4096),
            head_count: Some(32),
            head_count_kv: Some(8),
            vocab_size: Some(128256),
            feed_forward_length: Some(14336),
            key_length: Some(128),
            value_length: Some(128),
            ..Default::default()
        };
        let mut config: LaunchConfig = serde_json::from_value(serde_json::json!({
            "modelPath": "/models/llama-8b-q4.gguf", "autoFit": false, "gpuLayers": 999, "contextSize": 32768,
            "flashAttn": false, "noWarmup": false, "cacheTypeK": "f16", "cacheTypeV": "f16",
            "parallel": 1, "threads": -1, "mmprojPath": null
        }))
        .unwrap();
        let said = Mutex::new(Vec::<String>::new());
        let say = |line: &str| said.lock().unwrap().push(line.to_string());
        let planned = prepare_with(config.clone(), &eight_b, Some(8142.0), 32 << 30, &binary(), &say).unwrap();
        assert_eq!((planned.cache_type_k.as_str(), planned.cache_type_v.as_str()), ("q8_0", "q8_0"));
        assert!(planned.flash_attn);
        assert!(said.lock().unwrap().iter().any(|line| line.contains("q8_0")), "{:?}", said.lock().unwrap());

        config.context_size = 4096;
        said.lock().unwrap().clear();
        let stays = prepare_with(config.clone(), &eight_b, Some(8142.0), 32 << 30, &binary(), &say).unwrap();
        assert_eq!((stays.cache_type_k.as_str(), stays.cache_type_v.as_str()), ("f16", "f16"));

        config.context_size = 32768;
        config.cache_type_k = "q4_0".into();
        config.cache_type_v = "q4_0".into();
        let explicit = prepare_with(config.clone(), &eight_b, Some(8142.0), 32 << 30, &binary(), &say).unwrap();
        assert_eq!((explicit.cache_type_k.as_str(), explicit.cache_type_v.as_str()), ("q4_0", "q4_0"));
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
