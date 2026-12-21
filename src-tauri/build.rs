fn main() {
    // `shell_info` is the only command this phase registers. The build script
    // turns it into the `allow-shell-info` permission the window capability grants.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["shell_info"])),
    )
    .expect("failed to run tauri-build");
}
