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
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::mcp_http::HttpServer;

const PROTOCOL_VERSION: &str = "2025-06-18";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const START_TIMEOUT: Duration = Duration::from_secs(60);
/// A list longer than this is a server repeating itself.
pub const MAX_PAGES: usize = 50;
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Serialize, Deserialize)]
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
}

pub fn is_http_command(command: &str) -> bool {
    let lower = command.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub fn server_env(own: &HashMap<String, String>) -> HashMap<String, String> {
    let mut env = HashMap::new();
    for (name, value) in std::env::vars() {
        if inherited(&name) {
            env.insert(name, value);
        }
    }
    for (name, value) in own {
        env.insert(name.clone(), value.clone());
    }
    env
}

fn inherited(name: &str) -> bool {
    matches!(
        name,
        "PATH" | "HOME" | "USER" | "LOGNAME" | "SHELL" | "LANG" | "TZ" | "TERM" | "TMPDIR"
    ) || name.starts_with("LC_")
        || name.starts_with("XDG_")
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
}

pub struct McpServer {
    pub config: McpServerConfig,
    status: Mutex<String>,
    error: Mutex<Option<String>>,
    tools: Mutex<Vec<ToolDefinition>>,
    server_name: Mutex<Option<String>>,
    log: Mutex<Vec<String>>,
    stdio: Mutex<Option<LiveStdio>>,
    http: Mutex<Option<Arc<HttpServer>>>,
    offline: AtomicBool,
    on_state: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl McpServer {
    pub fn new(config: McpServerConfig) -> Self {
        Self {
            config,
            status: Mutex::new("stopped".into()),
            error: Mutex::new(None),
            tools: Mutex::new(Vec::new()),
            server_name: Mutex::new(None),
            log: Mutex::new(Vec::new()),
            stdio: Mutex::new(None),
            http: Mutex::new(None),
            offline: AtomicBool::new(false),
            on_state: Mutex::new(None),
        }
    }

    pub fn set_listener(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        *self.on_state.lock().unwrap_or_else(|e| e.into_inner()) = Some(listener);
    }

    pub fn state(&self) -> McpServerState {
        McpServerState {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            status: self.status.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            error: self.error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            tools: self.tools.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            server_name: self.server_name.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            log: self.log.lock().unwrap_or_else(|e| e.into_inner()).clone(),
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

    pub fn start(&self, offline: bool) -> Result<(), String> {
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
        self.set_status("starting", None);
        let result = self.start_stdio();
        if let Err(err) = result {
            self.stop();
            self.set_status("failed", Some(err.clone()));
            return Err(err);
        }
        Ok(())
    }

    fn start_stdio(&self) -> Result<(), String> {
        let env = server_env(self.config.env.as_ref().unwrap_or(&HashMap::new()));
        let mut cmd = Command::new(&self.config.command);
        cmd.args(&self.config.args)
            .env_clear()
            .envs(&env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take().ok_or("The server has no stdin.")?;
        let stdout = child.stdout.take().ok_or("The server has no stdout.")?;
        let stderr = child.stderr.take().ok_or("The server has no stderr.")?;
        let pending = Arc::new(Mutex::new(HashMap::<u64, Pending>::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let pending_r = pending.clone();
        let stop_r = stop.clone();
        thread::spawn(move || {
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
        });
        let log = Arc::new(Mutex::new(Vec::<String>::new()));
        // stderr is collected on the server itself after start; keep a local copy during handshake.
        let log_r = log.clone();
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().flatten() {
                let line = line.trim().to_string();
                if line.is_empty() {
                    continue;
                }
                let mut held = log_r.lock().unwrap_or_else(|e| e.into_inner());
                held.push(line);
                if held.len() > 40 {
                    let extra = held.len() - 40;
                    held.drain(0..extra);
                }
            }
        });
        *self.stdio.lock().unwrap_or_else(|e| e.into_inner()) = Some(LiveStdio {
            child,
            stdin,
            next_id: 1,
            pending,
            stop,
        });
        let started = Instant::now();
        let init = self.request_stdio(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "Lowerbeam", "version": VERSION }
            }),
        )?;
        if started.elapsed() > START_TIMEOUT {
            return Err("The server did not start in time.".into());
        }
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
        *self.tools.lock().unwrap_or_else(|e| e.into_inner()) = tools_from(&self.config, listed);
        {
            let collected = log.lock().unwrap_or_else(|e| e.into_inner()).clone();
            *self.log.lock().unwrap_or_else(|e| e.into_inner()) = collected;
        }
        self.set_status("ready", None);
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
        let connected = server.connect();
        let mut http = self.http.lock().unwrap_or_else(|e| e.into_inner());
        if server.is_closed() || !http.as_ref().is_some_and(|held| Arc::ptr_eq(held, &server)) {
            // Stopped meanwhile, and whoever did that has said so.
            return Err(crate::mcp_http::STOPPED.into());
        }
        match connected {
            Ok(connected) => {
                *self.server_name.lock().unwrap_or_else(|e| e.into_inner()) = connected.server_name;
                *self.tools.lock().unwrap_or_else(|e| e.into_inner()) = tools_from(&self.config, connected.tools);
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

    /// The Offline switch moved. A server on the web is let go at once, with
    /// whatever it was doing, and comes back when the network does.
    pub fn set_offline(self: &Arc<Self>, offline: bool) {
        self.offline.store(offline, Ordering::SeqCst);
        if !self.config.enabled || !is_http_command(&self.config.command) {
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
        if self.state().status != "ready" {
            return ToolResult {
                ok: false,
                summary: format!("{} is not running", self.config.name),
                content: "The server is not available.".into(),
            };
        }
        let prefix = format!("{}__", self.config.id);
        let bare = tool_name.strip_prefix(&prefix).unwrap_or(tool_name);
        let result = if is_http_command(&self.config.command) {
            let server = self.http.lock().unwrap_or_else(|e| e.into_inner()).clone();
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
                    summary: format!("{bare} via {}", self.config.name),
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
        self.set_status("stopped", None);
        if let Some(server) = self.http.lock().unwrap_or_else(|e| e.into_inner()).take() {
            server.close(!self.offline.load(Ordering::SeqCst));
        }
        let live = self.stdio.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut live) = live {
            live.stop.store(true, Ordering::SeqCst);
            let pid = live.child.id() as i32;
            unsafe {
                libc::kill(-pid, libc::SIGTERM);
            }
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
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let mut held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
            let live = held.as_mut().ok_or("The server is not running.")?;
            let id = live.next_id;
            live.next_id += 1;
            live.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending { tx });
            let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            writeln!(live.stdin, "{line}").map_err(|e| e.to_string())?;
            live.stdin.flush().map_err(|e| e.to_string())?;
        }
        rx.recv_timeout(REQUEST_TIMEOUT)
            .map_err(|_| format!("{method} timed out."))?
    }

    fn notify_stdio(&self, method: &str, params: Value) -> Result<(), String> {
        let mut held = self.stdio.lock().unwrap_or_else(|e| e.into_inner());
        let live = held.as_mut().ok_or("The server is not running.")?;
        let line = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        writeln!(live.stdin, "{line}").map_err(|e| e.to_string())?;
        live.stdin.flush().map_err(|e| e.to_string())
    }

    fn set_status(&self, status: &str, error: Option<String>) {
        *self.status.lock().unwrap_or_else(|e| e.into_inner()) = status.to_string();
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = error;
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
                parameters: normalise_schema(tool.get("inputSchema")),
            }
        })
        .collect()
}

fn normalise_schema(schema: Option<&Value>) -> Value {
    let mut properties = serde_json::Map::new();
    if let Some(props) = schema.and_then(|s| s.get("properties")).and_then(Value::as_object) {
        for (key, value) in props {
            let mut entry = serde_json::Map::new();
            entry.insert(
                "type".into(),
                Value::String(value.get("type").and_then(Value::as_str).unwrap_or("string").into()),
            );
            if let Some(description) = value.get("description").and_then(Value::as_str) {
                entry.insert("description".into(), Value::String(description.into()));
            }
            properties.insert(key.clone(), Value::Object(entry));
        }
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": schema.and_then(|s| s.get("required")).cloned().unwrap_or(json!([]))
    })
}

pub struct McpRegistry {
    servers: Mutex<Vec<Arc<McpServer>>>,
    persist: Box<dyn Fn(&[McpServerConfig]) + Send + Sync>,
    on_state: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl McpRegistry {
    pub fn new(persist: impl Fn(&[McpServerConfig]) + Send + Sync + 'static) -> Self {
        Self {
            servers: Mutex::new(Vec::new()),
            persist: Box::new(persist),
            on_state: Mutex::new(None),
        }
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
                let server = Arc::new(McpServer::new(config.clone()));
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
            .map(|server| server.config.clone())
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

    pub fn tools(&self) -> Vec<ToolDefinition> {
        self.states()
            .into_iter()
            .filter(|state| state.status == "ready")
            .flat_map(|state| state.tools)
            .collect()
    }

    pub fn owns(&self, tool_name: &str) -> bool {
        self.configs()
            .iter()
            .any(|config| tool_name.starts_with(&format!("{}__", config.id)))
    }

    pub fn call(&self, tool_name: &str, args: &Value) -> ToolResult {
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
            return server.call(tool_name, args);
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
        for server in servers {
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

fn same_command(a: &McpServerConfig, b: &McpServerConfig) -> bool {
    a.command == b.command && a.args == b.args && a.env == b.env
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
        out.push(config);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn mock_script() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mock-mcp.sh")
    }

    /// The window is told of every status change, and reads the whole list to
    /// say so. Stopping a server with the list locked waited on itself for good:
    /// quitting, or switching a server off, removing or editing it.
    #[test]
    fn stopping_a_server_can_be_reported_from_the_list() {
        let config = |id: &str, enabled: bool, args: &[&str]| McpServerConfig {
            id: id.into(),
            name: id.into(),
            command: mock_script().to_string_lossy().into_owned(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            env: None,
            enabled,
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
            assert_ne!(unsafe { libc::kill(old as i32, 0) }, 0, "{what} left process {old} running");
            registry.shutdown();
        }
    }

    #[test]
    fn stdio_lifecycle_lists_and_calls_then_leaves_no_orphan() {
        let script = mock_script();
        assert!(script.exists(), "missing mock MCP script");
        let mut perms = fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&script, perms).unwrap();
        let server = McpServer::new(McpServerConfig {
            id: "mock".into(),
            name: "Mock".into(),
            command: script.to_string_lossy().into_owned(),
            args: vec![],
            env: None,
            enabled: true,
        });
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
        let alive = unsafe { libc::kill(pid as i32, 0) } == 0;
        assert!(!alive, "orphan process {pid} still running");
    }

    #[test]
    fn http_mcp_is_refused_while_offline() {
        let server = McpServer::new(McpServerConfig {
            id: "remote".into(),
            name: "Remote".into(),
            command: "https://example.invalid/mcp".into(),
            args: vec![],
            env: None,
            enabled: true,
        });
        let err = server.start(true).unwrap_err();
        assert!(err.contains("Offline"), "{err}");
        assert_eq!(server.state().status, "failed");
    }
}
