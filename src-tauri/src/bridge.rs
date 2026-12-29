//! The one bridge command this phase runs.
//!
//! The page calls `shell_info` through the Tauri adapter. The answer uses the
//! same `{ ok, value }` envelope as Electron's IPC. Every other `window.llama`
//! method stays on the typed mock until a later phase registers it here.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShellInfo {
    pub shell: String,
    pub version: String,
    pub tauri: String,
    pub webview: String,
    pub runtime: String,
    pub ping: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BridgeOk<T> {
    pub ok: bool,
    pub value: T,
}

impl<T> BridgeOk<T> {
    fn ok(value: T) -> Self {
        Self { ok: true, value }
    }
}

/// What draws the window.
pub const WEBVIEW: &str = if cfg!(windows) { "WebView2" } else { "WebKitGTK" };

pub fn shell_info_value() -> ShellInfo {
    ShellInfo {
        shell: "tauri".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        tauri: "2".into(),
        webview: WEBVIEW.into(),
        runtime: "none".into(),
        ping: "pong".into(),
    }
}

#[tauri::command(async)]
pub fn shell_info() -> BridgeOk<ShellInfo> {
    // stdout is block-buffered when the smoke test pipes it. Flush so the
    // line is visible before the window is idle, not when the process exits.
    #[cfg(not(test))]
    {
        println!("lowerbeam-bridge shell_info ok");
        let _ = std::io::Write::flush(&mut std::io::stdout());
    }
    BridgeOk::ok(shell_info_value())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_info_is_a_successful_bridge_envelope() {
        let res = shell_info();
        assert!(res.ok);
        assert_eq!(res.value.shell, "tauri");
        assert_eq!(res.value.ping, "pong");
        assert_eq!(res.value.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(res.value.tauri, "2");
        assert_eq!(res.value.webview, WEBVIEW);
        assert_eq!(res.value.runtime, "none");

        let json = serde_json::to_value(&res).expect("shell_info serializes");
        assert_eq!(json["ok"], true);
        assert_eq!(json["value"]["shell"], "tauri");
        assert_eq!(json["value"]["ping"], "pong");
        assert!(json.get("error").is_none());
    }
}
