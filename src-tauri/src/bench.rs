//! Runs `llama bench` and turns its output into comparable numbers.
//!
//! Only settings that change throughput are swept: offload, KV cache type,
//! flash attention, threads and micro-batch size. Sampler settings do not
//! measurably affect speed, so benchmarking them would measure noise.

use crate::process::{kill_group, spawn_group, HELPERS, SIGTERM};
use crate::types::BinaryInfo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const KV_CACHE_TYPES: &[&str] = &["f32", "f16", "bf16", "q8_0", "q4_0", "q4_1", "iq4_nl", "q5_0", "q5_1"];
/// Stored unquantised, so they work without flash attention.
const UNQUANTISED_KV: &[&str] = &["f32", "f16", "bf16"];

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchRequest {
    pub model_path: String,
    pub n_prompt: u32,
    pub n_gen: u32,
    pub repetitions: u32,
    #[serde(default)]
    pub gpu_layers: Vec<i64>,
    #[serde(default)]
    pub threads: Vec<u32>,
    #[serde(default)]
    pub cache_types: Vec<String>,
    #[serde(default)]
    pub flash_attn: Vec<String>,
    #[serde(default)]
    pub ubatch: Vec<u32>,
}

impl BenchRequest {
    pub fn parse(value: &Value) -> Result<Self, String> {
        let request: Self = serde_json::from_value(value.clone()).map_err(|e| format!("Not a benchmark request: {e}"))?;
        let fail = |what: &str| Err(format!("Not a benchmark request: {what}."));
        if request.model_path.is_empty() {
            return fail("no model");
        }
        if request.n_prompt > 1 << 20 || request.n_gen > 1 << 20 || !(1..=20).contains(&request.repetitions) {
            return fail("token counts or repetitions out of range");
        }
        if request.gpu_layers.len() > 12 || request.gpu_layers.iter().any(|n| !(-1..=9999).contains(n)) {
            return fail("GPU layers out of range");
        }
        if request.threads.len() > 12 || request.threads.iter().any(|n| !(1..=1024).contains(n)) {
            return fail("threads out of range");
        }
        if request.cache_types.len() > 9 || request.cache_types.iter().any(|t| !KV_CACHE_TYPES.contains(&t.as_str())) {
            return fail("unknown KV cache type");
        }
        if request.flash_attn.len() > 3 || request.flash_attn.iter().any(|f| !["on", "off", "auto"].contains(&f.as_str())) {
            return fail("flash attention must be on, off or auto");
        }
        if request.ubatch.len() > 8 || request.ubatch.iter().any(|n| !(1..=1 << 16).contains(n)) {
            return fail("micro-batch out of range");
        }
        Ok(request)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchResult {
    /// Prompt processing and generation are different workloads.
    pub kind: &'static str,
    pub tokens_per_second: f64,
    pub stddev: f64,
    pub gpu_layers: i64,
    pub threads: i64,
    pub cache_type_k: String,
    pub cache_type_v: String,
    pub flash_attn: &'static str,
    pub ubatch: i64,
    pub n_prompt: i64,
    pub n_gen: i64,
    pub backend: String,
    pub model_type: String,
    pub build_commit: String,
}

/// Split a sweep into runs llama.cpp will accept. One run per cache type, so
/// K and V always match (several types in one list cross -ctk with -ctv), and
/// a quantised cache gets flash attention, without which llama.cpp cannot
/// create a context and the whole run aborts.
pub fn plan_batches(request: &BenchRequest) -> Vec<BenchRequest> {
    if request.cache_types.len() <= 1 {
        return vec![request.clone()];
    }
    request
        .cache_types
        .iter()
        .map(|kind| BenchRequest {
            cache_types: vec![kind.clone()],
            flash_attn: if UNQUANTISED_KV.contains(&kind.as_str()) { request.flash_attn.clone() } else { vec!["on".into()] },
            ..request.clone()
        })
        .collect()
}

/// The unified CLI has bench as a subcommand; a standalone build ships
/// `llama-bench` beside `llama-server`.
pub fn bench_program(binary: &BinaryInfo) -> Result<(PathBuf, Vec<String>), String> {
    if binary.kind == "unified" {
        return Ok((PathBuf::from(&binary.path), vec!["bench".into()]));
    }
    let beside = Path::new(&binary.path).with_file_name(crate::probe::exe("llama-bench"));
    if !beside.is_file() {
        return Err(format!("No llama-bench next to {}.", binary.path));
    }
    Ok((beside, Vec::new()))
}

/// The program and arguments.
pub fn bench_command(binary: &BinaryInfo, request: &BenchRequest) -> Result<(PathBuf, Vec<String>), String> {
    let (program, mut args) = bench_program(binary)?;
    let list = |values: &[String]| values.join(",");
    let numbers = |values: Vec<String>| values.join(",");
    args.extend(["--model".into(), request.model_path.clone()]);
    args.extend(["-p".into(), request.n_prompt.to_string(), "-n".into(), request.n_gen.to_string()]);
    args.extend(["-r".into(), request.repetitions.to_string(), "--progress".into(), "-o".into(), "json".into()]);
    if !request.gpu_layers.is_empty() {
        args.extend(["-ngl".into(), numbers(request.gpu_layers.iter().map(i64::to_string).collect())]);
    }
    if !request.threads.is_empty() {
        args.extend(["-t".into(), numbers(request.threads.iter().map(u32::to_string).collect())]);
    }
    if !request.cache_types.is_empty() {
        args.extend(["-ctk".into(), list(&request.cache_types), "-ctv".into(), list(&request.cache_types)]);
    }
    if !request.flash_attn.is_empty() {
        args.extend(["-fa".into(), list(&request.flash_attn)]);
    }
    if !request.ubatch.is_empty() {
        args.extend(["-ub".into(), numbers(request.ubatch.iter().map(u32::to_string).collect())]);
    }
    Ok((program, args))
}

/// Backend banners can precede the JSON on stdout, so the array is found
/// rather than assumed to start at byte zero.
pub fn parse_bench_json(stdout: &str) -> Result<Vec<BenchResult>, String> {
    let (Some(start), Some(end)) = (stdout.find('['), stdout.rfind(']')) else {
        return Err("no JSON array in output".into());
    };
    if end <= start {
        return Err("no JSON array in output".into());
    }
    let rows: Vec<Value> = serde_json::from_str(&stdout[start..=end]).map_err(|e| e.to_string())?;
    let int = |row: &Value, key: &str, default: i64| row.get(key).and_then(Value::as_i64).unwrap_or(default);
    let text = |row: &Value, key: &str, default: &str| row.get(key).and_then(Value::as_str).unwrap_or(default).to_string();
    Ok(rows
        .iter()
        .map(|row| BenchResult {
            // n_gen of 0 marks a prompt-processing row.
            kind: if int(row, "n_gen", 0) > 0 { "generation" } else { "prompt" },
            tokens_per_second: row.get("avg_ts").and_then(Value::as_f64).unwrap_or(0.0),
            stddev: row.get("stddev_ts").and_then(Value::as_f64).unwrap_or(0.0),
            gpu_layers: int(row, "n_gpu_layers", -1),
            threads: int(row, "n_threads", 0),
            cache_type_k: text(row, "type_k", "f16"),
            cache_type_v: text(row, "type_v", "f16"),
            // -1 means llama.cpp chose for itself; newer builds write a bool.
            flash_attn: match row.get("flash_attn") {
                Some(Value::Bool(true)) => "on",
                Some(Value::Bool(false)) => "off",
                Some(value) if value.as_i64() == Some(1) => "on",
                Some(value) if value.as_i64() == Some(0) => "off",
                _ => "auto",
            },
            ubatch: int(row, "n_ubatch", 0),
            n_prompt: int(row, "n_prompt", 0),
            n_gen: int(row, "n_gen", 0),
            backend: text(row, "backends", "unknown"),
            model_type: text(row, "model_type", ""),
            build_commit: text(row, "build_commit", ""),
        })
        .collect())
}

/// `llama-bench: benchmark 3/8: prompt run 1/1`
fn parse_progress(line: &str) -> Option<(u32, u32, String)> {
    let at = line.find("benchmark")?;
    let rest = line[at + "benchmark".len()..].trim_start();
    let (counts, stage) = rest.split_once(':')?;
    let (current, total) = counts.split_once('/')?;
    Some((current.trim().parse().ok()?, total.trim().parse().ok()?, stage.trim().to_string()))
}

/// The last line of stderr that says something, without ggml's chatter or a log prefix.
fn last_line(text: &str) -> String {
    let line = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("ggml_")).last().unwrap_or("");
    let mut parts = line.splitn(3, ' ');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(time), Some(level), Some(rest)) if time.chars().all(|c| c.is_ascii_digit() || c == '.') && ["E", "W", "I", "D"].contains(&level) => rest.to_string(),
        _ => line.to_string(),
    }
}

pub type BenchHook = Arc<dyn Fn(Value) + Send + Sync>;
/// Called with the request and its results when a sweep finishes.
pub type BenchDone = Box<dyn FnOnce(&BenchRequest, &[BenchResult]) + Send>;

/// One benchmark at a time: two sweeps on one GPU would measure each
/// other's contention instead of the settings under test.
pub struct BenchRunner {
    state: Arc<Mutex<Option<Value>>>,
    child: Arc<Mutex<Option<u32>>>,
    cancelled: Arc<AtomicBool>,
}

impl BenchRunner {
    pub fn new() -> Self {
        Self { state: Arc::new(Mutex::new(None)), child: Arc::new(Mutex::new(None)), cancelled: Arc::new(AtomicBool::new(false)) }
    }

    pub fn state(&self) -> Option<Value> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn start(&self, binary: &BinaryInfo, raw: &Value, on_change: BenchHook, on_done: BenchDone) -> Result<Value, String> {
        if binary.path.is_empty() {
            return Err("No llama.cpp binary selected.".into());
        }
        let request = BenchRequest::parse(raw)?;
        let batches = plan_batches(&request);
        let commands = batches
            .iter()
            .map(|batch| {
                let (program, args) = bench_command(binary, batch)?;
                let mut cmd = crate::graphics::command(binary, program);
                cmd.args(args);
                Ok(cmd)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let run = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.as_ref().and_then(|run| run.get("state")).and_then(Value::as_str) == Some("running") {
                return Err("A benchmark is already running.".into());
            }
            let now = crate::conversations::now_ms();
            let run = json!({
                "id": now.to_string(), "request": raw, "results": [], "progress": null,
                "state": "running", "error": null, "startedAt": now, "finishedAt": null
            });
            *state = Some(run.clone());
            run
        };
        self.cancelled.store(false, Ordering::SeqCst);
        let (state, child, cancelled) = (self.state.clone(), self.child.clone(), self.cancelled.clone());
        thread::spawn(move || {
            let update = |change: &dyn Fn(&mut Value)| {
                let snapshot = {
                    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(run) = guard.as_mut() else { return };
                    change(run);
                    run.clone()
                };
                on_change(snapshot);
            };
            let mut collected: Vec<BenchResult> = Vec::new();
            let mut completed = 0u32;
            let mut failure: Option<String> = None;
            for cmd in commands {
                if cancelled.load(Ordering::SeqCst) {
                    break;
                }
                match run_one(cmd, completed, &child, &cancelled, &|current, total, stage| {
                    update(&|run| run["progress"] = json!({ "current": current, "total": total, "stage": stage }));
                }) {
                    Ok((results, total)) => {
                        collected.extend(results);
                        completed += total;
                    }
                    Err(_) if cancelled.load(Ordering::SeqCst) => break,
                    // A batch that fails takes only itself down.
                    Err(message) if collected.is_empty() => {
                        failure = Some(message);
                        break;
                    }
                    Err(message) => update(&|run| run["progress"] = json!({ "current": completed, "total": completed, "stage": format!("skipped: {message}") })),
                }
            }
            let now = crate::conversations::now_ms();
            if cancelled.load(Ordering::SeqCst) {
                failure = Some("Benchmark cancelled.".into());
            }
            match failure {
                Some(error) => update(&|run| {
                    run["state"] = json!("failed");
                    run["error"] = json!(error);
                    run["progress"] = Value::Null;
                    run["finishedAt"] = json!(now);
                }),
                None => {
                    update(&|run| {
                        run["state"] = json!("done");
                        run["results"] = json!(collected);
                        run["progress"] = Value::Null;
                        run["finishedAt"] = json!(now);
                    });
                    on_done(&request, &collected);
                }
            }
        });
        Ok(run)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.child.lock().unwrap_or_else(|e| e.into_inner()) {
            kill_group(pid, SIGTERM);
        }
    }
}

type Progress<'a> = &'a dyn Fn(u32, u32, String);

pub fn run_one(mut cmd: Command, offset: u32, child_slot: &Mutex<Option<u32>>, cancelled: &AtomicBool, progress: Progress) -> Result<(Vec<BenchResult>, u32), String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn_group(&mut cmd).map_err(|e| e.to_string())?;
    let _listing = HELPERS.list(&child);
    *child_slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(child.id());
    let mut stdout = child.stdout.take().expect("piped");
    let reader = thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        text
    });
    let mut stderr = String::new();
    let mut total = 0u32;
    for line in BufReader::new(child.stderr.take().expect("piped")).lines().map_while(Result::ok) {
        if let Some((current, of, stage)) = parse_progress(&line) {
            total = of;
            // Across the whole sweep, so the bar does not restart partway.
            progress(offset + current, offset + of, stage);
        }
        stderr.push_str(&line);
        stderr.push('\n');
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    *child_slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let stdout = reader.join().unwrap_or_default();
    if cancelled.load(Ordering::SeqCst) {
        return Ok((Vec::new(), total));
    }
    if !status.success() {
        let line = last_line(&stderr);
        return Err(if line.is_empty() { format!("llama bench exited with {status}.") } else { line });
    }
    let results = parse_bench_json(&stdout).map_err(|e| format!("Could not read benchmark output: {e}"))?;
    Ok((results, total.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn request(cache_types: &[&str]) -> BenchRequest {
        BenchRequest::parse(&json!({
            "modelPath": "/m/model.gguf", "nPrompt": 512, "nGen": 128, "repetitions": 2,
            "gpuLayers": [99, 0], "threads": [], "cacheTypes": cache_types, "flashAttn": ["off", "on"], "ubatch": [512]
        }))
        .unwrap()
    }

    fn binary(path: &str, kind: &str) -> BinaryInfo {
        BinaryInfo { path: path.into(), kind: kind.into(), ..BinaryInfo::missing() }
    }

    #[test]
    fn a_quantised_cache_runs_alone_with_flash_attention() {
        let batches = plan_batches(&request(&["f16", "q8_0"]));
        assert_eq!(batches.len(), 2);
        assert_eq!((batches[0].cache_types.clone(), batches[0].flash_attn.clone()), (vec!["f16".to_string()], vec!["off".to_string(), "on".to_string()]));
        assert_eq!((batches[1].cache_types.clone(), batches[1].flash_attn.clone()), (vec!["q8_0".to_string()], vec!["on".to_string()]));
        assert_eq!(plan_batches(&request(&["f16"])).len(), 1);
    }

    #[test]
    fn the_unified_cli_benches_by_subcommand_with_each_sweep_as_a_list() {
        let (program, args) = bench_command(&binary("/opt/llama", "unified"), &request(&["q8_0"])).unwrap();
        assert_eq!(program, PathBuf::from("/opt/llama"));
        assert_eq!(args[0], "bench");
        let line = args.join(" ");
        assert!(line.contains("-ngl 99,0") && line.contains("-ctk q8_0 -ctv q8_0") && line.contains("-fa off,on") && line.contains("-o json"), "{line}");
        assert!(!line.contains("-t "), "an empty sweep leaves llama.cpp's default: {line}");
        assert!(bench_command(&binary("/nowhere/llama-server", "llama-server"), &request(&[])).unwrap_err().contains("llama-bench"));
    }

    #[test]
    fn a_request_out_of_range_is_refused() {
        let bad = json!({ "modelPath": "/m", "nPrompt": 1, "nGen": 1, "repetitions": 1, "gpuLayers": [], "threads": [], "cacheTypes": ["q9"], "flashAttn": [], "ubatch": [] });
        assert!(BenchRequest::parse(&bad).unwrap_err().contains("KV cache"));
    }

    #[test]
    fn output_after_a_banner_is_read_and_progress_lines_parse() {
        let out = r#"ggml_vulkan: Found 1 Vulkan devices
[{"model_type":"llama 8B Q4_K","backends":"Vulkan","build_commit":"abc","n_gpu_layers":99,"n_threads":6,"n_ubatch":512,"type_k":"q8_0","type_v":"q8_0","flash_attn":true,"n_prompt":512,"n_gen":0,"avg_ts":900.5,"stddev_ts":3.1},
 {"n_gpu_layers":99,"flash_attn":0,"n_prompt":0,"n_gen":128,"avg_ts":41.2,"stddev_ts":0.2}]"#;
        let rows = parse_bench_json(out).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].kind, rows[0].flash_attn, rows[0].cache_type_k.as_str()), ("prompt", "on", "q8_0"));
        assert_eq!((rows[1].kind, rows[1].flash_attn, rows[1].tokens_per_second), ("generation", "off", 41.2));
        assert!(parse_bench_json("no json").is_err());
        assert_eq!(parse_progress("llama-bench: benchmark 3/8: prompt run 1/1"), Some((3, 8, "prompt run 1/1".into())));
        assert_eq!(last_line("ggml_init: x\n0.01.002 E failed to load model\n"), "failed to load model");
    }

    /// A stand-in `llama` that prints progress, then rows, the way llama-bench does.
    #[test]
    fn a_sweep_runs_reports_progress_and_hands_its_results_on() {
        let dir = std::env::temp_dir().join(format!("lowerbeam-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let row = r#"[{"n_gpu_layers":99,"n_prompt":0,"n_gen":128,"avg_ts":40.0}]"#;
        let progress = |n: u8| format!("llama-bench: benchmark {n}/2: generation run 1/1");
        let fake = crate::platform::testing::script(
            &dir.join("llama"),
            &format!("echo '{}' >&2\necho '{}' >&2\necho '{row}'", progress(1), progress(2)),
            &format!("echo {}>&2\necho {}>&2\necho {row}", progress(1), progress(2)),
        );
        let runner = BenchRunner::new();
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let handed = Arc::new(Mutex::new(None::<usize>));
        let (s, h) = (seen.clone(), handed.clone());
        let raw = json!({ "modelPath": "/m/model.gguf", "nPrompt": 0, "nGen": 128, "repetitions": 1, "gpuLayers": [99], "threads": [], "cacheTypes": ["f16", "q8_0"], "flashAttn": [], "ubatch": [] });
        let run = runner
            .start(&binary(&fake.to_string_lossy(), "unified"), &raw, Arc::new(move |run| s.lock().unwrap().push(run)), Box::new(move |_, results| *h.lock().unwrap() = Some(results.len())))
            .unwrap();
        assert_eq!(run["state"], "running");
        assert!(runner.start(&binary(&fake.to_string_lossy(), "unified"), &raw, Arc::new(|_| {}), Box::new(|_, _| {})).unwrap_err().contains("already running"));
        let started = Instant::now();
        while runner.state().unwrap()["state"] == "running" {
            assert!(started.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(10));
        }
        let done = runner.state().unwrap();
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(done["results"].as_array().unwrap().len(), 2, "one row from each of the two batches");
        assert_eq!(*handed.lock().unwrap(), Some(2));
        let progress: Vec<u64> = seen.lock().unwrap().iter().filter_map(|run| run["progress"]["current"].as_u64()).collect();
        assert_eq!(progress, vec![1, 2, 3, 4], "progress runs across the whole sweep");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
