//! The application menu, matching Electron's `menu.ts`.
//!
//! Items ask the renderer to do what the UI already does, so there is one path
//! to every action. Help links open in the desktop browser. The stock
//! llama.cpp UI opens only once a later phase has a server URL to offer.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::nav;
use crate::AppState;

const REPO: &str = "https://github.com/giobuilds/lowerbeam";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEffect {
    Emit(&'static str),
    Open(&'static str),
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Reload,
    Devtools,
    ServerUi,
    Quit,
    Fullscreen,
    Minimize,
    CloseWindow,
    None,
}

/// What a menu id does. Quit, full screen, minimize and close are ordinary
/// items here: GTK does not support Tauri's predefined ones and shows them greyed out.
pub fn effect_for(id: &str) -> MenuEffect {
    match id {
        "chat:new" => MenuEffect::Emit("chat:new"),
        "models:add-folder" => MenuEffect::Emit("models:add-folder"),
        "models:rescan" => MenuEffect::Emit("models:rescan"),
        "tools:configure" => MenuEffect::Emit("tools:configure"),
        "settings:open" => MenuEffect::Emit("settings:open"),
        "server:start" => MenuEffect::Emit("server:start"),
        "server:stop" => MenuEffect::Emit("server:stop"),
        "server:verify" => MenuEffect::Emit("server:verify"),
        "server:ui" => MenuEffect::ServerUi,
        "tab:chat" => MenuEffect::Emit("tab:chat"),
        "tab:coding" => MenuEffect::Emit("tab:coding"),
        "tab:server" => MenuEffect::Emit("tab:server"),
        "tab:models" => MenuEffect::Emit("tab:models"),
        "tab:tuning" => MenuEffect::Emit("tab:tuning"),
        "view:zoom-reset" => MenuEffect::ZoomReset,
        "view:zoom-in" => MenuEffect::ZoomIn,
        "view:zoom-out" => MenuEffect::ZoomOut,
        "view:reload" => MenuEffect::Reload,
        "view:devtools" => MenuEffect::Devtools,
        "view:fullscreen" => MenuEffect::Fullscreen,
        "app:quit" => MenuEffect::Quit,
        "window:minimize" => MenuEffect::Minimize,
        "window:close" => MenuEffect::CloseWindow,
        "help:flags" => MenuEffect::Emit("help:flags"),
        "help:coding" => MenuEffect::Emit("help:coding"),
        "help:docs" => MenuEffect::Open("https://github.com/ggml-org/llama.cpp/tree/master/docs"),
        "help:readme" => MenuEffect::Open("https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md"),
        "help:issue" => MenuEffect::Open("https://github.com/giobuilds/lowerbeam/issues/new"),
        "help:issues" => MenuEffect::Open("https://github.com/giobuilds/lowerbeam/issues"),
        "help:source" => MenuEffect::Open(REPO),
        "help:about" => MenuEffect::Emit("help:about"),
        _ => MenuEffect::None,
    }
}

pub fn install_menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let item = |id: &str, label: &str, accel: Option<&str>| {
        MenuItem::with_id(app, id, label, true, accel)
    };

    let file = Submenu::with_items(
        app,
        "&File",
        true,
        &[
            &item("chat:new", "New Chat", Some("CmdOrCtrl+N"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("models:add-folder", "Add Model Folder…", None)?,
            &item("models:rescan", "Rescan Model Library", Some("CmdOrCtrl+Shift+R"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("tools:configure", "Tools and MCP Servers…", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("settings:open", "Settings…", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("app:quit", "Quit", Some("CmdOrCtrl+Q"))?,
        ],
    )?;

    let server = Submenu::with_items(
        app,
        "&Server",
        true,
        &[
            &item("server:start", "Start Server", Some("CmdOrCtrl+Enter"))?,
            &item("server:stop", "Stop Server", Some("CmdOrCtrl+."))?,
            &PredefinedMenuItem::separator(app)?,
            &item("server:verify", "Verify Binary", None)?,
            &item("server:ui", "Open llama.cpp's Own Web UI", None)?,
        ],
    )?;

    let view = Submenu::with_items(
        app,
        "&View",
        true,
        &[
            &item("tab:chat", "Chat", Some("CmdOrCtrl+1"))?,
            &item("tab:coding", "Coding", Some("CmdOrCtrl+2"))?,
            &item("tab:server", "Server", Some("CmdOrCtrl+3"))?,
            &item("tab:models", "Models", Some("CmdOrCtrl+4"))?,
            &item("tab:tuning", "Tuning", Some("CmdOrCtrl+5"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("view:zoom-reset", "Actual Size", Some("CmdOrCtrl+0"))?,
            &item("view:zoom-in", "Zoom In", Some("CmdOrCtrl+Plus"))?,
            &item("view:zoom-out", "Zoom Out", Some("CmdOrCtrl+-"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("view:fullscreen", "Toggle Full Screen", Some("F11"))?,
            &item("view:devtools", "Toggle Developer Tools", Some("CmdOrCtrl+Shift+I"))?,
            &item("view:reload", "Reload", Some("CmdOrCtrl+R"))?,
        ],
    )?;

    let window = Submenu::with_items(
        app,
        "&Window",
        true,
        &[
            &item("window:minimize", "Minimize", Some("CmdOrCtrl+M"))?,
            &item("window:close", "Close Window", Some("CmdOrCtrl+W"))?,
        ],
    )?;

    let help = Submenu::with_items(
        app,
        "&Help",
        true,
        &[
            &item("help:coding", "Coding Guide…", None)?,
            &item("help:flags", "llama.cpp Flag Reference…", Some("F1"))?,
            &item("help:docs", "llama.cpp Documentation", None)?,
            &item("help:readme", "llama-server README", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("help:issue", "Report an Issue…", None)?,
            &item("help:issues", "Search Issues", None)?,
            &item("help:source", "View Source", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("help:about", "About Lowerbeam", None)?,
        ],
    )?;

    let menu = Menu::with_items(app, &[&file, &server, &view, &window, &help])?;
    app.set_menu(menu)?;
    app.on_menu_event(|app, event| {
        handle_menu(app, event.id().as_ref());
    });
    Ok(())
}

fn handle_menu<R: Runtime>(app: &AppHandle<R>, id: &str) {
    match effect_for(id) {
        MenuEffect::Emit(action) => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.emit("menu:action", action);
            }
        }
        MenuEffect::Open(url) => {
            if let Ok(parsed) = url::Url::parse(url) {
                nav::open_externally(&parsed);
            }
        }
        MenuEffect::ServerUi => {
            let url = app
                .try_state::<AppState>()
                .and_then(|state| state.runtime.get().cloned())
                .and_then(|runtime| runtime.supervisor.base_url());
            if let Some(url) = url {
                if let Ok(parsed) = url::Url::parse(&url) {
                    nav::open_externally(&parsed);
                }
            }
        }
        MenuEffect::ZoomIn => adjust_zoom(app, 1.1),
        MenuEffect::ZoomOut => adjust_zoom(app, 1.0 / 1.1),
        MenuEffect::ZoomReset => set_zoom(app, 1.0),
        MenuEffect::Reload => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.eval("window.location.reload()");
            }
        }
        MenuEffect::Devtools => {
            if let Some(window) = app.get_webview_window("main") {
                if window.is_devtools_open() {
                    window.close_devtools();
                } else {
                    window.open_devtools();
                }
            }
        }
        // Exiting raises ExitRequested, which stops the server and the coding runs.
        MenuEffect::Quit => app.exit(0),
        MenuEffect::Fullscreen => {
            if let Some(window) = app.get_webview_window("main") {
                let on = window.is_fullscreen().unwrap_or(false);
                let _ = window.set_fullscreen(!on);
            }
        }
        MenuEffect::Minimize => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.minimize();
            }
        }
        MenuEffect::CloseWindow => {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.close();
            }
        }
        MenuEffect::None => {}
    }
}

fn adjust_zoom<R: Runtime>(app: &AppHandle<R>, factor: f64) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let next = {
        let mut zoom = state.zoom.lock().unwrap_or_else(|e| e.into_inner());
        *zoom = (*zoom * factor).clamp(0.5, 3.0);
        *zoom
    };
    set_zoom(app, next);
}

fn set_zoom<R: Runtime>(app: &AppHandle<R>, factor: f64) {
    if let Some(state) = app.try_state::<AppState>() {
        *state.zoom.lock().unwrap_or_else(|e| e.into_inner()) = factor;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_zoom(factor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_match_the_electron_actions() {
        assert_eq!(effect_for("chat:new"), MenuEffect::Emit("chat:new"));
        assert_eq!(effect_for("models:add-folder"), MenuEffect::Emit("models:add-folder"));
        assert_eq!(effect_for("models:rescan"), MenuEffect::Emit("models:rescan"));
        assert_eq!(effect_for("tools:configure"), MenuEffect::Emit("tools:configure"));
        assert_eq!(effect_for("settings:open"), MenuEffect::Emit("settings:open"));
        assert_eq!(effect_for("server:start"), MenuEffect::Emit("server:start"));
        assert_eq!(effect_for("server:stop"), MenuEffect::Emit("server:stop"));
        assert_eq!(effect_for("server:verify"), MenuEffect::Emit("server:verify"));
        assert_eq!(effect_for("server:ui"), MenuEffect::ServerUi);
        assert_eq!(effect_for("tab:chat"), MenuEffect::Emit("tab:chat"));
        assert_eq!(effect_for("tab:coding"), MenuEffect::Emit("tab:coding"));
        assert_eq!(effect_for("tab:server"), MenuEffect::Emit("tab:server"));
        assert_eq!(effect_for("tab:models"), MenuEffect::Emit("tab:models"));
        assert_eq!(effect_for("tab:tuning"), MenuEffect::Emit("tab:tuning"));
        assert_eq!(effect_for("help:flags"), MenuEffect::Emit("help:flags"));
        assert_eq!(effect_for("help:coding"), MenuEffect::Emit("help:coding"));
        assert_eq!(effect_for("help:about"), MenuEffect::Emit("help:about"));
        assert_eq!(
            effect_for("help:docs"),
            MenuEffect::Open("https://github.com/ggml-org/llama.cpp/tree/master/docs")
        );
        assert_eq!(effect_for("app:quit"), MenuEffect::Quit);
        assert_eq!(effect_for("view:fullscreen"), MenuEffect::Fullscreen);
        assert_eq!(effect_for("window:minimize"), MenuEffect::Minimize);
        assert_eq!(effect_for("window:close"), MenuEffect::CloseWindow);
        assert_eq!(effect_for("quit"), MenuEffect::None);
    }
}
