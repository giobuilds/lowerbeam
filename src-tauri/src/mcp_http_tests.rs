use super::*;
use crate::mcp::{McpRegistry, McpServer, McpServerConfig};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

struct Asked {
    verb: String,
    path: String,
    headers: HashMap<String, String>,
    body: Value,
}

impl Asked {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }
    fn method(&self) -> &str {
        self.body["method"].as_str().unwrap_or_default()
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Asked> {
    let mut raw = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let text = String::from_utf8_lossy(&raw).into_owned();
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let mut lines = head.lines();
            let mut first = lines.next()?.split(' ');
            let (verb, path) = (first.next()?.to_string(), first.next()?.to_string());
            let headers: HashMap<String, String> = lines.filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.to_ascii_lowercase(), v.to_string())).collect();
            let length = headers.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0);
            if body.len() >= length {
                return Some(Asked { verb, path, headers, body: serde_json::from_str(body).unwrap_or(Value::Null) });
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return None,
            Ok(n) => raw.extend_from_slice(&buffer[..n]),
        }
    }
}

/// A server on this machine that answers with whole HTTP replies, and what it was asked.
fn serve(answer: impl Fn(&Asked) -> String + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<Asked>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let log = Arc::new(Mutex::new(Vec::new()));
    let (seen, answer) = (log.clone(), Arc::new(answer));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (seen, answer) = (seen.clone(), answer.clone());
            std::thread::spawn(move || {
                let mut stream = stream;
                let Some(asked) = read_request(&mut stream) else { return };
                let reply = answer(&asked);
                seen.lock().unwrap().push(asked);
                let _ = stream.write_all(reply.as_bytes());
            });
        }
    });
    (url, log)
}

fn http(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\nconnection: close\r\n{headers}content-length: {}\r\n\r\n{body}", body.len())
}
fn result(asked: &Asked, result: Value) -> String {
    http("200 OK", "content-type: application/json\r\n", &json!({ "jsonrpc": "2.0", "id": asked.body["id"], "result": result }).to_string())
}
fn events(body: String) -> String {
    http("200 OK", "content-type: text/event-stream; charset=utf-8\r\n", &body)
}
fn text(said: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": said }] })
}
fn config(url: &str, headers: &[(&str, &str)]) -> McpServerConfig {
    McpServerConfig {
        id: "web".into(),
        name: "Web".into(),
        command: url.into(),
        args: vec![],
        env: Some(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()),
        enabled: true,
        ..Default::default()
    }
}
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "{what} did not happen");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// An older server: it refuses what it does not know, hands out a session and insists on it.
fn older(sessions: Arc<AtomicU64>) -> impl Fn(&Asked) -> String {
    move |asked| {
        if asked.method() == "initialize" {
            let session = sessions.fetch_add(1, Ordering::SeqCst) + 1;
            let body = json!({ "jsonrpc": "2.0", "id": asked.body["id"], "result": { "protocolVersion": "2025-06-18", "serverInfo": { "name": "older" } } });
            return http("200 OK", &format!("content-type: application/json\r\nMcp-Session-Id: s{session}\r\n"), &body.to_string());
        }
        if asked.header("mcp-session-id").is_empty() {
            return http("400 Bad Request", "", "Bad Request: No valid session ID provided");
        }
        if asked.header("mcp-session-id") != format!("s{}", sessions.load(Ordering::SeqCst)) {
            return http("404 Not Found", "", "{\"jsonrpc\":\"2.0\",\"error\":{\"code\":-32001,\"message\":\"Session not found\"},\"id\":null}");
        }
        match (asked.verb.as_str(), asked.method()) {
            ("DELETE", _) => http("200 OK", "", ""),
            (_, "tools/list") if asked.body["params"]["cursor"].is_null() => result(asked, json!({ "tools": [{ "name": "one" }], "nextCursor": "more" })),
            (_, "tools/list") => result(asked, json!({ "tools": [{ "name": "two" }] })),
            (_, "tools/call") => events(format!(
                ": hello\r\n\r\nevent: message\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{{}}}}\r\n\r\ndata: {{\"jsonrpc\":\"2.0\",\"id\":{},\r\ndata: \"result\":{}}}\r\n\r\n",
                asked.body["id"],
                text("from a stream")
            )),
            _ => http("202 Accepted", "", ""),
        }
    }
}

#[test]
fn an_older_server_gets_its_greeting_session_and_goodbye() {
    let sessions = Arc::new(AtomicU64::new(0));
    let (url, log) = serve(older(sessions.clone()));
    let server = Arc::new(McpServer::new(config(&url, &[("Authorization", "Bearer secret")])));
    server.start(false).unwrap();
    let state = server.state();
    assert_eq!((state.status.as_str(), state.server_name.as_deref()), ("ready", Some("older")));
    assert_eq!(state.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["web__one", "web__two"], "both pages");
    assert_eq!(server.call("web__one", &json!({})).content, "from a stream");

    // The server forgets the session: a new one is asked for and the call goes through.
    sessions.fetch_add(1, Ordering::SeqCst);
    let again = server.call("web__one", &json!({}));
    assert!(again.ok, "{}", again.content);

    server.stop();
    wait_until("the goodbye", || log.lock().unwrap().iter().any(|asked| asked.verb == "DELETE"));
    let log = log.lock().unwrap();
    assert!(log.iter().all(|asked| asked.header("authorization") == "Bearer secret"));
    let greeted = log.iter().position(|asked| asked.method() == "initialize").unwrap();
    for asked in &log[greeted + 1..] {
        if asked.method() == "initialize" {
            assert_eq!(asked.header("mcp-session-id"), "", "a new session is asked for without the old one");
            continue;
        }
        assert_eq!(asked.header("mcp-protocol-version"), "2025-06-18", "the version agreed on");
        assert!(asked.header("mcp-session-id").starts_with('s'));
        assert!(asked.verb != "POST" || asked.header("accept") == "application/json, text/event-stream", "{}", asked.header("accept"));
    }
}

#[test]
fn a_current_server_gets_no_greeting_and_is_told_who_asks_each_time() {
    let (url, log) = serve(|asked| match asked.method() {
        "server/discover" => result(asked, json!({ "supportedVersions": ["2026-07-28"], "_meta": { "io.modelcontextprotocol/serverInfo": { "name": "current" } } })),
        "tools/list" => result(asked, json!({ "tools": [
            { "name": "search ü", "inputSchema": { "type": "object", "properties": {
                "region": { "type": "string", "x-mcp-header": "Region" },
                "deep": { "type": "object", "properties": { "limit": { "type": "integer", "x-mcp-header": "Limit" } } },
                "unset": { "type": "string", "x-mcp-header": "Unset" } } } },
            { "name": "bad", "inputSchema": { "properties": { "list": { "type": "array", "items": { "type": "string", "x-mcp-header": "Item" } } } } },
        ] })),
        "tools/call" if asked.body["params"]["arguments"]["region"] == "ask" => result(asked, json!({ "resultType": "input_required" })),
        "tools/call" => result(asked, text("done")),
        _ => http("404 Not Found", "", "{\"error\":{\"code\":-32601,\"message\":\"no\"}}"),
    });
    let server = Arc::new(McpServer::new(config(&url, &[])));
    server.start(false).unwrap();
    let state = server.state();
    assert_eq!(state.server_name.as_deref(), Some("current"));
    assert_eq!(state.tools.len(), 1);
    assert!(state.log[0].starts_with("bad is left out"), "{:?}", state.log);
    let args = json!({ "region": " norð ", "deep": { "limit": 5 } });
    assert_eq!(server.call("web__search ü", &args).content, "done");
    assert!(!server.call("web__search ü", &json!({ "region": "ask" })).ok, "it cannot be given more input");
    server.stop();

    let log = log.lock().unwrap();
    assert!(!log.iter().any(|asked| asked.method() == "initialize" || asked.verb != "POST"));
    for asked in log.iter() {
        assert_eq!(asked.header("mcp-protocol-version"), "2026-07-28");
        assert_eq!(asked.header("mcp-method"), asked.method());
        assert_eq!(asked.body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"], "2026-07-28");
    }
    let call = log.iter().find(|asked| asked.method() == "tools/call").unwrap();
    assert_eq!(call.header("mcp-name"), "=?base64?c2VhcmNoIMO8?=");
    assert_eq!(call.header("mcp-param-region"), "=?base64?IG5vcsOwIA==?=");
    assert_eq!(call.header("mcp-param-limit"), "5");
    assert!(!call.headers.contains_key("mcp-param-unset"));
}

#[test]
fn a_stream_cut_short_is_taken_up_again_and_a_ping_is_answered() {
    let first = Arc::new(Mutex::new(Value::Null));
    let (url, log) = serve(move |asked| match (asked.verb.as_str(), asked.method()) {
        (_, "initialize") => result(asked, json!({ "protocolVersion": "2025-11-25" })),
        (_, "tools/list") => result(asked, json!({ "tools": [{ "name": "slow" }] })),
        (_, "tools/call") => {
            *first.lock().unwrap() = asked.body["id"].clone();
            events("id: e1\nretry: 20\ndata: {\"jsonrpc\":\"2.0\",\"id\":\"p\",\"method\":\"ping\"}\n\n".into())
        }
        ("GET", _) if asked.header("last-event-id") == "e1" => events(format!("data: {}\n\n", json!({ "jsonrpc": "2.0", "id": *first.lock().unwrap(), "result": text("the rest") }))),
        (_, "server/discover") => http("400 Bad Request", "", ""),
        _ => http("202 Accepted", "", ""),
    });
    let server = Arc::new(McpServer::new(config(&url, &[])));
    server.start(false).unwrap();
    assert_eq!(server.call("web__slow", &json!({})).content, "the rest");
    assert!(log.lock().unwrap().iter().any(|asked| asked.body == json!({ "jsonrpc": "2.0", "id": "p", "result": {} })));
}

#[test]
fn a_refusal_says_what_to_do_and_a_key_goes_nowhere_else() {
    let (elsewhere, reached) = serve(|_| http("200 OK", "", "{}"));
    let moved = elsewhere.clone();
    for (answer, says) in [
        (http("401 Unauthorized", "", "{}"), "Authorization=Bearer"),
        (http("404 Not Found", "", "<html>"), "Check the address"),
        (http("503 Service Unavailable", "", ""), "HTTP 503"),
        (http("307 Temporary Redirect", &format!("location: {moved}\r\n"), ""), "has moved to"),
        (http("200 OK", "content-type: text/html\r\n", "<html>"), "not MCP"),
        (http("400 Bad Request", "", "{\"error\":{\"code\":-32022,\"message\":\"no\",\"data\":{\"supported\":[\"2031-01-01\"]}}}"), "2031-01-01"),
    ] {
        let (url, _) = serve(move |_| answer.clone());
        let server = Arc::new(McpServer::new(config(&url, &[("X-Api-Key", "secret")])));
        let why = server.start(false).unwrap_err();
        assert!(why.contains(says), "{why}");
        assert_eq!((server.state().status, server.state().error), ("failed".to_string(), Some(why)));
    }
    assert!(reached.lock().unwrap().is_empty(), "the redirect was followed to another address");

    let closed = Arc::new(McpServer::new(config("http://127.0.0.1:1/mcp", &[])));
    assert!(closed.start(false).unwrap_err().contains("could not be reached"));
    assert!(Arc::new(McpServer::new(config(&elsewhere, &[("Not a header", "x")]))).start(false).is_err());
}

#[test]
fn a_redirect_on_the_same_server_is_followed() {
    let (url, _) = serve(|asked| match (asked.path.as_str(), asked.method()) {
        ("/mcp", _) => http("307 Temporary Redirect", "location: /mcp/\r\n", ""),
        (_, "server/discover") => result(asked, json!({ "supportedVersions": ["2026-07-28"] })),
        _ => result(asked, json!({ "tools": [{ "name": "one" }] })),
    });
    let server = Arc::new(McpServer::new(config(&url, &[("Authorization", "Bearer secret")])));
    server.start(false).unwrap();
    assert_eq!(server.state().tools.len(), 1);
}

/// Switching Offline on left a connected server connected, and its tools callable.
#[test]
fn going_offline_drops_the_server_and_its_call_and_coming_back_brings_it_back() {
    let sessions = Arc::new(AtomicU64::new(0));
    let answer = older(sessions);
    let (url, log) = serve(move |asked| {
        if asked.method() == "tools/call" {
            std::thread::sleep(Duration::from_secs(4));
        }
        answer(asked)
    });
    let registry = Arc::new(McpRegistry::new(|_| {}));
    registry.apply_wait(vec![config(&url, &[])], false);
    assert_eq!(registry.tools(crate::mcp::McpPlace::Chat).len(), 2);

    let (tx, rx) = channel();
    let caller = registry.clone();
    std::thread::spawn(move || tx.send(caller.call(crate::mcp::McpPlace::Chat, "web__one", &json!({}))));
    std::thread::sleep(Duration::from_millis(200));
    registry.set_offline(true);
    let dropped = rx.recv_timeout(Duration::from_secs(2)).expect("the call was still waited for");
    assert!(!dropped.ok);
    assert_eq!((registry.tools(crate::mcp::McpPlace::Chat).len(), registry.states()[0].status.as_str()), (0, "failed"));
    let asked = log.lock().unwrap().len();
    assert!(!registry.call(crate::mcp::McpPlace::Chat, "web__one", &json!({})).ok);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(log.lock().unwrap().len(), asked, "something was sent while offline");

    registry.set_offline(false);
    wait_until("coming back", || registry.tools(crate::mcp::McpPlace::Chat).len() == 2);
    registry.shutdown();
}

#[test]
fn stopping_a_server_that_is_still_connecting_leaves_it_stopped() {
    let (url, _) = serve(|_| {
        std::thread::sleep(Duration::from_secs(4));
        String::new()
    });
    let server = Arc::new(McpServer::new(config(&url, &[])));
    let starting = server.clone();
    let start = std::thread::spawn(move || starting.start(false));
    wait_until("starting", || server.state().status == "starting");
    std::thread::sleep(Duration::from_millis(100));
    let before = Instant::now();
    server.stop();
    assert!(start.join().unwrap().is_err());
    assert!(before.elapsed() < Duration::from_secs(2));
    assert_eq!((server.state().status.as_str(), server.state().error), ("stopped", None));
}

#[test]
fn events_are_read_whatever_way_they_are_cut_up() {
    for end in ["\n", "\r\n", "\r"] {
        let stream = [": note", "id: 7", "data: {\"a\":", "data: \"ü\"}", "", "data", "", "data:x", "", ""].join(end);
        for size in 1..6 {
            let mut events = Events::default();
            let got: Vec<Event> = stream.as_bytes().chunks(size).flat_map(|part| events.feed(part)).collect();
            assert_eq!(got.iter().map(|e| e.data.as_str()).collect::<Vec<_>>(), ["{\"a\":\n\"ü\"}", "", "x"], "{end:?} {size}");
            assert_eq!(got[0].id.as_deref(), Some("7"));
        }
    }
}
