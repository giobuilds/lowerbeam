//! End-to-end binary health check, matching Electron's `health.ts`.

use crate::local::{http_post_json, probe_health};
use crate::logs::now_ms;
use crate::supervisor::{is_alive, kill_group, pick_free_port};
use crate::types::{BinaryInfo, HealthCheckResult, HealthStep};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    let mut cmd = Command::new(&binary.path);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => return fail(steps, err.to_string()),
    };
    let pid = child.id();
    record("spawn", true, format!("pid {pid} on port {port}"), &mut steps, &mut mark);

    let stop = |pid: u32| {
        kill_group(pid, libc::SIGKILL);
    };

    let deadline = Instant::now() + Duration::from_secs(120);
    let mut ready = false;
    while Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            record("load", false, "exited during load".into(), &mut steps, &mut mark);
            return fail(steps, "The binary exited during load.".into());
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
        record("ready", false, "timeout".into(), &mut steps, &mut mark);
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
