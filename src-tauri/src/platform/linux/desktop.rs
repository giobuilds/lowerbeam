//! What the desktop does for the app.

/// What draws the window.
pub const WEBVIEW: &str = "WebKitGTK";

/// The desktop draws the title bar, each in its own way.
pub const OWN_TITLE_BAR: bool = false;

/// Nothing is painted behind the page.
pub fn mica() -> bool {
    false
}

/// Open a web address or a folder with whatever the desktop has for it.
pub fn open_in_desktop(target: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    use std::process::Stdio;
    let mut cmd = crate::process::command("xdg-open");
    cmd.arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}
