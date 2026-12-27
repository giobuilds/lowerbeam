//! Phase 5 Tauri commands: MCP, coding, updater, tools, and the remaining bridge.

use crate::commands::{blocking, err, off_runtime, ok};
use crate::mcp::{parse_configs, ToolResult};
use crate::phase5;
use crate::AppState;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};

fn runtime(state: &AppState) -> Result<std::sync::Arc<crate::runtime::Runtime>, String> {
    state
        .runtime
        .get()
        .cloned()
        .ok_or_else(|| "The server runtime is not ready.".to_string())
}

fn from_result<T: serde::Serialize>(result: Result<T, String>) -> Value {
    match result {
        Ok(value) => ok(value),
        Err(error) => err(error),
    }
}

fn snapshot(runtime: &crate::runtime::Runtime) -> Value {
    json!({ "configs": runtime.mcp.configs(), "states": runtime.mcp.states() })
}

#[tauri::command(async)]
pub fn mcp_list(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| snapshot(&runtime)))
}

#[tauri::command(async)]
pub async fn mcp_save(app: AppHandle, servers: Value) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let configs = parse_configs(&servers)?;
            state.settings.patch(&json!({ "mcpServers": configs }))?;
            runtime.mcp.apply_wait(configs, state.network.is_offline());
            let snap = snapshot(&runtime);
            let _ = app.emit("mcp:changed", &snap);
            Ok(snap)
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn tools_list(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let mut tools = phase5::builtin_tools();
        for tool in runtime.mcp.tools() {
            tools.push(serde_json::to_value(tool).unwrap_or(Value::Null));
        }
        tools
    }))
}

#[tauri::command(async)]
pub async fn tools_run(app: AppHandle, name: String, args: Value, confirmed: Option<bool>) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            if runtime.mcp.owns(&name) {
                if confirmed != Some(true) {
                    return Ok(json!({
                        "ok": false,
                        "summary": "Not run",
                        "content": format!("The call to {name} was not confirmed, so it was not run.")
                    }));
                }
                let result: ToolResult = runtime.mcp.call(&name, &args);
                return Ok(serde_json::to_value(result).unwrap_or(Value::Null));
            }
            let searxng = state
                .settings
                .current()
                .get("searxngUrl")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            Ok(phase5::run_builtin(&name, &args, &state.network, &searxng))
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn search_get_backend(state: State<AppState>) -> Value {
    ok(state.settings.current().get("searxngUrl").cloned().unwrap_or(json!("")))
}

#[tauri::command(async)]
pub fn search_set_backend(state: State<AppState>, url: String) -> Value {
    let url = url.trim().to_string();
    if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
        return err("Enter a full http or https address.");
    }
    from_result(state.settings.patch(&json!({ "searxngUrl": url })).map(|_| json!(url)))
}

#[tauri::command(async)]
pub async fn coding_pick_project(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        let dir = phase5::pick_directory("Choose the project the model may read");
        if let Some(dir) = &dir {
            let _ = state.settings.patch(&json!({ "lastProject": dir }));
        }
        ok(dir)
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_pick_read_root(app: AppHandle) -> Value {
    blocking(app, move |_, _| {
        ok(phase5::pick_directory("Choose a folder the run may also read"))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_start(state: State<'_, AppState>, req: Value) -> Result<Value, String> {
    let runtime = match runtime(&state) {
        Ok(runtime) => runtime,
        Err(error) => return Ok(err(error)),
    };
    let settings = state.settings.clone();
    Ok(from_result(off_runtime(move || {
        let mut req: crate::coding::CodingStartRequest = serde_json::from_value(req).map_err(|e| e.to_string())?;
        runtime.prepare_speculation(
            &settings,
            crate::speculation::Task::for_coding_mode(&req.mode),
        )?;
        let status = runtime.supervisor.status();
        if status.phase != "ready" {
            return Err("Start a model on the Server tab first: a coding run needs one loaded.".into());
        }
        let port = status.port.ok_or("The server has no port.")?;
        let served = runtime.supervisor.ensure_loaded(req.model.clone())?;
        req.context_window = served.context_per_slot;
        // A router knows its models by id, and needs it with every request.
        let model = if status.router.is_some() {
            served.id.clone()
        } else {
            served.model_path.rsplit('/').next().unwrap_or("model").to_string()
        };
        let (run, identity) = runtime.coding.start(
            req.clone(),
            format!("http://127.0.0.1:{port}"),
            status.api_key.clone(),
            model,
            Some(&served.model_path),
        )?;
        let _ = settings.patch(&json!({ "lastProject": run.project_root }));
        Ok(json!({ "run": run, "identity": identity }))
    }).await))
}

fn coding_id(state: &AppState, run_id: &str, identity: Option<String>) -> Result<std::sync::Arc<crate::runtime::Runtime>, String> {
    let runtime = runtime(state)?;
    runtime.coding.authorise(run_id, identity.as_deref())?;
    Ok(runtime)
}

#[tauri::command(async)]
pub fn coding_cancel(state: State<AppState>, run_id: String, identity: Option<String>) -> Value {
    from_result(coding_id(&state, &run_id, identity).map(|runtime| {
        runtime.coding.cancel(&run_id);
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn coding_list(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let runs = runtime.coding.list();
        let ids: Vec<String> = runs.iter().map(|run| run.id.clone()).collect();
        json!({
            "runs": runs,
            "lastProject": state.settings.current().get("lastProject").cloned().unwrap_or(Value::Null),
            "identities": runtime.coding.identities_for(&ids)
        })
    }))
}

#[tauri::command(async)]
pub fn coding_get(state: State<AppState>, run_id: String, identity: Option<String>) -> Value {
    from_result(coding_id(&state, &run_id, identity).map(|runtime| runtime.coding.events(&run_id)))
}

#[tauri::command(async)]
pub async fn coding_changes(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| runtime.coding.changes(&run_id)))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_apply(app: AppHandle, run_id: String, identity: Option<String>, options: Option<Value>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| {
            let options = match options {
                Some(options) => serde_json::from_value(options).map_err(|e| format!("The apply options are not valid: {e}"))?,
                None => crate::coding::ApplyOptions::default(),
            };
            runtime.coding.apply(&run_id, options)
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_git(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| runtime.coding.git(&run_id)))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_undo(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| runtime.coding.undo(&run_id)))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_discard(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| {
            runtime.coding.discard(&run_id)?;
            Ok(Value::Null)
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_remove(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| {
            runtime.coding.remove(&run_id)?;
            Ok(Value::Null)
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_sandbox(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| runtime.coding.sandbox()))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_capability(app: AppHandle, model: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| {
            let status = runtime.supervisor.status();
            // In a router, the model the tab picked: its file is known before it is loaded.
            let served = if status.phase == "ready" { crate::capability::served_model(&status, model.as_deref()) } else { None };
            runtime.coding.capability(served.map(|served| (served.path, served.context_per_slot)))
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_capability_of(app: AppHandle, model_path: String) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| runtime.coding.capability_of(&model_path)))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_evidence(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).map(|runtime| runtime.coding.evidence(&run_id)))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_check_baseline(app: AppHandle, run_id: String, identity: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result(coding_id(&state, &run_id, identity).and_then(|runtime| runtime.coding.check_baseline(&run_id)))
    })
    .await
}

#[tauri::command(async)]
pub async fn coding_measure(app: AppHandle, model: Option<String>) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let status = runtime.supervisor.status();
            let port = status.port.filter(|_| status.phase == "ready").ok_or("Start a model on the Server tab first: a measurement needs one loaded.")?;
            let served = crate::capability::served_model(&status, model.as_deref()).ok_or("No model is loaded.")?;
            let config = status.config.clone().ok_or("The launch this model runs under is not known.")?;
            runtime.coding.measure(crate::coding::MeasureOn {
                base_url: format!("http://127.0.0.1:{port}"),
                api_key: status.api_key.clone(),
                context: served.context_per_slot.filter(|n| *n > 0).unwrap_or(config.context_size),
                supports_tools: served.supports_tools,
                model_path: served.path,
                build: runtime.supervisor.binary_info().version,
                launch: crate::measure::launch_of(&config),
            })
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn coding_cancel_measure(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.coding.cancel_measure()))
}

#[tauri::command(async)]
pub fn coding_measure_state(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.coding.measure_state()))
}

#[tauri::command(async)]
pub fn update_state(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.updater.state()))
}

#[tauri::command(async)]
pub async fn update_check(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| {
            runtime.updater.set_offline(state.network.is_offline());
            runtime.updater.check()
        }))
    })
    .await
}

#[tauri::command(async)]
pub fn update_restart(state: State<AppState>) -> Value {
    from_result(runtime(&state).and_then(|runtime| {
        runtime.updater.restart()?;
        Ok(Value::Null)
    }))
}

#[tauri::command(async)]
pub async fn update_set_enabled(app: AppHandle, on: bool) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            state.settings.patch(&json!({ "updateChecks": on }))?;
            runtime.updater.set_enabled(on);
            if on {
                runtime.updater.set_offline(state.network.is_offline());
                Ok(runtime.updater.check())
            } else {
                Ok(runtime.updater.state())
            }
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn local_api_get(state: State<AppState>) -> Value {
    ok(state.settings.current().get("localApi").cloned().unwrap_or(json!({
        "port": null, "apiKey": "", "lan": false
    })))
}

#[tauri::command(async)]
pub fn local_api_set(state: State<AppState>, api: Value) -> Value {
    from_result(state.settings.patch(&json!({ "localApi": api })).map(|settings| settings.get("localApi").cloned().unwrap_or(Value::Null)))
}

#[tauri::command(async)]
pub async fn local_api_lan_addresses(app: AppHandle) -> Value {
    blocking(app, move |_, _| {
        ok(phase5::lan_addresses())
    })
    .await
}

#[tauri::command(async)]
pub fn presets_list(state: State<AppState>) -> Value {
    ok(state.settings.current().get("promptPresets").cloned().unwrap_or(json!([])))
}

#[tauri::command(async)]
pub fn presets_save(state: State<AppState>, presets: Value) -> Value {
    from_result(state.settings.patch(&json!({ "promptPresets": presets })).map(|settings| {
        settings.get("promptPresets").cloned().unwrap_or(json!([]))
    }))
}

#[tauri::command(async)]
pub async fn dialog_pick_model_file(app: AppHandle) -> Value {
    blocking(app, move |_, _| {
        ok(phase5::pick_gguf())
    })
    .await
}

#[tauri::command(async)]
pub async fn dialog_pick_model_dir(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        let dir = phase5::pick_directory("Add a folder to scan for GGUF models");
        if let Some(dir) = &dir {
            let mut dirs = state
                .settings
                .current()
                .get("modelDirs")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !dirs.iter().any(|item| item.as_str() == Some(dir)) {
                dirs.push(json!(dir));
                let _ = state.settings.patch(&json!({ "modelDirs": dirs }));
            }
        }
        ok(dir)
    })
    .await
}

#[tauri::command(async)]
pub async fn data_usage(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| {
            let days = state.settings.current().get("retentionDays").and_then(Value::as_u64);
            let mut usage = phase5::data_usage(&runtime.data_dir, days);
            usage["slots"] = runtime.slots.usage();
            usage
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn data_delete_runs(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| {
            runtime.coding.delete_all()?;
            let days = state.settings.current().get("retentionDays").and_then(Value::as_u64);
            let mut usage = phase5::data_usage(&runtime.data_dir, days);
            usage["slots"] = runtime.slots.usage();
            Ok(usage)
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn data_delete_conversations(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| {
            for chat in runtime.conversations.list() {
                if let Some(id) = chat.get("id").and_then(Value::as_str) {
                    let _ = runtime.conversations.remove(id);
                }
            }
            runtime.slots.clear();
            let days = state.settings.current().get("retentionDays").and_then(Value::as_u64);
            let mut usage = phase5::data_usage(&runtime.data_dir, days);
            usage["slots"] = runtime.slots.usage();
            Ok(usage)
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn data_set_retention(app: AppHandle, days: Option<i64>) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            if let Some(days) = days {
                if !(1..=3650).contains(&days) {
                    return Err("Keep runs’ copies for 1 to 3650 days, or always.".into());
                }
                runtime.coding.prune_older_than(days as u64)?;
            }
            state.settings.patch(&json!({ "retentionDays": days }))?;
            let mut usage = phase5::data_usage(&runtime.data_dir, days.map(|d| d as u64));
            usage["slots"] = runtime.slots.usage();
            Ok(usage)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn data_delete_all(app: AppHandle) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            crate::erase::ask(&runtime.data_dir)?;
            // Quits as File > Quit does, which stops the server, downloads,
            // coding runs and MCP servers, then starts again.
            app.request_restart();
            Ok(Value::Null)
        })())
    })
    .await
}

/// Whether this start deleted all app data, and what it could not delete.
#[tauri::command(async)]
pub fn data_erased(state: State<AppState>) -> Value {
    ok(state.erased.as_ref().map(|left| json!({ "left": left })))
}

fn slot_server(runtime: &crate::runtime::Runtime) -> Option<crate::slots::SlotServer> {
    crate::slots::SlotServer::of(&runtime.supervisor.status(), &runtime.supervisor.binary_info().version)
}

// The slot cache makes synchronous reqwest requests and holds its own
// mutex while a save/restore completes. Putting that work directly on
// Tokio's async command worker can panic before Chat even starts streaming.
#[tauri::command(async)]
pub async fn slots_prepare(state: State<'_, AppState>, conversation_id: String) -> Result<Value, String> {
    let runtime = match runtime(&state) {
        Ok(runtime) => runtime,
        Err(error) => return Ok(err(error)),
    };
    Ok(from_result(off_runtime(move || {
        Ok(runtime.slots.prepare(&conversation_id, slot_server(&runtime)))
    }).await))
}

#[tauri::command(async)]
pub async fn slots_leave(state: State<'_, AppState>, conversation_id: String, tokens: Option<f64>) -> Result<Value, String> {
    let runtime = match runtime(&state) {
        Ok(runtime) => runtime,
        Err(error) => return Ok(err(error)),
    };
    Ok(from_result(off_runtime(move || {
        Ok(runtime.slots.leave(&conversation_id, tokens.unwrap_or(0.0) as u32, slot_server(&runtime)))
    }).await))
}

#[tauri::command(async)]
pub async fn slots_report(state: State<'_, AppState>, conversation_id: String, cache_tokens: Option<f64>) -> Result<Value, String> {
    let runtime = match runtime(&state) {
        Ok(runtime) => runtime,
        Err(error) => return Ok(err(error)),
    };
    Ok(from_result(off_runtime(move || {
        runtime.slots.report(&conversation_id, cache_tokens.unwrap_or(0.0) as u64, slot_server(&runtime));
        Ok(Value::Null)
    }).await))
}

#[tauri::command(async)]
pub async fn bench_start(app: AppHandle, request: Value) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            if runtime.supervisor.status().pid.is_some() {
                return Err("Stop the running server before benchmarking — it would skew the results.".into());
            }
            let binary = runtime.supervisor.binary_info();
            let has_gpu = !binary.devices.is_empty();
            let settings = state.settings.clone();
            let measured = runtime.clone();
            runtime.bench.start(
                &binary,
                &request,
                std::sync::Arc::new(move |run| {
                    let _ = app.emit("bench:changed", run);
                }),
                // A benchmark is the most accurate measurement the app takes, and a
                // sweep with -ngl 0 measures the CPU too. Prompt rows are compute-bound
                // and say nothing about how fast weights are read.
                Box::new(move |request, results| {
                    for row in results.iter().filter(|row| row.kind == "generation") {
                        measured.observe_speed(&settings, &request.model_path, row.tokens_per_second, has_gpu && row.gpu_layers != 0);
                    }
                }),
            )
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn bench_cancel(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.bench.cancel();
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn bench_state(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.bench.state()))
}

#[tauri::command(async)]
pub fn reader_open(app: AppHandle, state: State<AppState>, url: String) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let state = runtime.reader.open(&url);
        let _ = app.emit("reader:changed", &state);
        state
    }))
}

#[tauri::command(async)]
pub fn reader_close(app: AppHandle, state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let state = runtime.reader.close();
        let _ = app.emit("reader:changed", &state);
        state
    }))
}

#[tauri::command(async)]
pub fn reader_back(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.reader.back();
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn reader_set_bounds(state: State<AppState>, bounds: Option<Value>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.reader.set_bounds(bounds);
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn reader_open_external(url: String) -> Value {
    from_result(phase5::open_external(&url).map(|_| Value::Null))
}

#[tauri::command(async)]
pub fn reader_decide_held(app: AppHandle, state: State<AppState>, open: bool) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let state = runtime.reader.decide_held(open);
        let _ = app.emit("reader:changed", &state);
        state
    }))
}

#[tauri::command(async)]
pub fn official_update(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.llama_update_view(&state.settings)))
}

#[tauri::command(async)]
pub async fn official_set_update(app: AppHandle, choice: String) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            if choice != "on" && choice != "off" {
                return Err("Choose on or off.".into());
            }
            let runtime = runtime(&state)?;
            state.settings.patch(&json!({ "llamaUpdateCheck": choice == "on" }))?;
            runtime.check_llama_update(&state.settings, &state.network);
            let view = runtime.llama_update_view(&state.settings);
            let _ = app.emit("official:update", &view);
            Ok(view)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn official_install_update(app: AppHandle) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let selection = runtime.install_llama_update(&state.settings, &state.network, &app)?;
            let _ = app.emit("official:update", runtime.llama_update_view(&state.settings));
            Ok(selection)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn official_restore_update(app: AppHandle) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let selection = runtime.restore_llama_update(&state.settings)?;
            let _ = app.emit("official:update", runtime.llama_update_view(&state.settings));
            Ok(selection)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn models_measure_speculation(app: AppHandle, config: Value) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            if runtime.supervisor.status().pid.is_some() {
                return Err("Stop the running server first: measuring launches the model twice on its own.".into());
            }
            let config: crate::types::LaunchConfig = serde_json::from_value(config).map_err(|e| e.to_string())?;
            let binary = runtime.supervisor.binary_info();
            let launch = crate::spec_measure::launch_server(&binary);
            let on_progress = |step: &str| {
                let _ = app.emit("models:measure-speculation-progress", step);
            };
            let result = crate::spec_measure::measure(config.clone(), &on_progress, &launch)?;
            let mut measures = state
                .settings
                .current()
                .get("speculationMeasures")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if let Some(object) = measures.as_object_mut() {
                object.insert(config.model_path.clone(), result.clone());
            }
            let _ = state.settings.patch(&json!({ "speculationMeasures": measures }));
            Ok(result)
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn context_menu_send(command: Value) -> Value {
    phase5::context_menu_send(&command);
    ok(Value::Null)
}

#[tauri::command(async)]
pub fn profiles_shared(state: State<AppState>, model_path: String) -> Value {
    if state.profiles.get(&model_path).is_some() {
        return ok(Value::Null);
    }
    if state.network.is_offline() {
        return ok(Value::Null);
    }
    ok(Value::Null)
}

#[tauri::command(async)]
pub fn profiles_share(state: State<AppState>, model_path: String, tok_per_sec: Option<f64>) -> Value {
    let _ = tok_per_sec;
    if state.profiles.get(&model_path).is_none() {
        return err("Launch this model once so there is a measurement to share.");
    }
    from_result(phase5::open_external("https://github.com/giobuilds/lowerbeam/issues/new").map(|_| Value::Null))
}

#[tauri::command(async)]
pub async fn profiles_confirm(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| phase5::confirm_local_speed(&runtime.supervisor)))
    })
    .await
}
