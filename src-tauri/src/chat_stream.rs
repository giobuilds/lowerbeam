//! OpenAI-compatible SSE streaming against the local llama-server.
//!
//! Only loopback HTTP is contacted. The parser keeps incomplete UTF-8 and
//! incomplete events across reads, and an abort drops the connection at once.

use crate::effort::Effort;
use crate::local::loopback_base;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamedToolCall {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub prompt_tokens: u64,
    pub predicted_tokens: u64,
    pub cache_tokens: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamDone {
    pub stream_id: String,
    pub tokens_per_second: Option<f64>,
    pub model: Option<String>,
    pub tool_calls: Vec<StreamedToolCall>,
    pub usage: Option<TokenUsage>,
    pub finish_reason: Option<String>,
}

#[derive(Default)]
pub struct StreamHub {
    cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl StreamHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&self, app: AppHandle, request: Value, effort: Effort) -> Result<String, String> {
        let stream_id = crate::conversations::uuid_v4();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(stream_id.clone(), cancel.clone());
        let id = stream_id.clone();
        let cancels = Arc::clone(&self.cancels);
        std::thread::spawn(move || {
            run_stream(&app, &id, request, effort, cancel);
            // A finished stream has nothing left to abort.
            cancels.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        });
        Ok(stream_id)
    }

    /// A task switch should not restart llama-server under an active chat.
    pub fn is_active(&self) -> bool {
        !self.cancels.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    pub fn abort(&self, stream_id: &str) {
        if let Some(flag) = self.cancels.lock().unwrap_or_else(|e| e.into_inner()).get(stream_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

fn run_stream(app: &AppHandle, stream_id: &str, request: Value, effort: Effort, cancel: Arc<AtomicBool>) {
    match stream_chat(stream_id, &request, &effort, &cancel, |event, payload| {
        let _ = app.emit(event, payload);
    }) {
        Ok(()) => {}
        Err(error) => {
            if cancel.load(Ordering::SeqCst) {
                let _ = app.emit(
                    "chat:stream-done",
                    StreamDone {
                        stream_id: stream_id.to_string(),
                        tokens_per_second: None,
                        model: None,
                        tool_calls: Vec::new(),
                        usage: None,
                        finish_reason: Some("aborted".into()),
                    },
                );
            } else {
                let _ = app.emit("chat:stream-error", json!({ "streamId": stream_id, "message": error }));
            }
        }
    }
}

pub fn stream_chat(
    stream_id: &str,
    request: &Value,
    effort: &Effort,
    cancel: &AtomicBool,
    mut emit: impl FnMut(&str, Value),
) -> Result<(), String> {
    let url = request
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "The server URL is missing.".to_string())?;
    let (host, port) = loopback_base(url)?;
    let api_key = request.get("apiKey").and_then(Value::as_str).filter(|key| !key.is_empty());
    let body = build_body(request, effort)?;
    let addr = format!("{host}:{port}");
    let mut stream = TcpStream::connect_timeout(
        &addr
            .to_socket_addrs()
            .map_err(|e| e.to_string())?
            .next()
            .ok_or_else(|| "could not resolve the local server".to_string())?,
        Duration::from_secs(10),
    )
    .map_err(|e| format!("Could not reach the server: {e}"))?;
    stream.set_read_timeout(Some(Duration::from_millis(250))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let mut req = format!(
        "POST /v1/chat/completions HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    if let Some(key) = api_key {
        req.push_str(&format!("Authorization: Bearer {key}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(&body);
    stream.write_all(req.as_bytes()).map_err(|e| format!("Could not reach the server: {e}"))?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    let mut headers_done = false;
    let mut status = 0u16;
    let mut chunked = false;
    let mut body_bytes = Vec::new();
    let mut parser = SseParser::default();
    let mut state = StreamState::default();

    loop {
        if cancel.load(Ordering::SeqCst) {
            emit(
                "chat:stream-done",
                json!(StreamDone {
                    stream_id: stream_id.to_string(),
                    tokens_per_second: state.tokens_per_second,
                    model: state.model.clone(),
                    tool_calls: state.tool_calls.values().cloned().collect(),
                    usage: state.usage.clone(),
                    finish_reason: Some("aborted".into()),
                }),
            );
            return Ok(());
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock || err.kind() == std::io::ErrorKind::TimedOut => {
                continue;
            }
            Err(err) => return Err(format!("Stream interrupted: {err}")),
        }
        if !headers_done {
            if let Some(idx) = find_headers_end(&raw) {
                let head = String::from_utf8_lossy(&raw[..idx]);
                status = head
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|code| code.parse().ok())
                    .unwrap_or(0);
                chunked = head.to_ascii_lowercase().contains("transfer-encoding: chunked");
                body_bytes.extend_from_slice(&raw[idx + 4..]);
                raw.clear();
                headers_done = true;
                if !(200..300).contains(&status) {
                    // Keep reading the error body.
                }
            } else {
                continue;
            }
        } else {
            body_bytes.extend_from_slice(&raw);
            raw.clear();
        }
        if headers_done && (200..300).contains(&status) {
            let decoded = if chunked { decode_chunked(&mut body_bytes)? } else { take_all(&mut body_bytes) };
            if !decoded.is_empty() {
                parser.push(&decoded, |payload| handle_payload(stream_id, payload, &mut state, &mut emit))?;
            }
        }
    }

    if !headers_done {
        return Err("The server sent a response with no headers.".into());
    }
    if !(200..300).contains(&status) {
        // The error is JSON, and a chunked one has to be unwrapped to be read.
        let raw = if chunked { decode_chunked(&mut body_bytes).unwrap_or_default() } else { take_all(&mut body_bytes) };
        let text = String::from_utf8_lossy(&raw);
        return Err(describe_http_error(status, &text));
    }
    if chunked {
        let decoded = decode_chunked(&mut body_bytes)?;
        if !decoded.is_empty() {
            parser.push(&decoded, |payload| handle_payload(stream_id, payload, &mut state, &mut emit))?;
        }
    } else if !body_bytes.is_empty() {
        parser.push(&body_bytes, |payload| handle_payload(stream_id, payload, &mut state, &mut emit))?;
    }
    parser.finish(|payload| handle_payload(stream_id, payload, &mut state, &mut emit))?;
    emit(
        "chat:stream-done",
        json!(StreamDone {
            stream_id: stream_id.to_string(),
            tokens_per_second: state.tokens_per_second,
            model: state.model,
            tool_calls: state.tool_calls.into_values().collect(),
            usage: state.usage,
            finish_reason: state.finish_reason,
        }),
    );
    Ok(())
}

#[derive(Default)]
struct StreamState {
    tokens_per_second: Option<f64>,
    model: Option<String>,
    usage: Option<TokenUsage>,
    finish_reason: Option<String>,
    /// By index, so they are handed over in the order the model asked for them.
    tool_calls: BTreeMap<u64, StreamedToolCall>,
}

fn handle_payload(
    stream_id: &str,
    payload: &str,
    state: &mut StreamState,
    emit: &mut impl FnMut(&str, Value),
) -> Result<(), String> {
    if payload.is_empty() || payload == "[DONE]" {
        return Ok(());
    }
    let Ok(chunk) = serde_json::from_str::<Value>(payload) else {
        return Ok(());
    };
    if let Some(message) = chunk.pointer("/error/message").and_then(Value::as_str) {
        return Err(message.to_string());
    }
    if let Some(model) = chunk.get("model").and_then(Value::as_str) {
        state.model = Some(model.to_string());
    }
    if let Some(tps) = chunk.pointer("/timings/predicted_per_second").and_then(Value::as_f64) {
        if tps > 0.0 {
            state.tokens_per_second = Some(tps);
        }
    }
    if let Some(prompt) = chunk.pointer("/timings/prompt_n").and_then(Value::as_u64) {
        state.usage = Some(TokenUsage {
            prompt_tokens: prompt,
            predicted_tokens: chunk.pointer("/timings/predicted_n").and_then(Value::as_u64).unwrap_or(0),
            cache_tokens: chunk.pointer("/timings/cache_n").and_then(Value::as_u64).unwrap_or(0),
        });
    }
    if let Some(reason) = chunk.pointer("/choices/0/finish_reason").and_then(Value::as_str) {
        state.finish_reason = Some(reason.to_string());
    }
    if let Some(text) = chunk.pointer("/choices/0/delta/reasoning_content").and_then(Value::as_str) {
        if !text.is_empty() {
            emit("chat:stream-reasoning", json!({ "streamId": stream_id, "text": text }));
        }
    }
    if let Some(text) = chunk.pointer("/choices/0/delta/content").and_then(Value::as_str) {
        if !text.is_empty() {
            emit("chat:stream-delta", json!({ "streamId": stream_id, "text": text }));
        }
    }
    if let Some(fragments) = chunk.pointer("/choices/0/delta/tool_calls").and_then(Value::as_array) {
        for fragment in fragments {
            let index = fragment.get("index").and_then(Value::as_u64).unwrap_or(0);
            let existing = state.tool_calls.entry(index).or_insert(StreamedToolCall {
                id: String::new(),
                name: String::new(),
                arguments_json: String::new(),
            });
            if let Some(id) = fragment.get("id").and_then(Value::as_str) {
                existing.id = id.to_string();
            }
            if let Some(name) = fragment.pointer("/function/name").and_then(Value::as_str) {
                if existing.name.is_empty() && !name.is_empty() {
                    emit("chat:stream-tool", json!({ "streamId": stream_id, "name": name }));
                }
                existing.name = name.to_string();
            }
            if let Some(args) = fragment.pointer("/function/arguments").and_then(Value::as_str) {
                existing.arguments_json.push_str(args);
            }
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct SseParser {
    pending: Vec<u8>,
    text: String,
}

impl SseParser {
    pub fn push(&mut self, bytes: &[u8], mut on_payload: impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
        self.pending.extend_from_slice(bytes);
        let valid = match std::str::from_utf8(&self.pending) {
            Ok(text) => text.len(),
            Err(err) => err.valid_up_to(),
        };
        if valid == 0 {
            return Ok(());
        }
        let chunk = std::str::from_utf8(&self.pending[..valid]).unwrap().to_string();
        self.pending.drain(..valid);
        self.text.push_str(&chunk);
        self.drain_events(&mut on_payload)
    }

    pub fn finish(&mut self, mut on_payload: impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
        if !self.pending.is_empty() {
            self.text.push_str(&String::from_utf8_lossy(&self.pending));
            self.pending.clear();
        }
        if !self.text.is_empty() {
            self.text.push_str("\n\n");
        }
        self.drain_events(&mut on_payload)
    }

    fn drain_events(&mut self, on_payload: &mut impl FnMut(&str) -> Result<(), String>) -> Result<(), String> {
        while let Some(idx) = self.text.find("\n\n") {
            let raw = self.text[..idx].to_string();
            self.text = self.text[idx + 2..].to_string();
            for line in raw.split('\n') {
                let line = line.trim_end_matches('\r');
                if let Some(payload) = line.strip_prefix("data:") {
                    on_payload(payload.trim())?;
                }
            }
        }
        Ok(())
    }
}

fn find_headers_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

fn take_all(buf: &mut Vec<u8>) -> Vec<u8> {
    std::mem::take(buf)
}

pub(crate) fn decode_chunked(buf: &mut Vec<u8>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = buf.windows(2).position(|window| window == b"\r\n") else {
            return Ok(out);
        };
        let line = std::str::from_utf8(&buf[..line_end]).map_err(|_| "The server sent a broken chunk.".to_string())?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "The server sent a broken chunk.".to_string())?;
        if buf.len() < line_end + 2 + size + 2 {
            return Ok(out);
        }
        if size == 0 {
            buf.clear();
            return Ok(out);
        }
        out.extend_from_slice(&buf[line_end + 2..line_end + 2 + size]);
        buf.drain(..line_end + 2 + size + 2);
    }
}

fn build_body(request: &Value, effort: &Effort) -> Result<String, String> {
    serde_json::to_string(&body_value(request, effort)).map_err(|e| e.to_string())
}

/// What a constraint adds to a request: the OpenAI form for a schema and
/// llama-server's own for a grammar, with thinking off. A thinking model starts
/// its reply in a reasoning block, and llama.cpp then files the constrained
/// text under reasoning and leaves the reply empty. A template without the
/// switch ignores it. This matches `constraintFields` in src/shared.
fn constraint_fields(constraint: &Value) -> Option<Value> {
    let thinking_off = json!({ "enable_thinking": false });
    match constraint.get("kind").and_then(Value::as_str)? {
        "json" => Some(json!({
            "response_format": {
                "type": "json_schema",
                "json_schema": { "name": "reply", "schema": constraint.get("schema")? }
            },
            "chat_template_kwargs": thinking_off
        })),
        "grammar" => Some(json!({
            "grammar": constraint.get("grammar").and_then(Value::as_str)?,
            "chat_template_kwargs": thinking_off
        })),
        _ => None,
    }
}

fn body_value(request: &Value, effort: &Effort) -> Value {
    let mut body = json!({
        "messages": request.get("messages").cloned().unwrap_or(json!([])),
        "stream": true,
        "timings_per_token": true,
        "temperature": request.pointer("/settings/temperature").cloned().unwrap_or(json!(0.8)),
        "top_p": request.pointer("/settings/topP").cloned().unwrap_or(json!(0.95)),
        "top_k": request.pointer("/settings/topK").cloned().unwrap_or(json!(40)),
        "min_p": request.pointer("/settings/minP").cloned().unwrap_or(json!(0.05)),
        "repeat_penalty": request.pointer("/settings/repeatPenalty").cloned().unwrap_or(json!(1.1)),
    });
    if let Some(model) = request.get("model").and_then(Value::as_str) {
        body["model"] = json!(model);
    }
    if let Some(slot) = request.get("slot").and_then(Value::as_i64) {
        body["id_slot"] = json!(slot);
    }
    if let Some(max) = request.pointer("/settings/maxTokens").and_then(Value::as_i64) {
        if max > 0 {
            body["max_tokens"] = json!(max);
        }
    }
    if let Some(tools) = request.get("tools") {
        if tools.as_array().map(|items| !items.is_empty()).unwrap_or(false) {
            body["tools"] = tools.clone();
            body["tool_choice"] = json!("auto");
        }
    }
    if let Some(fields) = request.get("constraint").and_then(constraint_fields) {
        for (key, value) in fields.as_object().into_iter().flatten() {
            body[key] = value.clone();
        }
    }
    // After the constraint, so a caller can turn thinking off on a free-text
    // request too. Summaries have a small token cap, and a thinking model
    // spends it before it writes anything.
    if request.get("thinking").and_then(Value::as_bool) == Some(false) {
        body["chat_template_kwargs"] = json!({ "enable_thinking": false });
    } else if body.get("chat_template_kwargs").is_none() {
        effort.ask(&mut body);
    }
    body
}

fn describe_http_error(status: u16, body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        if let Some(message) = value.pointer("/error/message").and_then(Value::as_str) {
            return message.to_string();
        }
    }
    if status == 503 {
        return "The model is still loading. Try again in a moment.".into();
    }
    format!("Server returned HTTP {status}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::thread;

    fn serve(script: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(script.as_bytes());
        });
        port
    }

    fn body(extra: Value) -> Value {
        let mut request = json!({ "messages": [{ "role": "user", "content": "hi" }] });
        for (key, value) in extra.as_object().unwrap() {
            request[key] = value.clone();
        }
        body_value(&request, &Effort { choice: "low".into(), levels: None })
    }

    #[test]
    fn a_json_schema_constraint_is_sent_with_thinking_off() {
        let sent = body(json!({ "constraint": { "kind": "json", "schema": { "type": "object" } } }));
        assert_eq!(sent["response_format"]["type"], "json_schema");
        assert_eq!(sent["response_format"]["json_schema"]["name"], "reply");
        assert_eq!(sent["response_format"]["json_schema"]["schema"]["type"], "object");
        assert_eq!(sent["chat_template_kwargs"]["enable_thinking"], false);
        assert!(sent.get("grammar").is_none());
    }

    #[test]
    fn a_grammar_constraint_is_sent_as_llama_servers_own_field() {
        let sent = body(json!({ "constraint": { "kind": "grammar", "grammar": "root ::= \"yes\" | \"no\"" } }));
        assert_eq!(sent["grammar"], "root ::= \"yes\" | \"no\"");
        assert_eq!(sent["chat_template_kwargs"]["enable_thinking"], false);
        assert!(sent.get("response_format").is_none());
    }

    #[test]
    fn free_text_is_left_alone_and_thinking_off_is_honoured_by_itself() {
        let plain = body(json!({}));
        assert!(plain.get("chat_template_kwargs").is_none());
        assert!(plain.get("response_format").is_none());
        assert!(plain.get("grammar").is_none());
        // null (what the view sends when it does not mind) and true change nothing.
        assert!(body(json!({ "constraint": null, "thinking": null })).get("chat_template_kwargs").is_none());
        assert!(body(json!({ "thinking": true })).get("chat_template_kwargs").is_none());
        let quiet = body(json!({ "thinking": false }));
        assert_eq!(quiet["chat_template_kwargs"]["enable_thinking"], false);
        assert!(quiet.get("response_format").is_none());
    }

    #[test]
    fn the_effort_chosen_goes_with_a_reply_but_not_where_thinking_is_off() {
        let sent = |request: Value| body_value(&request, &Effort { choice: "low".into(), levels: Some(vec![]) });
        let reply = sent(json!({ "messages": [], "thinking": null }));
        assert_eq!((&reply["thinking_budget_tokens"], &reply["chat_template_kwargs"]["enable_thinking"]), (&json!(512), &json!(true)));
        for off in [json!({ "thinking": false }), json!({ "constraint": { "kind": "grammar", "grammar": "root ::= \"a\"" } })] {
            let quiet = sent(off);
            assert!(quiet.get("thinking_budget_tokens").is_none());
            assert_eq!(quiet["chat_template_kwargs"], json!({ "enable_thinking": false }));
        }
    }

    #[test]
    fn a_malformed_constraint_adds_nothing() {
        for constraint in [json!({ "kind": "json" }), json!({ "kind": "grammar" }), json!({ "kind": "xml" }), json!("json")] {
            let sent = body(json!({ "constraint": constraint }));
            assert!(sent.get("response_format").is_none() && sent.get("grammar").is_none());
            assert!(sent.get("chat_template_kwargs").is_none());
        }
    }

    #[test]
    fn tools_and_a_constraint_can_travel_together() {
        let sent = body(json!({
            "tools": [{ "type": "function", "function": { "name": "x" } }],
            "constraint": { "kind": "grammar", "grammar": "root ::= \"a\"" }
        }));
        assert_eq!(sent["tool_choice"], "auto");
        assert_eq!(sent["grammar"], "root ::= \"a\"");
    }

    #[test]
    fn sse_parser_keeps_split_utf8_and_reads_content_and_reasoning() {
        let mut parser = SseParser::default();
        let mut seen = Vec::new();
        // "é" is C3 A9, split across the two pushes, and the event boundary too.
        parser
            .push(b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"why\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"caf", |payload| {
                seen.push(payload.to_string());
                Ok(())
            })
            .unwrap();
        parser
            .push(b"\xc3\xa9\"}}]}\n\ndata: [DONE]\n\n", |payload| {
                seen.push(payload.to_string());
                Ok(())
            })
            .unwrap();
        assert!(seen.iter().any(|item| item.contains("reasoning_content")));
        assert!(seen.iter().any(|item| item.contains("caf\u{e9}")));
        assert!(seen.iter().any(|item| item == "[DONE]"));
    }

    #[test]
    fn stream_reads_chunked_sse_from_a_local_server() {
        let body = concat!(
            "data: {\"model\":\"mock\",\"choices\":[{\"delta\":{\"reasoning_content\":\"plan\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hello\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"timings\":{\"predicted_per_second\":12.5,\"prompt_n\":3,\"predicted_n\":1,\"cache_n\":0}}\n\n",
            "data: [DONE]\n\n"
        );
        let chunk = format!("{:x}\r\n{body}\r\n0\r\n\r\n", body.len());
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n{chunk}"
        );
        let leaked: &'static str = Box::leak(response.into_boxed_str());
        let port = serve(leaked);
        let events = Mutex::new(Vec::new());
        stream_chat(
            "s1",
            &json!({
                "url": format!("http://127.0.0.1:{port}"),
                "messages": [{"role":"user","content":"hi"}],
                "settings": {"temperature":0.8,"topP":0.95,"topK":40,"minP":0.05,"repeatPenalty":1.1,"maxTokens":-1}
            }),
            &Effort::default(),
            &AtomicBool::new(false),
            |event, payload| events.lock().unwrap().push((event.to_string(), payload)),
        )
        .unwrap();
        let events = events.into_inner().unwrap();
        assert!(events.iter().any(|(name, payload)| name == "chat:stream-reasoning" && payload["text"] == "plan"));
        assert!(events.iter().any(|(name, payload)| name == "chat:stream-delta" && payload["text"] == "Hello"));
        let done = events.iter().find(|(name, _)| name == "chat:stream-done").unwrap();
        assert_eq!(done.1["finishReason"], "stop");
        assert_eq!(done.1["usage"]["promptTokens"], 3);
    }

    /// Fragments of several calls arrive interleaved, each naming its index.
    #[test]
    fn a_tool_call_is_announced_once_when_it_begins() {
        let mut state = StreamState::default();
        let mut said = Vec::new();
        for function in [r#"{"name":"create_file","arguments":""}"#, r##"{"arguments":"{\"name\""}"##, r#"{"name":"create_file","arguments":":1}"}"#] {
            let payload = format!(r#"{{"choices":[{{"delta":{{"tool_calls":[{{"index":0,"function":{function}}}]}}}}]}}"#);
            handle_payload("s", &payload, &mut state, &mut |event, value| said.push((event.to_string(), value))).unwrap();
        }
        assert_eq!(said, vec![("chat:stream-tool".to_string(), json!({ "streamId": "s", "name": "create_file" }))]);
    }

    #[test]
    fn tool_calls_are_handed_over_in_the_order_asked() {
        let mut state = StreamState::default();
        for part in ["\"name\":\"tool\",\"arguments\":\"{\"", "\"arguments\":\"}\""] {
            for index in [5, 0, 3, 1, 4, 2] {
                let payload = format!(r#"{{"choices":[{{"delta":{{"tool_calls":[{{"index":{index},"id":"c{index}","function":{{{part}}}}}]}}}}]}}"#);
                handle_payload("s", &payload, &mut state, &mut |_, _| {}).unwrap();
            }
        }
        let calls: Vec<StreamedToolCall> = state.tool_calls.into_values().collect();
        assert_eq!(calls.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["c0", "c1", "c2", "c3", "c4", "c5"]);
        assert!(calls.iter().all(|c| c.arguments_json == "{}"));
    }

    #[test]
    fn abort_stops_a_stream_before_it_finishes() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let first = "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\n";
            let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(first.as_bytes());
            thread::sleep(Duration::from_millis(400));
            let _ = stream.write_all(b"data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: [DONE]\n\n");
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            flag.store(true, Ordering::SeqCst);
        });
        let events = Mutex::new(Vec::new());
        stream_chat(
            "s2",
            &json!({
                "url": format!("http://127.0.0.1:{port}"),
                "messages": [{"role":"user","content":"hi"}],
                "settings": {"temperature":0.8,"topP":0.95,"topK":40,"minP":0.05,"repeatPenalty":1.1,"maxTokens":-1}
            }),
            &Effort::default(),
            &cancel,
            |event, payload| events.lock().unwrap().push((event.to_string(), payload)),
        )
        .unwrap();
        let events = events.into_inner().unwrap();
        assert!(events.iter().any(|(name, payload)| name == "chat:stream-delta" && payload["text"] == "Hel"));
        let done = events.iter().find(|(name, _)| name == "chat:stream-done").unwrap();
        assert_eq!(done.1["finishReason"], "aborted");
        assert!(!events.iter().any(|(name, payload)| name == "chat:stream-delta" && payload["text"] == "lo"));
    }

    fn failing_stream(response: String) -> String {
        let leaked: &'static str = Box::leak(response.into_boxed_str());
        let port = serve(leaked);
        stream_chat(
            "se",
            &json!({ "url": format!("http://127.0.0.1:{port}"), "messages": [], "settings": {} }),
            &Effort::default(),
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap_err()
    }

    #[test]
    fn a_chunked_error_body_is_read_for_its_message() {
        let body = r#"{"error":{"message":"the request exceeds the available context size"}}"#;
        let chunked = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n",
            body.len()
        );
        assert_eq!(failing_stream(chunked), "the request exceeds the available context size");
        let plain = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(failing_stream(plain), "the request exceeds the available context size");
    }

    #[test]
    fn non_loopback_urls_are_refused() {
        let err = stream_chat(
            "s3",
            &json!({ "url": "http://example.com:8080", "messages": [], "settings": {} }),
            &Effort::default(),
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap_err();
        assert!(err.contains("this computer only") || err.contains("loopback") || err.contains("HTTP"));
    }
}
