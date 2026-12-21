mod atomic;
mod bridge;
mod commands;
mod instance;
mod menu;
mod migrate;
mod nav;
mod network;
mod paths;
mod profiles;
mod quit;
mod settings;

use std::sync::Mutex;

use bridge::shell_info;
use commands::apply_theme;
use nav::allow_navigation;
use network::NetworkGate;
use profiles::ProfileStore;
use quit::QuitHooks;
use settings::SettingsStore;
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};
use tauri::{Manager, RunEvent};

pub struct AppState {
    pub settings: SettingsStore,
    pub profiles: ProfileStore,
    pub network: NetworkGate,
    pub quit: QuitHooks,
    /// Set by a later phase once llama-server is listening. The Server menu
    /// opens this URL, the way Electron opens the supervisor's base URL.
    pub server_url: Mutex<Option<String>>,
    pub zoom: Mutex<f64>,
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = paths::data_dir();
    if let Err(err) = paths::prepare_data_dir(&data_dir) {
        eprintln!("could not create the data folder: {err}");
        std::process::exit(1);
    }

    let args: Vec<String> = std::env::args().collect();
    let _lock = match instance::acquire(&data_dir, &args) {
        instance::Acquire::Primary(lock) => lock,
        instance::Acquire::Secondary { code } => std::process::exit(code),
    };

    if let Some(from) = migrate::migrate_legacy_user_data(&data_dir) {
        println!("carried settings across from {}", from.display());
    }
    let tightened = atomic::tighten_tree(&data_dir);
    if tightened > 0 {
        println!("made {tightened} file(s) and folder(s) in the app's data private");
    }

    let settings = SettingsStore::open(paths::settings_path(&data_dir));
    let profiles = ProfileStore::open(paths::profiles_path(&data_dir));
    let network = NetworkGate::new(settings.offline());
    let theme = settings.theme();

    let state = AppState {
        settings,
        profiles,
        network,
        quit: QuitHooks::new(),
        server_url: Mutex::new(None),
        zoom: Mutex::new(1.0),
    };

    let app = tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            shell_info,
            commands::settings_get,
            commands::settings_patch,
            commands::settings_theme,
            commands::settings_set_theme,
            commands::network_get,
            commands::network_set_offline,
            commands::profiles_get,
            commands::profiles_list,
            commands::profiles_put,
            commands::profiles_forget,
            commands::profiles_forget_key,
            commands::app_about,
        ])
        .setup(move |app| {
            instance::bind_app(app.handle().clone());
            menu::install_menu(app.handle())?;

            let config = app
                .config()
                .app
                .windows
                .first()
                .cloned()
                .ok_or("tauri.conf.json is missing the main window")?;

            let window = WebviewWindowBuilder::from_config(app.handle(), &config)?
                .on_navigation(|url| allow_navigation(url))
                .on_new_window(|url, _features| {
                    // window.open and target=_blank must not spawn a second
                    // Lowerbeam window holding the same page.
                    let _ = allow_navigation(&url);
                    NewWindowResponse::Deny
                })
                .build()?;
            apply_theme(&window, &theme);

            // Later phases register child cleanup on this hook. Quit itself
            // runs every hook once, the way Electron's before-quit does.
            let handle = app.handle().clone();
            app.state::<AppState>().quit.register(move || {
                let _ = handle;
                instance::release();
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Lowerbeam");

    app.run(|app, event| {
        if let RunEvent::ExitRequested { .. } = event {
            app.state::<AppState>().quit.run_once();
        }
    });
}
