//! What the desktop does for the app.

use crate::frame::Look;

/// What draws the window.
pub const WEBVIEW: &str = "WebKitGTK";

/// The look that goes with the desktop the app was started on.
pub fn look() -> Look {
    look_for(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

/// The names a desktop goes by, its own first: Ubuntu's is `ubuntu:GNOME`.
fn look_for(desktop: &str) -> Look {
    let is = |name: &str| desktop.split(':').any(|own| own.eq_ignore_ascii_case(name));
    if is("KDE") {
        Look::Kde
    // Budgie says GNOME as well, for its programs, and has a look of its own.
    } else if is("GNOME") && !is("Budgie") {
        Look::Gnome
    } else {
        Look::Neutral
    }
}

/// A window with its own bar gets nothing around it from the desktop, not even an edge.
pub const EDGED: bool = false;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_desktop_gets_its_look() {
        for (desktop, look) in [
            ("GNOME", Look::Gnome),
            ("ubuntu:GNOME", Look::Gnome),
            ("GNOME-Classic:GNOME", Look::Gnome),
            ("KDE", Look::Kde),
            ("Budgie:GNOME", Look::Neutral),
            ("X-Cinnamon", Look::Neutral),
            ("XFCE", Look::Neutral),
            ("sway", Look::Neutral),
            ("", Look::Neutral),
        ] {
            assert_eq!(look_for(desktop), look, "{desktop}");
        }
    }
}
