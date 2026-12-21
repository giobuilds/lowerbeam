#![cfg(test)]

use crate::local::probe_health;
use crate::supervisor::{is_alive, Supervisor};
use crate::types::{BinaryInfo, LaunchConfig};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn fixture() -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("tests/fixtures/fake-llama.sh");
    let mut perms = fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).unwrap();
    path
}

fn binary(path: &str) -> BinaryInfo {
    BinaryInfo {
        path: path.into(),
        kind: "unified".into(),
        argv_prefix: vec!["serve".into()],
        version: "test".into(),
        flags: vec!["--flash-attn".into(), "--fit".into()],
        flag_docs: vec![],
        flash_attn_style: "value".into(),
        devices: vec![],
        label: "test".into(),
    }
}

fn launch(model: &str) -> LaunchConfig {
    LaunchConfig {
        model_path: model.into(),
        auto_fit: false,
        gpu_layers: 0,
        context_size: 256,
        flash_attn: false,
        no_warmup: true,
        cache_type_k: "f16".into(),
        cache_type_v: "f16".into(),
        parallel: 1,
        threads: -1,
        cpu_moe_layers: 0,
        mmproj_path: None,
        alias: None,
        extra_args: String::new(),
        speculative: None,
        draft_model_path: None,
        mmproj_offload: None,
        embed: false,
    }
}

#[test]
fn spawn_probe_stop_leaves_no_orphan() {
    let bin = fixture();
    let dir = std::env::temp_dir().join(format!("lb-life-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    let supervisor = Supervisor::new(
        binary(&bin.to_string_lossy()),
        dir.join("server.json"),
        Arc::new(|_| {}),
        Arc::new(|| {}),
    );
    supervisor
        .start(launch("/fake/model.gguf"), Default::default())
        .expect("start");
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = supervisor.status();
        if status.phase == "ready" {
            break;
        }
        if status.phase == "crashed" {
            panic!("crashed: {:?} logs={:?}", status.error, supervisor.logs_since(0));
        }
        if Instant::now() > deadline {
            panic!("timeout in {} logs={:?}", status.phase, supervisor.logs_since(0));
        }
        thread::sleep(Duration::from_millis(50));
    }
    let status = supervisor.status();
    let pid = status.pid.expect("pid");
    let port = status.port.expect("port");
    assert!(probe_health(&format!("http://127.0.0.1:{port}")));
    supervisor.stop().expect("stop");
    thread::sleep(Duration::from_millis(200));
    assert_eq!(supervisor.status().phase, "stopped");
    assert!(!is_alive(pid), "llama-server pid {pid} is still alive");
    let _ = fs::remove_dir_all(dir);
}
