//! Conversation storage, matching Electron's `conversations.ts`.
//!
//! One JSON file per conversation under `conversations/`. Files are written
//! atomically, 0600, and the schema is the one Electron already saves.

use crate::atomic::{ensure_private_dir, write_file_atomic, WriteQueue};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

const DEFAULT_SETTINGS: &[(&str, f64)] = &[
    ("temperature", 0.8),
    ("topP", 0.95),
    ("topK", 40.0),
    ("minP", 0.05),
    ("repeatPenalty", 1.1),
    ("maxTokens", -1.0),
];

pub struct ConversationStore {
    dir: PathBuf,
    writes: WriteQueue,
}

impl ConversationStore {
    pub fn open(dir: PathBuf) -> Result<Self, String> {
        ensure_private_dir(&dir).map_err(|e| e.to_string())?;
        Ok(Self {
            dir,
            writes: WriteQueue::new(),
        })
    }

    fn file(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_id(id) {
            return Err("invalid conversation id".into());
        }
        Ok(self.dir.join(format!("{id}.json")))
    }

    pub fn list(&self) -> Vec<Value> {
        let Ok(names) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in names.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.ends_with(".json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else { continue };
            let Ok(raw) = serde_json::from_str::<Value>(&text) else { continue };
            let Ok(conversation) = normalize_conversation(&raw, false) else { continue };
            out.push(summary_of(&conversation));
        }
        out.sort_by(|a, b| {
            let left = b.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
            let right = a.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
            left.partial_cmp(&right).unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    pub fn search(&self, query: &str) -> Vec<Value> {
        if query.trim().is_empty() {
            return Vec::new();
        }
        let Ok(names) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut hits = Vec::new();
        for entry in names.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.ends_with(".json") {
                continue;
            }
            let Ok(text) = fs::read_to_string(entry.path()) else { continue };
            let Ok(raw) = serde_json::from_str::<Value>(&text) else { continue };
            let Ok(conversation) = normalize_conversation(&raw, false) else { continue };
            let Some(matched) = match_conversation(&conversation, query) else { continue };
            let mut summary = summary_of(&conversation);
            if let Some(obj) = summary.as_object_mut() {
                obj.insert("where".into(), json!(matched.0));
                obj.insert("snippet".into(), json!(matched.1));
            }
            hits.push(summary);
        }
        hits.sort_by(|a, b| {
            let left = b.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
            let right = a.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0);
            left.partial_cmp(&right).unwrap_or(std::cmp::Ordering::Equal)
        });
        hits
    }

    pub fn get(&self, id: &str) -> Option<Value> {
        let path = self.file(id).ok()?;
        let text = fs::read_to_string(path).ok()?;
        let raw = serde_json::from_str::<Value>(&text).ok()?;
        normalize_conversation(&raw, false).ok()
    }

    pub fn save(&self, conversation: &Value) -> Result<Value, String> {
        let mut parsed = normalize_conversation(conversation, true)?;
        if let Some(obj) = parsed.as_object_mut() {
            obj.insert("updatedAt".into(), json!(now_ms()));
        }
        let id = parsed
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalid conversation id".to_string())?
            .to_string();
        let path = self.file(&id)?;
        let body = serde_json::to_string_pretty(&parsed).map_err(|e| e.to_string())?;
        self.writes
            .run(|| write_file_atomic(&path, &body).map_err(|e| e.to_string()))?;
        Ok(parsed)
    }

    pub fn create(&self, system_prompt: &str, tools: Vec<String>) -> Result<Value, String> {
        let now = now_ms();
        self.save(&json!({
            "id": uuid_v4(),
            "title": "New chat",
            "createdAt": now,
            "updatedAt": now,
            "systemPrompt": system_prompt,
            "tools": tools,
            "messages": [],
            "settings": default_settings(),
            "compaction": null,
            "autoCompact": true,
            "output": { "mode": "text", "schema": "", "grammar": "" }
        }))
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let path = self.file(id)?;
        gone(fs::remove_file(path)).map_err(|e| format!("The chat could not be deleted: {e}"))
    }

    pub fn remove_all(&self) -> Result<u64, String> {
        self.writes.run(|| {
            let names: Vec<String> = fs::read_dir(&self.dir)
                .map(|entries| {
                    entries
                        .flatten()
                        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
                        .filter(|name| name.len() == 41 && name.ends_with(".json") && valid_id(&name[..36]))
                        .collect()
                })
                .unwrap_or_default();
            let failed: Vec<_> = names.iter().filter_map(|name| gone(fs::remove_file(self.dir.join(name))).err()).collect();
            match failed.first() {
                Some(why) => Err(format!("{} of {} chats could not be deleted: {why}", failed.len(), names.len())),
                None => Ok(names.len() as u64),
            }
        })
    }
}

pub fn valid_id(id: &str) -> bool {
    id.len() == 36
        && id.as_bytes().iter().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                *b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

pub fn conversation_markdown(conversation: &Value) -> String {
    let title = conversation.get("title").and_then(Value::as_str).unwrap_or("conversation");
    let created = conversation.get("createdAt").and_then(Value::as_u64).unwrap_or(0);
    let stamp = iso_minute(created);
    let mut lines = vec![
        format!("# {title}"),
        String::new(),
        format!("*{stamp} UTC, exported from Lowerbeam*"),
        String::new(),
    ];
    if let Some(prompt) = conversation.get("systemPrompt").and_then(Value::as_str) {
        if !prompt.trim().is_empty() {
            lines.push("**System prompt**".into());
            lines.push(String::new());
            lines.push(quote(prompt));
            lines.push(String::new());
        }
    }
    if let Some(messages) = conversation.get("messages").and_then(Value::as_array) {
        for message in messages {
            let role = message.get("role").and_then(Value::as_str).unwrap_or("");
            if role == "system" {
                continue;
            }
            let who = if role == "user" {
                "You".to_string()
            } else {
                match message.get("model").and_then(Value::as_str) {
                    Some(model) => format!("Model ({model})"),
                    None => "Model".into(),
                }
            };
            lines.push(format!("## {who}"));
            lines.push(String::new());
            if let Some(images) = message.get("images").and_then(Value::as_array) {
                if !images.is_empty() {
                    let noun = if images.len() == 1 { "image" } else { "images" };
                    lines.push(format!("*[{} {noun} attached]*", images.len()));
                    lines.push(String::new());
                }
            }
            if let Some(reasoning) = message.get("reasoning").and_then(Value::as_str) {
                if !reasoning.trim().is_empty() {
                    lines.push("<details><summary>Reasoning</summary>".into());
                    lines.push(String::new());
                    lines.push(reasoning.trim().into());
                    lines.push(String::new());
                    lines.push("</details>".into());
                    lines.push(String::new());
                }
            }
            if let Some(calls) = message.get("toolCalls").and_then(Value::as_array) {
                for call in calls {
                    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
                    match call.get("summary").and_then(Value::as_str) {
                        Some(summary) => lines.push(format!("- `{name}`: {summary}")),
                        None => lines.push(format!("- `{name}`")),
                    }
                    if let Some(file) = written_file(call) {
                        // A fence longer than any in the file, so the file cannot close it.
                        let longest = file.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                        let fence = "`".repeat(longest.max(2) + 1);
                        lines.extend([String::new(), fence.clone(), file.trim_end().to_string(), fence]);
                    }
                }
                if !calls.is_empty() {
                    lines.push(String::new());
                }
            }
            if let Some(content) = message.get("content").and_then(Value::as_str) {
                if !content.trim().is_empty() {
                    lines.push(content.trim().into());
                    lines.push(String::new());
                }
            }
            if message.get("stopped").and_then(Value::as_bool) == Some(true) {
                lines.push("*[stopped before the end]*".into());
                lines.push(String::new());
            }
            if let Some(error) = message.get("error").and_then(Value::as_str) {
                lines.push(format!("*[error: {error}]*"));
                lines.push(String::new());
            }
        }
    }
    let joined = lines.join("\n");
    let collapsed = collapse_blank_lines(&joined);
    format!("{}\n", collapsed.trim_end())
}

/// The text of a file a `create_file` call made.
fn written_file(call: &Value) -> Option<String> {
    if call.get("name")?.as_str()? != "create_file" || call.get("ok")? != &json!(true) {
        return None;
    }
    let args: Value = serde_json::from_str(call.get("argumentsJson")?.as_str()?).ok()?;
    Some(args.get("content")?.as_str()?.to_string())
}

pub fn export_file_name(title: &str, ext: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | '?' | '%' | '*' | ':' | '|' | '"' | '<' | '>') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    let base = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let base: String = if base.is_empty() {
        "conversation".into()
    } else {
        base.chars().take(80).collect()
    };
    format!("{base}.{ext}")
}

pub fn match_conversation(conversation: &Value, query: &str) -> Option<(&'static str, String)> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect();
    if words.is_empty() {
        return None;
    }
    let title = conversation.get("title").and_then(Value::as_str).unwrap_or("");
    let messages = conversation.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut texts = vec![title.to_string()];
    for message in &messages {
        if message.get("role").and_then(Value::as_str) == Some("system") {
            continue;
        }
        texts.push(message.get("content").and_then(Value::as_str).unwrap_or("").to_string());
    }
    let all = texts.join("\n").to_lowercase();
    if !words.iter().all(|word| all.contains(word)) {
        return None;
    }
    if words.iter().all(|word| title.to_lowercase().contains(word)) {
        return Some(("title", title.to_string()));
    }
    let first = &words[0];
    for message in &messages {
        if message.get("role").and_then(Value::as_str) == Some("system") {
            continue;
        }
        let content = message.get("content").and_then(Value::as_str).unwrap_or("");
        let lower = content.to_lowercase();
        let Some(at) = lower.find(first) else { continue };
        // Lowercasing can change a letter's byte length (İ becomes two
        // characters), so the offset only fits the original text when the
        // lengths agree. Otherwise cut the lowercased copy.
        let text = if lower.len() == content.len() { content } else { lower.as_str() };
        let start = char_floor(text, at.saturating_sub(40));
        let end = char_ceil(text, (at + first.len() + 80).min(text.len()));
        let snippet = format!(
            "{}{}{}",
            if start > 0 { "…" } else { "" },
            text[start..end].split_whitespace().collect::<Vec<_>>().join(" "),
            if end < text.len() { "…" } else { "" }
        );
        return Some(("message", snippet));
    }
    Some(("message", title.to_string()))
}

/// The nearest character boundary at or before `index`.
fn char_floor(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// The nearest character boundary at or after `index`.
fn char_ceil(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn summary_of(conversation: &Value) -> Value {
    let messages = conversation.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let last = messages.iter().rev().find(|message| message.get("role").and_then(Value::as_str) != Some("system"));
    let preview = last
        .and_then(|message| message.get("content").and_then(Value::as_str))
        .unwrap_or("")
        .chars()
        .take(120)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    json!({
        "id": conversation.get("id").cloned().unwrap_or(Value::Null),
        "title": conversation.get("title").cloned().unwrap_or(Value::Null),
        "createdAt": conversation.get("createdAt").cloned().unwrap_or(json!(0)),
        "updatedAt": conversation.get("updatedAt").cloned().unwrap_or(json!(0)),
        "messageCount": messages.len(),
        "preview": preview
    })
}

pub fn normalize_conversation(raw: &Value, strict: bool) -> Result<Value, String> {
    let obj = raw.as_object().ok_or_else(|| "conversation must be an object".to_string())?;
    let id = required_str(obj, "id")?;
    if !valid_id(&id) {
        return Err("invalid conversation id".into());
    }
    let title = required_str(obj, "title")?;
    let created = required_number(obj, "createdAt")?;
    let updated = required_number(obj, "updatedAt")?;
    let system_prompt = obj.get("systemPrompt").and_then(Value::as_str).unwrap_or("").to_string();
    let tools = match obj.get("tools") {
        Some(Value::Array(items)) => {
            if items.len() > 64 {
                return Err("tools: too many".into());
            }
            let mut out = Vec::new();
            for item in items {
                let name = item.as_str().ok_or_else(|| "tools: expected strings".to_string())?;
                if name.len() > 64 {
                    return Err("tools: name too long".into());
                }
                out.push(name.to_string());
            }
            out
        }
        None if !strict => Vec::new(),
        Some(_) => return Err("tools: expected an array".into()),
        None => Vec::new(),
    };
    let messages = match obj.get("messages") {
        Some(Value::Array(items)) => {
            let mut out = Vec::new();
            for item in items {
                out.push(normalize_message(item)?);
            }
            out
        }
        None => Vec::new(),
        Some(_) => return Err("messages: expected an array".into()),
    };
    let settings = normalize_settings(obj.get("settings"))?;
    let compaction = match obj.get("compaction") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => normalize_compaction(value)?,
    };
    let auto_compact = obj.get("autoCompact").and_then(Value::as_bool).unwrap_or(true);
    let output = normalize_output(obj.get("output"))?;
    Ok(json!({
        "id": id,
        "title": title,
        "createdAt": created,
        "updatedAt": updated,
        "systemPrompt": system_prompt,
        "tools": tools,
        "messages": messages,
        "settings": settings,
        "compaction": compaction,
        "autoCompact": auto_compact,
        "output": output
    }))
}

fn normalize_message(raw: &Value) -> Result<Value, String> {
    let obj = raw.as_object().ok_or_else(|| "message must be an object".to_string())?;
    let id = required_str(obj, "id")?;
    let role = required_str(obj, "role")?;
    if !matches!(role.as_str(), "system" | "user" | "assistant") {
        return Err("message.role: unknown".into());
    }
    let content = obj
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "message.content: expected a string".to_string())?
        .to_string();
    let created = required_number(obj, "createdAt")?;
    let mut out = Map::new();
    out.insert("id".into(), json!(id));
    out.insert("role".into(), json!(role));
    out.insert("content".into(), json!(content));
    out.insert("createdAt".into(), json_number(created));
    if let Some(model) = obj.get("model").and_then(Value::as_str) {
        out.insert("model".into(), json!(model));
    }
    if let Some(tps) = obj.get("tokensPerSecond").and_then(Value::as_f64) {
        out.insert("tokensPerSecond".into(), json_number(tps));
    }
    if let Some(reasoning) = obj.get("reasoning").and_then(Value::as_str) {
        out.insert("reasoning".into(), json!(reasoning));
    }
    if let Some(ms) = obj.get("thoughtMs").and_then(Value::as_f64) {
        out.insert("thoughtMs".into(), json_number(ms));
    }
    if let Some(Value::Array(images)) = obj.get("images") {
        let mut urls = Vec::new();
        for image in images {
            urls.push(image.as_str().ok_or_else(|| "images: expected strings".to_string())?.to_string());
        }
        out.insert("images".into(), json!(urls));
    }
    if let Some(day) = obj.get("day").and_then(Value::as_str) {
        out.insert("day".into(), json!(day));
    }
    if let Some(Value::Array(calls)) = obj.get("toolCalls") {
        out.insert("toolCalls".into(), Value::Array(calls.clone()));
    }
    if let Some(stopped) = obj.get("stopped").and_then(Value::as_bool) {
        out.insert("stopped".into(), json!(stopped));
    }
    if let Some(usage) = obj.get("usage") {
        out.insert("usage".into(), usage.clone());
    }
    if let Some(ran) = obj.get("ranOutOfContext").and_then(Value::as_bool) {
        out.insert("ranOutOfContext".into(), json!(ran));
    }
    if let Some(error) = obj.get("error").and_then(Value::as_str) {
        out.insert("error".into(), json!(error));
    }
    Ok(Value::Object(out))
}

fn normalize_settings(raw: Option<&Value>) -> Result<Value, String> {
    let mut out = default_settings();
    let Some(Value::Object(obj)) = raw else {
        return Ok(out);
    };
    let dest = out.as_object_mut().unwrap();
    for (key, _) in DEFAULT_SETTINGS {
        if let Some(value) = obj.get(*key) {
            let number = value.as_f64().ok_or_else(|| format!("settings.{key}: expected a number"))?;
            dest.insert((*key).into(), json_number(number));
        }
    }
    Ok(out)
}

fn default_settings() -> Value {
    let mut out = Map::new();
    for (key, value) in DEFAULT_SETTINGS {
        out.insert((*key).into(), json_number(*value));
    }
    Value::Object(out)
}

fn normalize_compaction(raw: &Value) -> Result<Value, String> {
    let obj = raw.as_object().ok_or_else(|| "compaction must be an object".to_string())?;
    Ok(json!({
        "summary": required_str(obj, "summary")?,
        "throughMessageId": required_str(obj, "throughMessageId")?,
        "userMessages": obj.get("userMessages").cloned().unwrap_or(json!([])),
        "messageCount": required_number(obj, "messageCount")?,
        "at": required_number(obj, "at")?
    }))
}

fn normalize_output(raw: Option<&Value>) -> Result<Value, String> {
    let Some(Value::Object(obj)) = raw else {
        return Ok(json!({ "mode": "text", "schema": "", "grammar": "" }));
    };
    let mode = obj.get("mode").and_then(Value::as_str).unwrap_or("text");
    if !matches!(mode, "text" | "json" | "grammar") {
        return Err("output.mode: unknown".into());
    }
    Ok(json!({
        "mode": mode,
        "schema": obj.get("schema").and_then(Value::as_str).unwrap_or(""),
        "grammar": obj.get("grammar").and_then(Value::as_str).unwrap_or("")
    }))
}

fn required_str(obj: &Map<String, Value>, key: &str) -> Result<String, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("{key}: expected a string"))
}

fn required_number(obj: &Map<String, Value>, key: &str) -> Result<f64, String> {
    obj.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("{key}: expected a number"))
}

fn json_number(value: f64) -> Value {
    if value.fract() == 0.0 && value >= i64::MIN as f64 && value <= i64::MAX as f64 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn quote(text: &str) -> String {
    text.trim()
        .lines()
        .map(|line| format!("> {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn collapse_blank_lines(text: &str) -> String {
    let mut out = String::new();
    let mut blanks = 0;
    for line in text.lines() {
        if line.is_empty() {
            blanks += 1;
            if blanks <= 2 {
                out.push('\n');
            }
        } else {
            blanks = 0;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
        }
    }
    out
}

fn iso_minute(ms: u64) -> String {
    // Enough of an ISO stamp for the export header; tests only check the suffix.
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        tod / 3600,
        (tod % 3600) / 60
    )
}

fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}



pub fn uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    if !crate::platform::random::fill(&mut bytes) {
        let now = now_ms();
        bytes[..8].copy_from_slice(&now.to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    )
}

pub fn conversations_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("conversations")
}

/// Deleting what is already gone is no failure.
pub(crate) fn gone(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    /// Ids name folders, so two made in the same moment must still differ.
    #[test]
    fn ids_made_at_once_are_all_different() {
        let ids: std::collections::HashSet<_> = (0..1000).map(|_| uuid_v4()).collect();
        assert_eq!(ids.len(), 1000);
    }

    fn one_message(content: &str) -> Value {
        json!({ "title": "Notes", "messages": [{ "role": "user", "content": content }] })
    }

    /// The match offset came from the lowercased text and was used on the
    /// original, and the cut could fall inside a multi-byte character.
    #[test]
    fn a_snippet_is_cut_on_character_boundaries() {
        let content = format!("{}needle{}", "é".repeat(30), "日本語".repeat(40));
        let (kind, snippet) = match_conversation(&one_message(&content), "needle").unwrap();
        assert_eq!(kind, "message");
        assert!(snippet.contains("needle"), "{snippet}");
        assert!(snippet.starts_with('…') && snippet.ends_with('…'), "{snippet}");
    }

    #[test]
    fn a_letter_that_lowercases_longer_does_not_shift_the_snippet() {
        // "İ" is two bytes and lowercases to three.
        let content = format!("{}needle and more text after it", "İ".repeat(60));
        let (_, snippet) = match_conversation(&one_message(&content), "needle").unwrap();
        assert!(snippet.contains("needle"), "{snippet}");
    }

    #[test]
    fn a_plain_match_keeps_the_original_case() {
        let (_, snippet) = match_conversation(&one_message("The Quick Brown Fox"), "quick").unwrap();
        assert_eq!(snippet, "The Quick Brown Fox");
    }

    use super::*;
    use crate::atomic::mode_of;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_store(label: &str) -> (PathBuf, ConversationStore) {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lb-chats-{label}-{nanos}"));
        let store = ConversationStore::open(dir.join("conversations")).unwrap();
        (dir, store)
    }

    #[test]
    fn create_save_and_reload_match_the_electron_schema() {
        let (root, store) = temp_store("roundtrip");
        let created = store.create("You are helpful.", vec!["web_search".into()]).unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        assert_eq!(created["title"], "New chat");
        assert_eq!(created["systemPrompt"], "You are helpful.");
        assert_eq!(created["settings"]["temperature"], 0.8);
        assert_eq!(created["output"]["mode"], "text");

        let mut saved = created.clone();
        saved["title"] = json!("Hello there");
        saved["messages"] = json!([{
            "id": "m1",
            "role": "user",
            "content": "Hello there",
            "createdAt": 10
        }, {
            "id": "m2",
            "role": "assistant",
            "content": "Hi",
            "createdAt": 11,
            "reasoning": "thinking",
            "thoughtMs": 6200,
            "model": "local"
        }]);
        let written = store.save(&saved).unwrap();
        assert_eq!(written["title"], "Hello there");
        let loaded = store.get(&id).unwrap();
        assert_eq!(loaded["messages"][1]["reasoning"], "thinking");
        assert_eq!(loaded["messages"][1]["thoughtMs"], 6200);
        let listed = store.list();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["preview"], "Hi");
        let path = conversations_dir(&root).join(format!("{id}.json"));
        assert_eq!(mode_of(&path).unwrap(), 0o600);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_electron_file_missing_optional_fields_still_loads() {
        let (root, store) = temp_store("compat");
        let id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let path = conversations_dir(&root).join(format!("{id}.json"));
        fs::write(
            &path,
            r#"{
              "id": "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
              "title": "Old chat",
              "createdAt": 1,
              "updatedAt": 2,
              "messages": [{"id":"u1","role":"user","content":"Find the lantern","createdAt":1}]
            }"#,
        )
        .unwrap();
        let loaded = store.get(id).unwrap();
        assert_eq!(loaded["systemPrompt"], "");
        assert_eq!(loaded["autoCompact"], true);
        assert_eq!(loaded["settings"]["topK"], 40);
        let hits = store.search("lantern");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["where"], "message");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_day_a_message_was_sent_is_kept() {
        let kept = |day: Value| normalize_message(&json!({ "id": "u", "role": "user", "content": "hi", "createdAt": 1, "day": day })).unwrap();
        assert_eq!(kept(json!("Thursday 31 December 2026, time zone Europe/Lisbon"))["day"], "Thursday 31 December 2026, time zone Europe/Lisbon");
        assert!(kept(Value::Null).get("day").is_none());
    }

    #[test]
    fn a_bad_id_is_refused_and_a_corrupt_file_does_not_hide_the_rest() {
        let (root, store) = temp_store("bad");
        assert!(store.get("../etc/passwd").is_none());
        assert!(store.save(&json!({"id":"nope"})).is_err());
        let created = store.create("", vec![]).unwrap();
        fs::write(conversations_dir(&root).join("broken.json"), "{").unwrap();
        assert_eq!(store.list().len(), 1);
        store.remove(created["id"].as_str().unwrap()).unwrap();
        assert!(store.list().is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn search_requires_every_word_and_prefers_the_title() {
        let conversation = json!({
            "title": "Lantern notes",
            "messages": [
                {"role":"user","content":"Where is the brass lantern?"},
                {"role":"assistant","content":"On the hook."}
            ]
        });
        assert_eq!(match_conversation(&conversation, "lantern notes").unwrap().0, "title");
        assert_eq!(match_conversation(&conversation, "brass hook").unwrap().0, "message");
        assert!(match_conversation(&conversation, "missing").is_none());
    }

    #[test]
    fn a_markdown_export_holds_the_files_the_model_wrote() {
        let call = |ok: bool| json!({ "id": "c", "name": "create_file", "ok": ok, "summary": "Wrote a.md",
            "argumentsJson": json!({ "name": "a.md", "content": "# A\n```\ncode\n```\n" }).to_string() });
        let export = |ok: bool| conversation_markdown(&json!({ "title": "T", "createdAt": 0, "messages": [{ "role": "assistant", "content": "Done.", "toolCalls": [call(ok)] }] }));
        assert!(export(true).contains("- `create_file`: Wrote a.md\n\n````\n# A\n```\ncode\n```\n````\n\nDone."), "{}", export(true));
        assert!(!export(false).contains("# A"));
    }

    /// A folder where the file should be cannot be removed as a file, whoever runs this.
    #[test]
    fn a_chat_that_cannot_be_deleted_is_reported_and_the_rest_still_go() {
        let dir = std::env::temp_dir().join(format!("lowerbeam-undeletable-{}", uuid_v4()));
        let store = ConversationStore::open(dir.clone()).unwrap();
        let chat = store.create("", vec![]).unwrap();
        let id = chat["id"].as_str().unwrap();
        let stuck = uuid_v4();
        std::fs::create_dir_all(dir.join(format!("{stuck}.json"))).unwrap();
        assert!(store.remove(&stuck).is_err());
        assert!(store.remove_all().unwrap_err().contains("1 of 2 chats"));
        assert!(store.get(id).is_none(), "the other chat was left");
        assert!(store.remove(id).is_ok(), "already gone is no failure");
        let _ = std::fs::remove_dir_all(dir);
    }
}
