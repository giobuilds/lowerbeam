//! Tauri commands the renderer bridge calls.
//!
//! Every command answers with the same envelope Electron's IPC uses:
//! `{ ok: true, value }` or `{ ok: false, error }`. The renderer unwraps it
//! and throws `error`, the way the preload does.

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State, Theme, WebviewWindow};

use crate::AppState;

pub fn ok<T: Serialize>(value: T) -> Value {
    json!({ "ok": true, "value": value })
}

pub fn err(error: impl ToString) -> Value {
    json!({ "ok": false, "error": error.to_string() })
}

#[tauri::command(async)]
pub fn settings_get(state: State<AppState>) -> Value {
    ok(state.settings.current())
}

#[tauri::command(async)]
pub fn settings_patch(state: State<AppState>, patch: Value) -> Value {
    match state.settings.patch(&patch) {
        Ok(settings) => ok(settings),
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn settings_theme(state: State<AppState>) -> Value {
    ok(state.settings.theme())
}

#[tauri::command(async)]
pub fn settings_memory(state: State<AppState>) -> Value {
    let (user, memory) = crate::memory_note::notes_from_settings(&state.settings.current());
    ok(crate::memory_note::notes_value(&user, &memory))
}

#[tauri::command(async)]
pub fn settings_set_memory(state: State<AppState>, notes: Value) -> Value {
    let Some(object) = notes.as_object() else {
        return err("memory notes: expected an object");
    };
    let user = match object.get("userNote") {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return err("userNote: expected a string"),
    };
    let memory = match object.get("memoryNote") {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return err("memoryNote: expected a string"),
    };
    match state.settings.patch(&json!({ "userNote": user, "memoryNote": memory })) {
        Ok(settings) => {
            if let Some(runtime) = state.runtime.get() {
                runtime
                    .coding
                    .set_memory(crate::memory_note::prompt_from_settings(&settings));
            }
            let (user, memory) = crate::memory_note::notes_from_settings(&settings);
            ok(crate::memory_note::notes_value(&user, &memory))
        }
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn settings_set_theme(app: AppHandle, state: State<AppState>, theme: Value) -> Value {
    let Some(choice) = theme.as_str() else {
        return err("theme: expected system, light or dark");
    };
    if !matches!(choice, "system" | "light" | "dark") {
        return err("theme: expected system, light or dark");
    }
    match state.settings.patch(&json!({ "theme": choice })) {
        Ok(_) => {
            if let Some(window) = app.get_webview_window("main") {
                apply_theme(&window, choice);
            }
            ok(choice)
        }
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn settings_effort(state: State<AppState>) -> Value {
    ok(state.settings.current()[crate::effort::CHOICE].clone())
}

#[tauri::command(async)]
pub fn settings_set_effort(state: State<AppState>, effort: Value) -> Value {
    from_result(state.settings.patch(&json!({ crate::effort::CHOICE: effort })).map(|saved| saved[crate::effort::CHOICE].clone()))
}

#[tauri::command(async)]
pub fn settings_start_last(state: State<AppState>) -> Value {
    ok(state.settings.current()[crate::start_last::CHOICE] == true)
}

#[tauri::command(async)]
pub fn settings_set_start_last(state: State<AppState>, on: bool) -> Value {
    from_result(state.settings.patch(&json!({ crate::start_last::CHOICE: on })).map(|_| on))
}

#[tauri::command(async)]
pub fn network_get(state: State<AppState>) -> Value {
    ok(state.network.view())
}

#[tauri::command(async)]
pub fn network_set_offline(state: State<AppState>, offline: Value) -> Value {
    // Only an explicit true turns requests off. Anything else leaves them on.
    let offline = offline == Value::Bool(true);
    if let Err(error) = state.settings.patch(&json!({ "offline": offline })) {
        return err(error);
    }
    // The gate tells the window itself when the switch moves.
    state.network.set_offline(offline);
    if let Some(runtime) = state.runtime.get() {
        runtime.sync_offline(offline);
    }
    ok(state.network.view())
}

#[tauri::command(async)]
pub fn profiles_get(state: State<AppState>, model_path: String) -> Value {
    ok(state.profiles.get(&model_path))
}

#[tauri::command(async)]
pub fn profiles_list(state: State<AppState>) -> Value {
    ok(state.profiles.list())
}

#[tauri::command(async)]
pub fn profiles_put(state: State<AppState>, profile: Value) -> Value {
    match state.profiles.put(&profile) {
        Ok(saved) => ok(saved),
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn profiles_forget(state: State<AppState>, model_path: String) -> Value {
    match state.profiles.forget(&model_path) {
        Ok(()) => ok(Value::Null),
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn profiles_forget_key(state: State<AppState>, key: String) -> Value {
    match state.profiles.forget_key(&key) {
        Ok(()) => ok(Value::Null),
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn app_about() -> Value {
    ok(json!({
        "name": "Lowerbeam",
        "version": env!("CARGO_PKG_VERSION"),
        "electron": format!("Tauri {}", tauri::VERSION),
        "chrome": crate::bridge::WEBVIEW,
        "node": "none"
    }))
}

/// What the title bar shows of the window.
#[tauri::command(async)]
pub fn frame_state(window: WebviewWindow, state: State<AppState>) -> Value {
    from_result(crate::frame::state(&window, state.settings.look()).map_err(|e| e.to_string()))
}

#[tauri::command(async)]
pub fn frame_set_look(window: WebviewWindow, state: State<AppState>, look: Value) -> Value {
    match state.settings.patch(&json!({ "look": look })) {
        Ok(_) => frame_state(window, state),
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn frame_act(app: AppHandle, window: WebviewWindow, action: String) -> Value {
    from_result(crate::frame::act(&app, &window, &action))
}

/// Apply a saved theme choice to the window. `system` follows the desktop.
pub fn apply_theme(window: &WebviewWindow, choice: &str) {
    let theme = match choice {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    };
    let _ = window.set_theme(theme);
    let dark = match choice {
        "light" => false,
        "dark" => true,
        _ => window.theme().map(|theme| theme == Theme::Dark).unwrap_or(true),
    };
    // Mica is behind the page, and follows the theme by itself.
    let color = if crate::platform::desktop::mica() {
        tauri::window::Color(0, 0, 0, 0)
    } else if dark {
        tauri::window::Color(0x0b, 0x0d, 0x12, 0xff)
    } else {
        tauri::window::Color(0xf4, 0xf6, 0xf8, 0xff)
    };
    let _ = window.set_background_color(Some(color));
}

fn runtime(state: &AppState) -> Result<std::sync::Arc<crate::runtime::Runtime>, String> {
    state
        .runtime
        .get()
        .cloned()
        .ok_or_else(|| "The server runtime is not ready.".to_string())
}

fn from_result<T: Serialize>(result: Result<T, String>) -> Value {
    match result {
        Ok(value) => ok(value),
        Err(error) => err(error),
    }
}

#[tauri::command(async)]
pub fn server_status(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.supervisor.status()))
}

/// Whether to start the model used last, now that the app has opened. True once.
#[tauri::command(async)]
pub fn server_last_due(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.start_last.take()))
}

#[tauri::command(async)]
pub async fn server_start(app: AppHandle, config: Value) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let config: crate::types::LaunchConfig =
                serde_json::from_value(config).map_err(|e| e.to_string())?;
            runtime.start(&state.settings, config)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn server_start_router(app: AppHandle, launch: Value) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let launch: crate::types::RouterLaunch =
                serde_json::from_value(launch).map_err(|e| e.to_string())?;
            runtime.start_router(&state.settings, launch)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn server_ensure_model(state: State<'_, AppState>, id: Option<String>) -> Result<Value, String> {
    let runtime = match runtime(&state) {
        Ok(runtime) => runtime,
        Err(error) => return Ok(err(error)),
    };
    let settings = state.settings.clone();
    // Auto speculation can stop, relaunch and wait for the model. Don't
    // occupy the async worker while that blocking lifecycle work runs.
    Ok(from_result(off_runtime(move || {
        runtime.prepare_speculation(&settings, crate::speculation::Task::Chat)?;
        runtime.supervisor.ensure_loaded(id)
    }).await))
}

#[tauri::command(async)]
pub async fn server_stop(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| runtime.supervisor.stop()))
    })
    .await
}

#[tauri::command(async)]
pub fn logs_since(state: State<AppState>, after_seq: Option<f64>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let seq = after_seq.filter(|n| n.is_finite()).unwrap_or(0.0).max(0.0) as u64;
        runtime.supervisor.logs_since(seq)
    }))
}

#[tauri::command(async)]
pub fn binary_info(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.supervisor.binary_info()))
}

#[tauri::command(async)]
pub fn binary_list(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime
            .discovered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }))
}

#[tauri::command(async)]
pub async fn binary_select(app: AppHandle, path: String) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| runtime.select_binary(&state.settings, &path)))
    })
    .await
}

#[tauri::command(async)]
pub async fn binary_health_check(app: AppHandle, model_path: String, gpu_layers: i64) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| runtime.health_check(&state.settings, &model_path, gpu_layers)))
    })
    .await
}

#[tauri::command(async)]
pub async fn binary_devices(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| crate::runtime::binary_devices(&runtime)))
    })
    .await
}

#[tauri::command(async)]
pub async fn setup_state(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        ok(crate::setup::view(&state.settings, || {
            runtime(state).is_ok_and(|runtime| runtime.list_models(&state.settings, false).iter().any(|model| !model.is_projector))
        }))
    })
    .await
}

/// Gone through or skipped: it does not open by itself again.
#[tauri::command(async)]
pub fn setup_done(state: State<AppState>) -> Value {
    from_result(crate::setup::finish(&state.settings).map(|()| Value::Null))
}

#[tauri::command(async)]
pub async fn graphics_state(app: AppHandle) -> Value {
    blocking(app, move |_, state| from_result(runtime(&state).map(|runtime| runtime.graphics(&state.settings)))).await
}

/// Runs the model on the integrated graphics and on the processor, and answers
/// when it is known which is faster.
#[tauri::command(async)]
pub async fn graphics_test(app: AppHandle, model_path: String) -> Value {
    blocking(app, move |app, state| {
        from_result(runtime(&state).and_then(|runtime| {
            runtime.test_graphics(&state.settings, &model_path, &|step| {
                let _ = app.emit("graphics:step", step);
            })
        }))
    })
    .await
}

#[tauri::command(async)]
pub async fn graphics_use(app: AppHandle, choice: crate::graphics::Use) -> Value {
    blocking(app, move |_, state| from_result(runtime(&state).and_then(|runtime| runtime.use_graphics(&state.settings, choice)))).await
}

#[tauri::command(async)]
pub fn graphics_cancel(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.graphics.cancel();
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn dictation_state(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.dictation.view()))
}

/// Turns the microphone on. Answers once it is, or with why it is not.
#[tauri::command(async)]
pub async fn dictation_start(app: AppHandle) -> Value {
    blocking(app, move |_, state| from_result(runtime(&state).and_then(|runtime| runtime.dictation.start(runtime.supervisor.binary_info())))).await
}

#[tauri::command(async)]
pub fn dictation_stop(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.dictation.stop()))
}

#[tauri::command(async)]
pub fn dictation_cancel(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.dictation.cancel()))
}

#[tauri::command(async)]
pub fn dictation_download(state: State<AppState>) -> Value {
    from_result(runtime(&state).and_then(|runtime| runtime.dictation.download(&state.network)))
}

#[tauri::command(async)]
pub fn dictation_cancel_download(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.dictation.cancel_download()))
}

#[tauri::command(async)]
pub async fn dictation_remove(app: AppHandle) -> Value {
    blocking(app, move |_, state| from_result(runtime(&state).and_then(|runtime| runtime.dictation.remove()))).await
}

#[tauri::command(async)]
pub async fn gpu_sensors(app: AppHandle) -> Value {
    blocking(app, move |_, _| {
        ok(crate::runtime::gpu_sensors())
    })
    .await
}

#[tauri::command(async)]
pub fn official_managed(state: State<AppState>) -> Value {
    ok(crate::llama_manage::managed_from_settings(&crate::llama_manage::for_this_version(state.settings.current())))
}

/// The path of the llama.cpp that comes with the app, in the Microsoft Store version.
#[tauri::command(async)]
pub fn official_bundled() -> Value {
    ok(crate::store::llama().map(|path| json!({ "path": path, "only": crate::store::package().is_some() })))
}

#[tauri::command(async)]
pub async fn official_install(app: AppHandle, choice: Value) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let backend = choice
                .get("backend")
                .and_then(Value::as_str)
                .ok_or_else(|| "Choose the Vulkan build or the CPU build.".to_string())?;
            let channel = choice
                .get("channel")
                .and_then(Value::as_str)
                .ok_or_else(|| "Choose the pinned build or the newest build.".to_string())?;
            runtime.install_official(&state.settings, &state.network, &app, backend, channel)
        })())
    })
    .await
}

#[tauri::command(async)]
pub fn official_cancel(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.cancel_download();
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn official_open(state: State<AppState>) -> Value {
    from_result(runtime(&state).and_then(|runtime| {
        runtime.open_official(&state.settings)?;
        Ok(Value::Null)
    }))
}

#[tauri::command(async)]
pub async fn official_remove(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| runtime.remove_official(&state.settings)))
    })
    .await
}

#[tauri::command(async)]
pub async fn official_pick(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| runtime.pick_binary(&state.settings)))
    })
    .await
}

#[tauri::command(async)]
pub async fn models_list(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| present_models(&runtime, &state, false)))
    })
    .await
}

#[tauri::command(async)]
pub async fn models_rescan(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| present_models(&runtime, &state, true)))
    })
    .await
}

fn present_models(runtime: &crate::runtime::Runtime, state: &AppState, force: bool) -> Vec<crate::types::ModelEntryView> {
    let mut models = runtime.list_models(&state.settings, force);
    for model in &mut models {
        model.last_used_at = state
            .profiles
            .get(&model.path)
            .and_then(|profile| profile.get("lastUsedAt").and_then(Value::as_u64).or_else(|| {
                profile.get("lastUsedAt").and_then(Value::as_f64).map(|n| n as u64)
            }));
    }
    models
}

#[tauri::command(async)]
pub async fn models_fit(app: AppHandle, model_path: String) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| runtime.fit(&model_path)))
    })
    .await
}

#[tauri::command(async)]
pub async fn models_plan(app: AppHandle, req: Value) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let req: crate::types::PlanRequest = serde_json::from_value(req).map_err(|e| e.to_string())?;
            runtime.plan(&state.settings, req)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn models_plan_router(app: AppHandle, launch: Value) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let launch: crate::types::RouterLaunch =
                serde_json::from_value(launch).map_err(|e| e.to_string())?;
            runtime.plan_router(&state.settings, launch)
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn machine_profile(app: AppHandle) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).map(|runtime| runtime.machine_profile(&state.settings)))
    })
    .await
}

#[tauri::command(async)]
pub async fn models_remove(app: AppHandle, path: String) -> Value {
    blocking(app, move |_, state| {
        from_result(runtime(&state).and_then(|runtime| {
            runtime
                .remove_model(&state.settings, &state.profiles, &path)
                .map(|freed_bytes| json!({ "freedBytes": freed_bytes }))
        }))
    })
    .await
}

/// Blocking HTTP clients can panic when built or dropped on the async runtime.
/// Keep blocking HTTP and model lifecycle work on the blocking pool.
pub(crate) async fn off_runtime<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err("The request stopped.".into()))
}

/// Runs a command's work on the blocking pool. `#[tauri::command(async)]` on a
/// plain function keeps it off the window's thread, but puts it on an async
/// worker: a blocking HTTP client panics there in a debug build, and in a
/// release build holds up every other command that worker would have run.
/// Anything that makes a request, runs a program, waits or asks the person
/// goes through here.
pub(crate) async fn blocking<F>(app: AppHandle, work: F) -> Value
where
    F: FnOnce(AppHandle, &AppState) -> Value + Send + 'static,
{
    off_runtime(move || {
        let state = app.state::<AppState>();
        Ok(work(app.clone(), &state))
    })
    .await
    .unwrap_or_else(err)
}

#[tauri::command(async)]
pub async fn downloads_search(state: State<'_, AppState>, query: Option<String>, chat_only: Option<bool>) -> Result<Value, String> {
    let runtime = runtime(&state)?;
    let _hold = state.network.hold(crate::network::NetReason::Models)?;
    let (query, chat_only) = crate::hf::model_search_request(query.as_deref(), chat_only);
    let offline = runtime.offline.clone();
    Ok(from_result(
        off_runtime(move || crate::hf::HfClient::production(offline).search(&query, chat_only)).await,
    ))
}

#[tauri::command(async)]
pub async fn downloads_files(state: State<'_, AppState>, repo: String) -> Result<Value, String> {
    let runtime = runtime(&state)?;
    let _hold = state.network.hold(crate::network::NetReason::Models)?;
    let offline = runtime.offline.clone();
    Ok(from_result(
        off_runtime(move || crate::hf::HfClient::production(offline).list_files(&repo)).await,
    ))
}

#[tauri::command(async)]
pub async fn downloads_fit(state: State<'_, AppState>, repo: String) -> Result<Value, String> {
    let runtime = runtime(&state)?;
    let _hold = state.network.hold(crate::network::NetReason::Models)?;
    let offline = runtime.offline.clone();
    let calibration = state.settings.current().get("calibration").cloned();
    Ok(from_result(
        off_runtime(move || {
            let client = crate::hf::HfClient::production(offline);
            let files = client.list_files(&repo)?;
            client.estimate_fit(&repo, &files, runtime.room(), calibration.as_ref())
        })
        .await,
    ))
}

#[tauri::command(async)]
pub async fn downloads_look(state: State<'_, AppState>, repo: String) -> Result<Value, String> {
    let runtime = runtime(&state)?;
    let _hold = state.network.hold(crate::network::NetReason::Models)?;
    let offline = runtime.offline.clone();
    let calibration = state.settings.current().get("calibration").cloned();
    Ok(from_result(
        off_runtime(move || crate::hf::HfClient::production(offline).look(&repo, runtime.room(), calibration.as_ref())).await,
    ))
}

#[tauri::command(async)]
pub async fn downloads_start(
    app: AppHandle,
    state: State<'_, AppState>,
    repo: String,
    file: String,
    expected_bytes: Option<f64>,
) -> Result<Value, String> {
    let runtime = runtime(&state)?;
    if state.network.is_offline() {
        return Ok(err(crate::network::OFFLINE_MESSAGE));
    }
    runtime.downloads.set_dest(crate::hf::download_dir(&state.settings));
    let job = match runtime.downloads.start(
        Some(app.clone()),
        &repo,
        &file,
        expected_bytes.filter(|n| n.is_finite() && *n >= 0.0).unwrap_or(0.0) as u64,
    ) {
        Ok(job) => job,
        Err(error) => return Ok(err(error)),
    };
    if !crate::hf::is_projector_name(&file) {
        let offline = runtime.offline.clone();
        let repo_for_list = repo.clone();
        if let Ok(files) = off_runtime(move || crate::hf::HfClient::production(offline).list_files(&repo_for_list)).await {
            if let Some(projector) = crate::hf::projector_for(&file, &files) {
                let _ = runtime.downloads.start(Some(app), &repo, &projector.path, projector.size);
            }
        }
    }
    Ok(ok(job))
}

#[tauri::command(async)]
pub fn downloads_cancel(state: State<AppState>, id: String) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.downloads.cancel(&id);
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn downloads_forget(state: State<AppState>, id: String) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.downloads.forget(&id);
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn downloads_clear_finished(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.downloads.clear_finished();
        Value::Null
    }))
}

#[tauri::command(async)]
pub fn downloads_list(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.downloads.list()))
}

#[tauri::command(async)]
pub fn chat_list(state: State<AppState>) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.conversations.list()))
}

#[tauri::command(async)]
pub fn chat_get(state: State<AppState>, id: String) -> Value {
    from_result(runtime(&state).map(|runtime| runtime.conversations.get(&id)))
}

#[tauri::command(async)]
pub fn chat_create(state: State<AppState>, system_prompt: Option<String>, tools: Option<Vec<String>>) -> Value {
    from_result(runtime(&state).and_then(|runtime| {
        runtime
            .conversations
            .create(system_prompt.as_deref().unwrap_or(""), tools.unwrap_or_default())
    }))
}

#[tauri::command(async)]
pub fn chat_save(state: State<AppState>, conversation: Value) -> Value {
    from_result(runtime(&state).and_then(|runtime| runtime.conversations.save(&conversation)))
}

#[tauri::command(async)]
pub fn chat_remove(state: State<AppState>, id: String) -> Value {
    from_result(runtime(&state).and_then(|runtime| {
        runtime.conversations.remove(&id)?;
        runtime.slots.drop_conversation(&id);
        Ok(Value::Null)
    }))
}

#[tauri::command(async)]
pub fn chat_search(state: State<AppState>, query: String) -> Value {
    from_result(runtime(&state).map(|runtime| {
        let clipped: String = query.chars().take(200).collect();
        runtime.conversations.search(&clipped)
    }))
}

#[tauri::command(async)]
pub async fn chat_export(app: AppHandle, id: String, format: String) -> Value {
    blocking(app, move |_, state| {
        from_result((|| {
            let runtime = runtime(&state)?;
            let conversation = runtime
                .conversations
                .get(&id)
                .ok_or_else(|| "That conversation no longer exists.".to_string())?;
            let ext = if format == "json" { "json" } else { "md" };
            let title = conversation.get("title").and_then(Value::as_str).unwrap_or("conversation");
            let picked = rfd::FileDialog::new()
                .set_title("Export conversation")
                .set_file_name(&crate::conversations::export_file_name(title, ext))
                .save_file();
            let Some(path) = picked else { return Ok(Value::Null) };
            let body = if ext == "json" {
                serde_json::to_string_pretty(&conversation).map_err(|e| e.to_string())?
            } else {
                crate::conversations::conversation_markdown(&conversation)
            };
            std::fs::write(&path, body).map_err(|e| e.to_string())?;
            Ok(json!(path.to_string_lossy()))
        })())
    })
    .await
}

/// The save window, for a file named `name`. None when the person cancels.
fn ask_where_to_save(name: &str) -> Option<std::path::PathBuf> {
    // The page cleans the name; a folder in it must not reach the dialog either way.
    let name = std::path::Path::new(name).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "document.md".into());
    rfd::FileDialog::new().set_title("Save file").set_file_name(&name).save_file()
}

/// Ask the loaded model a yes/no question about a message: how likely yes is.
#[tauri::command(async)]
pub async fn chat_ask(app: AppHandle, request: Value) -> Value {
    blocking(app, move |_, _| from_result(crate::decide::yes_probability(&request).map(|p| json!(p)))).await
}

/// Save a document as a PDF. `html` is what the window made of its Markdown.
#[tauri::command(async)]
pub async fn chat_save_pdf(app: AppHandle, name: String, html: String) -> Value {
    blocking(app, move |app, state| {
        from_result((|| {
            let Some(path) = ask_where_to_save(&name) else { return Ok(Value::Null) };
            let title = std::path::Path::new(&name).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // Made in the app's own folder first, so a failure half way leaves
            // whatever was at the chosen place as it was. Named so that Delete
            // all app data knows it, should the app be killed meanwhile.
            let draft = runtime(state)?.data_dir.join(format!(".conversations.{}.tmp", crate::conversations::uuid_v4()));
            let made = crate::pdf::write(&app, &title, &html, &draft)
                .map_err(|e| format!("The PDF could not be made: {e}"))
                .and_then(|()| std::fs::copy(&draft, &path).map_err(|e| e.to_string()));
            let _ = std::fs::remove_file(&draft);
            made.map(|_| json!(path.to_string_lossy()))
        })())
    })
    .await
}

#[tauri::command(async)]
pub async fn chat_save_file(app: AppHandle, name: String, content: String) -> Value {
    blocking(app, move |_, _| {
        from_result(match ask_where_to_save(&name) {
            Some(path) => crate::phase5::save_text(&path, &content).map(|path| json!(path)),
            None => Ok(Value::Null),
        })
    })
    .await
}

#[tauri::command(async)]
pub fn chat_stream_start(app: AppHandle, state: State<AppState>, request: Value) -> Value {
    // The caller has already prepared the model and selected its endpoint
    // (and possibly a slot). A second Auto-speculation switch here could
    // relaunch underneath that request, invalidating its port and API key.
    from_result(runtime(&state).and_then(|runtime| {
        let model = crate::capability::served_model(&runtime.supervisor.status(), request["model"].as_str());
        let effort = crate::effort::Effort::new(&state.settings.current(), model.and_then(|model| model.effort_levels));
        runtime.streams.start(app, request, effort).map(|stream_id| json!({ "streamId": stream_id }))
    }))
}

#[tauri::command(async)]
pub fn chat_stream_abort(state: State<AppState>, stream_id: String) -> Value {
    from_result(runtime(&state).map(|runtime| {
        runtime.streams.abort(&stream_id);
        Value::Null
    }))
}
