//! Owns one llama-server child, matching Electron's `supervisor.ts`.

use crate::local::{http_get, probe_health};
use crate::logs::{now_ms, LineSplitter, LogBuffer};
use crate::process::{is_alive, kill_group, spawn_group, SIGKILL, SIGTERM};
use crate::types::{
    BinaryInfo, LaunchConfig, LocalApiSettings, Modalities, RouterLaunch, RouterStatus, ServedModel, ServerStatus,
};
use serde_json::Value;
use std::fs;
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const HEALTH_INTERVAL: Duration = Duration::from_secs(1);
/// A large model from a slow disk.
const LOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long a loaded model has to say what it can do.
const PROPS_GRACE: Duration = Duration::from_secs(10);
const TERM_GRACE: Duration = Duration::from_secs(5);
const DEGRADED_AFTER: u32 = 3;

pub type StatusHook = Arc<dyn Fn(ServerStatus) + Send + Sync>;
pub type LogHook = Arc<dyn Fn() + Send + Sync>;

pub struct Supervisor {
    inner: Arc<Mutex<Inner>>,
    on_status: StatusHook,
    on_log: LogHook,
    /// Concrete mode the next start should pass to llama.cpp. Auto is resolved
    /// before start; the saved config keeps the user's setting.
    launch_speculation: Mutex<Option<String>>,
}

struct Inner {
    binary: BinaryInfo,
    handoff_path: PathBuf,
    logs: LogBuffer,
    child: Option<Child>,
    phase: String,
    port: Option<u16>,
    pid: Option<u32>,
    config: Option<LaunchConfig>,
    load_stage: Option<String>,
    error: Option<String>,
    exit_code: Option<i32>,
    ready_at: Option<u64>,
    started_at: Option<u64>,
    adopted: bool,
    modalities: Option<Modalities>,
    supports_tools: bool,
    effort_levels: Option<Vec<String>>,
    context_per_slot: Option<i64>,
    api_key: Option<String>,
    lan: bool,
    router_launch: Option<RouterLaunch>,
    router_models: Vec<ServedModel>,
    health_failures: u32,
    stopping: bool,
    /// How many times Stop was asked for. A start that sees it move gives up.
    stops: u64,
    /// The app is quitting: nothing starts any more.
    closed: bool,
    health_stop: Option<Arc<AtomicBool>>,
}

impl Supervisor {
    pub fn new(binary: BinaryInfo, handoff_path: PathBuf, on_status: StatusHook, on_log: LogHook) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                binary,
                handoff_path,
                logs: LogBuffer::new(),
                child: None,
                phase: "stopped".into(),
                port: None,
                pid: None,
                config: None,
                load_stage: None,
                error: None,
                exit_code: None,
                ready_at: None,
                started_at: None,
                adopted: false,
                modalities: None,
                supports_tools: false,
                effort_levels: None,
                context_per_slot: None,
                api_key: None,
                lan: false,
                router_launch: None,
                router_models: Vec::new(),
                health_failures: 0,
                stopping: false,
                stops: 0,
                closed: false,
                health_stop: None,
            })),
            on_status,
            on_log,
            launch_speculation: Mutex::new(None),
        }
    }

    /// The concrete speculation the running (or next) launch uses.
    pub fn set_launch_speculation(&self, mode: impl Into<String>) {
        *self.launch_speculation.lock().unwrap_or_else(|e| e.into_inner()) = Some(mode.into());
    }

    pub fn launch_speculation(&self) -> Option<String> {
        self.launch_speculation.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn status(&self) -> ServerStatus {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).status()
    }

    pub fn binary_info(&self) -> BinaryInfo {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).binary.clone()
    }

    pub fn set_binary(&self, binary: BinaryInfo) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.child.is_some() || inner.pid.is_some() {
            return Err("Stop the running server before changing the binary.".into());
        }
        inner.binary = binary;
        Ok(())
    }

    /// A line of the app's own in the server log.
    pub fn note(&self, text: String) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).logs.append("app", text);
        (self.on_log)();
    }

    pub fn logs_since(&self, after: u64) -> Vec<crate::types::LogLine> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).logs.since(after)
    }

    pub fn base_url(&self) -> Option<String> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .port
            .map(|port| format!("http://127.0.0.1:{port}"))
    }

    /// Read before the work that leads up to a start, for `start_since`.
    pub fn stops(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).stops
    }

    pub fn start(&self, config: LaunchConfig, api: LocalApiSettings) -> Result<ServerStatus, String> {
        self.start_since(config, api, self.stops())
    }

    /// Start, unless Stop was pressed since `since` was read. The status says
    /// which: a start that was stopped is not an error.
    pub fn start_since(&self, config: LaunchConfig, api: LocalApiSettings, since: u64) -> Result<ServerStatus, String> {
        config.validate()?;
        let (host, port, api) = self.prepare(api)?;
        let slot_dir = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .handoff_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("slots");
        let _ = crate::atomic::ensure_private_dir(&slot_dir);
        let binary = self.binary_info();
        let resolved = self.launch_speculation().unwrap_or_else(|| match config.speculative.as_deref() {
            Some(mode) if matches!(mode, "mtp" | "ngram" | "draft") => mode.to_string(),
            _ => "off".into(),
        });
        self.set_launch_speculation(resolved.clone());
        let mut args_config = config.clone();
        args_config.speculative = Some(resolved);
        let args = build_args(&args_config, port, &binary, Some(&host), Some(&slot_dir));
        self.spawn_server(args, port, api, Some(config), None, &[], since)?;
        Ok(self.status())
    }

    pub fn start_router(&self, launch: RouterLaunch, api: LocalApiSettings, since: u64) -> Result<ServerStatus, String> {
        launch.validate()?;
        let (host, port, api) = self.prepare(api)?;
        let data = self
            .inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .handoff_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let preset = data.join("router-presets.ini");
        let binary = self.binary_info();
        crate::atomic::write_file_atomic(&preset, &router_preset(&launch, &binary)).map_err(|e| e.to_string())?;
        let cache = data.join("router-cache");
        let _ = crate::atomic::ensure_private_dir(&cache);
        let mut args = binary.argv_prefix.clone();
        args.extend([
            "--models-preset".into(),
            preset.to_string_lossy().into_owned(),
            "--models-max".into(),
            launch.models_max.to_string(),
            "--host".into(),
            host,
            "--port".into(),
            port.to_string(),
        ]);
        let cache_s = cache.to_string_lossy().into_owned();
        self.spawn_server(
            args,
            port,
            api,
            None,
            Some(launch),
            &[
                ("HF_HUB_CACHE", cache_s.clone()),
                ("HUGGINGFACE_HUB_CACHE", cache_s.clone()),
                ("LLAMA_CACHE", cache_s),
            ],
            since,
        )?;
        Ok(self.status())
    }

    /// The address to listen on, and the settings with the key this launch
    /// uses. A free port gets a key of its own when none is set: any program
    /// on this computer can find the port, and only the app needs to know the
    /// key. A fixed port is left as it was set, for the programs that use it.
    fn prepare(&self, mut api: LocalApiSettings) -> Result<(String, u16, LocalApiSettings), String> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.child.is_some() || (inner.pid.is_some() && inner.adopted) {
            return Err("A server is already running. Stop it first.".into());
        }
        if inner.binary.path.is_empty() {
            return Err("No llama.cpp binary selected.".into());
        }
        if api.lan && api.api_key.is_empty() {
            return Err("Listening on the local network needs an API key. Set one under Settings > Local API, or turn the network off.".into());
        }
        let host = if api.lan { "0.0.0.0".to_string() } else { "127.0.0.1".to_string() };
        let port = if let Some(port) = api.port {
            if !port_free(port, &host) {
                return Err(format!(
                    "Port {port} is in use by another program. Choose another under Settings > Local API, or leave it empty for a free one each launch."
                ));
            }
            port
        } else {
            if api.api_key.is_empty() {
                api.api_key = new_key()?;
            }
            pick_free_port()?
        };
        Ok((host, port, api))
    }

    fn spawn_server(
        &self,
        args: Vec<String>,
        port: u16,
        api: LocalApiSettings,
        config: Option<LaunchConfig>,
        router: Option<RouterLaunch>,
        extra_env: &[(&str, String)],
        since: u64,
    ) -> Result<(), String> {
        let (binary, shown) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.closed || inner.stops != since {
                return Ok(());
            }
            // Checked again where the phase is taken: two starts can both have
            // passed the look in `prepare`.
            if inner.child.is_some() || inner.phase == "starting" {
                return Err("A server is already running. Stop it first.".into());
            }
            inner.config = config.clone();
            inner.router_launch = router.clone();
            inner.router_models = router.as_ref().map(initial_router_models).unwrap_or_default();
            inner.api_key = if api.api_key.is_empty() { None } else { Some(api.api_key.clone()) };
            inner.lan = api.lan;
            inner.port = Some(port);
            inner.exit_code = None;
            inner.ready_at = None;
            inner.adopted = false;
            inner.health_failures = 0;
            inner.started_at = Some(now_ms());
            inner.phase = "starting".into();
            inner.error = None;
            inner.load_stage = Some("Spawning process".into());
            let shown = format!("$ {} {}", inner.binary.path, redact_key(&args).join(" "));
            inner.logs.append("app", shown.clone());
            if inner.binary.processor_only {
                inner.logs.append("app", "It runs on the processor, which was chosen over the integrated graphics.");
            }
            (inner.binary.clone(), shown)
        };
        let _ = shown;
        (self.on_log)();
        (self.on_status)(self.status());

        let mut cmd = crate::graphics::command(&binary, &binary.path);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd.env_remove("LLAMA_API_KEY");
        if !api.api_key.is_empty() {
            cmd.env("LLAMA_API_KEY", &api.api_key);
        }
        for (key, value) in extra_env {
            cmd.env(key, value);
        }
        // Held from the last look at Stop until the process is on record, so
        // Stop finds either nothing started or a process to end.
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.closed || inner.stops != since {
            return Ok(());
        }
        let mut child = spawn_group(&mut cmd).map_err(|err| {
            inner.logs.append("app", format!("spawn failed: {err}"));
            inner.phase = "crashed".into();
            inner.error = Some(err.to_string());
            inner.load_stage = None;
            err.to_string()
        })?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        inner.pid = Some(pid);
        inner.child = Some(child);
        write_handoff(&inner);
        drop(inner);
        if let Some(stdout) = stdout {
            self.wire_stream(stdout, "stdout");
        }
        if let Some(stderr) = stderr {
            self.wire_stream(stderr, "stderr");
        }
        self.watch_exit();
        self.start_health();
        Ok(())
    }

    fn wire_stream(&self, mut stream: impl Read + Send + 'static, name: &'static str) {
        let inner = self.inner.clone();
        let on_status = self.on_status.clone();
        let on_log = self.on_log.clone();
        thread::spawn(move || {
            let mut splitter = LineSplitter::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => {
                        for line in splitter.flush() {
                            handle_line(&inner, name, &line, &on_status, &on_log);
                        }
                        break;
                    }
                    Ok(n) => {
                        let chunk = String::from_utf8_lossy(&buf[..n]);
                        for line in splitter.push(&chunk) {
                            handle_line(&inner, name, &line, &on_status, &on_log);
                        }
                    }
                    Err(_) => break,
                }
            }
        });
    }

    fn watch_exit(&self) {
        let inner = self.inner.clone();
        let on_status = self.on_status.clone();
        let on_log = self.on_log.clone();
        thread::spawn(move || {
            loop {
                let exited = {
                    let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.child.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(status)) => Some(status),
                            Ok(None) => None,
                            Err(_) => None,
                        },
                        None => return,
                    }
                };
                if let Some(status) = exited {
                    let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                    let code = status.code();
                    guard.exit_code = code;
                    stop_health_locked(&mut guard);
                    let signal = crate::platform::process::signal_name(&status);
                    guard.logs.append(
                        "app",
                        format!(
                            "process exited (code={}, signal={})",
                            code.map(|c| c.to_string()).unwrap_or_else(|| "null".into()),
                            signal.clone().unwrap_or_else(|| "none".into())
                        ),
                    );
                    let intentional = guard.stopping;
                    guard.child = None;
                    guard.pid = None;
                    guard.modalities = None;
                    guard.supports_tools = false;
                    guard.effort_levels = None;
                    guard.context_per_slot = None;
                    for model in &mut guard.router_models {
                        model.state = "unloaded".into();
                    }
                    let _ = fs::remove_file(&guard.handoff_path);
                    if intentional {
                        guard.phase = "stopped".into();
                        guard.error = None;
                    } else {
                        guard.phase = "crashed".into();
                        if guard.error.is_none() {
                            guard.error = Some(describe_crash(&guard, code, signal.as_deref()));
                        }
                    }
                    guard.load_stage = None;
                    let status = guard.status();
                    drop(guard);
                    on_log();
                    on_status(status);
                    return;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
    }

    fn start_health(&self) {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            stop_health_locked(&mut inner);
            inner.health_stop = Some(stop.clone());
        }
        let inner = self.inner.clone();
        let on_status = self.on_status.clone();
        let on_log = self.on_log.clone();
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                thread::sleep(HEALTH_INTERVAL);
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                check_health(&inner, &on_status, &on_log, &stop);
            }
        });
    }

    pub fn stop(&self) -> Result<ServerStatus, String> {
        let (pid, adopted) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.stops += 1;
            if inner.stopping {
                drop(inner);
                self.wait_until_stopped();
                return Ok(self.status());
            }
            if inner.child.is_none() && inner.pid.is_none() {
                inner.phase = "stopped".into();
                inner.error = None;
                inner.load_stage = None;
                let status = inner.status();
                drop(inner);
                (self.on_status)(status.clone());
                return Ok(status);
            }
            inner.stopping = true;
            inner.phase = "stopping".into();
            inner.load_stage = None;
            (inner.pid, inner.adopted)
        };
        (self.on_status)(self.status());
        if let Some(pid) = pid {
            kill_group(pid, SIGTERM);
            let deadline = std::time::Instant::now() + TERM_GRACE;
            while std::time::Instant::now() < deadline {
                if !is_alive(pid) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            if is_alive(pid) {
                {
                    let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                    inner.logs.append("app", format!("did not exit after {}ms, sending SIGKILL", TERM_GRACE.as_millis()));
                }
                (self.on_log)();
                kill_group(pid, SIGKILL);
                let kill_deadline = std::time::Instant::now() + Duration::from_secs(2);
                while std::time::Instant::now() < kill_deadline && is_alive(pid) {
                    thread::sleep(Duration::from_millis(50));
                }
            }
        }
        if adopted {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            stop_health_locked(&mut inner);
            inner.pid = None;
            inner.adopted = false;
            inner.stopping = false;
            let _ = fs::remove_file(&inner.handoff_path);
            inner.phase = if pid.is_some_and(is_alive) { "degraded".into() } else { "stopped".into() };
            if inner.phase == "degraded" {
                inner.error = Some(format!("could not terminate pid {}", pid.unwrap_or(0)));
            }
        } else {
            self.wait_until_stopped();
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.stopping = false;
            if inner.child.is_some() {
                if let Some(child) = inner.child.as_mut() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                inner.child = None;
                inner.pid = None;
                inner.phase = "stopped".into();
            }
        }
        let status = self.status();
        (self.on_status)(status.clone());
        Ok(status)
    }

    fn wait_until_stopped(&self) {
        let deadline = std::time::Instant::now() + TERM_GRACE + Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            let phase = self.status().phase;
            if phase == "stopped" || phase == "crashed" {
                return;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn shutdown(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).closed = true;
        let _ = self.stop();
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        stop_health_locked(&mut inner);
        if let Some(pid) = inner.pid {
            kill_group(pid, SIGKILL);
        }
        if let Some(child) = inner.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        inner.child = None;
        inner.pid = None;
    }

    /// The model a request will use, loaded and read.
    ///
    /// A router loads a model on its first request, but nothing knows its
    /// window or its tools before that. So it is loaded here first, and the
    /// caller gets the model as it will answer. That may unload another: the
    /// router keeps `modelsMax` of them.
    pub fn ensure_loaded(&self, id: Option<String>) -> Result<ServedModel, String> {
        let status = self.status();
        if status.phase != "ready" {
            return Err("Start a model first.".into());
        }
        let pick = served_model(&status, id.as_deref()).ok_or_else(|| "The server has no model to answer with.".to_string())?;
        if status.router.is_none() {
            return Ok(pick);
        }
        let known = |m: &ServedModel| m.state == "loaded" && m.context_per_slot.is_some();
        // What the last look saw may be from before another model pushed it out.
        read_router_models(&self.inner, &self.on_status);
        let model = |id: &str| self.status().router.and_then(|r| r.models.into_iter().find(|m| m.id == id));
        let now = model(&pick.id).unwrap_or(pick);
        if known(&now) {
            return Ok(now);
        }
        let url = status.port.map(|port| format!("http://127.0.0.1:{port}")).ok_or("The server has no port.")?;
        if now.state != "loaded" && now.state != "loading" {
            let body = serde_json::json!({ "model": now.id }).to_string();
            let (code, _) = crate::local::http_post_json(&url, "/models/load", status.api_key.as_deref(), &body, Duration::from_secs(30))?;
            // 400 is one already loading, or loaded since: the wait settles it.
            if !(200..300).contains(&code) && code != 400 {
                return Err(format!("The router would not load {}: HTTP {code}.", now.id));
            }
        }
        let deadline = std::time::Instant::now() + LOAD_TIMEOUT;
        let mut loaded_at = None;
        while std::time::Instant::now() < deadline {
            read_router_models(&self.inner, &self.on_status);
            let at = self.status();
            if at.pid != status.pid || !matches!(at.phase.as_str(), "ready" | "degraded") {
                return Err("The server stopped while the model was loading.".into());
            }
            match model(&now.id) {
                Some(m) if known(&m) => return Ok(m),
                // It answers requests even if it will not say what it can do.
                Some(m) if m.state == "loaded" && loaded_at.get_or_insert_with(std::time::Instant::now).elapsed() > PROPS_GRACE => return Ok(m),
                Some(m) if m.state == "failed" => return Err(format!("{} failed to load. The server log says why.", m.id)),
                _ => thread::sleep(Duration::from_millis(250)),
            }
        }
        Err(format!("{} did not finish loading in {} minutes.", now.id, LOAD_TIMEOUT.as_secs() / 60))
    }

    pub fn adopt_or_reap(&self) {
        let path = self.inner.lock().unwrap_or_else(|e| e.into_inner()).handoff_path.clone();
        let Ok(raw) = fs::read_to_string(&path) else { return };
        let Ok(value) = serde_json::from_str::<Value>(&raw) else { return };
        let Some(pid) = value.get("pid").and_then(Value::as_u64).map(|n| n as u32) else { return };
        let Some(port) = value.get("port").and_then(Value::as_u64).map(|n| n as u16) else { return };
        if !is_alive(pid) {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.logs.append("app", format!("cleaning up stale handoff for dead pid {pid}"));
            let _ = fs::remove_file(&path);
            drop(inner);
            (self.on_log)();
            return;
        }
        let url = format!("http://127.0.0.1:{port}");
        if probe_health(&url) {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.pid = Some(pid);
            inner.port = Some(port);
            inner.config = value.get("config").cloned().and_then(|v| serde_json::from_value(v).ok());
            inner.router_launch = value.get("router").cloned().and_then(|v| serde_json::from_value(v).ok());
            inner.router_models = inner.router_launch.as_ref().map(initial_router_models).unwrap_or_default();
            inner.api_key = value.get("apiKey").and_then(Value::as_str).map(str::to_string);
            inner.lan = value.get("lan").and_then(Value::as_bool).unwrap_or(false);
            inner.started_at = value.get("startedAt").and_then(Value::as_u64);
            inner.ready_at = Some(now_ms());
            inner.adopted = true;
            inner.phase = "ready".into();
            inner.logs.append("app", format!("adopted running llama-server pid {pid} on port {port}"));
            drop(inner);
            (self.on_log)();
            (self.on_status)(self.status());
            self.start_health();
        } else {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.logs.append("app", format!("pid {pid} is alive but not healthy; leaving it alone"));
            let _ = fs::remove_file(&path);
            drop(inner);
            (self.on_log)();
        }
    }
}

impl Inner {
    fn status(&self) -> ServerStatus {
        ServerStatus {
            phase: self.phase.clone(),
            pid: self.pid,
            port: self.port,
            config: self.config.clone(),
            load_stage: self.load_stage.clone(),
            started_at: self.started_at,
            error: self.error.clone(),
            exit_code: self.exit_code,
            ready_at: self.ready_at,
            adopted: self.adopted,
            context_per_slot: self.context_per_slot,
            modalities: self.modalities.clone(),
            supports_tools: self.supports_tools,
            effort_levels: self.effort_levels.clone(),
            api_key: self.api_key.clone(),
            lan: self.lan,
            router: self.router_launch.as_ref().map(|launch| RouterStatus {
                models_max: launch.models_max,
                models: self.router_models.clone(),
            }),
        }
    }
}

fn stop_health_locked(inner: &mut Inner) {
    if let Some(flag) = inner.health_stop.take() {
        flag.store(true, Ordering::SeqCst);
    }
}

fn handle_line(inner: &Arc<Mutex<Inner>>, stream: &str, line: &str, on_status: &StatusHook, on_log: &LogHook) {
    let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
    guard.logs.append(stream, line.to_string());
    let lower = line.to_ascii_lowercase();
    if (lower.contains("failed to load model")
        || lower.contains("failed to load models on startup")
        || lower.contains("failed to load draft model")
        || lower.contains("failed to load multimodal model")
        || lower.contains("error loading model"))
        && guard.router_launch.is_none()
    {
        guard.error = Some(line.trim().to_string());
        let status = guard.status();
        drop(guard);
        on_log();
        on_status(status);
        return;
    }
    if guard.phase == "starting" || guard.phase == "loading" {
        let stage = if lower.contains("loading model") {
            Some("Loading model")
        } else if lower.contains("model loaded") {
            Some("Model loaded, warming up")
        } else if lower.contains("http server is listening") || lower.contains("listening on http") {
            Some("Starting HTTP server")
        } else {
            None
        };
        if let Some(stage) = stage {
            guard.phase = "loading".into();
            guard.load_stage = Some(stage.into());
            let status = guard.status();
            drop(guard);
            on_log();
            on_status(status);
            return;
        }
    }
    drop(guard);
    on_log();
}

fn check_health(inner: &Arc<Mutex<Inner>>, on_status: &StatusHook, on_log: &LogHook, stop: &AtomicBool) {
    let (url, phase, adopted, pid, key) = {
        let guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        let url = guard.port.map(|port| format!("http://127.0.0.1:{port}"));
        (url, guard.phase.clone(), guard.adopted, guard.pid, guard.api_key.clone())
    };
    let Some(url) = url else { return };
    if probe_health(&url) {
        let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        // It answered, and has been told to stop since: it is not ready again.
        if stop.load(Ordering::SeqCst) || guard.stopping {
            return;
        }
        guard.health_failures = 0;
        let router = guard.router_launch.is_some();
        if guard.phase != "ready" {
            guard.ready_at = Some(now_ms());
            guard.phase = "ready".into();
            guard.error = None;
            guard.load_stage = None;
            let status = guard.status();
            drop(guard);
            on_status(status);
            if !router {
                read_modalities(inner, &url, key.as_deref(), on_status);
            }
        } else {
            drop(guard);
        }
        // A router's models come and go while it stays healthy.
        if router {
            read_router_models(inner, on_status);
        }
        return;
    }
    if adopted {
        if let Some(pid) = pid {
            if !is_alive(pid) {
                let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
                stop_health_locked(&mut guard);
                guard.logs.append("app", format!("adopted server pid {pid} is gone"));
                guard.pid = None;
                guard.adopted = false;
                let _ = fs::remove_file(&guard.handoff_path);
                guard.phase = "crashed".into();
                guard.error = Some("The adopted llama-server exited.".into());
                let status = guard.status();
                drop(guard);
                on_log();
                on_status(status);
                return;
            }
        }
    }
    if phase == "ready" || phase == "degraded" {
        let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.health_failures += 1;
        if guard.phase == "ready" && guard.health_failures >= DEGRADED_AFTER {
            guard.phase = "degraded".into();
            let status = guard.status();
            drop(guard);
            on_status(status);
        }
    }
}

struct Props {
    context_per_slot: Option<i64>,
    supports_tools: bool,
    effort_levels: Option<Vec<String>>,
    modalities: Modalities,
}

/// What the running model can do. In a router, `model` says which.
fn read_props(url: &str, key: Option<&str>, model: Option<&str>) -> Option<Props> {
    let path = match model {
        Some(id) => format!("/props?model={}", url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>()),
        None => "/props".into(),
    };
    let (status, body) = http_get(url, &path, key, Duration::from_secs(5)).ok()?;
    if !(200..300).contains(&status) {
        return None;
    }
    let props = serde_json::from_str::<Value>(&body).ok()?;
    let is = |path: &str| props.pointer(path).and_then(Value::as_bool).unwrap_or(false);
    Some(Props {
        context_per_slot: props.pointer("/default_generation_settings/n_ctx").and_then(Value::as_i64),
        supports_tools: is("/chat_template_caps/supports_tools") && is("/chat_template_caps/supports_tool_calls"),
        effort_levels: crate::effort::levels(&props),
        modalities: Modalities { vision: is("/modalities/vision"), audio: is("/modalities/audio"), video: is("/modalities/video") },
    })
}

fn read_modalities(inner: &Arc<Mutex<Inner>>, url: &str, key: Option<&str>, on_status: &StatusHook) {
    let Some(props) = read_props(url, key, None) else { return };
    let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
    if guard.pid.is_none() {
        return;
    }
    guard.context_per_slot = props.context_per_slot;
    guard.supports_tools = props.supports_tools;
    guard.effort_levels = props.effort_levels;
    guard.modalities = Some(props.modalities);
    let status = guard.status();
    drop(guard);
    on_status(status);
}

/// Which of the router's models are loaded, and for each one newly loaded
/// what it can do. That is read once: a model's launch does not change while
/// the router runs.
fn read_router_models(inner: &Arc<Mutex<Inner>>, on_status: &StatusHook) {
    let (url, key, pid, mut models) = {
        let guard = inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(port) = guard.port else { return };
        (format!("http://127.0.0.1:{port}"), guard.api_key.clone(), guard.pid, guard.router_models.clone())
    };
    let Ok((200, body)) = http_get(&url, "/models", key.as_deref(), Duration::from_secs(5)) else { return };
    let Ok(listed) = serde_json::from_str::<Value>(&body) else { return };
    let listed = listed["data"].as_array().cloned().unwrap_or_default();
    for model in &mut models {
        let status = listed.iter().find(|m| m["id"] == model.id.as_str()).map(|m| &m["status"]);
        model.state = match status {
            Some(s) if s["failed"] == true => "failed",
            Some(s) => match s["value"].as_str() {
                Some(state @ ("loaded" | "loading" | "failed")) => state,
                _ => "unloaded",
            },
            None => "unloaded",
        }
        .into();
        if model.state == "loaded" && model.context_per_slot.is_none() {
            if let Some(props) = read_props(&url, key.as_deref(), Some(&model.id)) {
                model.context_per_slot = props.context_per_slot;
                model.supports_tools = props.supports_tools;
                model.effort_levels = props.effort_levels;
                model.modalities = Some(props.modalities);
            }
        }
    }
    let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
    if guard.pid != pid || pid.is_none() || guard.stopping {
        return;
    }
    let shown = |all: &[ServedModel]| all.iter().map(|m| (m.state.clone(), m.context_per_slot)).collect::<Vec<_>>();
    if shown(&guard.router_models) == shown(&models) {
        return;
    }
    guard.router_models = models;
    let status = guard.status();
    drop(guard);
    on_status(status);
}

fn write_handoff(inner: &Inner) {
    let payload = serde_json::json!({
        "pid": inner.pid,
        "port": inner.port,
        "startedAt": inner.started_at,
        "config": inner.config,
        "router": inner.router_launch,
        "apiKey": inner.api_key,
        "lan": inner.lan,
    });
    let _ = crate::atomic::write_file_atomic(&inner.handoff_path, &payload.to_string());
}

fn describe_crash(inner: &Inner, code: Option<i32>, signal: Option<&str>) -> String {
    let recent = inner.logs.since(inner.logs.latest_seq().saturating_sub(5));
    let died_in_warmup = recent.iter().any(|line| line.text.to_ascii_lowercase().contains("warming up the model"));
    let how = if let Some(signal) = signal {
        format!("was killed by {signal}")
    } else {
        format!("exited with code {}", code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".into()))
    };
    if signal == Some("SIGSEGV") && died_in_warmup && inner.config.as_ref().map(|c| !c.no_warmup).unwrap_or(true) {
        return format!(
            "llama-server {how} during the model warmup run. This is a known failure on some ROCm builds rather than a problem with the model — enable \"Skip warmup (--no-warmup)\" and launch again."
        );
    }
    // Lowerbeam's own stop is not a crash, so this came from outside.
    if signal == Some("SIGKILL") {
        return "The system stopped llama-server, most likely because the computer ran out of memory. Try a shorter context, fewer concurrent chats or a smaller model.".into();
    }
    format!("llama-server {how}.")
}



pub fn build_args(
    config: &LaunchConfig,
    port: u16,
    binary: &BinaryInfo,
    host: Option<&str>,
    slot_dir: Option<&Path>,
) -> Vec<String> {
    if config.embed {
        return embedding_args(config, port, binary, host);
    }
    let can_fit = binary.flags.iter().any(|f| f == "--fit");
    let auto_fit = config.auto_fit && can_fit;
    let mut args = binary.argv_prefix.clone();
    args.extend([
        "--model".into(),
        config.model_path.clone(),
        "--host".into(),
        host.unwrap_or("127.0.0.1").into(),
        "--port".into(),
        port.to_string(),
        "--parallel".into(),
        config.parallel.to_string(),
        "--cache-type-k".into(),
        config.cache_type_k.clone(),
        "--cache-type-v".into(),
        config.cache_type_v.clone(),
        "--slots".into(),
        "--metrics".into(),
        "--props".into(),
        "--jinja".into(),
    ]);
    if auto_fit {
        args.push("--fit".into());
        args.push("on".into());
    } else {
        args.push("--ctx-size".into());
        args.push(config.context_size.to_string());
        args.push("--gpu-layers".into());
        args.push(config.gpu_layers.to_string());
    }
    if config.cpu_moe_layers == -1 {
        args.push("--cpu-moe".into());
    } else if config.cpu_moe_layers > 0 {
        args.push("--n-cpu-moe".into());
        args.push(config.cpu_moe_layers.to_string());
    }
    if let Some(mmproj) = &config.mmproj_path {
        args.push("--mmproj".into());
        args.push(mmproj.clone());
        if config.mmproj_offload == Some(false) && binary.flags.iter().any(|f| f == "--no-mmproj-offload") {
            args.push("--no-mmproj-offload".into());
        }
    }
    if binary.flash_attn_style == "value" {
        args.push("--flash-attn".into());
        args.push(if config.flash_attn { "on".into() } else { "off".into() });
    } else if config.flash_attn {
        args.push("--flash-attn".into());
    }
    if config.no_warmup {
        args.push("--no-warmup".into());
    }
    args.extend(speculative_args(config, binary));
    if let Some(dir) = slot_dir {
        if binary.flags.iter().any(|f| f == "--slot-save-path") {
            args.push("--slot-save-path".into());
            args.push(dir.to_string_lossy().into_owned());
        }
    }
    if config.threads > 0 {
        args.push("--threads".into());
        args.push(config.threads.to_string());
    }
    if let Some(alias) = &config.alias {
        if !alias.is_empty() {
            args.push("--alias".into());
            args.push(alias.clone());
        }
    }
    let extra = config.extra_args.trim();
    if !extra.is_empty() {
        args.extend(extra.split_whitespace().map(str::to_string));
    }
    args
}

fn embedding_args(config: &LaunchConfig, port: u16, binary: &BinaryInfo, host: Option<&str>) -> Vec<String> {
    let ctx = if config.context_size > 0 { config.context_size } else { 512 };
    let mut args = binary.argv_prefix.clone();
    args.extend([
        "--model".into(),
        config.model_path.clone(),
        "--host".into(),
        host.unwrap_or("127.0.0.1").into(),
        "--port".into(),
        port.to_string(),
        "--embeddings".into(),
        "--parallel".into(),
        "1".into(),
        "--ctx-size".into(),
        ctx.to_string(),
        "--gpu-layers".into(),
        "0".into(),
    ]);
    if config.threads > 0 {
        args.push("--threads".into());
        args.push(config.threads.to_string());
    }
    args
}

pub fn speculative_args(config: &LaunchConfig, binary: &BinaryInfo) -> Vec<String> {
    let mode = config.speculative.as_deref().unwrap_or("off");
    if mode == "off" || mode == "auto" {
        return Vec::new();
    }
    let typed = binary.flags.iter().any(|f| f == "--spec-type");
    if mode == "draft" {
        let Some(path) = config.draft_model_path.as_ref().filter(|p| !p.is_empty()) else {
            return Vec::new();
        };
        return if typed {
            vec!["--spec-type".into(), "draft-simple".into(), "--model-draft".into(), path.clone()]
        } else {
            vec!["--model-draft".into(), path.clone()]
        };
    }
    if !typed {
        return Vec::new();
    }
    vec![
        "--spec-type".into(),
        if mode == "mtp" { "draft-mtp".into() } else { "ngram-mod".into() },
    ]
}

pub fn redact_key(args: &[String]) -> Vec<String> {
    args.iter()
        .enumerate()
        .map(|(i, arg)| {
            if i > 0 && args[i - 1] == "--api-key" {
                "••••".into()
            } else {
                arg.clone()
            }
        })
        .collect()
}

/// A key for one launch, in the form the Generate button gives.
pub fn new_key() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    if !crate::platform::random::fill(&mut bytes) {
        return Err("The system gave no random numbers for the server's API key.".into());
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn pick_free_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    listener.local_addr().map(|addr| addr.port()).map_err(|e| e.to_string())
}

pub fn port_free(port: u16, host: &str) -> bool {
    TcpListener::bind((host, port)).is_ok()
}

pub fn model_id_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .trim_end_matches(".gguf")
        .trim_end_matches(".GGUF")
        .to_string()
}

pub fn router_ids(paths: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashMap::<String, u32>::new();
    paths
        .iter()
        .map(|path| {
            let base = model_id_of(path);
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            if *n == 1 {
                base
            } else {
                format!("{base}-{n}")
            }
        })
        .collect()
}

pub fn initial_router_models(launch: &RouterLaunch) -> Vec<ServedModel> {
    let ids = router_ids(&launch.models.iter().map(|m| m.model_path.clone()).collect::<Vec<_>>());
    launch
        .models
        .iter()
        .enumerate()
        .map(|(i, model)| ServedModel {
            id: ids[i].clone(),
            model_path: model.model_path.clone(),
            state: "unloaded".into(),
            context_per_slot: None,
            supports_tools: false,
            effort_levels: None,
            modalities: None,
            embed: Some(model.embed),
        })
        .collect()
}

pub fn router_preset(launch: &RouterLaunch, binary: &BinaryInfo) -> String {
    let ids = router_ids(&launch.models.iter().map(|m| m.model_path.clone()).collect::<Vec<_>>());
    let stripped = BinaryInfo {
        argv_prefix: Vec::new(),
        ..binary.clone()
    };
    let mut out = String::new();
    for (i, config) in launch.models.iter().enumerate() {
        let mut cfg = config.clone();
        cfg.alias = None;
        let argv = build_args(&cfg, 0, &stripped, None, None);
        out.push_str(&format!("[{}]\n", ids[i]));
        let mut j = 0;
        while j < argv.len() {
            let flag = &argv[j];
            let key = flag.trim_start_matches('-');
            let next = argv.get(j + 1);
            let value = if let Some(next) = next {
                let takes = !(next.starts_with("--")
                    || (next.starts_with('-') && next.chars().nth(1).is_some_and(|c| c.is_ascii_alphabetic())));
                if takes {
                    j += 1;
                    next.clone()
                } else {
                    "1".into()
                }
            } else {
                "1".into()
            };
            if key != "host" && key != "port" && key != "api-key" {
                out.push_str(&format!("{key} = {value}\n"));
            }
            j += 1;
        }
        out.push('\n');
    }
    out
}

fn served_model(status: &ServerStatus, wanted: Option<&str>) -> Option<ServedModel> {
    if status.phase == "stopped" || status.phase == "crashed" {
        return None;
    }
    if let Some(router) = &status.router {
        if let Some(wanted) = wanted {
            return router.models.iter().find(|m| m.id == wanted).cloned();
        }
        return router
            .models
            .iter()
            .find(|m| m.embed != Some(true) && m.state == "loaded")
            .cloned()
            .or_else(|| router.models.iter().find(|m| m.embed != Some(true)).cloned());
    }
    let config = status.config.as_ref()?;
    Some(ServedModel {
        id: config.alias.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| model_id_of(&config.model_path)),
        model_path: config.model_path.clone(),
        state: if status.phase == "ready" || status.phase == "degraded" {
            "loaded".into()
        } else {
            "loading".into()
        },
        context_per_slot: status.context_per_slot,
        supports_tools: status.supports_tools,
        effort_levels: status.effort_levels.clone(),
        modalities: status.modalities.clone(),
        embed: Some(config.embed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::BinaryInfo;

    fn server_bin() -> BinaryInfo {
        BinaryInfo {
            path: "/usr/bin/llama-server".into(),
            kind: "llama-server".into(),
            argv_prefix: vec![],
            version: "b6153".into(),
            flags: vec!["--flash-attn".into()],
            flag_docs: vec![],
            flash_attn_style: "bare".into(),
            devices: vec![],
            processor_only: false,
            label: "llama-server".into(),
        }
    }

    fn unified() -> BinaryInfo {
        BinaryInfo {
            path: "/home/x/.local/bin/llama".into(),
            kind: "unified".into(),
            argv_prefix: vec!["serve".into()],
            flash_attn_style: "value".into(),
            label: "llama serve".into(),
            ..server_bin()
        }
    }

    fn cfg() -> LaunchConfig {
        LaunchConfig {
            model_path: "/models/m.gguf".into(),
            auto_fit: true,
            gpu_layers: 999,
            context_size: 4096,
            flash_attn: true,
            no_warmup: false,
            cache_type_k: "f16".into(),
            cache_type_v: "f16".into(),
            parallel: 4,
            threads: -1,
            cpu_moe_layers: 0,
            mmproj_path: None,
            alias: Some("test".into()),
            extra_args: "--mlock --no-mmap".into(),
            speculative: None,
            draft_model_path: None,
            mmproj_offload: None,
            embed: false,
        }
    }

    #[test]
    fn build_args_matches_electron_flags() {
        let args = build_args(&cfg(), 12345, &server_bin(), None, None);
        assert_eq!(&args[..6], ["--model", "/models/m.gguf", "--host", "127.0.0.1", "--port", "12345"]);
        assert!(args.contains(&"--slots".into()));
        assert!(args.contains(&"--jinja".into()));
        assert!(!args.contains(&"--no-webui".into()));
        assert!(!args.contains(&"--threads".into()));
        assert!(args.contains(&"--mlock".into()));
        let unified_args = build_args(&cfg(), 12345, &unified(), None, None);
        assert_eq!(unified_args[0], "serve");
        let i = unified_args.iter().position(|a| a == "--flash-attn").unwrap();
        assert_eq!(unified_args[i + 1], "on");
        let mut moe = cfg();
        moe.cpu_moe_layers = -1;
        moe.auto_fit = false;
        assert!(build_args(&moe, 1, &unified(), None, None).contains(&"--cpu-moe".into()));
        moe.cpu_moe_layers = 24;
        let some = build_args(&moe, 1, &unified(), None, None);
        let i = some.iter().position(|a| a == "--n-cpu-moe").unwrap();
        assert_eq!(some[i + 1], "24");
    }

    #[test]
    fn a_free_port_gets_a_key_of_its_own_and_a_fixed_one_is_left_as_set() {
        let dir = std::env::temp_dir().join(format!("lb-key-{}", crate::conversations::uuid_v4()));
        let sup = Supervisor::new(server_bin(), dir.join("server.json"), Arc::new(|_| {}), Arc::new(|| {}));
        let key = |port: Option<u16>, set: &str| {
            sup.prepare(LocalApiSettings { port, api_key: set.into(), lan: false }).unwrap().2.api_key
        };
        let (one, two) = (key(None, ""), key(None, ""));
        assert_eq!(one.len(), 48);
        assert!(one.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(one, two);
        assert_eq!(key(None, "mine"), "mine");
        let fixed = pick_free_port().unwrap();
        assert_eq!(key(Some(fixed), ""), "");
        assert_eq!(key(Some(fixed), "mine"), "mine");
        // The network still needs a key someone chose.
        assert!(sup.prepare(LocalApiSettings { port: None, api_key: String::new(), lan: true }).is_err());
    }

    #[test]
    fn pick_free_port_and_health_on_closed_port() {
        let port = pick_free_port().unwrap();
        assert!(port > 0);
        assert!(!crate::local::probe_health(&format!("http://127.0.0.1:{port}")));
        assert!(is_alive(std::process::id()));
        assert!(!is_alive(0x7fff_fffe));
    }
}
