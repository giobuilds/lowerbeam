# Lowerbeam Tauri v2 shell

This is the desktop shell. The React renderer talks to `window.llama`, and
every method is a live Rust command. Settings, profiles and conversations
live in `~/.config/Lowerbeam`.

`XDG_CONFIG_HOME` and `LOWERBEAM_DATA_DIR` move the data folder. Files are
created 0600 and folders 0700.

Windows is on trial: see [below](#windows).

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

## Windows

Builds and runs on Windows 11, and is not released yet. It needs the Visual
Studio C++ build tools, Rust and Node as above, and WebView2, which Windows 11
has.

```powershell
npm install
npm run tauri:build
```

The installer lands under `src-tauri/target/release/bundle/nsis/`. It is not
signed, so Windows warns about it. It installs for one person, into
`%LOCALAPPDATA%\Lowerbeam`, and needs no administrator. What only Windows
builds use is in `tauri.windows.conf.json` and `windows/`.

Data is kept in `%USERPROFILE%\.lowerbeam`, which only
`LOWERBEAM_DATA_DIR` moves. Who may read it is left to the folder it is in.
Uninstalling keeps it, unless the box to delete the app's data is ticked. The
first Windows builds kept it in `%LOCALAPPDATA%\Lowerbeam\Data`:
move that folder yourself to keep your chats.

Coding's *edit and run* mode is off: it needs bubblewrap.
