//! What the desktop does for the app.

use crate::frame::Look;

/// What draws the window.
pub const WEBVIEW: &str = "WebView2";

/// There is only one desktop.
pub fn look() -> Look {
    Look::Windows
}

/// Windows draws the edge of every window.
pub const EDGED: bool = true;

/// Windows paints Mica behind the page: the desktop picture, blurred until
/// only its colours are left. It came with Windows 11.
pub fn mica() -> bool {
    windows_version::OsVersion::current().build >= 22000
}

/// Open a web address or a folder with whatever the desktop has for it. It
/// opens anything, programs too, so callers hand it nothing else.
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
