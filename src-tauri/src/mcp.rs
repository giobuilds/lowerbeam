//! Model Context Protocol client: programs on this computer, over stdio.
//! Servers on the web are in `mcp_http`; the registry holds both.
//!
//! Stdio servers are ordinary programs, one JSON-RPC message per line.
//! A command that is an `http://` or `https://` URL is a remote server.
//! Offline mode refuses those remote servers; a local stdio server the
//! person enabled still runs, matching Electron.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::mcp_http::HttpServer;
use crate::mcp_package::{self, Installed, Request};
use crate::network::{NetReason, NetworkGate, OFFLINE_MESSAGE};
use crate::process::{exit_signal, has_ended, kill_group, spawn_group, SIGTERM};
use crate::sandbox::{Gateway, Opening, ServerBox, ServerWork};

const PROTOCOL_VERSION: &str = "2025-06-18";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a server that comes as a package may take to download.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long the question for a newer version may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// How much of an answer from npm or uv is read. npm's has every version there was.
const MAX_SAID: u64 = 8 * 1024 * 1024;
/// A list longer than this is a server repeating itself.
pub const MAX_PAGES: usize = 50;
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<HashMap<String, String>>,
    #[serde(default)]
    pub enabled: bool,
    /// What a server on this computer can reach. None is one that runs outside
    /// the sandbox, as all did before there was one, and reaches what the person can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<McpSandbox>,
    /// Where its tools are offered. None is only in Chat, as before there was a choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered_in: Option<Vec<McpPlace>>,
    /// Its tools that are switched off, by the names the server gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools_off: Vec<String>,
}

impl McpServerConfig {
    fn offers(&self, place: McpPlace, tool_name: &str) -> bool {
        let bare = tool_name.strip_prefix(&self.id).and_then(|rest| rest.strip_prefix("__")).unwrap_or(tool_name);
        self.is_in(place) && !self.tools_off.iter().any(|off| off == bare)
    }

    fn is_in(&self, place: McpPlace) -> bool {
        self.offered_in.as_ref().map_or(place == McpPlace::Chat, |places| places.contains(&place))
    }
}

/// Where a model can be offered a server's tools: Chat, and the modes of a coding run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpPlace {
    Chat,
    Ask,
    Edit,
    Build,
}

impl McpPlace {
    /// A coding mode, by the name a run's record gives it.
    fn of_mode(mode: &str) -> Self {
        match mode {
            "run" => Self::Build,
            "edit" => Self::Edit,
            _ => Self::Ask,
        }
    }
}

/// The box of a server. It has a folder of its own, and no network unless given one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpSandbox {
    #[serde(default)]
    pub folders: Vec<McpFolder>,
    /// It reaches the internet, but not this computer or the local network.
    #[serde(default)]
    pub internet: bool,
}

impl McpSandbox {
    /// Something can leave it, or a folder of the person's can be changed.
    /// Without either, a coding run does not ask before a call.
    pub fn reaches_out(&self) -> bool {
        self.internet || self.folders.iter().any(|folder| folder.write)
    }
}

/// A folder of the person's that a server in the sandbox may use.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpFolder {
    pub path: String,
    /// It may change what is in there, not only read it.
    #[serde(default)]
    pub write: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub label: String,
    pub source: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub ok: bool,
    pub summary: String,
    pub content: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerState {
    pub id: String,
    pub name: String,
    pub status: String,
    pub error: Option<String>,
    pub tools: Vec<ToolDefinition>,
    pub server_name: Option<String>,
    pub log: Vec<String>,
    /// The package a server in the sandbox is run from.
    pub package: Option<McpPackage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct McpPackage {
    pub name: String,
    pub version: String,
}

impl From<Installed> for McpPackage {
    fn from(installed: Installed) -> Self {
        Self { name: installed.request.name, version: installed.version }
    }
}

pub fn is_http_command(command: &str) -> bool {
    let lower = command.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub fn server_env(own: &HashMap<String, String>) -> HashMap<String, String> {
    let mut env = HashMap::new();
    for (name, value) in std::env::vars() {
        if crate::platform::process::inherited(&name) {
            env.insert(name, value);
        }
    }
    for (name, value) in crate::process::outside_env() {
        let name = name.to_string_lossy();
        match value {
            Some(value) if crate::platform::process::inherited(&name) => env.insert(name.into_owned(), value.to_string_lossy().into_owned()),
            _ => env.remove(name.as_ref()),
        };
    }
    for (name, value) in own {
        // `Path` and `PATH` are one variable on Windows, and only one of them can win.
        env.retain(|held: &String, _| !crate::grant::same_name(held, name));
        env.insert(name.clone(), value.clone());
    }
    env
}



struct Pending {
    tx: std::sync::mpsc::Sender<Result<Value, String>>,
}

struct LiveStdio {
    child: Child,
    stdin: std::process::ChildStdin,
    next_id: u64,
    pending: Arc<Mutex<HashMap<u64, Pending>>>,
    stop: Arc<AtomicBool>,
    /// Reads what the server says on stderr.
    listening: thread::JoinHandle<()>,
    /// Its way to the internet from the sandbox, which closes with it.
    gateway: Option<Gateway>,
}

pub struct McpServer {
    /// What it was made from: its id and how it is started, which never change.
    /// Its name and whether it is switched on can, so those are asked of `saved`.
    config: McpServerConfig,
    saved: Mutex<McpServerConfig>,
    /// The app's data folder, where a server in the sandbox has its own.
    data_dir: Option<PathBuf>,
    /// The coding run it was started for, and its home for as long as that lasts.
    work: Option<(ServerWork, PathBuf)>,
    /// Asked before a download, which the app makes and not the server.
    network: Arc<NetworkGate>,
    package: Mutex<Option<McpPackage>>,
    /// Goes up at each stop, for a start that is under way to see.
    stops: AtomicU64,
    /// Held while a package is being downloaded.
    downloading: Mutex<()>,
    status: Mutex<String>,
    error: Mutex<Option<String>>,
    tools: Mutex<Vec<ToolDefinition>>,
    server_name: Mutex<Option<String>>,
    log: Arc<Mutex<Vec<String>>>,
    stdio: Mutex<Option<LiveStdio>>,
    http: Mutex<Option<Arc<HttpServer>>>,
    offline: AtomicBool,
    on_state: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl McpServer {
    pub fn new(config: McpServerConfig) -> Self {
        Self {
            saved: Mutex::new(config.clone()),
            config,
            data_dir: None,
            work: None,
            network: Arc::new(NetworkGate::new(false)),
            package: Mutex::new(None),
            stops: AtomicU64::new(0),
            downloading: Mutex::new(()),
            status: Mutex::new("stopped".into()),
            error: Mutex::new(None),
            tools: Mutex::new(Vec::new()),
            server_name: Mutex::new(None),
            log: Arc::new(Mutex::new(Vec::new())),
            stdio: Mutex::new(None),
            http: Mutex::new(None),
            offline: AtomicBool::new(false),
            on_state: Mutex::new(None),
        }
    }

    pub fn keeping_in(mut self, data_dir: Option<PathBuf>, network: Arc<NetworkGate>) -> Self {
        self.data_dir = data_dir;
        self.network = network;
        // Known from the start, for a server that is switched off.
        *self.package.get_mut().unwrap_or_else(|e| e.into_inner()) = self.installed().ok().flatten().map(McpPackage::from);
        self
    }

    pub fn set_listener(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        *self.on_state.lock().unwrap_or_else(|e| e.into_inner()) = Some(listener);
    }

    /// The settings as they were last saved.
    fn saved(&self) -> McpServerConfig {
        self.saved.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn state(&self) -> McpServerState {
        McpServerState {
            id: self.config.id.clone(),
            name: self.saved().name,
            status: self.status.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            error: self.error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            tools: self.tools.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            server_name: self.server_name.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            log: self.log.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            package: self.package.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        }
    }

    /// Test helper: the child process id, to prove it is gone after a stop.
    #[cfg(test)]
    pub fn pid(&self) -> Option<u32> {
        self.stdio
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|live| live.child.id())
    }

    pub fn start(self: &Arc<Self>, offline: bool) -> Result<(), String> {
        if self.stdio.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            || self.http.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        {
            return Ok(());
        }
        if is_http_command(&self.config.command) {
            if offline {
                self.offline.store(true, Ordering::SeqCst);
            }
            return self.start_http();
        }
        let stops = self.stops.load(Ordering::SeqCst);
        self.set_status("starting", None);
        let failed = |why: String| {
            self.set_status("failed", Some(why.clone()));
            Err(why)
        };
        match self.have_package(&|| self.stops.load(Ordering::SeqCst) != stops) {
            Ok(()) => {}
            // It was stopped meanwhile, and that has been said.
            Err(why) if self.stops.load(Ordering::SeqCst) != stops => return Err(why),
            Err(why) => return failed(why),
        }
        let stop = match self.spawn_stdio() {
            Ok(stop) => stop,
            Err(why) => return failed(why),
        };
        match self.greet_stdio(&stop) {
            Ok(()) => Ok(()),
            // It ended or was stopped meanwhile, and that has been said.
            Err(why) if !self.holds(&stop) => Err(why),
            Err(why) => {
                self.stop();
                failed(why)
            }
        }
    }

    /// The package this server is run from, when it is in the sandbox and comes as one.
    fn wanted_package(&self) -> Result<Option<(Request, Vec<String>, PathBuf)>, String> {
        let (Some(_), Some(data_dir)) = (&self.config.sandbox, &self.data_dir) else { return Ok(None) };
        Ok(mcp_package::read(&self.config.command, &self.config.args)?.map(|(request, args)| {
            let dir = mcp_package::place(&mcp_package::folder(data_dir, &self.config.id), &request);
            (request, args, dir)
        }))
    }

    /// Wait for the package while it is being downloaded.
    fn wait_for_package(&self, stopped: &dyn Fn() -> bool) -> Result<(), String> {
        while self.wanted_package()?.is_some() && self.installed()?.is_none() {
            if stopped() {
                return Err("The run was stopped.".into());
            }
            if !matches!(self.state().status.as_str(), "starting" | "downloading") {
                return Err("It is not downloaded. Switch it off and on under Tools to try again.".into());
            }
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Download the package, unless it is there already.
    fn have_package(&self, stopped: &dyn Fn() -> bool) -> Result<(), String> {
        let Some((request, _, dir)) = self.wanted_package()? else { return Ok(()) };
        let installed = match mcp_package::installed(&dir, &request) {
            Some(installed) => installed,
            None => {
                let _held = self.downloading.lock().unwrap_or_else(|e| e.into_inner());
                let _shown = self.network.hold(NetReason::McpPackage)?;
                self.set_status("downloading", None);
                let got = self.download(&request, &dir, stopped).and_then(|()| mcp_package::settle(&request, &dir));
                if got.is_err() {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                let got = got?;
                if stopped() {
                    return Err("The server was stopped.".into());
                }
                self.set_status("starting", None);
                got
            }
        };
        *self.package.lock().unwrap_or_else(|e| e.into_inner()) = Some(installed.into());
        Ok(())
    }

    fn download(&self, request: &Request, dir: &Path, stopped: &dyn Fn() -> bool) -> Result<(), String> {
        let _ = std::fs::remove_dir_all(dir);
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let none = HashMap::new();
        let run = mcp_package::download(request, dir, self.config.env.as_ref().unwrap_or(&none));
        match self.run_tool(run, dir, None, (DOWNLOAD_TIMEOUT, NetReason::McpPackage), stopped) {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(format!("{} could not be downloaded. The output says why.", request.spec)),
            Err(why) => Err(why),
        }
    }

    /// The newest version of the package, when it is later than the one here.
    fn newer_version(&self) -> Result<Option<String>, String> {
        let data_dir = self.data_dir.as_deref().ok_or("There is no data folder.")?;
        let (Some((.., dir)), Some(installed)) = (self.wanted_package()?, self.installed()?) else {
            return Err("There is no downloaded version of this server to compare with.".into());
        };
        let _shown = self.network.hold(NetReason::McpUpdate)?;
        let home = mcp_package::folder(data_dir, &self.config.id).join("check");
        let _ = std::fs::remove_dir_all(&home);
        let none = HashMap::new();
        let said = mcp_package::ask_newest(&installed, &dir, &home, self.config.env.as_ref().unwrap_or(&none))
            .and_then(|run| self.run_tool(run, &home, Some(&dir), (CHECK_TIMEOUT, NetReason::McpUpdate), &|| false));
        let _ = std::fs::remove_dir_all(&home);
        said?
            .and_then(|said| mcp_package::update_in(installed.request.tool, &said, &installed.version).ok())
            .ok_or_else(|| format!("The newest version of {} could not be found. The output says why.", installed.request.name))
    }

    /// Run npm or uv in a box with the internet and nothing of the person's,
    /// and give back what it says, or None when it fails. The thread that
    /// starts it stays until it ends, as the box needs.
    fn run_tool(&self, run: mcp_package::Run, home: &Path, package: Option<&Path>, (limit, reason): (Duration, NetReason), stopped: &dyn Fn() -> bool) -> Result<Option<String>, String> {
        let data_dir = self.data_dir.as_deref().ok_or("There is no data folder.")?;
        let (program, args, own) = run;
        let env = server_env(&own);
        let (mut cmd, opening) =
            crate::sandbox::server_command(&ServerBox { program, args: &args, env: &env, own: &own, home, data_dir, folders: &[], internet: true, package, work: None })?;
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = spawn_group(&mut cmd);
        drop(cmd);
        let mut child = child.map_err(|e| format!("{program} could not be started: {e}."))?;
        let listening = child.stderr.take().map(|stderr| listen_to(stderr, self.log.clone()));
        let reading = child.stdout.take().map(|mut stdout| {
            thread::spawn(move || {
                let mut said = Vec::new();
                let _ = stdout.by_ref().take(MAX_SAID).read_to_end(&mut said);
                let _ = std::io::copy(&mut stdout, &mut std::io::sink());
                String::from_utf8_lossy(&said).into_owned()
            })
        });
        let end = |child: &mut Child| {
            kill_group(child.id(), SIGTERM);
            let _ = child.kill();
            let _ = child.wait();
        };
        let log = self.log.clone();
        let _gateway = match opening.map(|opening| opening.open((self.network.clone(), reason), move |line| add_line(&log, line))).transpose() {
            Ok(gateway) => gateway,
            Err(e) => {
                end(&mut child);
                return Err(format!("{program} could not be given a way to the internet: {e}."));
            }
        };
        let until = Instant::now() + limit;
        let status = loop {
            let why = if stopped() {
                "The server was stopped.".to_string()
            } else if self.network.is_offline() {
                OFFLINE_MESSAGE.to_string()
            } else if Instant::now() > until {
                format!("{program} did not finish within {} minutes.", limit.as_secs() / 60)
            } else {
                match child.try_wait() {
                    Ok(None) => {
                        thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    Ok(Some(status)) => break status,
                    Err(e) => e.to_string(),
                }
            };
            end(&mut child);
            return Err(why);
        };
        if let Some(listening) = listening {
            let _ = listening.join();
        }
        let said = reading.and_then(|reading| reading.join().ok()).unwrap_or_default();
        Ok(status.success().then_some(said))
    }

    /// Start the program. What comes back tells it from one started later.
    fn spawn_stdio(self: &Arc<Self>) -> Result<Arc<AtomicBool>, String> {
        let (mut cmd, opening) = self.stdio_command()?;
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // The thread that starts the program is the one that reads it to its
        // end: bubblewrap ends a box when the thread that made it does.
        let (tell, started) = std::sync::mpsc::channel();
        let (hand, handed) = std::sync::mpsc::channel::<ChildStdout>();
        let pending = Arc::new(Mutex::new(HashMap::<u64, Pending>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let pending_r = pending.clone();
        let stop_r = stop.clone();
        let server: Weak<Self> = Arc::downgrade(self);
        thread::spawn(move || {
            let child = spawn_group(&mut cmd);
            drop(cmd);
            let _ = tell.send(child);
            let Ok(stdout) = handed.recv() else { return };
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                if stop_r.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(line) = line else { break };
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let Ok(message) = serde_json::from_str::<Value>(line) else { continue };
                let Some(id) = message.get("id").and_then(Value::as_u64) else { continue };
                let waiting = pending_r.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                if let Some(waiting) = waiting {
                    if let Some(error) = message.get("error") {
                        let text = error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("The server returned an error.")
                            .to_string();
                        let _ = waiting.tx.send(Err(text));
                    } else {
                        let _ = waiting.tx.send(Ok(message.get("result").cloned().unwrap_or(Value::Null)));
                    }
                }
            }
            if let Some(server) = server.upgrade() {
                server.ended(&stop_r);
            }
        });
        let started = started.recv().map_err(|_| format!("{} could not be started.", self.config.command))?;
        let mut child = started.map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("There is no program called {} on this computer.", self.config.command),
            _ => format!("{} could not be started: {e}.", self.config.command),
        })?;
        let stdin = child.stdin.take().ok_or("The server has no stdin.")?;
        let stdout = child.stdout.take().ok_or("The server has no stdout.")?;
        let stderr = child.stderr.take().ok_or("The server has no stderr.")?;
        // Kept as it arrives: a server that fails to start says why here.
        let log_r = self.log.clone();
        log_r.lock().unwrap_or_else(|e| e.into_inner()).clear();
        if let Some(installed) = self.installed()?.filter(|installed| !installed.scripts.is_empty()) {
            let line = format!("Lowerbeam: the install script of {} was not run. If the server does not work, that can be why.", installed.scripts.join(", "));
            add_line(&log_r, line);
        }
        let listening = listen_to(stderr, log_r);
        let log = self.log.clone();
        let gateway = match opening.map(|opening| opening.open((self.network.clone(), NetReason::McpServer), move |line| add_line(&log, line))) {
            None => None,
            Some(Ok(gateway)) => Some(gateway),
            Some(Err(e)) => {
                kill_group(child.id(), SIGTERM);
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("Not started, because its way to the internet could not be made: {e}."));
            }
        };
        *self.stdio.lock().unwrap_or_else(|e| e.into_inner()) = Some(LiveStdio {
            child,
            stdin,
            next_id: 1,
            pending,
            stop: stop.clone(),
            listening,
            gateway,
        });
        // Only now, so that a program that ends at once is found in its place.
        let _ = hand.send(stdout);
        Ok(stop)
    }

    /// How this server is started: in its box, or as the person would.
    fn stdio_command(&self) -> Result<(Command, Option<Opening>), String> {
        let none = HashMap::new();
        let own = self.config.env.as_ref().unwrap_or(&none);
        let env = server_env(own);
        if let Some(sandbox) = &self.config.sandbox {
            let data_dir = self.data_dir.as_deref().ok_or("Not started: there is no folder to keep the server's files in.")?;
            let package = self.wanted_package()?;
            let installed = self.installed()?;
            let (program, args, package) = match (&package, &installed) {
                (Some((_, args, dir)), Some(installed)) => (installed.program.to_string_lossy(), args, Some(dir.as_path())),
                (Some((request, ..)), None) => return Err(format!("{} is not downloaded.", request.name)),
                (None, _) => (self.config.command.as_str().into(), &self.config.args, None),
            };
            let shared = own_folder(data_dir, &self.config.id);
            return crate::sandbox::server_command(&ServerBox {
                program: &program,
                args,
                package,
                env: &env,
                own,
                home: self.work.as_ref().map_or(shared.as_path(), |(_, home)| home.as_path()),
                data_dir,
                folders: &sandbox.folders,
                internet: sandbox.internet,
                work: self.work.as_ref().map(|(work, _)| work),
            });
        }
        let path = env.iter().find(|(name, _)| crate::grant::same_name(name, "PATH")).map(|(_, value)| value.as_str());
        let mut cmd = crate::process::command(crate::process::find_program(&self.config.command, path));
        cmd.args(&self.config.args).env_clear().envs(&env);
        Ok((cmd, None))
    }

    fn installed(&self) -> Result<Option<Installed>, String> {
        Ok(self.wanted_package()?.and_then(|(request, _, dir)| mcp_package::installed(&dir, &request)))
    }

    fn holds(&self, stop: &Arc<AtomicBool>) -> bool {
        self.stdio.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|live| Arc::ptr_eq(&live.stop, stop))
    }

    /// The program closed its output, so it can answer nothing more.
    fn ended(&self, stop: &Arc<AtomicBool>) {
        let mut held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
        if !held.as_ref().is_some_and(|live| Arc::ptr_eq(&live.stop, stop)) {
            // Stopped on purpose.
            return;
        }
        let Some(mut live) = held.take() else { return };
        let how = match finish(&mut live) {
            Some(status) => match (status.code(), exit_signal(&status)) {
                (Some(code), _) => format!(" (exit code {code})"),
                (_, Some(signal)) => format!(" (signal {signal})"),
                _ => String::new(),
            },
            None => String::new(),
        };
        let why = format!("{} stopped by itself{how}. Switch it off and on to start it again.", self.saved().name);
        // Marked while the place is held, so that a stop or a start that comes
        // now has the last word.
        self.tools.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.mark("failed", Some(why.clone()));
        drop(held);
        self.notify();
        for (_, waiting) in live.pending.lock().unwrap_or_else(|e| e.into_inner()).drain() {
            let _ = waiting.tx.send(Err(why.clone()));
        }
    }

    fn greet_stdio(&self, stop: &Arc<AtomicBool>) -> Result<(), String> {
        let init = self.request_within(
            START_TIMEOUT,
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "Lowerbeam", "version": VERSION }
            }),
        )?;
        *self.server_name.lock().unwrap_or_else(|e| e.into_inner()) = init
            .get("serverInfo")
            .and_then(|info| info.get("name"))
            .and_then(Value::as_str)
            .map(str::to_string);
        self.notify_stdio("notifications/initialized", json!({}))?;
        let mut listed = Vec::new();
        let mut cursor = Value::Null;
        for _ in 0..MAX_PAGES {
            let params = if cursor.is_null() { json!({}) } else { json!({ "cursor": cursor }) };
            let page = self.request_stdio("tools/list", params)?;
            listed.extend(page["tools"].as_array().cloned().unwrap_or_default());
            let next = page["nextCursor"].clone();
            if !next.is_string() || next == cursor {
                break;
            }
            cursor = next;
        }
        {
            let held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
            if !held.as_ref().is_some_and(|live| Arc::ptr_eq(&live.stop, stop)) {
                return Err("The server is not running.".into());
            }
            *self.tools.lock().unwrap_or_else(|e| e.into_inner()) = tools_from(&self.saved(), listed);
            self.mark("ready", None);
        }
        self.notify();
        Ok(())
    }

    fn start_http(&self) -> Result<(), String> {
        let failed = |why: String| {
            self.set_status("failed", Some(why.clone()));
            Err(why)
        };
        let server = match HttpServer::new(&self.config.command, self.config.env.as_ref().unwrap_or(&HashMap::new())) {
            Ok(server) => Arc::new(server),
            Err(why) => return failed(why),
        };
        {
            let mut http = self.http.lock().unwrap_or_else(|e| e.into_inner());
            // Asked with the lock held: going offline marks first and looks here second.
            if self.offline.load(Ordering::SeqCst) {
                drop(http);
                return failed(crate::network::OFFLINE_MESSAGE.into());
            }
            if http.is_some() {
                return Ok(());
            }
            *http = Some(server.clone());
        }
        self.set_status("starting", None);
        let connected = {
            let _shown = self.shown();
            server.connect()
        };
        let mut http = self.http.lock().unwrap_or_else(|e| e.into_inner());
        if server.is_closed() || !http.as_ref().is_some_and(|held| Arc::ptr_eq(held, &server)) {
            // Stopped meanwhile, and whoever did that has said so.
            return Err(crate::mcp_http::STOPPED.into());
        }
        match connected {
            Ok(connected) => {
                *self.server_name.lock().unwrap_or_else(|e| e.into_inner()) = connected.server_name;
                *self.tools.lock().unwrap_or_else(|e| e.into_inner()) = tools_from(&self.saved(), connected.tools);
                *self.log.lock().unwrap_or_else(|e| e.into_inner()) = connected.notes;
                drop(http);
                self.set_status("ready", None);
                Ok(())
            }
            Err(why) => {
                *http = None;
                drop(http);
                server.close(true);
                failed(why)
            }
        }
    }

    /// Puts it in the badge while the app talks to a server on the web, and not
    /// to one on this computer that has a web address. Offline has let go of it
    /// by itself, so what `hold` refuses is not asked here.
    fn shown(&self) -> Option<crate::network::HoldGuard<'_>> {
        let url = url::Url::parse(self.config.command.trim()).ok()?;
        let here = match url.host()? {
            url::Host::Domain(name) => name == "localhost" || name.ends_with(".localhost"),
            url::Host::Ipv4(ip) => ip.is_loopback(),
            url::Host::Ipv6(ip) => ip.is_loopback(),
        };
        if here { None } else { self.network.hold(NetReason::McpServer).ok() }
    }

    /// The Offline switch moved. A server on the web is let go at once, with
    /// whatever it was doing, and comes back when the network does. One in the
    /// sandbox runs on, without the internet it was allowed.
    pub fn set_offline(self: &Arc<Self>, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
        if offline {
            if let Some(gateway) = self.stdio.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|live| live.gateway.as_ref()) {
                gateway.cut();
            }
        }
        if !self.saved().enabled {
            return;
        }
        // Of those on this computer, only one whose download Offline stopped waits for this.
        let waits = self.error.lock().unwrap_or_else(|e| e.into_inner()).as_deref() == Some(OFFLINE_MESSAGE);
        if !is_http_command(&self.config.command) && (offline || !waits) {
            return;
        }
        if offline {
            if let Some(server) = self.http.lock().unwrap_or_else(|e| e.into_inner()).take() {
                server.close(false);
            }
            self.tools.lock().unwrap_or_else(|e| e.into_inner()).clear();
            self.set_status("failed", Some(crate::network::OFFLINE_MESSAGE.into()));
        } else {
            let server = self.clone();
            thread::spawn(move || {
                let _ = server.start(false);
            });
        }
    }

    pub fn call(&self, tool_name: &str, args: &Value) -> ToolResult {
        let state = self.state();
        if state.status != "ready" {
            return ToolResult {
                ok: false,
                summary: format!("{} is not running", self.saved().name),
                content: state.error.unwrap_or_else(|| "The server is not available.".into()),
            };
        }
        let prefix = format!("{}__", self.config.id);
        let bare = tool_name.strip_prefix(&prefix).unwrap_or(tool_name);
        let result = if is_http_command(&self.config.command) {
            let server = self.http.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let _shown = self.shown();
            server.ok_or_else(|| crate::mcp_http::STOPPED.to_string()).and_then(|server| server.call(bare, args))
        } else {
            self.request_stdio("tools/call", json!({ "name": bare, "arguments": args }))
        };
        match result {
            Ok(value) => {
                let text = value
                    .get("content")
                    .and_then(Value::as_array)
                    .map(|parts| {
                        parts
                            .iter()
                            .map(|part| {
                                if part.get("type").and_then(Value::as_str) == Some("text") {
                                    part.get("text").and_then(Value::as_str).unwrap_or("").to_string()
                                } else {
                                    format!("[{}]", part.get("type").and_then(Value::as_str).unwrap_or("content"))
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let is_error = value.get("isError").and_then(Value::as_bool).unwrap_or(false);
                ToolResult {
                    ok: !is_error,
                    summary: format!("{bare} via {}", self.saved().name),
                    content: if text.trim().is_empty() {
                        "(the tool returned nothing)".into()
                    } else {
                        text.trim().to_string()
                    },
                }
            }
            Err(err) => ToolResult {
                ok: false,
                summary: format!("{bare} failed"),
                content: err,
            },
        }
    }

    pub fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        // A download sees that and ends. The next one uses the same folder.
        drop(self.downloading.lock().unwrap_or_else(|e| e.into_inner()));
        let live = {
            let mut held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
            self.mark("stopped", None);
            held.take()
        };
        self.notify();
        if let Some(server) = self.http.lock().unwrap_or_else(|e| e.into_inner()).take() {
            server.close(!self.offline.load(Ordering::SeqCst));
        }
        if let Some(mut live) = live {
            live.stop.store(true, Ordering::SeqCst);
            kill_group(live.child.id(), SIGTERM);
            let _ = live.child.kill();
            let _ = live.child.wait();
            let pending = live.pending.lock().unwrap_or_else(|e| e.into_inner());
            for (_, waiting) in pending.iter() {
                let _ = waiting.tx.send(Err("The server was stopped.".into()));
            }
        }
        self.tools.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn request_stdio(&self, method: &str, params: Value) -> Result<Value, String> {
        self.request_within(REQUEST_TIMEOUT, method, params)
    }

    fn request_within(&self, limit: Duration, method: &str, params: Value) -> Result<Value, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (id, pending) = {
            let mut held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
            let live = held.as_mut().ok_or("The server is not running.")?;
            let id = live.next_id;
            live.next_id += 1;
            live.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending { tx });
            let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            // One that has ended refuses this, and the answer says so: its
            // reader is about to tell everyone who waits.
            if let Err(e) = writeln!(live.stdin, "{line}").and_then(|()| live.stdin.flush()) {
                if e.kind() != std::io::ErrorKind::BrokenPipe {
                    live.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    return Err(e.to_string());
                }
            }
            (id, live.pending.clone())
        };
        rx.recv_timeout(limit).unwrap_or_else(|_| {
            pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            Err(format!("The server did not answer {method} within {} seconds.", limit.as_secs()))
        })
    }

    fn notify_stdio(&self, method: &str, params: Value) -> Result<(), String> {
        let mut held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
        let live = held.as_mut().ok_or("The server is not running.")?;
        let line = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        writeln!(live.stdin, "{line}").map_err(|e| e.to_string())?;
        live.stdin.flush().map_err(|e| e.to_string())
    }

    fn set_status(&self, status: &str, error: Option<String>) {
        self.mark(status, error);
        self.notify();
    }

    fn mark(&self, status: &str, error: Option<String>) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status.to_string();
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = error;
    }

    fn notify(&self) {
        if let Some(listener) = self.on_state.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            listener();
        }
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// See a program out that has closed its output, with whatever it started, and
/// let the last of what it said arrive.
fn finish(live: &mut LiveStdio) -> Option<ExitStatus> {
    let wait_for = |done: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_millis(500);
        while !done() && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        done()
    };
    let by_itself = wait_for(&|| has_ended(&live.child));
    kill_group(live.child.id(), SIGTERM);
    if !by_itself {
        let _ = live.child.kill();
    }
    let status = live.child.wait().ok();
    wait_for(&|| live.listening.is_finished());
    status.filter(|_| by_itself)
}

/// Keep what a program says on stderr, as it arrives.
fn listen_to(stderr: std::process::ChildStderr, log: Arc<Mutex<Vec<String>>>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for line in BufReader::new(stderr).split(b'\n') {
            let Ok(line) = line else { break };
            let line = String::from_utf8_lossy(&line).trim().to_string();
            if !line.is_empty() {
                add_line(&log, line);
            }
        }
    })
}

/// Add to a server's recent output, which has room for 40 lines.
fn add_line(log: &Mutex<Vec<String>>, line: String) {
    let mut held = log.lock().unwrap_or_else(|e| e.into_inner());
    held.push(line);
    let extra = held.len().saturating_sub(40);
    held.drain(..extra);
}

/// Where the server called `id` keeps its files when it runs in the sandbox.
fn own_folder(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("mcp").join(id)
}

/// Where the servers of coding runs have their homes. No server's id has a dot.
fn work_folder(data_dir: &Path) -> PathBuf {
    data_dir.join("mcp").join(".runs")
}

/// The most of one result that Chat gives the model, in characters. As much as
/// of a web page: it stays in the context for the rest of the reply.
const CHAT_RESULT: usize = 6000;

fn shortened(text: String) -> String {
    let Some((end, _)) = text.char_indices().nth(CHAT_RESULT) else { return text };
    let left = text[end..].chars().count();
    format!("{}\n\n[cut here: {left} more characters were left out. If you need them, ask the tool for less at a time, or for the next part.]", &text[..end])
}

fn tools_from(config: &McpServerConfig, listed: Vec<Value>) -> Vec<ToolDefinition> {
    listed
        .into_iter()
        .map(|tool| {
            let name = tool.get("name").and_then(Value::as_str).unwrap_or("tool").to_string();
            ToolDefinition {
                name: format!("{}__{name}", config.id),
                label: name.clone(),
                source: "mcp".into(),
                description: tool
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or(&format!("{name} (from {})", config.name))
                    .to_string(),
                parameters: crate::mcp_schema::arguments(tool.get("inputSchema")),
            }
        })
        .collect()
}

pub struct McpRegistry {
    servers: Mutex<Vec<Arc<McpServer>>>,
    persist: Box<dyn Fn(&[McpServerConfig]) + Send + Sync>,
    data_dir: Option<PathBuf>,
    network: Arc<NetworkGate>,
    /// Held while a newer version of a package is downloaded.
    updating: Mutex<()>,
    /// How many coding runs have servers of their own.
    working: AtomicU64,
    /// Those servers, for as long as they run.
    lent: Mutex<Vec<Weak<McpServer>>>,
    on_state: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl McpRegistry {
    pub fn new(persist: impl Fn(&[McpServerConfig]) + Send + Sync + 'static) -> Self {
        Self {
            servers: Mutex::new(Vec::new()),
            persist: Box::new(persist),
            data_dir: None,
            network: Arc::new(NetworkGate::new(false)),
            updating: Mutex::new(()),
            working: AtomicU64::new(0),
            lent: Mutex::new(Vec::new()),
            on_state: Mutex::new(None),
        }
    }

    /// Servers in the sandbox get their folders in the app's data folder.
    pub fn keeping_in(mut self, data_dir: PathBuf, network: Arc<NetworkGate>) -> Self {
        // Left by a run that was cut off.
        let _ = std::fs::remove_dir_all(work_folder(&data_dir));
        self.data_dir = Some(data_dir);
        self.network = network;
        self
    }

    pub fn set_listener(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        *self.on_state.lock().unwrap_or_else(|e| e.into_inner()) = Some(listener);
    }

    pub fn apply(&self, configs: Vec<McpServerConfig>, offline: bool) {
        // Stopping or starting a server reports its status, and the report reads
        // this list. So the list is settled first, and let go before either.
        let mut stopping = Vec::new();
        let mut starting = Vec::new();
        {
            let mut servers = self.servers.lock().unwrap_or_else(|e| e.into_inner());
            let mut before = std::mem::take(&mut *servers);
            for config in &configs {
                let held = before.iter().position(|server| server.config.id == config.id).map(|at| before.remove(at));
                if let Some(existing) = held {
                    if same_command(&existing.config, config) {
                        *existing.saved.lock().unwrap_or_else(|e| e.into_inner()) = config.clone();
                        let stopped = existing.state().status == "stopped";
                        if config.enabled && stopped {
                            starting.push(existing.clone());
                        }
                        if !config.enabled && !stopped {
                            stopping.push(existing.clone());
                        }
                        servers.push(existing);
                        continue;
                    }
                    stopping.push(existing);
                }
                let server = Arc::new(McpServer::new(config.clone()).keeping_in(self.data_dir.clone(), self.network.clone()));
                let notify = self.on_state.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(notify) = notify {
                    server.set_listener(notify);
                }
                if config.enabled {
                    starting.push(server.clone());
                }
                servers.push(server);
            }
            stopping.append(&mut before);
        }
        for server in stopping {
            server.stop();
            // One of the same name later is another server, and does not get this one's files.
            if let Some(data_dir) = self.data_dir.as_ref().filter(|_| !configs.iter().any(|config| config.id == server.config.id)) {
                let _ = std::fs::remove_dir_all(own_folder(data_dir, &server.config.id));
                let _ = std::fs::remove_dir_all(mcp_package::folder(data_dir, &server.config.id));
            }
        }
        for server in starting {
            thread::spawn(move || {
                let _ = server.start(offline);
            });
        }
        (self.persist)(&configs);
        self.emit();
    }

    pub fn apply_wait(&self, configs: Vec<McpServerConfig>, offline: bool) {
        self.apply(configs.clone(), offline);
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            let states = self.states();
            let pending = configs.iter().any(|config| {
                config.enabled
                    && states
                        .iter()
                        .find(|state| state.id == config.id)
                        .map(|state| state.status == "starting" || state.status == "stopped")
                        .unwrap_or(true)
            });
            if !pending {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
    }

    pub fn configs(&self) -> Vec<McpServerConfig> {
        self.servers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|server| server.saved())
            .collect()
    }

    pub fn states(&self) -> Vec<McpServerState> {
        self.servers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|server| server.state())
            .collect()
    }

    fn server(&self, id: &str) -> Result<Arc<McpServer>, String> {
        let servers = self.servers.lock().unwrap_or_else(|e| e.into_inner());
        servers.iter().find(|server| server.config.id == id).cloned().ok_or_else(|| "That server is no longer in the list.".into())
    }

    /// The version a server's package could be updated to, if there is one.
    pub fn newer_version(&self, id: &str) -> Result<Option<String>, String> {
        self.server(id)?.newer_version()
    }

    /// Download `version` of a server's package while the one it has runs on.
    /// What comes back is the list with that version in the server's command,
    /// to be saved and applied. When this fails, nothing has changed.
    pub fn download_version(&self, id: &str, version: &str) -> Result<Vec<McpServerConfig>, String> {
        let _one_at_a_time = self.updating.lock().unwrap_or_else(|e| e.into_inner());
        let server = self.server(id)?;
        let args = mcp_package::at_version(&server.config.command, &server.config.args, version)?;
        let next = McpServer::new(McpServerConfig { args: args.clone(), ..server.config.clone() }).keeping_in(self.data_dir.clone(), self.network.clone());
        // Removed or changed meanwhile, there is nothing to update.
        let changed = || !self.server(id).is_ok_and(|now| same_command(&now.config, &server.config));
        if let Err(why) = next.have_package(&changed) {
            for line in next.state().log {
                add_line(&server.log, line);
            }
            return Err(why);
        }
        let mut configs = self.configs();
        for config in configs.iter_mut().filter(|config| config.id == id) {
            config.args = args.clone();
        }
        Ok(configs)
    }

    /// Delete the versions of a server's package that it no longer runs from.
    pub fn forget_old_versions(&self, id: &str) {
        let _one_at_a_time = self.updating.lock().unwrap_or_else(|e| e.into_inner());
        let Some(data_dir) = &self.data_dir else { return };
        // A coding run may be on the old one. The next update deletes it.
        if self.working.load(Ordering::SeqCst) > 0 {
            return;
        }
        let Ok(Some((_, _, current))) = self.server(id).and_then(|server| server.wanted_package()) else { return };
        for old in std::fs::read_dir(mcp_package::folder(data_dir, id)).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| *path != current) {
            let _ = std::fs::remove_dir_all(old);
        }
    }

    /// The tools a model is offered there: of servers that run, those not switched off.
    pub fn tools(&self, place: McpPlace) -> Vec<ToolDefinition> {
        let servers = self.servers.lock().unwrap_or_else(|e| e.into_inner()).clone();
        servers
            .iter()
            .map(|server| (server.saved(), server.state()))
            .filter(|(_, state)| state.status == "ready")
            .flat_map(|(config, state)| state.tools.into_iter().filter(move |tool| config.offers(place, &tool.name)))
            .collect()
    }

    pub fn owns(&self, tool_name: &str) -> bool {
        self.configs()
            .iter()
            .any(|config| tool_name.starts_with(&format!("{}__", config.id)))
    }

    pub fn call(&self, place: McpPlace, tool_name: &str, args: &Value) -> ToolResult {
        // The list is let go before the call: a slow tool must not hold up
        // the settings page, or stopping the server it runs on.
        let server = self
            .servers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|server| tool_name.starts_with(&format!("{}__", server.config.id)))
            .cloned();
        if let Some(server) = server {
            // A reply that was under way when it was switched off still has it.
            if !server.saved().offers(place, tool_name) {
                return ToolResult {
                    ok: false,
                    summary: "Not run".into(),
                    content: format!("{tool_name} is switched off, so it was not run. Answer without it."),
                };
            }
            let mut result = server.call(tool_name, args);
            // Coding has a limit of its own, which follows the model's context.
            if place == McpPlace::Chat {
                result.content = shortened(result.content);
            }
            return result;
        }
        ToolResult {
            ok: false,
            summary: "No such server".into(),
            content: format!("Nothing provides {tool_name}."),
        }
    }

    pub fn set_offline(&self, offline: bool) {
        // Each server reports its change, and the report reads the list.
        let servers = self.servers.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let lent: Vec<_> = self.lent.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(Weak::upgrade).collect();
        for server in servers.into_iter().chain(lent) {
            server.set_offline(offline);
        }
    }

    pub fn shutdown(&self) {
        // Taken out first: each stop is reported, and the report reads the list.
        let servers = std::mem::take(&mut *self.servers.lock().unwrap_or_else(|e| e.into_inner()));
        for server in servers {
            server.stop();
        }
    }

    fn emit(&self) {
        if let Some(listener) = self.on_state.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            listener();
        }
    }
}

/// The servers of one coding run: those in the sandbox started for it, with its
/// copy of the project, and the others as they are.
struct RunServers {
    registry: Arc<McpRegistry>,
    place: McpPlace,
    boxed: Vec<Arc<McpServer>>,
    homes: Option<PathBuf>,
    closed: AtomicBool,
}

impl crate::coding::OutsideTools for McpRegistry {
    fn open(self: Arc<Self>, work: &ServerWork, mode: &str, abort: &AtomicBool) -> crate::coding::Opened {
        let place = McpPlace::of_mode(mode);
        let homes = self.data_dir.as_ref().map(|data_dir| work_folder(data_dir).join(crate::conversations::uuid_v4()));
        self.working.fetch_add(1, Ordering::SeqCst);
        let wanted: Vec<Arc<McpServer>> = {
            let servers = self.servers.lock().unwrap_or_else(|e| e.into_inner());
            servers.iter().filter(|server| Some(server.saved()).is_some_and(|config| config.enabled && config.sandbox.is_some() && config.is_in(place))).cloned().collect()
        };
        let stopped = || abort.load(Ordering::SeqCst);
        let (send, receive) = std::sync::mpsc::channel();
        let mut boxed = Vec::new();
        let mut failed = Vec::new();
        for shared in wanted {
            let config = shared.saved();
            if let Err(why) = shared.wait_for_package(&stopped) {
                failed.push((config.name, why));
                continue;
            }
            let mut server = McpServer::new(config.clone()).keeping_in(self.data_dir.clone(), self.network.clone());
            server.work = homes.as_ref().map(|homes| (work.clone(), homes.join(&config.id)));
            let server = Arc::new(server);
            boxed.push(server.clone());
            {
                let mut lent = self.lent.lock().unwrap_or_else(|e| e.into_inner());
                lent.retain(|server| server.strong_count() > 0);
                lent.push(Arc::downgrade(&server));
            }
            let send = send.clone();
            let offline = self.network.is_offline();
            thread::spawn(move || {
                let _ = send.send((config.name, server.start(offline)));
            });
        }
        drop(send);
        // All at once, and Stop does not wait for them.
        loop {
            match receive.recv_timeout(Duration::from_millis(100)) {
                Ok((name, Err(why))) => failed.push((name, why)),
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) if !stopped() => {}
                Err(_) => break,
            }
        }
        crate::coding::Opened { tools: Arc::new(RunServers { registry: self, place, boxed, homes, closed: AtomicBool::new(false) }), failed }
    }
}

impl crate::coding::OpenTools for RunServers {
    fn tools(&self) -> Vec<crate::coding::OutsideTool> {
        let outside = self.registry.servers.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let outside = outside.into_iter().filter(|server| server.config.sandbox.is_none());
        self.boxed
            .iter()
            .cloned()
            .chain(outside)
            .map(|server| (server.saved(), server.state()))
            .filter(|(_, state)| state.status == "ready")
            .flat_map(|(config, state)| {
                let place = self.place;
                state.tools.into_iter().filter(move |tool| config.offers(place, &tool.name)).map(|tool| (state.id.clone(), tool)).collect::<Vec<_>>()
            })
            .filter_map(|(id, tool)| {
                let config = self.registry.server(&id).ok()?.saved();
                Some(crate::coding::OutsideTool { server: config.name, web: is_http_command(&config.command), sandbox: config.sandbox, tool })
            })
            .collect()
    }

    fn call(&self, name: &str, args: &Value) -> ToolResult {
        let own = |server: &Arc<McpServer>| name.starts_with(&format!("{}__", server.config.id));
        let Some(server) = self.boxed.iter().find(|server| own(server)) else {
            return self.registry.call(self.place, name, args);
        };
        // The list has the last word: it can be switched off while a run has it.
        let still = self.registry.server(&server.config.id).is_ok_and(|now| {
            let now = now.saved();
            now.enabled && now.offers(self.place, name) && same_command(&now, &server.config)
        });
        if !still {
            return ToolResult { ok: false, summary: "Not run".into(), content: format!("{name} was switched off or changed, so it was not run. Go on without it.") };
        }
        server.call(name, args)
    }

    fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        for server in &self.boxed {
            server.stop();
        }
        if let Some(homes) = &self.homes {
            let _ = std::fs::remove_dir_all(homes);
        }
        self.registry.working.fetch_sub(1, Ordering::SeqCst);
    }
}

fn same_command(a: &McpServerConfig, b: &McpServerConfig) -> bool {
    a.command == b.command && a.args == b.args && a.env == b.env && a.sandbox == b.sandbox
}

pub fn parse_configs(raw: &Value) -> Result<Vec<McpServerConfig>, String> {
    let list = raw.as_array().ok_or("mcp servers: expected an array")?;
    if list.len() > 20 {
        return Err("mcp servers: too many".into());
    }
    let mut out = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let config: McpServerConfig = serde_json::from_value(item.clone()).map_err(|e| format!("mcpServers.{index}: {e}"))?;
        if config.id.is_empty() || config.id.len() > 40 || !config.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(format!("mcpServers.{index}.id: lowercase letters, digits and dashes only"));
        }
        if config.command.is_empty() || config.command.len() > 1000 {
            return Err(format!("mcpServers.{index}.command: length"));
        }
        if let Some(sandbox) = &config.sandbox {
            if is_http_command(&config.command) {
                return Err(format!("mcpServers.{index}.sandbox: a server on the web cannot be put in one"));
            }
            if sandbox.folders.len() > 20 || sandbox.folders.iter().any(|folder| folder.path.is_empty() || folder.path.len() > 4096) {
                return Err(format!("mcpServers.{index}.sandbox.folders: length"));
            }
        }
        if config.offered_in.as_ref().is_some_and(|places| places.len() > 4) {
            return Err(format!("mcpServers.{index}.offeredIn: too many"));
        }
        if config.tools_off.len() > 1000 || config.tools_off.iter().any(|name| name.len() > 1000) {
            return Err(format!("mcpServers.{index}.toolsOff: length"));
        }
        out.push(config);
    }
    Ok(out)
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn a_server_gets_what_windows_needs_and_its_own_settings_win() {
        let own = HashMap::from([("path".to_string(), r"C:\mine".to_string()), ("TOKEN".to_string(), "x".to_string())]);
        let env = server_env(&own);
        let held = |name: &str| env.iter().filter(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str()).collect::<Vec<_>>();
        assert_eq!((held("PATH"), held("TOKEN")), (vec![r"C:\mine"], vec!["x"]));
        for name in ["SystemRoot", "USERPROFILE", "TEMP", "APPDATA"] {
            assert_eq!(held(name).len(), 1, "{name}");
        }
        for name in ["GITHUB_TOKEN", "AWS_SECRET_ACCESS_KEY", "HF_TOKEN", "OPENAI_API_KEY"] {
            assert!(!crate::platform::process::inherited(name), "{name}");
        }
    }

    #[test]
    fn a_script_on_path_is_started_and_talked_to() {
        let dir = std::env::temp_dir().join(format!("lb mcp {}", crate::conversations::uuid_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // Answers the greeting, then the question of which tools it has. It reads the
        // number of a message itself: for `ConvertFrom-Json`, PowerShell looks through
        // every module there is, which took up to a minute on GitHub's computers.
        std::fs::write(dir.join("notes.cmd"), "@powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0notes.ps1\" %1\r\n").unwrap();
        let script = r#"
            $name = $args[0]
            while ($line = [Console]::In.ReadLine()) {
                $id = if ($line -match '"id":(\d+)') { $Matches[1] }
                if ($id -eq 1) { "{`"jsonrpc`":`"2.0`",`"id`":1,`"result`":{`"protocolVersion`":`"2025-06-18`",`"capabilities`":{`"tools`":{}},`"serverInfo`":{`"name`":`"$name`",`"version`":`"1`"}}}" }
                elseif ($id) { "{`"jsonrpc`":`"2.0`",`"id`":$id,`"result`":{`"tools`":[]}}" }
            }
        "#;
        std::fs::write(dir.join("notes.ps1"), script).unwrap();
        let config = |command: &str| McpServerConfig {
            id: "notes".into(),
            name: "Notes".into(),
            command: command.into(),
            args: vec!["My Notes".into()],
            env: Some(HashMap::from([("Path".to_string(), format!("{};{}", dir.display(), std::env::var("PATH").unwrap()))])),
            enabled: true,
            ..Default::default()
        };
        let server = Arc::new(McpServer::new(config("notes")));
        server.start(false).unwrap();
        let state = server.state();
        assert_eq!((state.status.as_str(), state.server_name.as_deref()), ("ready", Some("My Notes")), "{:?}", state.log);
        server.stop();
        let missing = Arc::new(McpServer::new(config("no-such-mcp-program")));
        assert!(missing.start(false).unwrap_err().contains("There is no program called no-such-mcp-program"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::testing::{mock_mcp, silent, waits};
    use crate::process::{is_alive, SIGKILL};

    /// The window is told of every status change, and reads the whole list to
    /// say so. Stopping a server with the list locked waited on itself for good:
    /// quitting, or switching a server off, removing or editing it.
    #[test]
    fn stopping_a_server_can_be_reported_from_the_list() {
        let config = |id: &str, enabled: bool, args: &[&str]| McpServerConfig {
            id: id.into(),
            name: id.into(),
            command: mock_mcp().to_string_lossy().into_owned(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            env: None,
            enabled,
            ..Default::default()
        };
        type Step = (&'static str, fn(&McpRegistry, Vec<McpServerConfig>), Vec<McpServerConfig>);
        let save = |registry: &McpRegistry, configs| registry.apply_wait(configs, false);
        let steps: [Step; 4] = [
            ("switching off", save, vec![config("one", false, &[])]),
            ("editing", save, vec![config("one", true, &["changed"])]),
            ("removing", save, vec![]),
            ("quitting", |registry, _| registry.shutdown(), vec![]),
        ];
        for (what, step, configs) in steps {
            let registry = Arc::new(McpRegistry::new(|_| {}));
            let listed = Arc::downgrade(&registry);
            registry.set_listener(Arc::new(move || {
                if let Some(registry) = listed.upgrade() {
                    registry.states();
                }
            }));
            registry.apply_wait(vec![config("one", true, &[])], false);
            assert_eq!(registry.states()[0].status, "ready", "{what}");
            let old = registry.servers.lock().unwrap()[0].pid().expect("pid");

            let (done, finished) = std::sync::mpsc::channel();
            let worker = registry.clone();
            thread::spawn(move || {
                step(&worker, configs);
                let _ = done.send(());
            });
            assert!(finished.recv_timeout(Duration::from_secs(10)).is_ok(), "{what} never finished");
            assert!(!is_alive(old), "{what} left process {old} running");
            registry.shutdown();
        }
    }

    #[test]
    fn a_tool_that_is_switched_off_is_not_offered_or_run_and_its_server_runs_on() {
        let base = McpServerConfig {
            id: "one".into(),
            name: "One".into(),
            command: mock_mcp().to_string_lossy().into_owned(),
            enabled: true,
            ..Default::default()
        };
        let registry = McpRegistry::new(|_| {});
        let names = || registry.tools(McpPlace::Chat).into_iter().map(|tool| tool.label).collect::<Vec<_>>();
        let pid = || registry.servers.lock().unwrap()[0].pid();
        registry.apply_wait(vec![base.clone()], false);
        let (all, running) = (names(), pid());
        let called = format!("one__{}", all[0]);
        let runs = || registry.call(McpPlace::Chat, &called, &json!({})).summary != "Not run";
        assert!(runs());

        registry.apply_wait(vec![McpServerConfig { tools_off: vec![all[0].clone()], ..base.clone() }], false);
        assert_eq!(names(), all[1..]);
        assert!(!runs());
        // The window still lists it, to switch it back on.
        assert_eq!(registry.states()[0].tools.len(), all.len());

        registry.apply_wait(vec![base], false);
        assert_eq!(names(), all);
        assert!(runs());
        assert_eq!(pid(), running, "the server was restarted");
        registry.shutdown();
    }

    #[test]
    fn a_server_is_offered_where_it_was_chosen() {
        use crate::coding::{OpenTools, OutsideTools};
        let project = std::env::temp_dir();
        let opened = |registry: &Arc<McpRegistry>, mode: &str| {
            let work = ServerWork { copy: project.clone(), project: project.clone(), write: false };
            registry.clone().open(&work, mode, &AtomicBool::new(false)).tools
        };
        let run = |tools: Arc<dyn OpenTools>, called: &str| {
            let said = tools.call(called, &json!({})).summary;
            tools.close();
            said
        };
        let base = McpServerConfig { id: "one".into(), name: "One".into(), command: mock_mcp().to_string_lossy().into_owned(), enabled: true, ..Default::default() };
        let registry = Arc::new(McpRegistry::new(|_| {}));
        let places = [McpPlace::Chat, McpPlace::Ask, McpPlace::Edit, McpPlace::Build];
        let offered = || places.map(|place| !registry.tools(place).is_empty());
        registry.apply_wait(vec![base.clone()], false);
        assert_eq!(offered(), [true, false, false, false]);
        let called = registry.tools(McpPlace::Chat)[0].name.clone();
        assert_eq!(run(opened(&registry, "run"), &called), "Not run");

        registry.apply_wait(vec![McpServerConfig { offered_in: Some(vec![McpPlace::Ask, McpPlace::Build]), ..base.clone() }], false);
        assert_eq!(offered(), [false, true, false, true]);
        assert_eq!(registry.call(McpPlace::Chat, &called, &json!({})).summary, "Not run");
        let there = opened(&registry, "inspect").tools();
        assert_eq!((there[0].server.as_str(), there[0].web, there[0].sandbox.is_none()), ("One", false, true));
        assert_ne!(run(opened(&registry, "run"), &called), "Not run");
        registry.shutdown();
    }

    /// The window shows this list and saves it back with one thing changed, so
    /// what it says of a server must be what was saved last.
    #[test]
    fn the_list_has_what_was_saved_last_and_offline_goes_by_it() {
        let config = |id: &str, command: &str, name: &str, enabled| McpServerConfig {
            id: id.into(),
            name: name.into(),
            command: command.into(),
            args: vec![],
            env: None,
            enabled,
            ..Default::default()
        };
        let program = mock_mcp().to_string_lossy().into_owned();
        // Nothing answers there, and a start would say so.
        let web = "http://127.0.0.1:9/mcp";
        let registry = McpRegistry::new(|_| {});
        registry.apply_wait(vec![config("one", &program, "One", true), config("web", web, "Web", true)], false);
        let off = vec![config("one", &program, "Renamed", false), config("web", web, "Web", false)];
        registry.apply_wait(off.clone(), false);
        assert_eq!(registry.configs(), off);
        assert_eq!(registry.states()[0].name, "Renamed");

        registry.set_offline(true);
        registry.set_offline(false);
        thread::sleep(Duration::from_millis(300));
        assert!(registry.states().iter().all(|state| state.status == "stopped"), "one that is switched off was started");

        let on = vec![config("one", &program, "Renamed", true), config("web", web, "Web", false)];
        registry.apply_wait(on.clone(), false);
        assert_eq!(registry.configs(), on);
        assert_eq!(registry.states()[0].status, "ready");
        registry.shutdown();
    }

    #[test]
    fn stdio_lifecycle_lists_and_calls_then_leaves_no_orphan() {
        let server = local(mock_mcp().to_str().unwrap(), &[]);
        server.start(false).expect("start");
        let state = server.state();
        assert_eq!(state.status, "ready", "{:?}", state.error);
        assert_eq!(state.tools[0].name, "mock__echo");
        let pid = server.pid().expect("pid");
        let result = server.call("mock__echo", &json!({ "text": "hello-mcp" }));
        assert!(result.ok, "{}", result.content);
        assert!(result.content.contains("hello-mcp"), "{}", result.content);
        server.stop();
        thread::sleep(Duration::from_millis(150));
        assert!(server.pid().is_none());
        assert!(!is_alive(pid), "orphan process {pid} still running");
    }

    fn local(command: &str, args: &[&str]) -> Arc<McpServer> {
        Arc::new(McpServer::new(McpServerConfig {
            id: "mock".into(),
            name: "Mock".into(),
            command: command.into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            env: None,
            enabled: true,
            ..Default::default()
        }))
    }

    #[test]
    fn a_server_that_ends_by_itself_says_so_and_can_be_started_again() {
        let server = local(mock_mcp().to_str().unwrap(), &[]);
        let told = Arc::new(Mutex::new(Vec::new()));
        let (log, seen) = (told.clone(), Arc::downgrade(&server));
        server.set_listener(Arc::new(move || {
            if let Some(server) = seen.upgrade() {
                let state = server.state();
                log.lock().unwrap().push((state.status, state.tools.len()));
            }
        }));
        server.start(false).unwrap();
        let pid = server.pid().unwrap();

        let asked = Instant::now();
        let result = server.call("mock__echo", &json!({ "text": "crash" }));
        assert!(asked.elapsed() < Duration::from_secs(5), "the call waited {:?}", asked.elapsed());
        assert!(!result.ok && result.content.contains("stopped by itself (exit code 3)"), "{}", result.content);
        let state = server.state();
        assert_eq!((state.status.as_str(), state.tools.len()), ("failed", 0));
        assert_eq!(state.log, ["out of luck"]);
        assert_eq!(told.lock().unwrap().last().unwrap(), &("failed".to_string(), 0));
        assert!(!is_alive(pid), "it was left behind");
        let next = server.call("mock__echo", &json!({ "text": "hi" }));
        assert!(next.content.contains("stopped by itself"), "{}", next.content);

        // Ended while nothing was being asked of it.
        server.start(false).unwrap();
        assert!(server.state().log.is_empty());
        kill_group(server.pid().unwrap(), SIGKILL);
        let until = Instant::now() + Duration::from_secs(5);
        while server.state().status == "ready" && Instant::now() < until {
            thread::sleep(Duration::from_millis(10));
        }
        let how = if cfg!(windows) { "(exit code 1)" } else { "(signal 9)" };
        assert!(server.state().error.unwrap().contains(how));

        server.start(false).unwrap();
        server.stop();
        thread::sleep(Duration::from_millis(100));
        assert_eq!((server.state().status.as_str(), server.state().error), ("stopped", None), "a stop is not a crash");
    }

    #[test]
    fn a_server_that_cannot_start_says_why() {
        let server = local(mock_mcp().to_str().unwrap(), &["no-key"]);
        let asked = Instant::now();
        assert!(server.start(false).unwrap_err().contains("exit code 2"));
        assert!(asked.elapsed() < Duration::from_secs(5));
        let state = server.state();
        assert_eq!((state.status.as_str(), state.log), ("failed", vec!["MOCK_KEY is not set".to_string()]));

        let missing = local("no-such-mcp-program", &[]);
        assert!(missing.start(false).unwrap_err().contains("There is no program called no-such-mcp-program"));
        assert_eq!(missing.state().status, "failed");

        // It answers nothing more, though the program is still there.
        let (program, args) = silent();
        let silent = local(&program, &args.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(silent.start(false).unwrap_err().contains("stopped by itself. "));
        assert!(silent.pid().is_none());
    }

    #[test]
    fn stopping_a_server_while_it_starts_is_not_a_failure() {
        let program = waits();
        let args: Vec<_> = program.get_args().map(|arg| arg.to_str().unwrap()).collect();
        let server = local(program.get_program().to_str().unwrap(), &args);
        let starting = server.clone();
        let start = thread::spawn(move || starting.start(false));
        while server.pid().is_none() {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(50));
        server.stop();
        assert!(start.join().unwrap().is_err());
        assert_eq!(server.state().status, "stopped");
    }

    #[test]
    fn http_mcp_is_refused_while_offline() {
        let server = Arc::new(McpServer::new(McpServerConfig {
            id: "remote".into(),
            name: "Remote".into(),
            command: "https://example.invalid/mcp".into(),
            args: vec![],
            env: None,
            enabled: true,
            ..Default::default()
        }));
        let err = server.start(true).unwrap_err();
        assert!(err.contains("Offline"), "{err}");
        assert_eq!(server.state().status, "failed");
    }

    #[test]
    fn a_long_result_is_cut_for_chat_and_says_so() {
        let fits = "é".repeat(CHAT_RESULT);
        assert_eq!(shortened(fits.clone()), fits);
        let registry = McpRegistry::new(|_| {});
        let everywhere = Some(vec![McpPlace::Chat, McpPlace::Build]);
        registry.apply_wait(vec![McpServerConfig { offered_in: everywhere, ..local(mock_mcp().to_str().unwrap(), &[]).saved() }], false);
        let said = |place| registry.call(place, "mock__echo", &json!({ "text": format!("{fits}123") })).content;
        assert_eq!(said(McpPlace::Build), format!("{fits}123"));
        let cut = said(McpPlace::Chat);
        assert!(cut.starts_with(&format!("{fits}\n\n[cut here: 3 more characters")), "{}", &cut[cut.len().min(fits.len())..]);
        registry.shutdown();
    }
}
