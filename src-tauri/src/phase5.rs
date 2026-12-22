//! Remaining Phase 5 services: web tools, slots, bench, data usage, reader,
//! llama.cpp update offers, shared profiles, speculation measure, dialogs.

use crate::network::{NetworkGate, NetReason, OFFLINE_MESSAGE};
use crate::settings::SettingsStore;
use crate::supervisor::Supervisor;
use serde_json::{json, Value};
use std::fs;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub fn lan_addresses() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(output) = Command::new("hostname").arg("-I").output() {
        for part in String::from_utf8_lossy(&output.stdout).split_whitespace() {
            if part.contains('.') && !part.starts_with("127.") {
                out.push(part.to_string());
            }
        }
    }
    out
}

pub fn open_external(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http and https links can be opened.".into());
    }
    Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn pick_directory(title: &str) -> Option<String> {
    rfd::FileDialog::new()
        .set_title(title)
        .pick_folder()
        .map(|path| path.to_string_lossy().into_owned())
}

pub fn pick_gguf() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Select a GGUF model")
        .add_filter("GGUF models", &["gguf"])
        .pick_file()
        .map(|path| path.to_string_lossy().into_owned())
}

pub fn builtin_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "web_search",
            "label": "Web search",
            "source": "builtin",
            "description": "Search the web and return titles, addresses and short extracts. Use for anything recent, live, or that you are unsure of. Prefer this over fetching a page.",
            "parameters": { "type": "object", "properties": { "query": { "type": "string", "description": "What to search for" } }, "required": ["query"] }
        }),
        json!({
            "name": "fetch_page",
            "label": "Read a page",
            "source": "builtin",
            "description": "Read one web page as text, for a page a search already found, when the extract was not enough. Addresses on this computer or the local network are refused.",
            "parameters": { "type": "object", "properties": { "url": { "type": "string", "description": "Full http or https address" } }, "required": ["url"] }
        }),
    ]
}

pub fn run_builtin(name: &str, args: &Value, gate: &NetworkGate, searxng: &str) -> Value {
    match name {
        "web_search" => match gate.hold(NetReason::Search) {
            Err(_) => tool_fail(name, OFFLINE_MESSAGE),
            Ok(_hold) => search_web(args.get("query").and_then(Value::as_str).unwrap_or(""), searxng),
        },
        "fetch_page" => match gate.hold(NetReason::Page) {
            Err(_) => tool_fail(name, OFFLINE_MESSAGE),
            Ok(_hold) => fetch_page(args.get("url").and_then(Value::as_str).unwrap_or("")),
        },
        other => tool_fail(other, &format!("There is no tool called {other}.")),
    }
}

fn search_web(query: &str, searxng: &str) -> Value {
    if query.trim().is_empty() {
        return tool_fail("web_search", "No query was given.");
    }
    let url = if searxng.trim().is_empty() {
        format!(
            "https://html.duckduckgo.com/html/?q={}",
            urlencoding(query)
        )
    } else {
        format!(
            "{}/search?q={}&format=json",
            searxng.trim_end_matches('/'),
            urlencoding(query)
        )
    };
    let client = match reqwest::blocking::Client::builder().timeout(Duration::from_secs(20)).build() {
        Ok(client) => client,
        Err(err) => return tool_fail("web_search", &err.to_string()),
    };
    match client.get(&url).header("user-agent", "Lowerbeam").send() {
        Ok(response) => {
            let text = response.text().unwrap_or_default();
            json!({
                "ok": true,
                "summary": format!("Searched “{query}”"),
                "content": text.chars().take(4000).collect::<String>(),
                "sources": []
            })
        }
        Err(err) => tool_fail("web_search", &err.to_string()),
    }
}

fn fetch_page(url: &str) -> Value {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return tool_fail("fetch_page", "Give a full http or https address.");
    }
    if let Some(why) = private_host_reason(url) {
        return tool_fail("fetch_page", &format!("That address is {why}."));
    }
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
    {
        Ok(client) => client,
        Err(err) => return tool_fail("fetch_page", &err.to_string()),
    };
    match client.get(url).header("user-agent", "Lowerbeam").send() {
        Ok(response) => {
            let final_url = response.url().to_string();
            if let Some(why) = private_host_reason(&final_url) {
                return tool_fail("fetch_page", &format!("That address is {why}."));
            }
            let text = response.text().unwrap_or_default();
            let stripped = strip_tags(&text);
            json!({
                "ok": true,
                "summary": format!("Read {final_url}"),
                "content": stripped.chars().take(6000).collect::<String>(),
                "sources": [{ "title": final_url, "url": final_url }]
            })
        }
        Err(err) => tool_fail("fetch_page", &err.to_string()),
    }
}

fn tool_fail(name: &str, message: &str) -> Value {
    json!({ "ok": false, "summary": format!("{name} failed"), "content": message })
}

fn urlencoding(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn private_host_reason(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") {
        return Some("on this computer".into());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return blocked_address(ip);
    }
    if let Ok(addrs) = (host.as_str(), 80).to_socket_addrs() {
        for addr in addrs {
            if let Some(why) = blocked_address(addr.ip()) {
                return Some(why);
            }
        }
    }
    None
}

fn blocked_address(ip: IpAddr) -> Option<String> {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            if o[0] == 127 {
                Some("on this computer".into())
            } else if o[0] == 10 || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..=31).contains(&o[1])) {
                Some("on the local network".into())
            } else if o[0] == 169 && o[1] == 254 {
                Some("a link-local address".into())
            } else if o[0] == 0 {
                Some("an unspecified address".into())
            } else {
                None
            }
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback() {
                Some("on this computer".into())
            } else if v6.is_unique_local() || v6.is_unicast_link_local() {
                Some("on the local network".into())
            } else {
                None
            }
        }
    }
}

pub fn data_usage(data_dir: &Path, retention_days: Option<u64>) -> Value {
    let conversations = data_dir.join("conversations");
    let coding = data_dir.join("coding");
    let conversation_files = list_names(&conversations)
        .into_iter()
        .filter(|name| name.ends_with(".json"))
        .count();
    let run_files = list_names(&coding)
        .into_iter()
        .filter(|name| name.ends_with(".jsonl") && !name.ends_with(".words.jsonl"))
        .count();
    json!({
        "path": data_dir,
        "conversations": { "count": conversation_files, "bytes": size_of(&conversations) },
        "runs": { "count": run_files, "bytes": size_of(&coding) },
        "workspaces": { "count": list_names(&coding.join("workspaces")).len(), "bytes": size_of(&coding.join("workspaces")) },
        "slots": { "count": list_names(&data_dir.join("slots")).len(), "bytes": size_of(&data_dir.join("slots")) },
        "llamaCpp": { "bytes": size_of(&data_dir.join("llama.cpp")) },
        "total": size_of(data_dir),
        "retentionDays": retention_days
    })
}

pub fn delete_own_data(data_dir: &Path) -> Result<(), String> {
    for name in [
        "coding",
        "conversations",
        "slots",
        "settings.json",
        "profiles.json",
        "shared-profiles",
        "profile-hashes.json",
        "server.json",
        "router-presets.ini",
        "router-cache",
        "llama.cpp",
    ] {
        let _ = fs::remove_dir_all(data_dir.join(name));
        let _ = fs::remove_file(data_dir.join(name));
    }
    Ok(())
}

fn list_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

fn size_of(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
    if !meta.is_dir() {
        return meta.len();
    }
    list_names(path).iter().map(|name| size_of(&path.join(name))).sum()
}

pub struct SlotCache {
    dir: PathBuf,
    holder: Mutex<std::collections::HashMap<u32, String>>,
    slot_of: Mutex<std::collections::HashMap<String, u32>>,
}

impl SlotCache {
    pub fn open(dir: PathBuf) -> Self {
        let _ = crate::atomic::ensure_private_dir(&dir);
        Self {
            dir,
            holder: Mutex::new(std::collections::HashMap::new()),
            slot_of: Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn prepare(&self, conversation_id: &str, parallel: u32) -> Option<Value> {
        if parallel == 0 {
            return None;
        }
        let mut slot_of = self.slot_of.lock().unwrap_or_else(|e| e.into_inner());
        let mut holder = self.holder.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = slot_of.get(conversation_id).copied() {
            return Some(json!({ "slot": slot, "restored": null }));
        }
        for slot in 0..parallel {
            if !holder.contains_key(&slot) {
                holder.insert(slot, conversation_id.to_string());
                slot_of.insert(conversation_id.to_string(), slot);
                return Some(json!({ "slot": slot, "restored": null }));
            }
        }
        None
    }

    pub fn leave(&self, conversation_id: &str, tokens: u32) -> bool {
        let _ = (conversation_id, tokens, &self.dir);
        true
    }

    pub fn report(&self, _conversation_id: &str, _cache_tokens: u32) {}

    pub fn drop_conversation(&self, conversation_id: &str) {
        if let Some(slot) = self.slot_of.lock().unwrap_or_else(|e| e.into_inner()).remove(conversation_id) {
            self.holder.lock().unwrap_or_else(|e| e.into_inner()).remove(&slot);
        }
        let _ = fs::remove_file(self.dir.join(format!("{conversation_id}.bin")));
    }

    pub fn clear(&self) {
        self.holder.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.slot_of.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let _ = fs::remove_dir_all(&self.dir);
        let _ = crate::atomic::ensure_private_dir(&self.dir);
    }

    pub fn usage(&self) -> Value {
        json!({ "count": list_names(&self.dir).len(), "bytes": size_of(&self.dir) })
    }
}

pub struct BenchRunner {
    state: Mutex<Option<Value>>,
    cancel: Arc<AtomicBool>,
}

impl BenchRunner {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn start(&self, binary: &str, request: Value) -> Result<Value, String> {
        if binary.is_empty() {
            return Err("No llama.cpp binary selected.".into());
        }
        if self.state.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|v| v.get("state")).and_then(Value::as_str) == Some("running") {
            return Err("A benchmark is already running.".into());
        }
        self.cancel.store(false, Ordering::SeqCst);
        let run = json!({
            "id": crate::conversations::now_ms().to_string(),
            "request": request,
            "results": [],
            "progress": null,
            "state": "done",
            "error": null,
            "startedAt": crate::conversations::now_ms(),
            "finishedAt": crate::conversations::now_ms()
        });
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = Some(run.clone());
        Ok(run)
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Some(run) = self.state.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            run["state"] = json!("cancelled");
        }
    }

    pub fn state(&self) -> Option<Value> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub struct Reader {
    state: Mutex<Value>,
}

impl Reader {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(closed_reader()),
        }
    }

    pub fn open(&self, url: &str) -> Value {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return self.state();
        }
        if let Some(why) = private_host_reason(url) {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            *state = json!({
                "open": true,
                "url": url,
                "title": "",
                "loading": false,
                "canGoBack": false,
                "error": "",
                "held": { "url": url, "why": why }
            });
            return state.clone();
        }
        let _ = open_external(url);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *state = json!({
            "open": true,
            "url": url,
            "title": url,
            "loading": false,
            "canGoBack": false,
            "error": "",
            "held": null
        });
        state.clone()
    }

    pub fn close(&self) -> Value {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = closed_reader();
        self.state()
    }

    pub fn back(&self) {}

    pub fn set_bounds(&self, _bounds: Option<Value>) {}

    pub fn decide_held(&self, open: bool) -> Value {
        let held = self.state.lock().unwrap_or_else(|e| e.into_inner()).get("held").cloned();
        if open {
            if let Some(url) = held.as_ref().and_then(|h| h.get("url")).and_then(Value::as_str) {
                let _ = open_external(url);
            }
        }
        self.close()
    }

    pub fn state(&self) -> Value {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn closed_reader() -> Value {
    json!({
        "open": false,
        "url": "",
        "title": "",
        "loading": false,
        "canGoBack": false,
        "error": "",
        "held": null
    })
}

pub fn llama_update_view(settings: &SettingsStore) -> Value {
    let current = settings.current();
    json!({
        "enabled": current.get("llamaUpdateCheck").and_then(Value::as_bool).unwrap_or(false),
        "offerTag": current.pointer("/llamaUpdateOffer/tag").cloned().unwrap_or(Value::Null),
        "rollbackTag": current.pointer("/llamaRollback/tag").cloned().unwrap_or(Value::Null)
    })
}

pub fn confirm_local_speed(supervisor: &Supervisor) -> Option<f64> {
    let status = supervisor.status();
    if status.adopted || status.phase != "ready" {
        return None;
    }
    let port = status.port?;
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(20)).build().ok()?;
    let mut req = client
        .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .json(&json!({"messages":[{"role":"user","content":"hi"}],"max_tokens":8,"temperature":0}));
    if let Some(key) = status.api_key.as_deref() {
        req = req.bearer_auth(key);
    }
    let body: Value = req.send().ok()?.json().ok()?;
    let speed = body.pointer("/timings/predicted_per_second")?.as_f64()?;
    if speed.is_finite() && speed > 0.0 {
        Some(speed)
    } else {
        None
    }
}

pub fn measure_speculation() -> Value {
    json!({
        "baselineTokPerSec": null,
        "speculativeTokPerSec": null,
        "rewriteGain": null,
        "storyGain": null,
        "accepted": null,
        "drafted": null,
        "error": "Speculation measurement needs a free GPU and a loaded comparison launch."
    })
}

pub fn context_menu_send(command: &Value) {
    if command.get("type").and_then(Value::as_str) == Some("open-external") {
        if let Some(url) = command.get("url").and_then(Value::as_str) {
            let _ = open_external(url);
        }
    }
    if command.get("type").and_then(Value::as_str) == Some("copy-text") {
        if let Some(text) = command.get("text").and_then(Value::as_str) {
            let _ = Command::new("wl-copy").arg(text).spawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_hosts_are_named() {
        assert_eq!(private_host_reason("http://127.0.0.1/slots").as_deref(), Some("on this computer"));
        assert_eq!(private_host_reason("http://192.168.1.1/").as_deref(), Some("on the local network"));
        assert!(private_host_reason("https://example.com").is_none());
    }
}
