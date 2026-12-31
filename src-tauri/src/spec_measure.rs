//! Speculative decoding, measured rather than promised.
//!
//! The same launch is started twice on a free port, once without speculation
//! and once with the chosen kind, and given the same two requests: a code
//! rewrite, where most of the output repeats the input and a draft is usually
//! right, and a short story, where it is right less often. The gain is one
//! launch's generation speed against the other's, as the server reports it,
//! with how many drafted tokens it accepted, for the rewrite and the story
//! apart, and the context `--fit` chose for each launch. In the Electron
//! build on 10 Oct 2026 the 9B's MTP head took the rewrite from 36.4 to 48.0
//! tokens a second and prose from 36.5 to 25.8, so the story matters.

use crate::local::{http_get, http_post_json, probe_health};
use crate::logs::now_ms;
use crate::process::{kill_group, spawn_group, HELPERS, SIGKILL};
use crate::supervisor::{build_args, pick_free_port};
use crate::types::{BinaryInfo, LaunchConfig};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CODE: &str = r#"export function parseLine(line: string): Entry | null {
  const text = line.trim()
  if (text === '' || text.startsWith('#')) return null
  const parts = text.split(',').map((p) => p.trim())
  if (parts.length !== 3) throw new Error(`expected date, category, amount: ${line}`)
  const [date, category, amount] = parts
  if (!isIsoDate(date)) throw new Error(`not a date: ${date}`)
  return { date, category: normalise(category), cents: toCents(amount) }
}

export function parseLog(text: string): Entry[] {
  return text.split('\n').map(parseLine).filter((e): e is Entry => e !== null)
}

export function monthlyTotals(entries: Entry[]): Record<string, number> {
  const totals = new Map<string, number>()
  for (const e of entries) {
    const month = e.date.slice(0, 7)
    totals.set(month, (totals.get(month) ?? 0) + e.cents)
  }
  return Object.fromEntries([...totals].sort(([a], [b]) => (a < b ? -1 : 1)))
}"#;

const PROSE: &str = "Write a short story, about 200 words, about a lighthouse keeper who finds a message in a bottle.";
const TOKENS: u64 = 256;
const READY_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5 * 60);

static MEASURING: AtomicBool = AtomicBool::new(false);

/// A launch being measured: where it answers, and how to end it.
pub struct Launched {
    pub base_url: String,
    pub stop: Box<dyn FnOnce()>,
}

pub type Launch<'a> = dyn Fn(&LaunchConfig, &dyn Fn(&str)) -> Result<Launched, String> + 'a;

/// Both launches and both requests. Refuses a second measurement while one runs.
pub fn measure(config: LaunchConfig, on_progress: &dyn Fn(&str), launch: &Launch<'_>) -> Result<Value, String> {
    let mode = config.speculative.clone().unwrap_or_else(|| "off".into());
    if mode == "off" || mode == "auto" {
        return Err("Choose a kind of speculative decoding to measure.".into());
    }
    if MEASURING.swap(true, Ordering::SeqCst) {
        return Err("A measurement is already running.".into());
    }
    let result = (|| {
        let without = LaunchConfig { speculative: Some("off".into()), parallel: 1, ..config.clone() };
        let with = LaunchConfig { parallel: 1, ..config.clone() };
        let without = run(&without, &|s| on_progress(&format!("without speculation: {s}")), launch)?;
        let with = run(&with, &|s| on_progress(&format!("with {mode}: {s}")), launch)?;
        Ok(json!({
            "mode": mode,
            "modelPath": config.model_path,
            "draftModelPath": if mode == "draft" { json!(config.draft_model_path) } else { Value::Null },
            "without": without,
            "with": with,
            "measuredAt": now_ms()
        }))
    })();
    MEASURING.store(false, Ordering::SeqCst);
    result
}

fn run(config: &LaunchConfig, on_progress: &dyn Fn(&str), launch: &Launch<'_>) -> Result<Value, String> {
    on_progress("loading the model");
    let launched = launch(config, on_progress)?;
    let result = requests(&launched.base_url, on_progress);
    (launched.stop)();
    result
}

fn requests(base_url: &str, on_progress: &dyn Fn(&str)) -> Result<Value, String> {
    let (status, text) = http_get(base_url, "/props", None, Duration::from_secs(10))?;
    if !(200..300).contains(&status) {
        return Err(format!("the server did not report its context (HTTP {status})"));
    }
    let props: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let context = props.pointer("/default_generation_settings/n_ctx").and_then(Value::as_u64).filter(|&n| n > 0);
    let Some(context) = context else { return Err("the server did not say which context it fitted".into()) };
    let mut result = json!({
        "code": 0.0, "prose": 0.0, "codeDrafted": 0, "codeAccepted": 0, "proseDrafted": 0, "proseAccepted": 0,
        "drafted": 0, "accepted": 0, "context": context
    });
    let code_prompt = format!("Rewrite this TypeScript exactly, changing only the name of the function parseLine to readLine everywhere. Output the whole code, nothing else.\n\n{CODE}");
    let (mut drafted_all, mut accepted_all) = (0u64, 0u64);
    for (kind, prompt, step) in [("code", code_prompt.as_str(), "a code rewrite"), ("prose", PROSE, "a short story")] {
        on_progress(step);
        let body = json!({
            "messages": [{ "role": "user", "content": prompt }],
            "max_tokens": TOKENS,
            "temperature": 0.2,
            "top_p": 0.95,
            "top_k": 40,
            "min_p": 0.05,
            // reasoning_budget is ignored. A thinking model's reasoning varies
            // in length, so the two launches only compare with it off.
            "chat_template_kwargs": { "enable_thinking": false }
        });
        let (status, text) = http_post_json(base_url, "/v1/chat/completions", None, &body.to_string(), REQUEST_TIMEOUT)?;
        if !(200..300).contains(&status) {
            return Err(format!("the server answered HTTP {status}"));
        }
        let reply: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let timings = &reply["timings"];
        let drafted = timings["draft_n"].as_u64().unwrap_or(0);
        let accepted = timings["draft_n_accepted"].as_u64().unwrap_or(0);
        result[kind] = json!(timings["predicted_per_second"].as_f64().unwrap_or(0.0));
        result[format!("{kind}Drafted")] = json!(drafted);
        result[format!("{kind}Accepted")] = json!(accepted);
        drafted_all += drafted;
        accepted_all += accepted;
    }
    result["drafted"] = json!(drafted_all);
    result["accepted"] = json!(accepted_all);
    Ok(result)
}

/// A real llama-server on a free loopback port, launched as the app would
/// launch it, without slot saving. It is killed with its process group.
pub fn launch_server(binary: &BinaryInfo) -> impl Fn(&LaunchConfig, &dyn Fn(&str)) -> Result<Launched, String> + '_ {
    move |config, _| {
        if binary.path.is_empty() {
            return Err("No llama.cpp binary selected.".into());
        }
        config.validate()?;
        let port = pick_free_port()?;
        let mut cmd = crate::graphics::command(binary, &binary.path);
        cmd.args(build_args(config, port, binary, None, None)).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = spawn_group(&mut cmd).map_err(|e| format!("could not start llama-server: {e}"))?;
        let listing = HELPERS.list(&child);
        let last = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let last = last.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        *last.lock().unwrap_or_else(|e| e.into_inner()) = line;
                    }
                }
            });
        }
        let base_url = format!("http://127.0.0.1:{port}");
        let stop = move |mut child: Child| {
            kill_group(child.id(), SIGKILL);
            let _ = child.wait();
            drop(listing);
        };
        let deadline = Instant::now() + READY_TIMEOUT;
        loop {
            if let Ok(Some(_)) = child.try_wait() {
                let line = last.lock().unwrap_or_else(|e| e.into_inner()).clone();
                return Err(if line.is_empty() { "the server stopped while loading".into() } else { format!("the server stopped while loading: {line}") });
            }
            if probe_health(&base_url) {
                break;
            }
            if Instant::now() > deadline {
                stop(child);
                return Err("the model did not load in five minutes".into());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(Launched { base_url, stop: Box::new(move || stop(child)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// One measurement at a time is the rule under test, so the tests take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    /// A server that answers /props and chat completions with the given speeds and drafts.
    fn fake(code: (f64, u64, u64), prose: (f64, u64, u64)) -> (String, Arc<AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let done = Arc::new(AtomicBool::new(false));
        let stop = done.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else { break };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut text = String::new();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    text.push_str(&line);
                }
                let mut body = vec![0u8; length];
                let _ = reader.read_exact(&mut body);
                text.push_str(&String::from_utf8_lossy(&body));
                let reply = if text.starts_with("GET /props") {
                    json!({ "default_generation_settings": { "n_ctx": 8192 } })
                } else {
                    assert!(text.contains("\"enable_thinking\":false"), "{text}");
                    let (speed, drafted, accepted) = if text.contains("lighthouse") { prose } else { code };
                    json!({ "timings": { "predicted_per_second": speed, "draft_n": drafted, "draft_n_accepted": accepted } })
                }
                .to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (url, done)
    }

    fn config(speculative: &str) -> LaunchConfig {
        LaunchConfig {
            model_path: "/m/model.gguf".into(),
            auto_fit: true,
            gpu_layers: 999,
            context_size: 4096,
            flash_attn: true,
            no_warmup: false,
            cache_type_k: "f16".into(),
            cache_type_v: "f16".into(),
            parallel: 4,
            threads: -1,
            cpu_moe_layers: 0,
            mmproj_path: None,
            alias: None,
            extra_args: String::new(),
            speculative: Some(speculative.into()),
            draft_model_path: None,
            mmproj_offload: None,
            embed: false,
        }
    }

    #[test]
    fn both_launches_get_both_requests_with_one_slot_and_speculation_only_on_the_second() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let without = fake((36.4, 0, 0), (36.5, 0, 0));
        let with = fake((48.0, 197, 189), (25.8, 367, 131));
        let seen = Mutex::new(Vec::new());
        let launch = |c: &LaunchConfig, _: &dyn Fn(&str)| {
            seen.lock().unwrap().push((c.speculative.clone(), c.parallel));
            let url = if c.speculative.as_deref() == Some("off") { without.0.clone() } else { with.0.clone() };
            Ok(Launched { base_url: url, stop: Box::new(|| {}) })
        };
        let steps = Mutex::new(Vec::new());
        let result = measure(config("mtp"), &|s| steps.lock().unwrap().push(s.to_string()), &launch).unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![(Some("off".into()), 1), (Some("mtp".into()), 1)]);
        assert_eq!(result["mode"], "mtp");
        assert!(result["draftModelPath"].is_null());
        assert_eq!(result["without"]["code"], 36.4);
        assert_eq!(result["with"]["code"], 48.0);
        assert_eq!(result["with"]["prose"], 25.8);
        assert_eq!((result["with"]["codeAccepted"].as_u64(), result["with"]["proseDrafted"].as_u64()), (Some(189), Some(367)));
        assert_eq!((result["with"]["drafted"].as_u64(), result["with"]["accepted"].as_u64()), (Some(564), Some(320)));
        assert_eq!(result["with"]["context"], 8192);
        let steps = steps.lock().unwrap();
        assert_eq!(steps.first().map(String::as_str), Some("without speculation: loading the model"));
        assert!(steps.iter().any(|s| s == "with mtp: a short story"), "{steps:?}");
        for (_, done) in [without, with] {
            done.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn off_is_refused_and_a_failed_launch_says_why() {
        let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let never = |_: &LaunchConfig, _: &dyn Fn(&str)| -> Result<Launched, String> { panic!("nothing should launch") };
        assert!(measure(config("off"), &|_| {}, &never).unwrap_err().contains("Choose a kind"));
        let fails = |_: &LaunchConfig, _: &dyn Fn(&str)| -> Result<Launched, String> { Err("the server stopped while loading".into()) };
        assert_eq!(measure(config("ngram"), &|_| {}, &fails).unwrap_err(), "the server stopped while loading");
        assert!(!MEASURING.load(Ordering::SeqCst), "a failure frees the next measurement");
    }
}
