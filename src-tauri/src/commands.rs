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

#[tauri::command]
pub fn settings_get(state: State<AppState>) -> Value {
    ok(state.settings.current())
}

#[tauri::command]
pub fn settings_patch(state: State<AppState>, patch: Value) -> Value {
    match state.settings.patch(&patch) {
        Ok(settings) => ok(settings),
        Err(error) => err(error),
    }
}

#[tauri::command]
pub fn settings_theme(state: State<AppState>) -> Value {
    ok(state.settings.theme())
}

#[tauri::command]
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

#[tauri::command]
pub fn network_get(state: State<AppState>) -> Value {
    ok(state.network.view())
}

#[tauri::command]
pub fn network_set_offline(app: AppHandle, state: State<AppState>, offline: Value) -> Value {
    // Only an explicit true turns requests off. Anything else leaves them on.
    let offline = offline == Value::Bool(true);
    if let Err(error) = state.settings.patch(&json!({ "offline": offline })) {
        return err(error);
    }
    if state.network.set_offline(offline) {
        let _ = app.emit("network:changed", state.network.view());
    }
    ok(state.network.view())
}

#[tauri::command]
pub fn profiles_get(state: State<AppState>, model_path: String) -> Value {
    ok(state.profiles.get(&model_path))
}

#[tauri::command]
pub fn profiles_list(state: State<AppState>) -> Value {
    ok(state.profiles.list())
}

#[tauri::command]
pub fn profiles_put(state: State<AppState>, profile: Value) -> Value {
    match state.profiles.put(&profile) {
        Ok(saved) => ok(saved),
        Err(error) => err(error),
    }
}

#[tauri::command]
pub fn profiles_forget(state: State<AppState>, model_path: String) -> Value {
    match state.profiles.forget(&model_path) {
        Ok(()) => ok(Value::Null),
        Err(error) => err(error),
    }
}

#[tauri::command]
pub fn profiles_forget_key(state: State<AppState>, key: String) -> Value {
    match state.profiles.forget_key(&key) {
        Ok(()) => ok(Value::Null),
        Err(error) => err(error),
    }
}

#[tauri::command]
pub fn app_about() -> Value {
    ok(json!({
        "name": "Lowerbeam",
        "version": env!("CARGO_PKG_VERSION"),
        "electron": format!("Tauri {}", tauri::VERSION),
        "chrome": "WebKitGTK",
        "node": "none"
    }))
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
    let color = if dark {
        tauri::window::Color(0x0b, 0x0d, 0x12, 0xff)
    } else {
        tauri::window::Color(0xf4, 0xf6, 0xf8, 0xff)
    };
    let _ = window.set_background_color(Some(color));
}
