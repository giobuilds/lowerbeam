mod atomic;
mod bridge;
mod chat_stream;
mod commands;
mod conversations;
mod fit;
mod gguf;
mod gpu;
mod health;
mod hf;
mod instance;
mod llama_manage;
mod library;
mod llama_release;
mod local;
mod logs;
mod memory;
mod menu;
mod migrate;
mod models;
mod moe_fit;
mod nav;
mod network;
mod paths;
mod probe;
mod profiles;
mod quit;
mod runtime;
mod settings;
mod supervisor;
mod types;
mod vram_planner;

#[cfg(test)]
mod lifecycle_it;

use std::sync::{Mutex, OnceLock};

use bridge::shell_info;
use commands::apply_theme;
use nav::allow_navigation;
use network::NetworkGate;
use profiles::ProfileStore;
use quit::QuitHooks;
use runtime::Runtime;
use settings::SettingsStore;
use tauri::webview::{NewWindowResponse, WebviewWindowBuilder};
use tauri::{Manager, RunEvent};

pub struct AppState {
    pub settings: SettingsStore,
    pub profiles: ProfileStore,
    pub network: NetworkGate,
    pub quit: QuitHooks,
    /// Set once llama-server is listening. The Server menu opens this URL.
    pub server_url: Mutex<Option<String>>,
    pub zoom: Mutex<f64>,
    pub runtime: OnceLock<std::sync::Arc<Runtime>>,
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
        runtime: OnceLock::new(),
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
            commands::server_status,
            commands::server_start,
            commands::server_start_router,
            commands::server_ensure_model,
            commands::server_stop,
            commands::logs_since,
            commands::binary_info,
            commands::binary_list,
            commands::binary_select,
            commands::binary_health_check,
            commands::binary_devices,
            commands::gpu_sensors,
            commands::official_managed,
            commands::official_install,
            commands::official_cancel,
            commands::official_open,
            commands::official_remove,
            commands::official_pick,
            commands::models_list,
            commands::models_rescan,
            commands::models_fit,
            commands::models_plan,
            commands::models_plan_router,
            commands::machine_profile,
            commands::models_remove,
            commands::downloads_search,
            commands::downloads_files,
            commands::downloads_fit,
            commands::downloads_start,
            commands::downloads_cancel,
            commands::downloads_forget,
            commands::downloads_clear_finished,
            commands::downloads_list,
            commands::chat_list,
            commands::chat_get,
            commands::chat_create,
            commands::chat_save,
            commands::chat_remove,
            commands::chat_search,
            commands::chat_export,
            commands::chat_stream_start,
            commands::chat_stream_abort,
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

            let runtime = std::sync::Arc::new(Runtime::boot(
                paths::data_dir(),
                &app.state::<AppState>().settings,
                app.handle().clone(),
                &app.state::<AppState>().network,
            ));
            let _ = app.state::<AppState>().runtime.set(runtime.clone());

            let handle = app.handle().clone();
            app.state::<AppState>().quit.register(move || {
                if let Some(runtime) = handle.try_state::<AppState>().and_then(|state| state.runtime.get().cloned()) {
                    runtime.shutdown();
                    if let Some(url) = runtime.supervisor.base_url() {
                        if let Ok(mut slot) = handle.state::<AppState>().server_url.lock() {
                            *slot = Some(url);
                        }
                    }
                }
                instance::release();
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Lowerbeam");

    app.run(|app, event| {
        match event {
            RunEvent::ExitRequested { .. } | RunEvent::Exit => {
                app.state::<AppState>().quit.run_once();
            }
            _ => {}
        }
    });
}
