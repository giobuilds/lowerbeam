//! Remaining Phase 5 services: web tools, slots, bench, data usage, reader,
//! llama.cpp update offers, shared profiles, dialogs.

use crate::network::{NetworkGate, NetReason, OFFLINE_MESSAGE};
use crate::supervisor::Supervisor;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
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
        json!({
            "name": "create_file",
            "label": "Write files",
            "source": "builtin",
            "description": "Create a text file the user can download from this chat. Use it only when the user asks for a file or a document, or to save or export something; then put the text in the file, not in your reply. Answer every other question, comparisons and explanations included, in your reply with no file. Text formats only, such as .md, .txt, .csv, .html, .json or source code. For a PDF, end the name in .pdf and write the content as Markdown: the app turns it into a real PDF. For a Word document, make a .md file. To change a file, create it again with the whole new content.",
            "parameters": { "type": "object", "properties": {
                "name": { "type": "string", "description": "File name with its extension, such as comparison.md" },
                "content": { "type": "string", "description": "The whole content of the file" }
            }, "required": ["name", "content"] }
        }),
    ]
}

pub fn run_builtin(name: &str, args: &Value, gate: &NetworkGate, searxng: &str) -> Value {
    match name {
        "web_search" => match gate.hold(NetReason::Search) {
            Err(_) => crate::web::tool_fail(name, OFFLINE_MESSAGE),
            Ok(_hold) => crate::web::run_search(args.get("query").and_then(Value::as_str).unwrap_or(""), searxng),
        },
        "fetch_page" => match gate.hold(NetReason::Page) {
            Err(_) => crate::web::tool_fail(name, OFFLINE_MESSAGE),
            Ok(_hold) => crate::web::run_fetch(args.get("url").and_then(Value::as_str).unwrap_or("")),
        },
        "create_file" => create_file(args),
        other => crate::web::tool_fail(other, &format!("There is no tool called {other}.")),
    }
}

/// Formats that are not text. A model asked for one would write something no program opens.
const NOT_TEXT: &[&str] = &[
    "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "epub", "png", "jpg", "jpeg", "gif", "webp", "zip", "gz", "tar", "exe",
];

/// `create_file`. The file is the call itself, kept in the chat: nothing is
/// written until the person downloads it.
fn create_file(args: &Value) -> Value {
    let name = args.get("name").and_then(Value::as_str).unwrap_or("").trim();
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    if name.is_empty() {
        return crate::web::tool_fail("create_file", "Give the file a name, such as notes.md.");
    }
    let content = args.get("content").and_then(Value::as_str).unwrap_or("");
    if content.trim().is_empty() {
        return crate::web::tool_fail("create_file", "Give the whole content of the file in content.");
    }
    let extension = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if NOT_TEXT.contains(&extension.as_str()) {
        return crate::web::tool_fail("create_file", &format!("A .{extension} file cannot be made here, only text. Make a .md file instead, and tell the user so."));
    }
    json!({
        "ok": true,
        "summary": format!("Wrote {name}"),
        "content": format!("{name} is ready, and the user sees it with a Download button. Do not repeat its content. Say in a sentence what it holds.")
    })
}

/// Write a file the person asked to save, where they chose.
pub fn save_text(path: &Path, content: &str) -> Result<String, String> {
    fs::write(path, content).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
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
        "workspaces": { "count": list_names(&coding.join("workspaces")).iter().filter(|name| !name.ends_with(".undo")).count(), "bytes": size_of(&coding.join("workspaces")) },
        "slots": { "count": list_names(&data_dir.join("slots")).len(), "bytes": size_of(&data_dir.join("slots")) },
        "llamaCpp": { "bytes": size_of(&data_dir.join("llama.cpp")) },
        "total": size_of(data_dir) + crate::erase::outside_data_dir().iter().map(|dir| size_of(dir)).sum::<u64>(),
        "retentionDays": retention_days
    })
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
        if let Some(why) = crate::web::private_host_reason(url) {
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
    fn a_file_is_made_in_the_chat_and_only_from_text() {
        let make = |args: Value| create_file(&args);
        let made = make(json!({ "name": "notes.md", "content": "# Notes" }));
        assert_eq!((made["ok"].as_bool(), made["summary"].as_str()), (Some(true), Some("Wrote notes.md")));
        for (args, why) in [
            (json!({ "content": "x" }), "a name"),
            (json!({ "name": "a.md" }), "whole content"),
            (json!({ "name": "a.md", "content": " \n" }), "whole content"),
            (json!({ "name": "report.DOCX", "content": "x" }), "Make a .md file"),
        ] {
            let refused = make(args);
            assert!(refused["ok"] == false && refused["content"].as_str().unwrap().contains(why), "{refused}");
        }
        assert!(builtin_tools().iter().any(|tool| tool["name"] == "create_file"));
    }
}
