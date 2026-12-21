mod bridge;
mod nav;

use bridge::shell_info;
use nav::allow_navigation;
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![shell_info])
        .setup(|app| {
            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or("tauri.conf.json is missing the main window")?;

            WebviewWindowBuilder::from_config(app.handle(), &config)?
                .on_navigation(|url| allow_navigation(url))
                .on_new_window(|url, _features| {
                    // window.open and target=_blank must not spawn a second
                    // Lowerbeam window holding the same page.
                    let _ = allow_navigation(&url);
                    NewWindowResponse::Deny
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Lowerbeam");
}
