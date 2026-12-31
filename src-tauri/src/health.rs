//! End-to-end binary health check, matching Electron's `health.ts`.

use crate::local::{http_post_json, probe_health};
use crate::logs::now_ms;
use crate::process::{is_alive, kill_group, spawn_group, SIGKILL};
use crate::supervisor::pick_free_port;
use crate::types::{BinaryInfo, HealthCheckResult, HealthStep};
use std::io::Read;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The end of what the server printed, for a failure's reason.
const TAIL: usize = 4096;

/// Read a pipe until it closes. One nobody reads fills up, and the server
/// then stops at its next line of log, so a model that prints a lot on loading
/// never became ready.
fn drain(mut pipe: impl Read + Send + 'static, tail: Arc<Mutex<Vec<u8>>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut tail = tail.lock().unwrap_or_else(|e| e.into_inner());
            tail.extend_from_slice(&buf[..n]);
            let extra = tail.len().saturating_sub(TAIL);
            tail.drain(..extra);
        }
    })
}

fn last_lines(tail: &Mutex<Vec<u8>>) -> String {
    let tail = tail.lock().unwrap_or_else(|e| e.into_inner());
    let text = String::from_utf8_lossy(&tail);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(4)..].join(" | ")
}

pub fn run_health_check(binary: &BinaryInfo, model_path: &str, gpu_layers: i64) -> HealthCheckResult {
    let started = Instant::now();
    let mut mark = started;
    let mut steps = Vec::new();
    let record = |step: &str, ok: bool, detail: String, steps: &mut Vec<HealthStep>, mark: &mut Instant| {
        let now = Instant::now();
        steps.push(HealthStep {
            step: step.into(),
            ok,
            detail,
            ms: now.duration_since(*mark).as_millis() as u64,
        });
        *mark = now;
    };
    let fail = |steps: Vec<HealthStep>, error: String| HealthCheckResult {
        binary_path: binary.path.clone(),
        ok: false,
        steps,
        error: Some(error),
        tokens_per_second: None,
        checked_at: now_ms(),
    };

    if binary.path.is_empty() {
        return fail(steps, "No llama.cpp binary selected.".into());
    }
    let port = match pick_free_port() {
        Ok(port) => port,
        Err(err) => return fail(steps, err),
    };
    let mut args = binary.argv_prefix.clone();
    args.extend([
        "--model".into(),
        model_path.into(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "--ctx-size".into(),
        "256".into(),
        "--gpu-layers".into(),
        gpu_layers.to_string(),
        "--jinja".into(),
    ]);
    if binary.flags.iter().any(|f| f == "--fit") {
        args.push("--fit".into());
        args.push("off".into());
    }
    let mut cmd = crate::graphics::command(binary, &binary.path);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match spawn_group(&mut cmd) {
        Ok(child) => child,
        Err(err) => return fail(steps, err.to_string()),
    };
    let _listing = crate::process::HELPERS.list(&child);
    let pid = child.id();
    let printed = Arc::new(Mutex::new(Vec::new()));
    let readers: Vec<_> = [
        child.stdout.take().map(|pipe| drain(pipe, printed.clone())),
        child.stderr.take().map(|pipe| drain(pipe, printed.clone())),
    ]
    .into_iter()
    .flatten()
    .collect();
    record("spawn", true, format!("pid {pid} on port {port}"), &mut steps, &mut mark);

    let stop = |pid: u32| {
        kill_group(pid, SIGKILL);
    };

    let deadline = Instant::now() + Duration::from_secs(120);
    let mut ready = false;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            // Anything it left running keeps the pipes open.
            stop(pid);
            for reader in readers {
                let _ = reader.join();
            }
            let said = last_lines(&printed);
            record("load", false, if said.is_empty() { "exited during load".into() } else { said }, &mut steps, &mut mark);
            return fail(steps, format!("The binary exited during load ({status})."));
        }
        if probe_health(&format!("http://127.0.0.1:{port}")) {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    if !ready {
        stop(pid);
        let _ = child.wait();
        record("ready", false, last_lines(&printed), &mut steps, &mut mark);
        return fail(steps, "The server never became healthy within the timeout.".into());
    }
    record("load", true, "model loaded".into(), &mut steps, &mut mark);
    record("ready", true, format!("/health OK on port {port}"), &mut steps, &mut mark);

    let body = r#"{"messages":[{"role":"user","content":"hi"}],"max_tokens":8,"temperature":0}"#;
    match http_post_json(
        &format!("http://127.0.0.1:{port}"),
        "/v1/chat/completions",
        None,
        body,
        Duration::from_secs(120),
    ) {
        Ok((status, text)) if (200..300).contains(&status) => {
            let json: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
            let produced = json.pointer("/usage/completion_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
            let tps = json.pointer("/timings/predicted_per_second").and_then(|v| v.as_f64());
            if produced == 0 {
                stop(pid);
                let _ = child.wait();
                record("inference", false, "the server returned no tokens".into(), &mut steps, &mut mark);
                return fail(steps, "The server accepted the request but generated no tokens.".into());
            }
            record(
                "inference",
                true,
                format!("generated {produced} token{}", if produced == 1 { "" } else { "s" }),
                &mut steps,
                &mut mark,
            );
            stop(pid);
            let _ = child.wait();
            let _ = is_alive(pid);
            record("stop", true, "stopped cleanly".into(), &mut steps, &mut mark);
            HealthCheckResult {
                binary_path: binary.path.clone(),
                ok: true,
                steps,
                error: None,
                tokens_per_second: tps,
                checked_at: now_ms(),
            }
        }
        Ok((status, _)) => {
            stop(pid);
            let _ = child.wait();
            record("inference", false, format!("HTTP {status}"), &mut steps, &mut mark);
            fail(steps, format!("Inference request failed with HTTP {status}."))
        }
        Err(err) => {
            stop(pid);
            let _ = child.wait();
            record("inference", false, err.clone(), &mut steps, &mut mark);
            fail(steps, format!("Inference failed: {err}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::testing;

    /// The fake llama.cpp, after something else, in sh and in cmd.
    fn check(name: &str, sh: &str, cmd: &str) -> HealthCheckResult {
        let fake = testing::fake_llama().display().to_string();
        let path = std::env::temp_dir().join(format!("lb-health-{name}-{}", std::process::id()));
        let path = testing::script(&path, &format!("{sh}\nexec '{fake}' \"$@\""), &format!("{cmd}\n\"{fake}\" %*"));
        let binary = BinaryInfo {
            path: path.to_string_lossy().into_owned(),
            kind: "llama-server".into(),
            argv_prefix: vec![],
            version: "test".into(),
            flags: vec![],
            flag_docs: vec![],
            flash_attn_style: "bare".into(),
            devices: vec![],
            processor_only: false,
            label: "test".into(),
        };
        let result = run_health_check(&binary, "/fake/model.gguf", 0);
        let _ = std::fs::remove_file(path);
        result
    }

    /// 512 KiB on each pipe, many times what one holds.
    #[test]
    fn a_server_that_prints_a_lot_still_starts() {
        let noise = "head -c 524288 /dev/zero | tr '\\0' x; head -c 524288 /dev/zero | tr '\\0' x >&2";
        let result = check("noisy", noise, r#"node -e "for (const to of [process.stdout, process.stderr]) to.write('x'.repeat(524288))""#);
        assert!(result.steps.iter().any(|s| s.step == "ready" && s.ok), "{:?}", result.error);
    }

    #[test]
    fn a_server_that_exits_says_what_it_printed() {
        let result = check("exits", "echo 'unknown model architecture' >&2; exit 3", "echo unknown model architecture>&2\nexit /b 3");
        assert!(!result.ok);
        assert!(result.steps.iter().any(|s| s.step == "load" && s.detail.contains("unknown model architecture")));
        assert!(result.error.unwrap().contains('3'));
    }
}
