//! Coding runs: grant, journal, workspace copy, git, sandbox probe, and the agent loop.

use crate::atomic::{ensure_private_dir, PRIVATE_FILE};
use crate::conversations::{now_ms, uuid_v4};
use crate::grant::{visible_at, Grant, Resolved};
use crate::workspace::{read_confined, Workspace};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_ROUNDS: u32 = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantTerms {
    #[serde(default)]
    pub also_read: Vec<String>,
    #[serde(default)]
    pub network: bool,
    #[serde(default)]
    pub install: bool,
}

impl Default for GrantTerms {
    fn default() -> Self {
        Self {
            also_read: vec![],
            network: false,
            install: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingStartRequest {
    pub project_root: String,
    pub task: String,
    #[serde(default = "inspect")]
    pub mode: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub grant: Option<GrantTerms>,
}

fn inspect() -> String {
    "inspect".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodingRunSummary {
    pub id: String,
    pub task: String,
    pub project_root: String,
    pub mode: String,
    pub applied_at: Option<u64>,
    pub model: String,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub outcome: String,
    pub answer: String,
    pub rounds: u32,
    pub denials: u32,
    pub grant: GrantTerms,
}

pub struct CodingSupervisor {
    dir: PathBuf,
    runs: Mutex<HashMap<String, CodingRunSummary>>,
    identities: Mutex<HashMap<String, String>>,
    live: Mutex<HashMap<String, Arc<AtomicBool>>>,
    workspaces: Mutex<HashMap<String, PathBuf>>,
    measure: Mutex<Option<Value>>,
    on_event: Mutex<Option<Arc<dyn Fn(Value) + Send + Sync>>>,
    on_runs: Mutex<Option<Arc<dyn Fn(Vec<CodingRunSummary>) + Send + Sync>>>,
    on_measure: Mutex<Option<Arc<dyn Fn(Value) + Send + Sync>>>,
}

impl CodingSupervisor {
    pub fn open(dir: PathBuf) -> Self {
        let _ = ensure_private_dir(&dir);
        let supervisor = Self {
            dir,
            runs: Mutex::new(HashMap::new()),
            identities: Mutex::new(HashMap::new()),
            live: Mutex::new(HashMap::new()),
            workspaces: Mutex::new(HashMap::new()),
            measure: Mutex::new(None),
            on_event: Mutex::new(None),
            on_runs: Mutex::new(None),
            on_measure: Mutex::new(None),
        };
        supervisor.load();
        supervisor
    }

    pub fn set_hooks(
        &self,
        on_event: Arc<dyn Fn(Value) + Send + Sync>,
        on_runs: Arc<dyn Fn(Vec<CodingRunSummary>) + Send + Sync>,
        on_measure: Arc<dyn Fn(Value) + Send + Sync>,
    ) {
        *self.on_event.lock().unwrap_or_else(|e| e.into_inner()) = Some(on_event);
        *self.on_runs.lock().unwrap_or_else(|e| e.into_inner()) = Some(on_runs);
        *self.on_measure.lock().unwrap_or_else(|e| e.into_inner()) = Some(on_measure);
    }

    fn load(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".jsonl") || name.ends_with(".words.jsonl") {
                continue;
            }
            if let Some(summary) = summarise(&read_journal(&entry.path())) {
                self.issue(&summary.id);
                self.runs.lock().unwrap_or_else(|e| e.into_inner()).insert(summary.id.clone(), summary);
            }
        }
    }

    pub fn list(&self) -> Vec<CodingRunSummary> {
        let mut runs: Vec<_> = self.runs.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        runs.sort_by_key(|run| run.started_at);
        runs
    }

    pub fn identities_for(&self, ids: &[String]) -> HashMap<String, String> {
        let held = self.identities.lock().unwrap_or_else(|e| e.into_inner());
        ids.iter()
            .filter_map(|id| held.get(id).map(|token| (id.clone(), token.clone())))
            .collect()
    }

    pub fn authorise(&self, id: &str, presented: Option<&str>) -> Result<(), String> {
        let held = self.identities.lock().unwrap_or_else(|e| e.into_inner());
        match (held.get(id), presented) {
            (Some(token), Some(given)) if token == given => Ok(()),
            _ => Err("This request is not for that run.".into()),
        }
    }

    pub fn events(&self, id: &str) -> Vec<Value> {
        read_journal(&self.file(id))
    }

    pub fn start(
        self: &Arc<Self>,
        req: CodingStartRequest,
        base_url: String,
        api_key: Option<String>,
        model_name: String,
    ) -> Result<(CodingRunSummary, String), String> {
        check_project_root(&req.project_root, &self.dir)?;
        let terms = req.grant.clone().unwrap_or_default();
        for extra in &terms.also_read {
            if !Path::new(extra).is_dir() {
                return Err(format!("Not a folder: {extra}"));
            }
        }
        if req.mode == "run" {
            let probe = probe_sandbox();
            if probe.get("ok") != Some(&Value::Bool(true)) {
                return Err(format!(
                    "Commands cannot be run on this machine: {}",
                    probe.get("reason").and_then(Value::as_str).unwrap_or("sandbox unavailable")
                ));
            }
        }
        let id = uuid_v4();
        let mut grant_root = req.project_root.clone();
        if req.mode == "edit" || req.mode == "run" {
            let copy = self.dir.join("workspaces").join(&id);
            let workspace = Workspace::create(Path::new(&req.project_root), &copy)?;
            grant_root = workspace.root.to_string_lossy().into_owned();
            self.workspaces.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), copy);
        } else {
            Grant::open(Path::new(&req.project_root), "inspect", &[])?;
        }
        let summary = CodingRunSummary {
            id: id.clone(),
            task: req.task.clone(),
            project_root: req.project_root.clone(),
            mode: req.mode.clone(),
            applied_at: None,
            model: model_name,
            started_at: now_ms(),
            finished_at: None,
            outcome: "running".into(),
            answer: String::new(),
            rounds: 0,
            denials: 0,
            grant: terms.clone(),
        };
        let identity = self.issue(&id);
        self.runs.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), summary.clone());
        let abort = Arc::new(AtomicBool::new(false));
        self.live.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), abort.clone());
        self.emit_runs();
        let this = Arc::clone(self);
        let task = req.task.clone();
        let mode = req.mode.clone();
        thread::spawn(move || {
            this.drive(id, grant_root, task, mode, terms, base_url, api_key, abort);
        });
        Ok((summary, identity))
    }

    fn drive(
        &self,
        id: String,
        grant_root: String,
        task: String,
        mode: String,
        terms: GrantTerms,
        base_url: String,
        api_key: Option<String>,
        abort: Arc<AtomicBool>,
    ) {
        let extra: Vec<PathBuf> = terms.also_read.iter().map(PathBuf::from).collect();
        let grant = match Grant::open(Path::new(&grant_root), &mode, &extra) {
            Ok(grant) => grant,
            Err(err) => {
                self.finish(&id, "error", &err, 0, 0);
                return;
            }
        };
        let mut seq = 0u64;
        let mut emit = |event: Value| {
            seq += 1;
            let mut event = event;
            event["v"] = json!(1);
            event["run"] = json!(id);
            event["seq"] = json!(seq);
            event["ts"] = json!(now_ms());
            append_journal(&self.file(&id), &event);
            if let Some(hook) = self.on_event.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                hook(event);
            }
        };
        emit(json!({
            "type": "run.started",
            "task": task,
            "model": self.runs.lock().unwrap_or_else(|e| e.into_inner()).get(&id).map(|r| r.model.clone()).unwrap_or_default(),
            "grantRoot": grant_root,
            "mode": mode,
            "grant": terms
        }));
        let tools = agent_tools(&mode);
        let mut messages = vec![
            json!({"role":"system","content":"You work inside one project. Use tools to list, search and read files. Stay inside the project."}),
            json!({"role":"user","content": task}),
        ];
        let mut denials = 0u32;
        let mut answer = String::new();
        let mut outcome = "answered";
        let mut rounds = 0u32;
        for round in 1..=MAX_ROUNDS {
            if abort.load(Ordering::SeqCst) {
                outcome = "cancelled";
                break;
            }
            rounds = round;
            emit(json!({"type":"model.request","round":round,"turns":messages.len(),"tools": tools.iter().map(|t| t["function"]["name"].clone()).collect::<Vec<_>>()}));
            let started = now_ms();
            let response = match chat_complete(&base_url, api_key.as_deref(), &messages, &tools) {
                Ok(value) => value,
                Err(err) => {
                    outcome = "error";
                    answer = err;
                    break;
                }
            };
            let choice = response.pointer("/choices/0/message").cloned().unwrap_or(json!({}));
            let content = choice.get("content").and_then(Value::as_str).unwrap_or("").to_string();
            let tool_calls = choice.get("tool_calls").and_then(Value::as_array).cloned().unwrap_or_default();
            emit(json!({
                "type":"model.response",
                "round": round,
                "contentChars": content.len(),
                "reasoningChars": 0,
                "toolCalls": tool_calls.len(),
                "usage": null,
                "finishReason": response.pointer("/choices/0/finish_reason"),
                "ms": now_ms().saturating_sub(started)
            }));
            if tool_calls.is_empty() {
                answer = content;
                break;
            }
            messages.push(choice);
            for call in tool_calls {
                let call_id = call.get("id").and_then(Value::as_str).unwrap_or("call").to_string();
                let name = call.pointer("/function/name").and_then(Value::as_str).unwrap_or("").to_string();
                let args: Value = call
                    .pointer("/function/arguments")
                    .and_then(Value::as_str)
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or(json!({}));
                emit(json!({"type":"tool.call","callId": call_id, "name": name, "args": args}));
                let result = run_agent_tool(&grant, &name, &args, &mode);
                if result.denied {
                    denials += 1;
                    emit(json!({"type":"grant.denied","callId": call_id, "path": args.get("path").cloned().unwrap_or(json!("")), "reason": result.content}));
                }
                emit(json!({"type":"tool.result","callId": call_id, "ok": result.ok, "chars": result.content.len()}));
                messages.push(json!({"role":"tool","tool_call_id": call_id, "content": result.content}));
            }
            if round == MAX_ROUNDS {
                outcome = "max_rounds";
            }
        }
        emit(json!({"type":"run.finished","outcome": outcome, "answer": answer, "rounds": rounds, "denials": denials}));
        self.finish(&id, outcome, &answer, rounds, denials);
        self.live.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
    }

    fn finish(&self, id: &str, outcome: &str, answer: &str, rounds: u32, denials: u32) {
        if let Some(run) = self.runs.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
            run.outcome = outcome.into();
            run.answer = answer.into();
            run.rounds = rounds;
            run.denials = denials;
            run.finished_at = Some(now_ms());
        }
        self.emit_runs();
    }

    pub fn cancel(&self, id: &str) {
        if let Some(flag) = self.live.lock().unwrap_or_else(|e| e.into_inner()).get(id) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn shutdown(&self) {
        for flag in self.live.lock().unwrap_or_else(|e| e.into_inner()).values() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn changes(&self, id: &str) -> Result<Option<Value>, String> {
        let Some(path) = self.workspaces.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned() else {
            let copy = self.dir.join("workspaces").join(id);
            if !copy.join(".lowerbeam-baseline.json").exists() {
                return Ok(None);
            }
            let workspace = Workspace::open(&copy)?;
            return Ok(Some(serde_json::to_value(workspace.changes()?).unwrap_or(Value::Null)));
        };
        let workspace = Workspace::open(&path)?;
        Ok(Some(serde_json::to_value(workspace.changes()?).unwrap_or(Value::Null)))
    }

    pub fn apply(&self, id: &str) -> Result<Value, String> {
        let path = self.workspace_dir(id)?;
        let workspace = Workspace::open(&path)?;
        let result = workspace.apply()?;
        if let Some(run) = self.runs.lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
            run.applied_at = Some(now_ms());
        }
        Ok(serde_json::to_value(result).unwrap_or(Value::Null))
    }

    pub fn undo(&self, id: &str) -> Result<Value, String> {
        let path = self.workspace_dir(id)?;
        Ok(serde_json::to_value(Workspace::open(&path)?.undo()?).unwrap_or(Value::Null))
    }

    pub fn discard(&self, id: &str) -> Result<(), String> {
        if let Ok(path) = self.workspace_dir(id) {
            let _ = Workspace::open(&path).and_then(|ws| ws.discard());
        }
        Ok(())
    }

    pub fn git(&self, id: &str) -> Result<Option<Value>, String> {
        let Some(run) = self.runs.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned() else {
            return Ok(None);
        };
        Ok(Some(git_state(Path::new(&run.project_root))))
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.cancel(id);
        let _ = self.discard(id);
        let _ = fs::remove_file(self.file(id));
        let _ = fs::remove_file(self.dir.join(format!("{id}.words.jsonl")));
        self.runs.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.identities.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
        self.emit_runs();
        Ok(())
    }

    pub fn delete_all(&self) -> Result<(), String> {
        self.shutdown();
        for run in self.list() {
            let _ = self.remove(&run.id);
        }
        let _ = fs::remove_dir_all(self.dir.join("workspaces"));
        let _ = fs::remove_dir_all(self.dir.join("measure"));
        Ok(())
    }

    pub fn prune_older_than(&self, days: u64) -> Result<(), String> {
        let cutoff = now_ms().saturating_sub(days * 24 * 60 * 60 * 1000);
        for run in self.list() {
            if run.finished_at.unwrap_or(run.started_at) < cutoff {
                let _ = self.discard(&run.id);
            }
        }
        Ok(())
    }

    pub fn sandbox(&self) -> Value {
        probe_sandbox()
    }

    pub fn capability(&self, _model: Option<&str>) -> Value {
        json!({ "state": "none" })
    }

    pub fn capability_of(&self, path: &str) -> Value {
        if path.is_empty() || !Path::new(path).exists() {
            return json!({ "state": "none" });
        }
        let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        json!({ "state": "unmeasured", "path": path, "bytes": bytes, "sha256": crate::workspace::hash_file(Path::new(path)).unwrap_or_default() })
    }

    pub fn evidence(&self, id: &str) -> Option<Value> {
        if !self.runs.lock().unwrap_or_else(|e| e.into_inner()).contains_key(id) {
            return None;
        }
        Some(json!({ "run": id, "events": self.events(id).len() }))
    }

    pub fn measure_state(&self) -> Option<Value> {
        self.measure.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn measure(&self, model: Option<&str>) -> Value {
        let progress = json!({
            "state": "done",
            "model": model,
            "done": 0,
            "total": 0,
            "error": null
        });
        *self.measure.lock().unwrap_or_else(|e| e.into_inner()) = Some(progress.clone());
        if let Some(hook) = self.on_measure.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            hook(progress.clone());
        }
        progress
    }

    pub fn cancel_measure(&self) {
        *self.measure.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn workspace_dir(&self, id: &str) -> Result<PathBuf, String> {
        let path = self
            .workspaces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
            .unwrap_or_else(|| self.dir.join("workspaces").join(id));
        if path.join(".lowerbeam-baseline.json").exists() {
            Ok(path)
        } else {
            Err("This run has no workspace copy.".into())
        }
    }

    fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.jsonl"))
    }

    fn issue(&self, id: &str) -> String {
        let mut held = self.identities.lock().unwrap_or_else(|e| e.into_inner());
        held.entry(id.to_string()).or_insert_with(|| uuid_v4().replace('-', "")).clone()
    }

    fn emit_runs(&self) {
        if let Some(hook) = self.on_runs.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            hook(self.list());
        }
    }
}

struct ToolOut {
    ok: bool,
    denied: bool,
    content: String,
}

pub fn run_agent_tool(grant: &Grant, name: &str, args: &Value, mode: &str) -> ToolOut {
    match name {
        "list_files" => list_files(grant, args.get("path").and_then(Value::as_str).unwrap_or(".")),
        "search" => search(
            grant,
            args.get("query").and_then(Value::as_str).unwrap_or(""),
            args.get("path").and_then(Value::as_str).unwrap_or("."),
        ),
        "read" => read_file(grant, args.get("path").and_then(Value::as_str).unwrap_or("")),
        "edit_file" | "write_file" if mode == "inspect" => ToolOut {
            ok: false,
            denied: true,
            content: "This run is read-only.".into(),
        },
        "write_file" => write_file(
            grant,
            args.get("path").and_then(Value::as_str).unwrap_or(""),
            args.get("content").and_then(Value::as_str).unwrap_or(""),
        ),
        "edit_file" => edit_file(
            grant,
            args.get("path").and_then(Value::as_str).unwrap_or(""),
            args.get("find").and_then(Value::as_str).unwrap_or(""),
            args.get("replace").and_then(Value::as_str).unwrap_or(""),
        ),
        other => ToolOut {
            ok: false,
            denied: false,
            content: format!("There is no tool called {other}."),
        },
    }
}

fn list_files(grant: &Grant, dir: &str) -> ToolOut {
    match grant.resolve(dir) {
        Resolved::Ok { path, relative } => {
            let mut names = Vec::new();
            if let Ok(entries) = fs::read_dir(&path) {
                for entry in entries.flatten() {
                    if visible_at(&entry.path()) {
                        let mut name = entry.file_name().to_string_lossy().into_owned();
                        if entry.path().is_dir() {
                            name.push('/');
                        }
                        names.push(name);
                    }
                }
            }
            names.sort();
            names.truncate(200);
            ToolOut {
                ok: true,
                denied: false,
                content: format!("{relative}:\n{}", names.join("\n")),
            }
        }
        Resolved::Err { denied, reason } => ToolOut {
            ok: false,
            denied,
            content: reason,
        },
    }
}

fn search(grant: &Grant, query: &str, dir: &str) -> ToolOut {
    if query.trim().is_empty() {
        return ToolOut {
            ok: false,
            denied: false,
            content: "Give something to search for.".into(),
        };
    }
    match grant.resolve(dir) {
        Resolved::Err { denied, reason } => ToolOut {
            ok: false,
            denied,
            content: reason,
        },
        Resolved::Ok { path, .. } => {
            let needle = query.to_lowercase();
            let mut hits = Vec::new();
            fn walk(grant: &Grant, abs: &Path, needle: &str, hits: &mut Vec<String>) {
                if hits.len() >= 30 {
                    return;
                }
                if abs.is_file() {
                    if let Ok(text) = fs::read_to_string(abs) {
                        for (i, line) in text.lines().enumerate() {
                            if line.to_lowercase().contains(needle) {
                                hits.push(format!("{}:{}: {}", grant.name_for(abs), i + 1, line.chars().take(200).collect::<String>()));
                                if hits.len() >= 30 {
                                    return;
                                }
                            }
                        }
                    }
                    return;
                }
                if let Ok(entries) = fs::read_dir(abs) {
                    for entry in entries.flatten() {
                        if visible_at(&entry.path()) {
                            walk(grant, &entry.path(), needle, hits);
                        }
                    }
                }
            }
            walk(grant, &path, &needle, &mut hits);
            ToolOut {
                ok: true,
                denied: false,
                content: if hits.is_empty() {
                    format!("No lines contain \"{query}\".")
                } else {
                    hits.join("\n")
                },
            }
        }
    }
}

fn read_file(grant: &Grant, path: &str) -> ToolOut {
    if path.is_empty() {
        return ToolOut {
            ok: false,
            denied: false,
            content: "Give a path to read.".into(),
        };
    }
    match grant.resolve(path) {
        Resolved::Err { denied, reason } => ToolOut {
            ok: false,
            denied,
            content: reason,
        },
        Resolved::Ok { path, relative } => match fs::read_to_string(&path) {
            Ok(text) => {
                let lines: Vec<_> = text.lines().take(200).collect();
                ToolOut {
                    ok: true,
                    denied: false,
                    content: format!("{relative}\n{}", lines.join("\n")),
                }
            }
            Err(_) => ToolOut {
                ok: false,
                denied: false,
                content: format!("{relative} is not a text file."),
            },
        },
    }
}

fn write_file(grant: &Grant, path: &str, content: &str) -> ToolOut {
    match grant.resolve_for_write(path) {
        Resolved::Err { denied, reason } => ToolOut {
            ok: false,
            denied,
            content: reason,
        },
        Resolved::Ok { path, relative } => {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            match fs::write(&path, content) {
                Ok(()) => ToolOut {
                    ok: true,
                    denied: false,
                    content: format!("wrote {relative}"),
                },
                Err(err) => ToolOut {
                    ok: false,
                    denied: false,
                    content: err.to_string(),
                },
            }
        }
    }
}

fn edit_file(grant: &Grant, path: &str, find: &str, replace: &str) -> ToolOut {
    match grant.resolve_for_write(path) {
        Resolved::Err { denied, reason } => ToolOut {
            ok: false,
            denied,
            content: reason,
        },
        Resolved::Ok { path, relative } => {
            let Ok(text) = fs::read_to_string(&path) else {
                return ToolOut {
                    ok: false,
                    denied: false,
                    content: format!("{relative} is not a text file."),
                };
            };
            let count = text.matches(find).count();
            if count != 1 {
                return ToolOut {
                    ok: false,
                    denied: false,
                    content: format!("find matched {count} times"),
                };
            }
            let next = text.replacen(find, replace, 1);
            match fs::write(&path, next) {
                Ok(()) => ToolOut {
                    ok: true,
                    denied: false,
                    content: format!("edited {relative}"),
                },
                Err(err) => ToolOut {
                    ok: false,
                    denied: false,
                    content: err.to_string(),
                },
            }
        }
    }
}

fn agent_tools(mode: &str) -> Vec<Value> {
    let mut tools = vec![
        tool("list_files", "List files", json!({"path":{"type":"string"}})),
        tool("search", "Search", json!({"query":{"type":"string"},"path":{"type":"string"}})),
        tool("read", "Read a file", json!({"path":{"type":"string"}})),
    ];
    if mode == "edit" || mode == "run" {
        tools.push(tool("edit_file", "Edit a file", json!({"path":{"type":"string"},"find":{"type":"string"},"replace":{"type":"string"}})));
        tools.push(tool("write_file", "Write a file", json!({"path":{"type":"string"},"content":{"type":"string"}})));
    }
    tools
}

fn tool(name: &str, description: &str, properties: Value) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": { "type": "object", "properties": properties }
        }
    })
}

fn chat_complete(base_url: &str, api_key: Option<&str>, messages: &[Value], tools: &[Value]) -> Result<Value, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client
        .post(format!("{base_url}/v1/chat/completions"))
        .json(&json!({
            "messages": messages,
            "tools": tools,
            "temperature": 0.2,
            "max_tokens": 1024
        }));
    if let Some(key) = api_key {
        req = req.bearer_auth(key);
    }
    let response = req.send().map_err(|e| e.to_string())?;
    response.json().map_err(|e| e.to_string())
}

pub fn probe_sandbox() -> Value {
    let bubblewrap = Command::new("bwrap").arg("--version").output().ok().filter(|o| o.status.success());
    let user_ns = fs::read_to_string("/proc/sys/user/max_user_namespaces")
        .ok()
        .and_then(|text| text.trim().parse::<u64>().ok())
        .unwrap_or(0)
        > 0;
    let reason = if bubblewrap.is_none() {
        Some("bubblewrap (bwrap) is not installed, so commands cannot be contained.".to_string())
    } else if !user_ns {
        Some("unprivileged user namespaces are disabled, so bubblewrap cannot run without root.".to_string())
    } else {
        None
    };
    json!({
        "ok": reason.is_none(),
        "reason": reason,
        "toolchain": "system"
    })
}

pub fn git_state(root: &Path) -> Value {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(["-C", &root.to_string_lossy(), "-c", "core.hooksPath=/dev/null"])
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let Some(top) = git(&["rev-parse", "--show-toplevel"]) else {
        return json!({"repo":false,"top":null,"branch":null,"head":null,"changed":0,"untracked":0});
    };
    let branch = git(&["branch", "--show-current"]).filter(|s| !s.is_empty());
    let head = git(&["rev-parse", "--short", "HEAD"]);
    let porcelain = git(&["status", "--porcelain=v1"]).unwrap_or_default();
    let mut changed = 0;
    let mut untracked = 0;
    for line in porcelain.lines() {
        if line.starts_with("??") {
            untracked += 1;
        } else if !line.is_empty() {
            changed += 1;
        }
    }
    json!({"repo":true,"top":top,"branch":branch,"head":head,"changed":changed,"untracked":untracked})
}

fn check_project_root(root: &str, coding_dir: &Path) -> Result<(), String> {
    let path = Path::new(root);
    if !path.is_dir() {
        return Err("Choose a project folder first.".into());
    }
    let real = fs::canonicalize(path).map_err(|e| e.to_string())?;
    if let Ok(data) = fs::canonicalize(coding_dir.parent().unwrap_or(coding_dir)) {
        if real.starts_with(&data) {
            return Err("The app's own data folder cannot be a project.".into());
        }
    }
    Ok(())
}

fn append_journal(path: &Path, event: &Value) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).mode(PRIVATE_FILE).open(path) {
        let _ = writeln!(file, "{event}");
    }
}

fn read_journal(path: &Path) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(path) else { return vec![] };
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

fn summarise(events: &[Value]) -> Option<CodingRunSummary> {
    let started = events.iter().find(|event| event.get("type").and_then(Value::as_str) == Some("run.started"))?;
    let finished = events.iter().rev().find(|event| event.get("type").and_then(Value::as_str) == Some("run.finished"));
    Some(CodingRunSummary {
        id: started.get("run").and_then(Value::as_str)?.to_string(),
        task: started.get("task").and_then(Value::as_str).unwrap_or("").into(),
        project_root: started.get("grantRoot").and_then(Value::as_str).unwrap_or("").into(),
        mode: started.get("mode").and_then(Value::as_str).unwrap_or("inspect").into(),
        applied_at: None,
        model: started.get("model").and_then(Value::as_str).unwrap_or("").into(),
        started_at: started.get("ts").and_then(Value::as_u64).unwrap_or(0),
        finished_at: finished.and_then(|event| event.get("ts").and_then(Value::as_u64)),
        outcome: finished
            .and_then(|event| event.get("outcome").and_then(Value::as_str))
            .unwrap_or("running")
            .into(),
        answer: finished
            .and_then(|event| event.get("answer").and_then(Value::as_str))
            .unwrap_or("")
            .into(),
        rounds: finished.and_then(|event| event.get("rounds").and_then(Value::as_u64)).unwrap_or(0) as u32,
        denials: finished.and_then(|event| event.get("denials").and_then(Value::as_u64)).unwrap_or(0) as u32,
        grant: GrantTerms::default(),
    })
}

/// Used by tests and the smoke path: confined read against a project root.
pub fn workspace_read(root: &Path, path: &str) -> Result<String, String> {
    read_confined(root, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_read_uses_the_grant() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lb-coding-{}-{nanos}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("project")).unwrap();
        fs::write(base.join("project/note.txt"), "hello workspace\n").unwrap();
        fs::write(base.join("secret.txt"), "no\n").unwrap();
        let grant = Grant::open(&base.join("project"), "inspect", &[]).unwrap();
        let ok = run_agent_tool(&grant, "read", &json!({"path":"note.txt"}), "inspect");
        assert!(ok.ok, "{}", ok.content);
        assert!(ok.content.contains("hello workspace"));
        let denied = run_agent_tool(&grant, "read", &json!({"path":"../secret.txt"}), "inspect");
        assert!(denied.denied);
        let _ = fs::remove_dir_all(&base);
    }
}
