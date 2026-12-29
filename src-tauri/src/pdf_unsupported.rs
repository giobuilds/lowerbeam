//! Saving as a PDF, where the app cannot do it yet. On Linux `pdf.rs` prints
//! through WebKitGTK; the WebView2 equivalent is still to be written.
use std::path::Path;

use tauri::AppHandle;

pub fn write(_: &AppHandle, _title: &str, _body: &str, _: &Path) -> Result<(), String> {
    Err("saving as a PDF does not work on Windows yet. Save it as Markdown instead.".into())
}
