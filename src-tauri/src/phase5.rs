//! Remaining Phase 5 services: web tools, slots, bench, data usage, reader,
//! llama.cpp update offers, shared profiles, dialogs.

pub use crate::platform::network::lan_addresses;
use crate::network::{NetworkGate, NetReason, OFFLINE_MESSAGE};
use crate::supervisor::Supervisor;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::time::Duration;



pub fn open_external(url: &str) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Only http and https links can be opened.".into());
    }
    crate::nav::open_in_desktop(url)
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
        json!({
            "name": "calculate",
            "label": "Calculate",
            "source": "builtin",
            "description": "Calculate arithmetic, percentages or unit conversions.",
            "parameters": { "type": "object", "properties": {
                "expression": { "type": "string", "description": "Such as (3 + 4) * 2, 15% of 80 or sqrt(2). For a conversion only the amount, such as 26.2" },
                "from": { "type": "string", "description": "Only for a conversion: the unit of the amount, such as miles" },
                "to": { "type": "string", "description": "Only for a conversion: the unit wanted, such as km" }
            }, "required": ["expression"] }
        }),
        json!({
            "name": "date_time",
            "label": "Dates and times",
            "source": "builtin",
            "description": "Convert a time between time zones or count days between dates.",
            "parameters": { "type": "object", "properties": {
                "start": { "type": "string", "description": "A date such as 2027-02-14, a time such as 2027-02-14 15:00, or now" },
                "from": { "type": "string", "description": "Only for a conversion: the time zone of start, such as Europe/London" },
                "to": { "type": "string", "description": "Only for a conversion: the time zone wanted, such as Asia/Tokyo" },
                "until": { "type": "string", "description": "Only to count days: the other date" }
            }, "required": ["start"] }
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
        "calculate" => one_line(name, crate::calculator::calculate(args)),
        "date_time" => one_line(name, crate::date_time::date_time(args)),
        other => crate::web::tool_fail(other, &format!("There is no tool called {other}.")),
    }
}

/// Formats that are not text. A model asked for one would write something no program opens.
const NOT_TEXT: &[&str] = &[
    "doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "epub", "png", "jpg", "jpeg", "gif", "webp", "zip", "gz", "tar", "exe",
];

/// The answer of a tool that says it in one line.
fn one_line(name: &str, answer: Result<String, String>) -> Value {
    match answer {
        Ok(line) => json!({ "ok": true, "summary": line, "content": line }),
        Err(why) => crate::web::tool_fail(name, &why),
    }
}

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

/// How fast the model that runs answers, in tokens a second, from one short reply.
pub fn confirm_local_speed(supervisor: &Supervisor) -> Option<f64> {
    let status = supervisor.status();
    if status.adopted || status.phase != "ready" {
        return None;
    }
    let port = status.port?;
    let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(60)).build().ok()?;
    let mut req = client
        .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .json(&json!({"messages":[{"role":"user","content":"Say in two sentences what you can help with."}],"max_tokens":32,"temperature":0}));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_other_computers_reach_this_one_at_is_listed() {
        let found = lan_addresses();
        assert!(found.iter().all(|ip| ip.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| !ip.is_loopback())), "{found:?}");
        // Nothing is sent: connecting a UDP socket only picks the address to send from.
        let socket = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        if socket.connect("192.0.2.1:9").is_ok() {
            let own = socket.local_addr().unwrap().ip().to_string();
            assert!(own.starts_with("127.") || found.contains(&own), "{own} is not in {found:?}");
        }
    }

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
