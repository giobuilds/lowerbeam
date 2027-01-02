mod approval;
mod atomic;
mod bench;
mod bridge;
mod calculator;
mod date_time;
mod capability;
mod cli;
mod chat_stream;
mod commands;
mod context_menu;
mod conversations;
mod decide;
mod dictation;
mod documents;
mod edit_match;
mod erase;
mod evidence;
mod fit;
mod gguf;
mod gpu;
mod graphics;
mod headless;
mod health;
mod hybrid;
mod hf;
mod instance;
mod llama_manage;
mod library;
mod library_docs;
mod llama_release;
mod llama_update;
mod local;
mod logs;
mod measure;
mod memory_note;
mod frame;
mod models;
mod moe_fit;
mod nav;
mod network;
mod office;
mod outline;
mod passages;
mod paths;
mod pdf_page;
mod platform;
mod probe;
mod process;
mod profiles;
mod project_git;
mod project_notes;
mod recorder;
mod repeat_guard;
mod repo_map;
mod sandbox;
mod text_tools;
mod slots;
mod snapshot;
mod speculation;
mod spec_measure;
mod speed;
mod start_last;
mod effort;
mod store;
mod quit;
mod runtime;
mod settings;
mod setup;
mod shared_profiles;
mod supervisor;
mod types;
mod vram_planner;
mod web;
mod grant;
mod mcp;
mod mcp_http;
mod mcp_package;
mod mcp_schema;
mod work_check;
mod workspace;
mod updater;
mod coding;
mod phase5;
mod commands_phase5;
mod diagnostics;

#[cfg(test)]
mod lifecycle_it;
mod test_summary;

use std::sync::{Arc, Mutex, OnceLock};

use bridge::shell_info;
use commands::apply_theme;
use nav::allow_navigation;
use platform::{console, memory, migrate, pdf, perms, signals};
use network::NetworkGate;
use profiles::ProfileStore;
use quit::QuitHooks;
use runtime::Runtime;
use settings::SettingsStore;
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};
use tauri::window::{Effect, EffectsBuilder};
use tauri::{Emitter, Manager, RunEvent};

pub struct AppState {
    pub settings: std::sync::Arc<SettingsStore>,
    pub profiles: std::sync::Arc<ProfileStore>,
    pub network: Arc<NetworkGate>,
    pub quit: QuitHooks,
    pub zoom: Mutex<f64>,
    pub runtime: OnceLock<std::sync::Arc<Runtime>>,
    /// Set when this start deleted all app data: what it could not delete.
    pub erased: Option<Vec<String>>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    // Help and a bad invocation come first, before the data folder is touched
    // or the lock is taken, so they work while the app is open.
    let command = cli::parse_cli(&args);
    if matches!(command, cli::Cli::Help(_) | cli::Cli::Error { .. } | cli::Cli::Run(_) | cli::Cli::Serve(_)) {
        console::use_the_terminal();
    }
    match &command {
        cli::Cli::Help(which) => {
            println!("{}", cli::help_for(*which));
            std::process::exit(0);
        }
        cli::Cli::Error { message, command } => {
            eprintln!("{message}");
            match command {
                Some(which) => eprintln!("{}", cli::help_for(*which)),
                None => eprintln!("{}\n\n{}", cli::run_help(), cli::serve_help()),
            }
            std::process::exit(2);
        }
        _ => {}
    }
    let headless = matches!(command, cli::Cli::Run(_) | cli::Cli::Serve(_));

    let data_dir = paths::data_dir();
    if let Err(err) = paths::prepare_data_dir(&data_dir) {
        eprintln!("could not create the data folder: {err}");
        std::process::exit(1);
    }

    if headless {
        instance::set_headless();
    }
    let lock = match instance::acquire(&data_dir, &args) {
        instance::Acquire::Primary(lock) => lock,
        instance::Acquire::Secondary { code } => std::process::exit(code),
    };

    // Before anything is opened, so nothing can write it back.
    let erased = erase::if_asked(&data_dir, &erase::outside_data_dir());
    for path in erased.iter().flatten() {
        eprintln!("could not delete {path}");
    }

    if let Some(from) = migrate::migrate_legacy_user_data(&data_dir) {
        eprintln!("carried settings across from {}", from.display());
    }
    let tightened = atomic::tighten_tree(&data_dir);
    if tightened > 0 {
        eprintln!("made {tightened} file(s) and folder(s) in the app's data private");
    }

    let code = match &command {
        cli::Cli::Serve(serve) => Some(headless::serve_main(serve, &data_dir)),
        cli::Cli::Run(run) => Some(headless::run_main(run, &data_dir)),
        _ => None,
    };
    if let Some(code) = code {
        drop(lock);
        std::process::exit(code);
    }
    let _lock = lock;

    let settings = SettingsStore::open(paths::settings_path(&data_dir));
    let profiles = ProfileStore::open(paths::profiles_path(&data_dir));
    let network = Arc::new(NetworkGate::new(settings.offline()));
    let theme = settings.theme();

    let state = AppState {
        settings: std::sync::Arc::new(settings),
        profiles: std::sync::Arc::new(profiles),
        network,
        quit: QuitHooks::new(),
        zoom: Mutex::new(1.0),
        runtime: OnceLock::new(),
        erased,
    };

    let app = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            shell_info,
            commands::settings_get,
            commands::settings_patch,
            commands::settings_theme,
            commands::settings_set_theme,
            commands::settings_memory,
            commands::settings_set_memory,
            commands::settings_effort,
            commands::settings_set_effort,
            commands::settings_start_last,
            commands::settings_set_start_last,
            commands::network_get,
            commands::network_set_offline,
            commands::profiles_get,
            commands::profiles_list,
            commands::profiles_put,
            commands::profiles_forget,
            commands::profiles_forget_key,
            commands::app_about,
            commands::frame_state,
            commands::frame_act,
            commands::frame_set_look,
            commands::server_status,
            commands::server_last_due,
            commands::server_start,
            commands::server_start_router,
            commands::server_ensure_model,
            commands::server_stop,
            commands::logs_since,
            commands::binary_info,
            commands::binary_list,
            commands::binary_select,
            commands::binary_health_check,
            commands::binary_devices,
            commands::gpu_sensors,
            commands::setup_state,
            commands::setup_done,
            commands::dictation_state,
            commands::dictation_start,
            commands::dictation_stop,
            commands::dictation_cancel,
            commands::dictation_download,
            commands::dictation_cancel_download,
            commands::dictation_remove,
            commands_phase5::documents_state,
            commands_phase5::documents_choose,
            commands_phase5::documents_forget,
            commands_phase5::documents_open,
            commands_phase5::documents_next_pdf,
            commands_phase5::documents_pdf_text,
            commands::graphics_state,
            commands::graphics_test,
            commands::graphics_use,
            commands::graphics_cancel,
            commands::official_managed,
            commands::official_bundled,
            commands::official_install,
            commands::official_cancel,
            commands::official_open,
            commands::official_remove,
            commands::official_pick,
            commands::models_list,
            commands::models_rescan,
            commands::models_fit,
            commands::models_plan,
            commands::models_plan_router,
            commands::machine_profile,
            commands::models_remove,
            commands::downloads_search,
            commands::downloads_files,
            commands::downloads_fit,
            commands::downloads_look,
            commands::downloads_start,
            commands::downloads_cancel,
            commands::downloads_forget,
            commands::downloads_clear_finished,
            commands::downloads_list,
            commands::chat_list,
            commands::chat_get,
            commands::chat_create,
            commands::chat_save,
            commands::chat_remove,
            commands::chat_search,
            commands::chat_export,
            commands::chat_ask,
            commands::chat_save_file,
            commands::chat_save_pdf,
            commands::chat_stream_start,
            commands::chat_stream_abort,
            commands_phase5::mcp_list,
            commands_phase5::mcp_save,
            commands_phase5::mcp_check_update,
            commands_phase5::mcp_update,
            commands_phase5::tools_list,
            commands_phase5::tools_run,
            commands_phase5::search_get_backend,
            commands_phase5::search_set_backend,
            commands_phase5::coding_pick_project,
            commands_phase5::coding_pick_read_root,
            commands_phase5::coding_start,
            commands_phase5::coding_cancel,
            commands_phase5::coding_compact,
            commands_phase5::coding_decide,
            commands_phase5::coding_list,
            commands_phase5::coding_get,
            commands_phase5::coding_changes,
            commands_phase5::coding_apply,
            commands_phase5::coding_git,
            commands_phase5::coding_undo,
            commands_phase5::coding_discard,
            commands_phase5::coding_remove,
            commands_phase5::coding_sandbox,
            commands_phase5::coding_capability,
            commands_phase5::coding_capability_of,
            commands_phase5::coding_evidence,
            commands_phase5::coding_check_baseline,
            commands_phase5::coding_measure,
            commands_phase5::coding_cancel_measure,
            commands_phase5::coding_measure_state,
            commands_phase5::update_state,
            commands_phase5::update_check,
            commands_phase5::update_set_enabled,
            commands_phase5::local_api_get,
            commands_phase5::local_api_set,
            commands_phase5::local_api_lan_addresses,
            commands_phase5::presets_list,
            commands_phase5::presets_save,
            commands_phase5::dialog_pick_model_file,
            commands_phase5::dialog_pick_model_dir,
            commands_phase5::data_usage,
            commands_phase5::data_delete_runs,
            commands_phase5::data_delete_conversations,
            commands_phase5::data_set_retention,
            commands_phase5::data_delete_all,
            commands_phase5::data_erased,
            commands_phase5::slots_prepare,
            commands_phase5::slots_leave,
            commands_phase5::slots_report,
            commands_phase5::bench_start,
            commands_phase5::bench_cancel,
            commands_phase5::bench_state,
            commands_phase5::reader_open,
            commands_phase5::reader_open_external,
            commands_phase5::official_update,
            commands_phase5::official_set_update,
            commands_phase5::official_install_update,
            commands_phase5::official_restore_update,
            commands_phase5::models_measure_speculation,
            commands_phase5::profiles_shared,
            commands_phase5::profiles_confirm,
        ])
        .setup(move |app| {
            instance::bind_app(app.handle().clone());

            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or("tauri.conf.json is missing the main window")?;

            let mut builder = WebviewWindowBuilder::from_config(app.handle(), &config)?.decorations(false);
            if platform::desktop::mica() {
                builder = builder.transparent(true).effects(EffectsBuilder::new().effect(Effect::Mica).build());
            }
            let window = builder
                .on_navigation(|url| allow_navigation(url))
                .on_new_window(|url, _features| {
                    // window.open and target=_blank must not spawn a second
                    // Lowerbeam window holding the same page.
                    let _ = allow_navigation(&url);
                    NewWindowResponse::Deny
                })
                .build()?;
            apply_theme(&window, &theme);
            context_menu::trim(&window);

            let app_network = app.handle().clone();
            app.state::<AppState>().network.set_listener(std::sync::Arc::new(move |view| {
                let _ = app_network.emit("network:changed", view);
            }));

            let runtime = std::sync::Arc::new(Runtime::boot(
                paths::data_dir(),
                app.state::<AppState>().settings.clone(),
                app.handle().clone(),
                &app.state::<AppState>().network,
                app.state::<AppState>().profiles.clone(),
            ));
            let _ = app.state::<AppState>().runtime.set(runtime.clone());

            // The day's llama.cpp check: asks at most once a day, only while it
            // is on and the managed build is selected, and never offline.
            let schedule = app.handle().clone();
            // Lowerbeam's own: after start, then every six hours. One that was
            // off or offline when it came round is asked as soon as it can be.
            let mut asked: Option<std::time::Instant> = None;
            std::thread::spawn(move || loop {
                if asked.is_none_or(|at| at.elapsed() >= updater::CHECK_EVERY) {
                    if let Some(state) = schedule.try_state::<AppState>() {
                        if let Some(runtime) = state.runtime.get().cloned() {
                            runtime.updater.set_offline(state.network.is_offline());
                            if runtime.updater.may_check() {
                                let _ = schedule.emit("update:changed", runtime.check_app_update(&state.network));
                                asked = Some(std::time::Instant::now());
                            }
                        }
                    }
                }
                if let (Some(state), Some(runtime)) = (schedule.try_state::<AppState>(), schedule.try_state::<AppState>().and_then(|s| s.runtime.get().cloned())) {
                    if runtime.check_llama_update(&state.settings, &state.network) != llama_update::Outcome::Skipped {
                        let _ = schedule.emit("official:update", runtime.llama_update_view(&state.settings));
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(600));
            });

            let handle = app.handle().clone();
            app.state::<AppState>().quit.register(move || {
                if let Some(runtime) = handle.try_state::<AppState>().and_then(|state| state.runtime.get().cloned()) {
                    process::HELPERS.end();
                    runtime.shutdown();
                }
                instance::release();
            });
            let handle = app.handle().clone();
            if let Err(err) = signals::quit_on_signal(move || handle.exit(0)) {
                eprintln!("could not watch for signals: {err}");
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Lowerbeam");

    app.run(|app, event| {
        match event {
            RunEvent::ExitRequested { .. } | RunEvent::Exit => {
                app.state::<AppState>().quit.run_once();
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod threading_tests {
    /// A plain `#[tauri::command]` runs on the thread that paints the window.
    /// Loading a model, measuring its fit or running the health check can take
    /// seconds to minutes, and the window froze for all of it. Every command
    /// has to be declared `#[tauri::command(async)]` so it runs off that thread.
    #[test]
    fn no_command_runs_on_the_window_thread() {
        for (file, source) in [
            ("commands.rs", include_str!("commands.rs")),
            ("commands_phase5.rs", include_str!("commands_phase5.rs")),
            ("bridge.rs", include_str!("bridge.rs")),
        ] {
            for (index, line) in source.lines().enumerate() {
                assert!(
                    line.trim() != "#[tauri::command]",
                    "{file}:{} is a command on the window thread; use #[tauri::command(async)]",
                    index + 1
                );
            }
        }
    }

    /// The commands that stay on an async worker: they read or write what the
    /// app already holds, or start work that runs elsewhere. A new plain
    /// command is either as quick as these and named here, or an `async fn`
    /// that goes through `blocking` or `off_runtime`.
    const QUICK: &[&str] = &[
        "app_about", "bench_cancel", "bench_state", "binary_info", "binary_list", "chat_create", "chat_get", "chat_list",
        "chat_remove", "chat_save", "chat_search", "chat_stream_abort", "chat_stream_start", "coding_cancel",
        "coding_cancel_measure", "coding_compact", "coding_decide", "coding_get", "coding_list", "coding_measure_state", "data_erased",
        "dictation_cancel", "dictation_cancel_download", "dictation_download", "dictation_state", "dictation_stop", "documents_state", "downloads_cancel",
        "downloads_clear_finished", "downloads_forget", "downloads_list", "frame_act", "frame_set_look", "frame_state", "graphics_cancel", "local_api_get", "local_api_set", "logs_since",
        "mcp_list", "network_get", "network_set_offline", "official_bundled", "official_cancel", "official_managed", "official_open",
        "official_update", "presets_list", "presets_save", "profiles_forget", "profiles_forget_key", "profiles_get",
        "profiles_list", "profiles_put",
        "reader_open_external", "search_get_backend",
        "search_set_backend", "server_last_due", "server_status", "settings_effort", "settings_get", "settings_memory", "settings_patch", "settings_set_effort", "settings_set_memory",
        "settings_set_start_last", "settings_set_theme", "settings_start_last", "settings_theme", "setup_done", "shell_info", "tools_list", "update_state",
    ];

    #[test]
    fn a_command_that_can_block_runs_on_the_blocking_pool() {
        let mut quick = Vec::new();
        for source in [include_str!("commands.rs"), include_str!("commands_phase5.rs"), include_str!("bridge.rs")] {
            let lines: Vec<&str> = source.lines().collect();
            for (index, _) in lines.iter().enumerate().filter(|(_, line)| line.trim().starts_with("#[tauri::command")) {
                let declared = lines[index + 1..].iter().find(|line| line.contains("fn ")).unwrap();
                if let Some(rest) = declared.trim().strip_prefix("pub fn ") {
                    quick.push(rest.split(['(', '<']).next().unwrap().to_string());
                }
            }
        }
        quick.sort();
        assert_eq!(quick, QUICK, "a plain command runs on an async worker: use `blocking`, or name it in QUICK if it only touches memory or a small file");
    }

    /// Tauri refuses a command that is registered but not declared and allowed,
    /// and only when the window calls it.
    #[test]
    fn every_registered_command_may_be_called_by_the_window() {
        let source = include_str!("lib.rs");
        let list = source.split_once("generate_handler![").unwrap().1.split_once(']').unwrap().0;
        let allowed = include_str!("../capabilities/default.json");
        let declared = include_str!("../build.rs");
        let commands: Vec<&str> = list.split(',').filter_map(|line| line.trim().rsplit("::").next()).filter(|name| !name.is_empty()).collect();
        assert!(commands.len() > 100, "{commands:?}");
        let missing: Vec<&&str> = commands
            .iter()
            .filter(|name| !declared.contains(&format!("\"{name}\"")) || !allowed.contains(&format!("\"allow-{}\"", name.replace('_', "-"))))
            .collect();
        assert!(missing.is_empty(), "add these to build.rs and capabilities/default.json: {missing:?}");
    }

    /// Answers every request with `body`, on loopback.
    fn json_server(body: &'static str) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 8192];
                let _ = stream.read(&mut buf);
                let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
            }
        });
        url
    }

    /// Run `work` the way a command does: awaited on the app's async runtime,
    /// done on its blocking pool.
    fn as_a_command_does<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        tauri::async_runtime::block_on(async { tauri::async_runtime::spawn(crate::commands::off_runtime(work)).await.unwrap() })
    }

    #[test]
    fn every_blocking_http_client_works_from_a_command() {
        let searx = json_server(r#"{"results":[{"url":"https://example.com/a","title":"A","content":"text"}]}"#);
        let found = as_a_command_does(move || {
            let gate = crate::network::NetworkGate::new(false);
            Ok(crate::phase5::run_builtin("web_search", &serde_json::json!({ "query": "q" }), &gate, &searx))
        });
        assert_eq!(found.unwrap()["ok"], true);

        let feed = json_server(r#"{"tag_name":"v9.9.9"}"#);
        assert_eq!(as_a_command_does(move || crate::updater::fetch_latest(&feed)).unwrap()["tag_name"], "v9.9.9");

        let list = json_server(r#"{"profiles":[1]}"#);
        assert_eq!(as_a_command_does(move || crate::shared_profiles::fetch(&list)).unwrap()["profiles"][0], 1);

        let github = json_server(r#"{"assets":[]}"#);
        let resolved = as_a_command_does(move || {
            let mut client = crate::llama_release::ReleaseClient::github(Default::default(), Default::default());
            client.api_origin = github;
            client.allow_private = true;
            client.resolve("cpu", "pinned").map(|asset| asset.tag)
        });
        // It read the answer: only then can it say what the release lacks.
        let refused = resolved.unwrap_err();
        assert!(refused.contains("no nightly-tag.txt"), "{refused}");

        let mcp = json_server(r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[{"name":"say","inputSchema":{}}],"content":[{"type":"text","text":"hello"}]}}"#);
        let called = as_a_command_does(move || {
            let config = serde_json::from_value(serde_json::json!({ "id": "m", "name": "M", "command": mcp, "enabled": true })).unwrap();
            let server = std::sync::Arc::new(crate::mcp::McpServer::new(config));
            server.start(false)?;
            Ok(server.call("m__say", &serde_json::json!({})))
        });
        assert!(called.unwrap().content.contains("hello"));
    }

    /// What the test above is worth: the same call made directly on a worker
    /// is the panic. reqwest only checks in a debug build.
    #[cfg(debug_assertions)]
    #[test]
    fn a_blocking_http_client_on_an_async_worker_panics() {
        let feed = json_server("{}");
        let direct = tauri::async_runtime::block_on(async { tauri::async_runtime::spawn(async move { crate::updater::fetch_latest(&feed) }).await });
        assert!(direct.is_err());
    }
}
