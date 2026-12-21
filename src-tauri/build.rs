fn main() {
    // Each registered command becomes an `allow-…` permission. The window
    // capability grants the ones the page is allowed to call.
    tauri_build::try_build(
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "shell_info",
            "settings_get",
            "settings_patch",
            "settings_theme",
            "settings_set_theme",
            "network_get",
            "network_set_offline",
            "profiles_get",
            "profiles_list",
            "profiles_put",
            "profiles_forget",
            "profiles_forget_key",
            "app_about",
        ])),
    )
    .expect("failed to run tauri-build");
}
