//! A long chat's place in the server, kept when you leave it and put back
//! when you return.
//!
//! Re-reading a long conversation is the slow part on a small GPU: 8,000
//! tokens of prompt take the 9B seventeen seconds on an RX 6600, and a
//! conversation loses its place as soon as another one uses its slot. So
//! each chat goes back to the slot it last used, and when you leave a long
//! one its slot is saved to disk with llama-server's own slot save; when you
//! come back and its slot has gone to another chat, it is restored into a
//! free one first.
//!
//! A hybrid model (recurrent layers beside attention) can only reuse a cache
//! by rolling back to checkpoints kept in memory, which a saved file does not
//! carry. Rather than guess, the first reply after a restore says how much it
//! reused; if it reused little, saving stops for that model under that build
//! and its files are deleted.
//!
//! Files are named by conversation, bounded in total size (oldest dropped
//! first), removed with their conversation, and swept on start.

use crate::types::ServerStatus;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// A conversation is saved when leaving it only past this many tokens: below it, re-reading is quick.
pub const SAVE_FROM_TOKENS: u32 = 2048;
/// All saved slots together; the least recently used go first.
pub const SLOT_BUDGET_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    conversation_id: String,
    /// Which model, under which build, at what window: a saved slot is only valid for exactly these.
    model: String,
    build: String,
    context_per_slot: i64,
    tokens: u32,
    bytes: u64,
    saved_at: u64,
    used_at: u64,
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    #[serde(default)]
    entries: BTreeMap<String, Entry>,
    /// Model and build pairs where a restore was measured not to help.
    #[serde(default)]
    ineffective: Vec<String>,
}

/// The running one-model server a slot belongs to.
#[derive(Clone, Debug)]
pub struct SlotServer {
    url: String,
    api_key: Option<String>,
    model: String,
    build: String,
    context_per_slot: i64,
    key: String,
}

impl SlotServer {
    /// None unless one model is loaded and ready: a router or a server still
    /// loading has no slots this can manage.
    pub fn of(status: &ServerStatus, build: &str) -> Option<Self> {
        if status.phase != "ready" || status.router.is_some() {
            return None;
        }
        let port = status.port?;
        let config = status.config.as_ref()?;
        let context_per_slot = status.context_per_slot.filter(|n| *n > 0)?;
        Some(Self {
            url: format!("http://127.0.0.1:{port}"),
            api_key: status.api_key.clone(),
            model: config.model_path.clone(),
            build: build.to_string(),
            context_per_slot,
            key: format!("{}:{port}", status.pid.unwrap_or(0)),
        })
    }
}

#[derive(Default)]
struct State {
    index: Option<Index>,
    /// Which conversation each slot of the running server last served, and the reverse.
    holder: HashMap<u32, String>,
    slot_of: HashMap<String, u32>,
    /// Conversations restored since their last reply, with how many tokens came back.
    pending: HashMap<String, u64>,
    server_key: String,
}

pub struct SlotCache {
    dir: PathBuf,
    budget: u64,
    state: Mutex<State>,
}

#[derive(Deserialize)]
struct SlotInfo {
    id: u32,
    #[serde(default)]
    is_processing: bool,
}

impl SlotCache {
    pub fn open(dir: PathBuf) -> Self {
        Self::with_budget(dir, SLOT_BUDGET_BYTES)
    }

    pub fn with_budget(dir: PathBuf, budget: u64) -> Self {
        let _ = crate::atomic::ensure_private_dir(&dir);
        Self { dir, budget, state: Mutex::new(State::default()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The slot a conversation's next request should use, restoring its
    /// saved state into it first when that is what it needs. None when there
    /// is no one-model server, or every slot is busy: the server then picks.
    pub fn prepare(&self, conversation_id: &str, server: Option<SlotServer>) -> Option<Value> {
        let server = server?;
        let file = file_name(conversation_id)?;
        let mut state = self.lock();
        forget_old_server(&mut state, &server);
        let slots = list_slots(&server)?;
        let idle = |id: u32| slots.iter().any(|s| s.id == id && !s.is_processing);
        if let Some(own) = state.slot_of.get(conversation_id).copied() {
            if state.holder.get(&own).map(String::as_str) == Some(conversation_id) && idle(own) {
                return Some(json!({ "slot": own, "restored": null }));
            }
        }
        let free: Vec<u32> = slots.iter().filter(|s| !s.is_processing).map(|s| s.id).collect();
        let slot = free.iter().copied().find(|id| !state.holder.contains_key(id)).or_else(|| free.first().copied())?;
        claim(&mut state, slot, conversation_id);

        let Some(entry) = self.index(&mut state).entries.get(conversation_id).cloned() else {
            return Some(json!({ "slot": slot, "restored": null }));
        };
        // An edited conversation is restored all the same: the server compares
        // tokens and reuses only what still matches. Another model, build or
        // window is a different cache.
        if entry.model != server.model || entry.build != server.build || entry.context_per_slot != server.context_per_slot {
            self.drop_locked(&mut state, conversation_id);
            return Some(json!({ "slot": slot, "restored": null }));
        }
        match post(&server, &format!("/slots/{slot}?action=restore"), &json!({ "filename": file })) {
            Ok(reply) => {
                let restored = reply.get("n_restored").and_then(Value::as_u64).unwrap_or(0);
                if let Some(entry) = self.index(&mut state).entries.get_mut(conversation_id) {
                    entry.used_at = crate::conversations::now_ms();
                }
                self.save(&mut state);
                if restored > 0 {
                    state.pending.insert(conversation_id.to_string(), restored);
                }
                Some(json!({ "slot": slot, "restored": restored }))
            }
            Err(_) => {
                self.drop_locked(&mut state, conversation_id);
                Some(json!({ "slot": slot, "restored": null }))
            }
        }
    }

    /// The reply after a restore, as the server counted it. A restore that
    /// reused under half of what it put back did not help this model under
    /// this build: saving stops for them, and their files go.
    pub fn report(&self, conversation_id: &str, cache_tokens: u64, server: Option<SlotServer>) {
        let mut state = self.lock();
        let Some(restored) = state.pending.remove(conversation_id) else { return };
        let Some(server) = server else { return };
        if cache_tokens * 2 >= restored {
            return;
        }
        let key = model_key(&server.model, &server.build);
        let index = self.index(&mut state);
        if !index.ineffective.contains(&key) {
            index.ineffective.push(key.clone());
        }
        let gone: Vec<String> = index.entries.values().filter(|e| model_key(&e.model, &e.build) == key).map(|e| e.conversation_id.clone()).collect();
        for id in gone {
            self.remove_file(&id);
            index.entries.remove(&id);
        }
        self.save(&mut state);
    }

    /// Leaving a conversation: save its slot, if it is long enough and its slot still holds it.
    pub fn leave(&self, conversation_id: &str, tokens: u32, server: Option<SlotServer>) -> bool {
        let Some(server) = server else { return false };
        let Some(file) = file_name(conversation_id) else { return false };
        if tokens < SAVE_FROM_TOKENS {
            return false;
        }
        let mut state = self.lock();
        forget_old_server(&mut state, &server);
        let Some(slot) = state.slot_of.get(conversation_id).copied() else { return false };
        if state.holder.get(&slot).map(String::as_str) != Some(conversation_id) {
            return false;
        }
        if self.index(&mut state).ineffective.contains(&model_key(&server.model, &server.build)) {
            return false;
        }
        if !list_slots(&server).is_some_and(|slots| slots.iter().any(|s| s.id == slot && !s.is_processing)) {
            return false;
        }
        if post(&server, &format!("/slots/{slot}?action=save"), &json!({ "filename": file })).is_err() {
            return false;
        }
        let Ok(meta) = fs::metadata(self.dir.join(&file)) else { return false };
        let now = crate::conversations::now_ms();
        self.index(&mut state).entries.insert(
            conversation_id.to_string(),
            Entry {
                conversation_id: conversation_id.to_string(),
                model: server.model.clone(),
                build: server.build.clone(),
                context_per_slot: server.context_per_slot,
                tokens,
                bytes: meta.len(),
                saved_at: now,
                used_at: now,
            },
        );
        self.trim(&mut state);
        self.save(&mut state);
        true
    }

    /// A deleted conversation's saved slot goes with it.
    pub fn drop_conversation(&self, conversation_id: &str) {
        let mut state = self.lock();
        if let Some(slot) = state.slot_of.remove(conversation_id) {
            state.holder.remove(&slot);
        }
        self.drop_locked(&mut state, conversation_id);
    }

    /// On start: files no entry names, and entries for conversations that no
    /// longer exist or whose file is gone, removed.
    pub fn sweep(&self, exists: impl Fn(&str) -> bool) {
        let mut state = self.lock();
        let dir = self.dir.clone();
        let index = self.index(&mut state);
        let ids: Vec<String> = index.entries.keys().cloned().collect();
        for id in ids {
            let size = file_name(&id).and_then(|file| fs::metadata(dir.join(file)).ok()).map(|meta| meta.len());
            match size {
                Some(bytes) if exists(&id) => {
                    if let Some(entry) = index.entries.get_mut(&id) {
                        entry.bytes = bytes;
                    }
                }
                _ => {
                    self.remove_file(&id);
                    index.entries.remove(&id);
                }
            }
        }
        for name in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()) {
            let id = name.strip_suffix(".bin").unwrap_or(&name);
            if name != "index.json" && !index.entries.contains_key(id) {
                let _ = fs::remove_file(dir.join(&name));
            }
        }
        self.trim(&mut state);
        self.save(&mut state);
    }

    /// Bytes of saved slots, for the Data row.
    pub fn usage(&self) -> Value {
        let mut state = self.lock();
        let index = self.index(&mut state);
        json!({ "count": index.entries.len(), "bytes": index.entries.values().map(|e| e.bytes).sum::<u64>() })
    }

    /// Every saved slot gone, and what restores were measured to do kept.
    pub fn clear(&self) {
        let mut state = self.lock();
        let ids: Vec<String> = self.index(&mut state).entries.keys().cloned().collect();
        for id in &ids {
            self.remove_file(id);
        }
        self.index(&mut state).entries.clear();
        state.holder.clear();
        state.slot_of.clear();
        self.save(&mut state);
    }

    fn drop_locked(&self, state: &mut State, conversation_id: &str) {
        self.remove_file(conversation_id);
        if self.index(state).entries.remove(conversation_id).is_some() {
            self.save(state);
        }
    }

    fn remove_file(&self, conversation_id: &str) {
        if let Some(file) = file_name(conversation_id) {
            let _ = fs::remove_file(self.dir.join(file));
        }
    }

    fn trim(&self, state: &mut State) {
        let index = self.index(state);
        let mut entries: Vec<(String, u64, u64)> = index.entries.values().map(|e| (e.conversation_id.clone(), e.bytes, e.used_at)).collect();
        entries.sort_by(|a, b| b.2.cmp(&a.2));
        let mut total = 0u64;
        for (id, bytes, _) in entries {
            total += bytes;
            if total > self.budget {
                self.remove_file(&id);
                index.entries.remove(&id);
            }
        }
    }

    fn index<'a>(&self, state: &'a mut State) -> &'a mut Index {
        state.index.get_or_insert_with(|| {
            fs::read_to_string(self.dir.join("index.json"))
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        })
    }

    fn save(&self, state: &mut State) {
        let text = serde_json::to_string_pretty(self.index(state)).unwrap_or_default();
        let _ = crate::atomic::write_file_atomic(&self.dir.join("index.json"), &text);
    }
}

/// A new launch forgets which chat held which slot.
fn forget_old_server(state: &mut State, server: &SlotServer) {
    if state.server_key != server.key {
        state.server_key = server.key.clone();
        state.holder.clear();
        state.slot_of.clear();
        state.pending.clear();
    }
}

fn claim(state: &mut State, slot: u32, conversation_id: &str) {
    if let Some(previous) = state.slot_of.get(conversation_id).copied() {
        if state.holder.get(&previous).map(String::as_str) == Some(conversation_id) {
            state.holder.remove(&previous);
        }
    }
    state.holder.insert(slot, conversation_id.to_string());
    state.slot_of.insert(conversation_id.to_string(), slot);
}

fn client(timeout: Duration) -> Option<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder().timeout(timeout).build().ok()
}

fn list_slots(server: &SlotServer) -> Option<Vec<SlotInfo>> {
    let mut req = client(Duration::from_secs(3))?.get(format!("{}/slots", server.url));
    if let Some(key) = &server.api_key {
        req = req.bearer_auth(key);
    }
    req.send().ok()?.error_for_status().ok()?.json().ok()
}

fn post(server: &SlotServer, path: &str, body: &Value) -> Result<Value, String> {
    let mut req = client(Duration::from_secs(60)).ok_or("no client")?.post(format!("{}{path}", server.url)).json(body);
    if let Some(key) = &server.api_key {
        req = req.bearer_auth(key);
    }
    let response = req.send().map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    response.json().map_err(|e| e.to_string())
}

/// Conversation ids are our own UUIDs, but they cross IPC; the server
/// refuses anything with a path in it, and so does this.
fn file_name(conversation_id: &str) -> Option<String> {
    let valid = conversation_id.len() == 36 && conversation_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    valid.then(|| format!("{conversation_id}.bin"))
}

fn model_key(model: &str, build: &str) -> String {
    format!("{model}\u{0}{build}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::Arc;

    const A: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const B: &str = "bbbbbbbb-0000-4000-8000-000000000002";
    const C: &str = "cccccccc-0000-4000-8000-000000000003";

    #[derive(Default)]
    struct Fake {
        tokens: [u64; 2],
        busy: [bool; 2],
        calls: Vec<String>,
    }

    /// llama-server's slot API, as far as this needs: two slots, each holding
    /// a token count; save writes a file of ten bytes a token, restore reads it back.
    fn fake_server(dir: PathBuf) -> (u16, Arc<Mutex<Fake>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Arc::new(Mutex::new(Fake::default()));
        let shared = fake.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut path, mut length) = (String::new(), 0usize);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if path.is_empty() {
                        path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0u8; length];
                let _ = reader.read_exact(&mut body);
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let mut fake = shared.lock().unwrap();
                let reply = if path == "/slots" {
                    json!([{ "id": 0, "is_processing": fake.busy[0] }, { "id": 1, "is_processing": fake.busy[1] }])
                } else {
                    let (slot, action) = path.trim_start_matches("/slots/").split_once("?action=").unwrap();
                    let slot: usize = slot.parse().unwrap();
                    fake.calls.push(format!("{action} {slot}"));
                    let file = dir.join(body["filename"].as_str().unwrap());
                    if action == "save" {
                        fs::write(&file, vec![0u8; fake.tokens[slot] as usize * 10]).unwrap();
                        json!({ "id_slot": slot, "n_saved": fake.tokens[slot] })
                    } else {
                        fake.tokens[slot] = fs::metadata(&file).unwrap().len() / 10;
                        json!({ "id_slot": slot, "n_restored": fake.tokens[slot] })
                    }
                };
                let reply = reply.to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (port, fake)
    }

    fn server(port: u16, model: &str, context_per_slot: i64, pid: u32) -> Option<SlotServer> {
        Some(SlotServer {
            url: format!("http://127.0.0.1:{port}"),
            api_key: None,
            model: model.into(),
            build: "b1".into(),
            context_per_slot,
            key: format!("{pid}:{port}"),
        })
    }

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lowerbeam-slots-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn bins(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".bin")).collect();
        names.sort();
        names
    }

    // Exercise the same blocking-pool adapter the desktop slot commands
    // use. A direct reqwest::blocking call in this async block panics on
    // Tokio ("Cannot drop a runtime in a context where blocking is not
    // allowed"), before the chat can send its completion request.
    #[test]
    fn chat_slot_work_can_be_awaited_from_an_async_command() {
        let dir = scratch("async-command");
        let (port, fake) = fake_server(dir.clone());
        let cache = Arc::new(SlotCache::open(dir.clone()));
        tauri::async_runtime::block_on(async {
            let prepare = cache.clone();
            let placed = crate::commands::off_runtime(move || {
                Ok(prepare.prepare(A, server(port, "/m/model.gguf", 16384, 1)))
            }).await.unwrap();
            assert_eq!(placed.unwrap()["slot"], 0);
            fake.lock().unwrap().tokens[0] = 9000;
            let leave = cache.clone();
            let saved = crate::commands::off_runtime(move || {
                Ok(leave.leave(A, 9000, server(port, "/m/model.gguf", 16384, 1)))
            }).await.unwrap();
            assert!(saved);
            let other = cache.clone();
            fake.lock().unwrap().busy[1] = true;
            let _ = crate::commands::off_runtime(move || {
                Ok(other.prepare(B, server(port, "/m/model.gguf", 16384, 1)))
            }).await.unwrap();
            let restored = cache.clone();
            let placed = crate::commands::off_runtime(move || {
                Ok(restored.prepare(A, server(port, "/m/model.gguf", 16384, 1)))
            }).await.unwrap();
            assert_eq!(placed.unwrap()["restored"], 9000);
        });
        assert_eq!(bins(&dir), vec![format!("{A}.bin")]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_chat_goes_back_to_its_slot_and_a_long_one_is_saved_and_restored() {
        let dir = scratch("cycle");
        let (port, fake) = fake_server(dir.clone());
        let cache = SlotCache::open(dir.clone());
        let at = || server(port, "/m/model.gguf", 16384, 1);
        assert_eq!(cache.prepare(A, at()), Some(json!({ "slot": 0, "restored": null })));
        fake.lock().unwrap().tokens[0] = 9000;
        assert_eq!(cache.prepare(B, at()), Some(json!({ "slot": 1, "restored": null })));
        fake.lock().unwrap().tokens[1] = 500;
        assert_eq!(cache.prepare(A, at()), Some(json!({ "slot": 0, "restored": null })), "its slot still holds it");

        assert!(!cache.leave(B, 500, at()), "a short chat is not saved");
        assert!(cache.leave(A, 9000, at()));
        assert_eq!(bins(&dir), vec![format!("{A}.bin")]);
        assert_eq!(cache.usage(), json!({ "count": 1, "bytes": 90000 }));
        fake.lock().unwrap().busy[0] = true;
        assert!(!cache.leave(A, 9000, at()), "a busy slot is not saved mid-reply");

        // C takes slot 0, A's slot; then A comes back.
        {
            let mut f = fake.lock().unwrap();
            f.busy = [false, true];
        }
        assert_eq!(cache.prepare(C, at()), Some(json!({ "slot": 0, "restored": null })));
        {
            let mut f = fake.lock().unwrap();
            f.tokens[0] = 300;
            f.busy = [false, false];
            f.calls.clear();
        }
        let back = cache.prepare(A, at()).unwrap();
        assert_eq!(back["restored"], 9000);
        assert!(fake.lock().unwrap().calls.contains(&format!("restore {}", back["slot"])));
        cache.report(A, 8990, at());
        assert_eq!(cache.usage()["count"], 1, "a reply that reused it all keeps the file");

        cache.drop_conversation(A);
        assert!(bins(&dir).is_empty(), "deleting a chat deletes its saved slot");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_one_slot_a_chat_left_is_saved_before_the_next_one_takes_its_slot() {
        let dir = scratch("one-slot");
        let (port, fake) = fake_server(dir.clone());
        let cache = SlotCache::open(dir.clone());
        let at = || server(port, "/m/model.gguf", 16384, 1);
        fake.lock().unwrap().busy[1] = true;
        assert_eq!(cache.prepare(A, at()).unwrap()["slot"], 0);
        fake.lock().unwrap().tokens[0] = 9000;

        assert!(cache.leave(A, 9000, at()));
        assert_eq!(cache.prepare(B, at()).unwrap()["slot"], 0);
        assert_eq!(bins(&dir), vec![format!("{A}.bin")]);
        assert_eq!(fake.lock().unwrap().calls, vec!["save 0".to_string()]);
        assert!(!cache.leave(A, 9000, at()), "the slot is B's now: a late save would be refused");

        fake.lock().unwrap().tokens[0] = 100;
        assert_eq!(cache.prepare(A, at()).unwrap()["restored"], 9000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_restore_that_did_not_help_stops_saving_for_that_model() {
        let dir = scratch("ineffective");
        let (port, fake) = fake_server(dir.clone());
        let cache = SlotCache::open(dir.clone());
        let at = || server(port, "/m/hybrid.gguf", 16384, 1);
        cache.prepare(A, at());
        fake.lock().unwrap().tokens[0] = 9000;
        assert!(cache.leave(A, 9000, at()));
        fake.lock().unwrap().busy[1] = true;
        cache.prepare(B, at());
        fake.lock().unwrap().busy[1] = false;
        assert_eq!(cache.prepare(A, at()).unwrap()["restored"], 9000);
        cache.report(A, 4, at());
        assert_eq!(cache.usage(), json!({ "count": 0, "bytes": 0 }));
        assert!(bins(&dir).is_empty());
        assert!(!cache.leave(A, 9000, at()), "nothing more is saved for that model under that build");
        let index: Value = serde_json::from_str(&fs::read_to_string(dir.join("index.json")).unwrap()).unwrap();
        assert_eq!(index["ineffective"].as_array().unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn another_window_is_not_restored_and_the_budget_and_sweep_hold() {
        let dir = scratch("bounds");
        let (port, fake) = fake_server(dir.clone());
        let cache = SlotCache::open(dir.clone());
        fake.lock().unwrap().tokens[0] = 5000;
        cache.prepare(A, server(port, "/m/other.gguf", 16384, 2));
        assert!(cache.leave(A, 5000, server(port, "/m/other.gguf", 16384, 2)));
        fake.lock().unwrap().calls.clear();
        let mismatched = cache.prepare(A, server(port, "/m/other.gguf", 8192, 3)).unwrap();
        assert_eq!(mismatched["restored"], Value::Null);
        assert!(!fake.lock().unwrap().calls.iter().any(|c| c.starts_with("restore")));
        assert_eq!(cache.usage()["count"], 0, "a saved slot for another window goes");
        assert_eq!(cache.prepare(A, None), None, "no one-model server: no slot handled here");

        let small = SlotCache::with_budget(dir.clone(), 150_000);
        let at = || server(port, "/m/third.gguf", 16384, 4);
        for id in [A, B, C] {
            {
                let mut f = fake.lock().unwrap();
                f.tokens[0] = 6000;
                f.busy[1] = true;
            }
            small.prepare(id, at());
            fake.lock().unwrap().busy[1] = false;
            assert!(small.leave(id, 6000, at()));
            std::thread::sleep(Duration::from_millis(5));
        }
        let kept = small.usage();
        assert_eq!(kept["count"], 2, "{kept}");
        assert!(kept["bytes"].as_u64().unwrap() <= 150_000);

        fs::write(dir.join("stray.bin"), "x").unwrap();
        small.sweep(|id| id != C);
        let left = bins(&dir);
        assert!(!left.contains(&"stray.bin".to_string()) && !left.contains(&format!("{C}.bin")), "{left:?}");
        small.clear();
        assert_eq!(small.usage(), json!({ "count": 0, "bytes": 0 }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_id_with_a_path_in_it_is_never_a_file_name() {
        assert!(file_name("../../etc/passwd-0000-4000-8000-0000000").is_none());
        assert_eq!(file_name(A), Some(format!("{A}.bin")));
    }
}
