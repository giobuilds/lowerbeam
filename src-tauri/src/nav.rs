//! Keep the app window on Lowerbeam's own pages.
//!
//! Electron refuses a remote navigation because the preload bridge would
//! otherwise arrive on a page the app does not control. The Tauri shell does
//! the same: only the bundled UI (and the Vite loopback origin in development)
//! may load, and an http(s) link is handed to the desktop instead.

use url::Url;

/// True when the webview may load this URL as the app itself.
pub fn is_app_navigation(url: &Url) -> bool {
    match url.scheme() {
        "tauri" | "asset" => true,
        "http" | "https" if url.host_str() == Some("tauri.localhost") => true,
        "about" if url.path() == "blank" || url.as_str() == "about:blank" => true,
        "http" | "https" if cfg!(dev) && is_loopback_host(url) => true,
        _ => false,
    }
}

/// A page a person might open in a browser. Loopback stays in-process: that is
/// llama-server, not a site to hand to the desktop.
pub fn is_external_web_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && !is_loopback_host(url)
}

pub fn is_loopback_host(url: &Url) -> bool {
    matches!(url.host_str(), Some("localhost") | Some("127.0.0.1") | Some("[::1]") | Some("::1"))
}

/// Open a web address or a folder with whatever the desktop has for it.
#[cfg(not(windows))]
pub fn open_in_desktop(target: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new("xdg-open");
    cmd.arg(target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Open a web address or a folder with whatever the desktop has for it. It
/// opens anything, programs too, so callers hand it nothing else.
#[cfg(windows)]
pub fn open_in_desktop(target: impl AsRef<std::ffi::OsStr>) -> Result<(), String> {
    use windows::core::{w, HSTRING};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let target = HSTRING::from(target.as_ref());
    // Some programs are opened through COM, which each thread sets up for itself.
    let opened = std::thread::spawn(move || {
        // SAFETY: the strings outlive the call, and COM is let go of as often as it was taken.
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let code = ShellExecuteW(None, w!("open"), &target, None, None, SW_SHOWNORMAL).0 as isize;
            if com.is_ok() {
                CoUninitialize();
            }
            code
        }
    });
    match opened.join() {
        // More than 32 is success, whatever the number.
        Ok(code) if code > 32 => Ok(()),
        Ok(code) => Err(format!("Windows could not open it (error {code}).")),
        Err(_) => Err("Windows could not open it.".into()),
    }
}

/// Hand an http(s) URL to the desktop browser. Failure is ignored: the window
/// still refuses to navigate, which is the part that keeps the bridge safe.
pub fn open_externally(url: &Url) {
    if !is_external_web_url(url) {
        return;
    }
    #[cfg(not(test))]
    {
        let _ = open_in_desktop(url.as_str());
    }
}

/// Allow the app's own pages. Anything else is cancelled; a web URL is opened
/// outside the window when it is a real remote page.
pub fn allow_navigation(url: &Url) -> bool {
    if is_app_navigation(url) {
        return true;
    }
    if is_external_web_url(url) {
        open_externally(url);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Url {
        Url::parse(raw).expect(raw)
    }

    #[test]
    fn app_pages_may_load() {
        assert!(is_app_navigation(&parse("tauri://localhost")));
        assert!(is_app_navigation(&parse("https://tauri.localhost/index.html")));
        assert!(is_app_navigation(&parse("asset://localhost/index.html")));
        assert!(is_app_navigation(&parse("about:blank")));
    }

    #[test]
    fn remote_pages_never_load_in_the_window() {
        assert!(!is_app_navigation(&parse("https://example.com/")));
        assert!(!is_app_navigation(&parse("http://example.com/")));
        assert!(!is_app_navigation(&parse("file:///etc/passwd")));
        assert!(!is_app_navigation(&parse("javascript:alert(1)")));
    }

    #[test]
    fn loopback_http_is_not_handed_to_the_desktop() {
        let local = parse("http://127.0.0.1:8080/");
        assert!(!is_external_web_url(&local));
        assert!(is_external_web_url(&parse("https://github.com/giobuilds/lowerbeam")));
    }

    #[test]
    fn navigation_guard_blocks_remote_loads() {
        assert!(allow_navigation(&parse("https://tauri.localhost/")));
        assert!(!allow_navigation(&parse("https://example.com/")));
        assert!(!allow_navigation(&parse("file:///tmp/secret")));
    }
}
