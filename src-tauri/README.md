# Lowerbeam Tauri v2 shell

Phase 0 put a Tauri v2 window around the real React renderer. Phase 1 gives
Electron and Tauri the same `window.llama` contract. The page picks the
Electron preload when it is already there, the Tauri adapter inside Tauri,
and the Phase 0 mock otherwise. Rust registers `shell_info`; every other
method still returns the mock, so the tabs paint while the Node backend
(settings, llama-server, downloads, MCP, coding) is ported.

The Electron app is unchanged and remains the shippable build.

## Fedora (GNOME on Wayland)

```bash
sudo dnf install webkit2gtk4.1-devel openssl-devel curl wget file \
  libappindicator-gtk3-devel librsvg2-devel libxdo-devel
sudo dnf group install "c-development"
# Rust 1.92 or newer, Node 22.12 or newer
npm install
npm run tauri:dev
```

Production-shaped build:

```bash
npm run tauri:build
```

The AppImage / RPM / deb land under `src-tauri/target/release/bundle/`.

### WebKitGTK DMA-BUF

On some AMD cards WebKitGTK's DMA-BUF renderer glitches or crashes under
Wayland. Compare both:

```bash
npm run tauri:dev
WEBKIT_DISABLE_DMABUF_RENDERER=1 npm run tauri:dev
```

### What to record

On the same machine, with the window idle on the Chat tab:

1. Idle RAM of the Tauri window versus the Electron AppImage (`ps` RSS of
   the process tree, or `systemd-cgtop` / GNOME System Monitor).
2. Package size of the Tauri bundle versus `Lowerbeam.AppImage`.
3. Whether the UI paints, tabs switch, and the window stays up with and
   without `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
4. That an external `https://` link does not navigate the app window.

Phase 0 passes when the real UI loads, every tab renders without a runtime
error, and those numbers are worth continuing the migration.
