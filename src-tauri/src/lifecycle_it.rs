#![cfg(all(test, unix))]

use crate::local::probe_health;
use crate::process::is_alive;
use crate::supervisor::Supervisor;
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

fn supervisor(name: &str, on_status: crate::supervisor::StatusHook) -> (Supervisor, PathBuf) {
    let dir = std::env::temp_dir().join(format!("lb-{name}-{}", std::process::id()));
    let _ = fs::create_dir_all(&dir);
    (Supervisor::new(binary(&fixture().to_string_lossy()), dir.join("server.json"), on_status, Arc::new(|| {})), dir)
}

fn wait_ready(supervisor: &Supervisor) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while supervisor.status().phase != "ready" {
        assert!(Instant::now() < deadline, "not ready: {:?}", supervisor.status());
        thread::sleep(Duration::from_millis(30));
    }
}

/// Stop found no process yet and said stopped, and then the process appeared.
#[test]
fn stop_pressed_before_the_process_exists_holds() {
    let slot: Arc<std::sync::OnceLock<Arc<Supervisor>>> = Default::default();
    let seen = slot.clone();
    let (server, dir) = supervisor(
        "stop-early",
        Arc::new(move |status| {
            if status.phase == "starting" && status.pid.is_none() {
                seen.get().unwrap().stop().unwrap();
            }
        }),
    );
    let server = Arc::new(server);
    let _ = slot.set(server.clone());
    let status = server.start(launch("/fake/model.gguf"), Default::default()).unwrap();
    assert_eq!((status.phase.as_str(), status.pid), ("stopped", None));
    // Pressed while the launch was still being planned.
    let since = server.stops();
    server.stop().unwrap();
    assert_eq!(server.start_since(launch("/fake/model.gguf"), Default::default(), since).unwrap().phase, "stopped");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(server.status().phase, "stopped");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn two_starts_at_once_make_one_server() {
    let slot: Arc<std::sync::OnceLock<Arc<Supervisor>>> = Default::default();
    let seen = slot.clone();
    let refused = Arc::new(std::sync::Mutex::new(None));
    let second = refused.clone();
    let (server, dir) = supervisor(
        "start-twice",
        Arc::new(move |status| {
            if status.phase == "starting" && second.lock().unwrap().is_none() {
                *second.lock().unwrap() = Some(Err("asking".into()));
                let answer = seen.get().unwrap().start(launch("/fake/model.gguf"), Default::default());
                *second.lock().unwrap() = Some(answer.map(|_| ()));
            }
        }),
    );
    let server = Arc::new(server);
    let _ = slot.set(server.clone());
    server.start(launch("/fake/model.gguf"), Default::default()).unwrap();
    assert_eq!(*refused.lock().unwrap(), Some(Err("A server is already running. Stop it first.".to_string())));
    wait_ready(&server);
    server.shutdown();
    // Nothing starts once the app is quitting.
    assert!(server.start(launch("/fake/model.gguf"), Default::default()).unwrap().pid.is_none());
    let _ = fs::remove_dir_all(dir);
}

/// Every model used to be reported unloaded, with no window and no tools.
#[test]
fn a_router_loads_the_model_asked_for_and_reads_it() {
    let (server, dir) = supervisor("router", Arc::new(|_| {}));
    let models = ["/m/tools.gguf", "/m/plain model.gguf", "/m/bad.gguf"].map(launch).to_vec();
    server.start_router(crate::types::RouterLaunch { models, models_max: 1 }, Default::default(), 0).unwrap();
    wait_ready(&server);
    let got = server.ensure_loaded(Some("tools".into())).unwrap();
    assert_eq!((got.state.as_str(), got.context_per_slot, got.supports_tools), ("loaded", Some(1005), true));
    let got = server.ensure_loaded(Some("plain model".into())).unwrap();
    assert_eq!((got.state.as_str(), got.context_per_slot, got.supports_tools), ("loaded", Some(1011), false));
    // The first was pushed out, and is loaded again rather than taken as it was.
    assert_eq!(server.status().router.unwrap().models[0].state, "unloaded");
    assert_eq!(server.ensure_loaded(Some("tools".into())).unwrap().state, "loaded");
    assert!(server.ensure_loaded(Some("bad".into())).unwrap_err().contains("failed to load"));
    assert!(server.ensure_loaded(Some("gone".into())).is_err());
    server.stop().unwrap();
    let _ = fs::remove_dir_all(dir);
}
