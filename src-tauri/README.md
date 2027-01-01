# Lowerbeam Tauri v2 shell

This is the desktop shell. The React renderer talks to `window.llama`, and
every method is a live Rust command. Settings, profiles and conversations
live in `~/.config/Lowerbeam`.

`XDG_CONFIG_HOME` and `LOWERBEAM_DATA_DIR` move the data folder. Files are
created 0600 and folders 0700.

Windows is on trial: see [below](#windows).

## Linux and Windows

What differs between the two systems is in `src/platform/`, and nowhere else:

| Folder | What is in it |
|---|---|
| `platform/linux/` | Linux, the same for every distribution |
| `platform/linux/distro.rs` | What differs between distributions: package names, install commands, Ubuntu's rule against sandboxes |
| `platform/windows/` | Windows |

Both have the same modules with the same functions, and only one is compiled.
The rest of `src/` calls them without asking which system it is on. A test
fails when a `cfg(windows)` or `cfg(unix)` appears outside the folder, or when
a program is started without `process::command`. Tests may still ask.

To change one system, change its folder. To add something both need, add the
function to both. A pull request is tested on the system whose folder it
changes, and on both when it changes anything they share. The Linux packages are
then started on each distribution the main README names.

Tests of the shared code run on both. What they need from a system is in its
`testing.rs`: a stand-in for llama.cpp, one for an MCP server, a program that
waits, a file that cannot be replaced. The stand-ins are in `tests/fixtures/`,
as `.sh` for Linux and `.mjs` for Windows. They answer alike, so what one
learns the other must too.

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
npm run tauri:installer
```

This puts an official llama.cpp build in the installer. `scripts/llama-windows.mjs`
downloads it once, as published, and checks it against the sha256 in
`windows/llama.json`; `node scripts/llama-windows.mjs pin` moves that to the
build llama.cpp recommends now. The programs the app does not start are left out,
and Visual C++'s runtime is added, which it needs and a new Windows does not
have. A llama.cpp of your own is used before it. `npm run tauri:build` makes an
installer without one.

The installer lands under `src-tauri/target/release/bundle/nsis/`. It is not
signed, so Windows warns about it. It installs for one person, into
`%LOCALAPPDATA%\Lowerbeam`, and needs no administrator. What only Windows
builds use is in `tauri.windows.conf.json` and `windows/`.

Data is kept in `%USERPROFILE%\.lowerbeam`, which only
`LOWERBEAM_DATA_DIR` moves. Who may read it is left to the folder it is in.
Uninstalling keeps it, unless the box to delete the app's data is ticked. The
first Windows builds kept it in `%LOCALAPPDATA%\Lowerbeam\Data`:
move that folder yourself to keep your chats.

Work's *Build* mode needs Windows 11, version 24H2 or later, with the
updates of August 2026 or newer. Commands run in Windows PowerShell, inside a
sandbox that is part of Windows (`src/platform/windows/sandbox.rs`). Without it the mode
is off, and the app says why. As on Linux, a command can change its copy of the
project and nothing else, and has the network only when you allow it. Some
things are different from Linux:

- A command can see the names of folders on the way to the project, and the
  environment variables you have saved in Windows. If you keep keys or tokens
  there, commands can read them.
- Git Bash does not start in the sandbox, and Rust projects cannot be linked.
- PowerShell reads every module installed for everyone before it refuses a
  command that does not exist. The app has it do that once, when Work looks for
  the sandbox. Where large ones are installed, such as those for Azure, that can
  take a minute, and such a command is slow until then.
- Vite and Vitest write to `node_modules` to load their config, which is
  read-only. They work with `--configLoader runner`.
- Where packages are links, as with pnpm and workspaces, some programs cannot
  open them. Allowing the network and dependency installs lets the run install
  its own.

### The Microsoft Store package

The same app in an MSIX package, with an official llama.cpp build inside. Not in
the Store yet. It needs the Windows SDK too.

```powershell
npm run tauri:store     # src-tauri/target/release/bundle/msix/
npm run test:app:store  # installs it, uses it and removes it; needs Developer Mode
```

- `scripts/msix.mjs` makes it, from `windows/store/`. The Store signs what it
  publishes, so the package is not signed.
- The llama.cpp in it is the one the installer has.
- The app knows this version by the manifest beside it (`src/store.rs`). It then
  uses the llama.cpp in the package, downloads none, and leaves updates to the
  Store. A build of your own can still be chosen.
- The Store wants a first number above 0, so 0.21.0 is 1.21.0.0 there.
- `windows/store/AppxManifest.xml` holds a stand-in identity until the name is
  reserved in Partner Center, which gives the real one.
- Data is in the same folder as the other Windows version's. Windows does not
  offer to delete it when it removes the app: Settings → Data does that.
