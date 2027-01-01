//! The window around the page.
//!
//! There is no menu bar. The page has a menu and the shortcuts, and asks here
//! for what only the window can do.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

use crate::platform::desktop;
use crate::AppState;

/// The page looks at home on the desktop it is on: its font, its corners, and
/// the title bar, which the page draws on every system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Windows,
    Gnome,
    Kde,
    /// Every other desktop.
    Neutral,
}

/// The look that was chosen in the settings, or the desktop's. For tests and
/// pictures, `LOWERBEAM_LOOK` says which desktop this is.
fn look(chosen: &str) -> Look {
    let named = |name: String| serde_json::from_value(name.into()).ok();
    named(chosen.into()).or_else(|| std::env::var("LOWERBEAM_LOOK").ok().and_then(named)).unwrap_or_else(desktop::look)
}

#[derive(Debug, Serialize)]
pub struct Frame {
    pub look: Look,
    /// What the settings say: `auto`, or one of the looks.
    pub chosen: String,
    /// The system draws the edge of the window. Where it does not, the page does.
    pub edged: bool,
    /// Windows paints Mica behind the page, where the page lets it through.
    pub mica: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Drag,
    Minimize,
    Maximize,
    Close,
    Fullscreen,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Reload,
    Devtools,
    Quit,
}

fn named(action: &str) -> Option<Act> {
    Some(match action {
        "window:drag" => Act::Drag,
        "window:minimize" => Act::Minimize,
        "window:maximize" => Act::Maximize,
        "window:close" => Act::Close,
        "view:fullscreen" => Act::Fullscreen,
        "view:zoom-in" => Act::ZoomIn,
        "view:zoom-out" => Act::ZoomOut,
        "view:zoom-reset" => Act::ZoomReset,
        "view:reload" => Act::Reload,
        "view:devtools" => Act::Devtools,
        "app:quit" => Act::Quit,
        _ => return None,
    })
}

pub fn state<R: Runtime>(window: &WebviewWindow<R>, chosen: String) -> tauri::Result<Frame> {
    let look = look(&chosen);
    Ok(Frame {
        look,
        chosen,
        edged: desktop::EDGED,
        mica: look == Look::Windows && desktop::mica(),
        maximized: window.is_maximized()?,
        fullscreen: window.is_fullscreen()?,
    })
}

pub fn act<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, action: &str) -> Result<(), String> {
    let act = named(action).ok_or_else(|| format!("The window cannot do “{action}”."))?;
    match act {
        Act::Drag => window.start_dragging(),
        Act::Minimize => window.minimize(),
        Act::Maximize if window.is_maximized().unwrap_or(false) => window.unmaximize(),
        Act::Maximize => window.maximize(),
        Act::Close => window.close(),
        Act::Fullscreen => window.set_fullscreen(!window.is_fullscreen().unwrap_or(false)),
        Act::ZoomIn => zoom(app, window, |now| now * 1.1),
        Act::ZoomOut => zoom(app, window, |now| now / 1.1),
        Act::ZoomReset => zoom(app, window, |_| 1.0),
        Act::Reload => window.eval("window.location.reload()"),
        Act::Devtools => {
            if window.is_devtools_open() {
                window.close_devtools();
            } else {
                window.open_devtools();
            }
            Ok(())
        }
        // Exiting raises ExitRequested, which stops the server and the coding runs.
        Act::Quit => {
            app.exit(0);
            Ok(())
        }
    }
    .map_err(|e| e.to_string())
}

fn zoom<R: Runtime>(app: &AppHandle<R>, window: &WebviewWindow<R>, next: impl Fn(f64) -> f64) -> tauri::Result<()> {
    let state = app.state::<AppState>();
    let factor = {
        let mut zoom = state.zoom.lock().unwrap_or_else(|e| e.into_inner());
        *zoom = next(*zoom).clamp(0.5, 3.0);
        *zoom
    };
    window.set_zoom(factor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_look_wins_over_the_desktops() {
        for (name, look_of_it) in [("windows", Look::Windows), ("gnome", Look::Gnome), ("kde", Look::Kde), ("neutral", Look::Neutral)] {
            assert_eq!(look(name), look_of_it);
        }
        if std::env::var_os("LOWERBEAM_LOOK").is_none() {
            assert_eq!(look("auto"), desktop::look());
        }
    }

    #[test]
    fn the_window_does_what_the_page_names_and_nothing_else() {
        assert_eq!(named("window:close"), Some(Act::Close));
        assert_eq!(named("view:fullscreen"), Some(Act::Fullscreen));
        assert_eq!(named("app:quit"), Some(Act::Quit));
        // What the page does by itself never comes here.
        assert_eq!(named("tab:chat"), None);
        assert_eq!(named(""), None);
    }

    /// The page's shortcuts are written in TypeScript, and an action that is
    /// named there and not here would do nothing.
    #[test]
    fn every_action_the_page_can_ask_for_is_known() {
        let source = include_str!("../../src/shared/shortcuts.ts");
        let list = source.split("WINDOW_ACTS = [").nth(1).and_then(|rest| rest.split(']').next()).expect("the list of actions");
        let acts: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
        assert_eq!(acts.len(), 11, "{acts:?}");
        for act in acts {
            assert!(named(act).is_some(), "{act}");
        }
    }
}
