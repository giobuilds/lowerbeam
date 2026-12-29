# Lowerbeam Tauri v2 shell

This is the desktop shell. The React renderer talks to `window.llama`, and
every method is a live Rust command. Settings, profiles and conversations
live in `~/.config/Lowerbeam`.

`XDG_CONFIG_HOME` and `LOWERBEAM_DATA_DIR` move the data folder. Files are
created 0600 and folders 0700.

Windows is not supported yet. A build made there keeps its data in
`%LOCALAPPDATA%\Lowerbeam\Data`, which only `LOWERBEAM_DATA_DIR` moves, and
leaves who may read it to the folder it is in.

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
