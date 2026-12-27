//! MCP servers reached over the web ("Streamable HTTP").
//!
//! There are two kinds. Since the 2026-07-28 revision a server keeps nothing
//! between requests: each says which version it speaks and who is asking.
//! Before it, a server is greeted first (`initialize`) and may hand out a
//! session that every later request names. Which kind a server is gets asked
//! once, when it is started. Either may answer with plain JSON or with a stream
//! of events that has the answer in it.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use base64::Engine;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE, LOCATION};
use serde_json::{json, Value};
use tauri::async_runtime::JoinHandle;

const CURRENT: &str = "2026-07-28";
/// The older versions this speaks, newest first; the first is offered.
const GREETED: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const CONNECT: Duration = Duration::from_secs(10);
/// A server that says nothing for this long has stalled. A stream that keeps
/// reporting progress may go on until `LONGEST`.
const SILENCE: Duration = Duration::from_secs(30);
const LONGEST: Duration = Duration::from_secs(300);
const MAX_REPLY: usize = 10 * 1024 * 1024;

pub const STOPPED: &str = "The server was stopped.";

#[derive(Clone, PartialEq)]
enum Kind {
    Unasked,
    Current,
    Greeted { version: String, session: Option<String> },
}

#[derive(Debug)]
enum Failed {
    /// A JSON-RPC error.
    Rpc { code: i64, message: String, data: Value },
    /// An HTTP status with nothing more to say.
    Status(u16, String),
    Other(String),
}

impl Failed {
    fn text(self) -> String {
        match self {
            Failed::Rpc { message, .. } if message.is_empty() => "The server returned an error.".into(),
            Failed::Rpc { message, .. } | Failed::Other(message) => message,
            Failed::Status(401 | 403, _) => {
                "The server refused access. If it needs a key or token, add it to this server's headers, such as Authorization=Bearer and the token.".into()
            }
            Failed::Status(status @ (404 | 405), _) => {
                format!("There is no MCP server Lowerbeam can use at this address (HTTP {status}). Check the address; many end in /mcp.")
            }
            Failed::Status(status, to) if (300..400).contains(&status) && !to.is_empty() => {
                format!("The server has moved to {to}. Use that address if you trust it.")
            }
            Failed::Status(status, _) => format!("The server answered with HTTP {status}."),
        }
    }
}

pub struct Connected {
    pub server_name: Option<String>,
    pub tools: Vec<Value>,
    /// Tools left out, and why.
    pub notes: Vec<String>,
}

pub struct HttpServer {
    url: String,
    headers: HeaderMap,
    client: reqwest::Client,
    kind: Mutex<Kind>,
    next_id: AtomicU64,
    /// For each tool, the arguments a server wants repeated as headers, by path.
    repeated: Mutex<HashMap<String, Vec<(String, Vec<String>)>>>,
    running: Mutex<Vec<JoinHandle<()>>>,
    closed: AtomicBool,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

impl HttpServer {
    pub fn new(url: &str, headers: &HashMap<String, String>) -> Result<Self, String> {
        let mut own = HeaderMap::new();
        for (name, value) in headers {
            let key = HeaderName::from_bytes(name.trim().as_bytes()).map_err(|_| format!("{name} is not a header name."))?;
            let mut value = HeaderValue::from_str(value.trim()).map_err(|_| format!("The value of the {name} header has characters a header cannot hold."))?;
            value.set_sensitive(true);
            own.insert(key, value);
        }
        // The headers may hold a key, so they only ever go to the address that was typed.
        let same_place = reqwest::redirect::Policy::custom(|attempt| {
            let same = attempt.previous().last().is_some_and(|from| from.origin() == attempt.url().origin());
            if same && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.stop()
            }
        });
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT)
            .read_timeout(SILENCE)
            .timeout(LONGEST)
            .redirect(same_place)
            .user_agent(format!("Lowerbeam/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            url: url.trim().to_string(),
            headers: own,
            client,
            kind: Mutex::new(Kind::Unasked),
            next_id: AtomicU64::new(1),
            repeated: Mutex::new(HashMap::new()),
            running: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
        })
    }

    pub fn connect(self: &Arc<Self>) -> Result<Connected, String> {
        self.wait(|server| async move {
            let server_name = server.meet().await?;
            let (tools, notes) = server.list().await?;
            Ok(Connected { server_name, tools, notes })
        })
    }

    pub fn call(self: &Arc<Self>, name: &str, arguments: &Value) -> Result<Value, String> {
        let params = json!({ "name": name, "arguments": arguments });
        self.wait(|server| async move {
            let result = match server.ask("tools/call", params.clone()).await {
                // The tool wants other arguments repeated in its headers than it did when it was listed.
                Err(Failed::Rpc { code: -32020, .. }) => {
                    server.list().await?;
                    server.ask("tools/call", params).await?
                }
                other => other?,
            };
            if result["resultType"] == "input_required" {
                return Err(Failed::Other("The tool asked for more input, which Lowerbeam cannot give it.".into()));
            }
            Ok(result)
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Drop every request at once. `goodbye` also ends the session, which is
    /// one more request, so not when the person has switched the network off.
    pub fn close(&self, goodbye: bool) {
        self.closed.store(true, Ordering::SeqCst);
        for task in held(&self.running).drain(..) {
            task.abort();
        }
        let in_session = matches!(&*held(&self.kind), Kind::Greeted { session: Some(_), .. });
        if goodbye && in_session {
            let request = self.addressed(self.client.delete(&self.url)).timeout(Duration::from_secs(3));
            tauri::async_runtime::spawn(async move {
                let _ = request.send().await;
            });
        }
    }

    /// Run a conversation with the server, and wait for it. Closing ends the wait.
    fn wait<T, F, W>(self: &Arc<Self>, work: W) -> Result<T, String>
    where
        T: Send + 'static,
        F: std::future::Future<Output = Result<T, Failed>> + Send + 'static,
        W: FnOnce(Arc<Self>) -> F,
    {
        let (tx, rx) = channel();
        let work = work(self.clone());
        {
            let mut running = held(&self.running);
            // Asked with the list held: `close` marks first and empties it second.
            if self.is_closed() {
                return Err(STOPPED.into());
            }
            running.retain(|task| !task.inner().is_finished());
            running.push(tauri::async_runtime::spawn(async move {
                let _ = tx.send(work.await);
            }));
        }
        rx.recv().map_err(|_| STOPPED.to_string())?.map_err(Failed::text)
    }

    /// Find out which kind of server this is, and greet it if it wants that.
    async fn meet(&self) -> Result<Option<String>, Failed> {
        *held(&self.kind) = Kind::Current;
        let versions = match self.send("server/discover", json!({}), CONNECT).await {
            Ok(found) => {
                let versions = named(&found["supportedVersions"]);
                if versions.iter().any(|version| version == CURRENT) {
                    let info = &found["_meta"]["io.modelcontextprotocol/serverInfo"]["name"];
                    return Ok(info.as_str().map(str::to_string));
                }
                versions
            }
            Err(Failed::Rpc { code: -32022, data, .. }) => named(&data["supported"]),
            // An older server refuses the question in whatever way it likes.
            Err(Failed::Rpc { code, message, data }) if (-32021..=-32020).contains(&code) => return Err(Failed::Rpc { code, message, data }),
            Err(failed @ Failed::Status(401 | 403 | 300..=399, _)) => return Err(failed),
            Err(Failed::Other(why)) if why.starts_with(UNREACHED) => return Err(Failed::Other(why)),
            Err(_) => Vec::new(),
        };
        if !versions.is_empty() && !versions.iter().any(|version| GREETED.contains(&version.as_str())) {
            return Err(Failed::Other(format!("The server speaks MCP {}, which Lowerbeam does not know yet.", versions.join(", "))));
        }
        self.greet().await
    }

    async fn greet(&self) -> Result<Option<String>, Failed> {
        *held(&self.kind) = Kind::Unasked;
        let init = self
            .send(
                "initialize",
                json!({ "protocolVersion": GREETED[0], "capabilities": {}, "clientInfo": { "name": "Lowerbeam", "version": env!("CARGO_PKG_VERSION") } }),
                LONGEST,
            )
            .await?;
        let version = init["protocolVersion"].as_str().unwrap_or("2025-03-26").to_string();
        if !GREETED.contains(&version.as_str()) {
            return Err(Failed::Other(format!("The server speaks MCP {version}, which Lowerbeam does not know yet.")));
        }
        if let Kind::Greeted { version: agreed, .. } = &mut *held(&self.kind) {
            *agreed = version;
        }
        self.tell(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await?;
        Ok(init["serverInfo"]["name"].as_str().map(str::to_string))
    }

    async fn list(&self) -> Result<(Vec<Value>, Vec<String>), Failed> {
        let mut found = Vec::new();
        let mut cursor = Value::Null;
        for _ in 0..crate::mcp::MAX_PAGES {
            let params = if cursor.is_null() { json!({}) } else { json!({ "cursor": cursor }) };
            let page = self.ask("tools/list", params).await?;
            found.extend(page["tools"].as_array().cloned().unwrap_or_default());
            let next = page["nextCursor"].clone();
            if !next.is_string() || next == cursor {
                break;
            }
            cursor = next;
        }
        let mut notes = Vec::new();
        if *held(&self.kind) == Kind::Current {
            let mut repeated = HashMap::new();
            found.retain(|tool| {
                let name = tool["name"].as_str().unwrap_or_default().to_string();
                match headers_wanted(&tool["inputSchema"]) {
                    Ok(wanted) => repeated.insert(name, wanted).is_none(),
                    Err(why) => {
                        notes.push(format!("{name} is left out: {why}"));
                        false
                    }
                }
            });
            *held(&self.repeated) = repeated;
        }
        Ok((found, notes))
    }

    /// One request. A session the server has ended is replaced, once.
    async fn ask(&self, method: &str, params: Value) -> Result<Value, Failed> {
        let before = held(&self.kind).clone();
        match self.send(method, params.clone(), LONGEST).await {
            Err(Failed::Status(404, _)) if matches!(before, Kind::Greeted { session: Some(_), .. }) => {
                // Another call may have got there first.
                if *held(&self.kind) == before {
                    self.greet().await?;
                }
                self.send(method, params, LONGEST).await
            }
            other => other,
        }
    }

    fn is_greeted(&self) -> bool {
        matches!(&*held(&self.kind), Kind::Greeted { .. })
    }

    fn addressed(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let mut protocol = HeaderMap::new();
        match &*held(&self.kind) {
            Kind::Unasked => {}
            Kind::Current => drop(protocol.insert("mcp-protocol-version", HeaderValue::from_static(CURRENT))),
            Kind::Greeted { version, session } => {
                if let Ok(version) = HeaderValue::from_str(version) {
                    protocol.insert("mcp-protocol-version", version);
                }
                if let Some(Ok(session)) = session.as_deref().map(HeaderValue::from_str) {
                    protocol.insert("mcp-session-id", session);
                }
            }
        }
        // The protocol's own go last, so they win over a header of the same name.
        request.headers(self.headers.clone()).headers(protocol)
    }

    fn post(&self, message: &Value) -> reqwest::RequestBuilder {
        self.addressed(self.client.post(&self.url))
            .header("accept", "application/json, text/event-stream")
            .json(message)
    }

    /// Something that has no answer.
    async fn tell(&self, message: Value) -> Result<(), Failed> {
        let response = self.post(&message).send().await.map_err(unreached)?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(refused(response).await)
    }

    async fn send(&self, method: &str, mut params: Value, within: Duration) -> Result<Value, Failed> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let current = *held(&self.kind) == Kind::Current;
        let mut headers = HeaderMap::new();
        if current {
            params["_meta"] = json!({
                "io.modelcontextprotocol/protocolVersion": CURRENT,
                "io.modelcontextprotocol/clientInfo": { "name": "Lowerbeam", "version": env!("CARGO_PKG_VERSION") },
                "io.modelcontextprotocol/clientCapabilities": {}
            });
            headers.insert("mcp-method", header_value(method));
            if method == "tools/call" {
                let name = params["name"].as_str().unwrap_or_default();
                headers.insert("mcp-name", header_value(name));
                for (header, path) in held(&self.repeated).get(name).into_iter().flatten() {
                    let value = path.iter().fold(&params["arguments"], |value, key| &value[key.as_str()]);
                    let text = match value {
                        Value::Null => continue,
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    };
                    if let Ok(header) = HeaderName::from_bytes(format!("mcp-param-{header}").as_bytes()) {
                        headers.insert(header, header_value(&text));
                    }
                }
            }
        }
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let until = Instant::now() + within;
        let response = self.post(&message).headers(headers).timeout(within).send().await.map_err(unreached)?;
        if !response.status().is_success() {
            return Err(refused(response).await);
        }
        if method == "initialize" {
            let session = response.headers().get("mcp-session-id").and_then(|id| id.to_str().ok()).map(str::to_string);
            *held(&self.kind) = Kind::Greeted { version: GREETED[0].into(), session };
        }
        let result = if is_events(&response) {
            self.from_events(response, id, until).await
        } else {
            answer_in(&serde_json::from_slice(&body(response, MAX_REPLY).await?).unwrap_or(Value::Null), None)
                .unwrap_or_else(|| Err(Failed::Other("The server answered with something that is not MCP.".into())))
        };
        if matches!(result, Err(Failed::Other(_))) && method == "tools/call" && self.is_greeted() {
            // To an older server a dropped connection is not a cancellation.
            let _ = self.tell(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id } })).await;
        }
        result
    }

    /// Read a stream until it has the answer to `id`. An older server may close
    /// it early and have the rest asked for.
    async fn from_events(&self, mut response: reqwest::Response, id: u64, until: Instant) -> Result<Value, Failed> {
        let mut last_event: Option<String> = None;
        let mut pause = Duration::from_millis(500);
        let mut read = 0;
        loop {
            let mut events = Events::default();
            let broke = loop {
                let chunk = match response.chunk().await {
                    Ok(Some(chunk)) => chunk,
                    Ok(None) => break None,
                    Err(e) => break Some(unreached(e)),
                };
                read += chunk.len();
                if read > MAX_REPLY {
                    return Err(Failed::Other("The server's answer is too long.".into()));
                }
                for event in events.feed(&chunk) {
                    if let Some(retry) = event.retry {
                        pause = Duration::from_millis(retry.min(5000));
                    }
                    last_event = event.id.or(last_event);
                    let Ok(message) = serde_json::from_str::<Value>(&event.data) else { continue };
                    if let Some(answer) = answer_in(&message, Some(id)) {
                        return answer;
                    }
                    self.reply_to(&message).await;
                }
            };
            let lost = broke.unwrap_or_else(|| Failed::Other("The server ended the connection before it answered.".into()));
            let Some(event) = last_event.as_deref().filter(|_| self.is_greeted()) else { return Err(lost) };
            if Instant::now() + pause >= until {
                return Err(lost);
            }
            let Ok(event) = HeaderValue::from_str(event) else { return Err(lost) };
            let rest = until - Instant::now();
            let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(pause)).await;
            response = self
                .addressed(self.client.get(&self.url))
                .header("accept", "text/event-stream")
                .header("last-event-id", event)
                .timeout(rest)
                .send()
                .await
                .map_err(unreached)?;
            if !response.status().is_success() || !is_events(&response) {
                return Err(lost);
            }
        }
    }

    /// A question from an older server. Only "are you there" has an answer.
    async fn reply_to(&self, message: &Value) {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else { return };
        if !self.is_greeted() {
            return;
        }
        let reply = if method == "ping" {
            json!({ "jsonrpc": "2.0", "id": id, "result": {} })
        } else {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Lowerbeam does not offer this." } })
        };
        let _ = self.tell(reply).await;
    }
}

const UNREACHED: &str = "The server could not be reached";

fn unreached(error: reqwest::Error) -> Failed {
    if error.is_timeout() && !error.is_connect() {
        return Failed::Other("The server took too long to answer.".into());
    }
    if error.is_connect() || error.is_builder() {
        // The innermost cause says it best, and none of them names a header.
        let mut cause: &dyn std::error::Error = &error;
        while let Some(next) = cause.source() {
            cause = next;
        }
        return Failed::Other(format!("{UNREACHED}: {cause}"));
    }
    Failed::Other("The connection to the server was lost.".into())
}

async fn refused(response: reqwest::Response) -> Failed {
    let status = response.status().as_u16();
    let moved = response.headers().get(LOCATION).and_then(|to| to.to_str().ok()).unwrap_or_default().to_string();
    let said = body(response, 64 * 1024).await.unwrap_or_default();
    match serde_json::from_slice::<Value>(&said).ok().as_ref().and_then(rpc_error) {
        // A session that has ended is told by its status, whatever is in the body.
        Some(error) if !matches!(status, 401 | 403 | 404) => error,
        _ => Failed::Status(status, moved),
    }
}

async fn body(mut response: reqwest::Response, limit: usize) -> Result<Vec<u8>, Failed> {
    let mut all = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(unreached)? {
        all.extend_from_slice(&chunk);
        if all.len() > limit {
            return Err(Failed::Other("The server's answer is too long.".into()));
        }
    }
    Ok(all)
}

fn is_events(response: &reqwest::Response) -> bool {
    let kind = response.headers().get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    kind.to_ascii_lowercase().starts_with("text/event-stream")
}

fn rpc_error(message: &Value) -> Option<Failed> {
    let error = message.get("error").filter(|error| error.is_object())?;
    Some(Failed::Rpc {
        code: error["code"].as_i64().unwrap_or(0),
        message: error["message"].as_str().unwrap_or_default().to_string(),
        data: error["data"].clone(),
    })
}

/// The answer in a message, or in a list of them. In a stream it has to carry the id that was asked with.
fn answer_in(message: &Value, id: Option<u64>) -> Option<Result<Value, Failed>> {
    if let Some(list) = message.as_array() {
        return list.iter().find_map(|message| answer_in(message, id));
    }
    if id.is_some_and(|id| message["id"] != id && message["id"].as_str() != Some(&id.to_string())) {
        return None;
    }
    rpc_error(message).map(Err).or_else(|| message.get("result").cloned().map(Ok))
}

fn named(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}

/// A value as a header holds it: as it is, or in base64 with a mark around it.
fn header_value(text: &str) -> HeaderValue {
    let plain = text.bytes().all(|b| (0x20..0x7f).contains(&b)) && text.trim() == text && !(text.starts_with("=?base64?") && text.ends_with("?="));
    let encoded = if plain {
        text.to_string()
    } else {
        format!("=?base64?{}?=", base64::engine::general_purpose::STANDARD.encode(text))
    };
    HeaderValue::from_str(&encoded).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// The arguments a tool wants repeated as headers. A tool that asks for it in a way the rules forbid is not offered.
fn headers_wanted(schema: &Value) -> Result<Vec<(String, Vec<String>)>, String> {
    fn marks(value: &Value) -> usize {
        match value {
            Value::Object(map) => map.iter().map(|(key, value)| usize::from(key == MARK && !value.is_object()) + marks(value)).sum(),
            Value::Array(list) => list.iter().map(marks).sum(),
            _ => 0,
        }
    }
    fn walk(schema: &Value, path: &[String], found: &mut Vec<(String, Vec<String>)>) -> Result<(), String> {
        for (key, property) in schema["properties"].as_object().into_iter().flatten() {
            let path = [path, &[key.clone()]].concat();
            if let Some(mark) = property.get(MARK) {
                let name = mark.as_str().filter(|name| HeaderName::from_bytes(name.as_bytes()).is_ok());
                let name = name.ok_or_else(|| format!("{key} asks for a header with a name that is not allowed"))?;
                if !matches!(property["type"].as_str(), Some("string" | "integer" | "boolean")) {
                    return Err(format!("{key} asks for a header but is not text, a whole number or yes/no"));
                }
                if found.iter().any(|(other, _)| other.eq_ignore_ascii_case(name)) {
                    return Err(format!("two arguments ask for the same header, {name}"));
                }
                found.push((name.to_string(), path.clone()));
            }
            walk(property, &path, found)?;
        }
        Ok(())
    }
    const MARK: &str = "x-mcp-header";
    let mut found = Vec::new();
    walk(schema, &[], &mut found)?;
    if marks(schema) != found.len() {
        return Err("it asks for a header in a place that is not allowed".into());
    }
    Ok(found)
}

#[derive(Default)]
struct Event {
    data: String,
    id: Option<String>,
    retry: Option<u64>,
}

/// Server-sent events, as they come in.
#[derive(Default)]
struct Events {
    line: Vec<u8>,
    after_cr: bool,
    event: Event,
    has_data: bool,
}

impl Events {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Event> {
        let mut done = Vec::new();
        for &byte in bytes {
            let after_cr = std::mem::replace(&mut self.after_cr, byte == b'\r');
            match byte {
                b'\n' if after_cr => {}
                b'\n' | b'\r' => {
                    let line = String::from_utf8_lossy(&std::mem::take(&mut self.line)).into_owned();
                    done.extend(self.take(line.trim_start_matches('\u{feff}')));
                }
                _ => self.line.push(byte),
            }
        }
        done
    }

    fn take(&mut self, line: &str) -> Option<Event> {
        if line.is_empty() {
            self.has_data = false;
            return Some(std::mem::take(&mut self.event));
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => {
                if std::mem::replace(&mut self.has_data, true) {
                    self.event.data.push('\n');
                }
                self.event.data.push_str(value);
            }
            "id" => self.event.id = Some(value.to_string()),
            "retry" => self.event.retry = value.parse().ok(),
            _ => {}
        }
        None
    }
}

#[cfg(test)]
#[path = "mcp_http_tests.rs"]
mod tests;
