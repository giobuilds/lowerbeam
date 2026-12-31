# Contributing to Lowerbeam

Thanks for taking an interest in Lowerbeam, the local AI workbench for small
(8 GB) GPUs. Help of every size is welcome, from a single speed measurement to
a pull request.

## Ways to help

- **Report a bug.** Open an issue and include:
  - your Lowerbeam version (shown in About) and how you installed it
    (AppImage, RPM or from source);
  - your distribution;
  - your GPU and how much VRAM it has;
  - your llama.cpp build (the official download, or your own build and its
    backend: Vulkan, ROCm, CUDA or CPU);
  - the model and its quantisation;
  - the steps to reproduce it, what you expected and what happened instead;
  - the server log, if the problem involves the server.
- **Share a profile.** Start a model and press *Share* on its launch profile, on
  the Server panel. That adds how it runs on your computer to
  [the public list](https://github.com/giobuilds/lowerbeam-profiles), which
  Lowerbeam shows to people with a computer like yours.
- **Share a measurement.** Figures from other programs, such as `llama-bench`,
  and how much VRAM a launch really took help too, because Lowerbeam's estimates
  are calibrated against them. Open an issue with your GPU and VRAM, the model
  and quant, the context size, your launch settings, what you measured and your
  Lowerbeam version.
- **Improve the docs.** If something in the README was unclear or wrong for
  you, a fix is a great first pull request.
- **Write code.** For anything bigger than a small fix, please open an issue
  first so we can agree on the approach before you spend time on it.

## Questions

Please ask questions in
[GitHub Discussions](https://github.com/giobuilds/lowerbeam/discussions)
rather than opening an issue. Issues are for bugs, measurements and agreed
work.

## What Lowerbeam will not do

Lowerbeam drives the llama.cpp you have, or the one that comes with it: on
Windows an official build left as it is, on Linux one made from the same
unchanged source. It does not fork or patch llama.cpp, and pull requests that do
are not accepted. Fine-tuning and training models are
also out of scope. Bugs in llama.cpp itself belong in
[its own tracker](https://github.com/ggml-org/llama.cpp/issues).

Only Linux on x86_64 is supported for now. See [ROADMAP.md](ROADMAP.md) for
what is planned.

## Running from source

You need Linux on x86_64 and Node.js 22.12 or newer. The repository's
`.nvmrc` pins Node 24, which is what Lowerbeam is developed on, so with nvm
you can run `nvm use`.

```bash
git clone https://github.com/giobuilds/lowerbeam.git
cd lowerbeam
npm install
npm run tauri:dev  # starts the app with renderer hot reload
```

You do not need a GPU or a model to work on most of the app, but you will
need a llama.cpp build to try the server. Lowerbeam can download the official
one for you, in the setup of the first start or under *Server*.

The *edit and run* coding mode and its tests need bubblewrap on Linux. The
Requirements section of the [README](README.md) explains how to install it
and what Ubuntu needs. On Windows they use a sandbox that is part of Windows 11,
and the tests are skipped where it is missing.

To build the packages, run `npm run tauri:build`, which writes the AppImage,
RPM and deb under `src-tauri/target/release/bundle/`. On Fedora the RPM also
needs `sudo dnf install libxcrypt-compat`. The Linux build needs WebKitGTK 4.1
and Rust 1.92 or newer. On Windows it writes an installer: see the
[Tauri README](src-tauri/README.md#windows).

### Where things live

| Path | What it holds |
| --- | --- |
| `src-tauri/` | The Rust and Tauri v2 shell: llama.cpp lifecycle, models, downloads, coding, MCP and updates |
| `src-tauri/src/platform/` | What differs between Linux, its distributions and Windows. The rest of the Rust code asks nothing about the system |
| `src/context/` | Context management and compaction |
| `src/renderer/` | The React interface |
| `src/shared/` | Types, the `window.llama` contract and schemas used by the window |
| `tests/unit/` | Test suites for the window's code. The Rust side has its tests beside the code |
| `scripts/` | Release, checksum and audit scripts |
| `scripts/smoke/` | The test that uses the built app: `checks.mjs` for what is the same everywhere, `linux.mjs` and `windows.mjs` for the rest |

## Before you open a pull request

Run these from the repository root. CI runs the same checks on Node 22.12 and
Node 24 for every pull request. It tests and builds the app on the systems the
change can reach: on Linux or on Windows when it is in that system's folder, and
on both when it is in what they share. One that changes only docs or unit tests
skips that. `scripts/ci-paths.mjs` has the rules.

```bash
npm run typecheck   # TypeScript, for the renderer and shared modules
npm test            # unit suites, which need nothing but a checkout
npm run build       # type check, then a production renderer build
(cd src-tauri && cargo test)   # the Rust side; on Linux it needs bubblewrap, on Windows Node on PATH
```

`npm test -- planner` runs only the suites whose name contains `planner`.
There is no separate lint step; the type check is the gate.

`npm run test:app` starts the built app on a virtual display and uses it: it
clicks through the tabs, chats with a fake llama.cpp, and runs tools and coding
changes. It takes about 15 seconds, opens no window and uses none of your data.
Build first with `npx tauri build --no-bundle`; it also needs Xvfb
(`xorg-x11-server-Xvfb` on Fedora, `xvfb` on Ubuntu). CI runs it on the packaged
build. With `mutter` installed it also checks the app on a Wayland desktop. CI
skips that part: it needs a graphics card to show the bugs it is for.
Run it if your change touches the Rust side or `window.llama`.

`npm run test:app:windows` is the one for Windows. It installs the built
installer into a temporary folder, has the app do the same things and a coding
run in the sandbox, and uninstalls it. It takes about two minutes and does show
a window. It stops where Lowerbeam is already installed. To use an app you just
built, without installing it, add `-- --app` and the path of its
`lowerbeam.exe`; `npx tauri build --debug --no-bundle` makes one in a minute.
`npm run test:app:store` is for the Microsoft Store package.

A check that both systems can pass goes in `checks.mjs`, and runs on both.

Neither test uses your microphone. On Linux a stand-in for `parec` plays a
recording, and on Windows the app plays the file in `LOWERBEAM_TEST_MICROPHONE`:
16-bit samples, 16,000 a second, in one channel, with no header.

The window has the look of the desktop it is on. Start the app with
`LOWERBEAM_LOOK` set to `windows`, `gnome`, `kde` or `neutral` to see another.

The tests use no framework. Each suite in `tests/unit/` is a `.test.ts` file
that imports the app's own modules and uses `node:assert`, so the existing
suites are the best guide to writing a new one.

## Pull request guidelines

- **Keep it small and focused.** One fix or feature per pull request is far
  easier to review than several mixed together.
- **Link the issue** it addresses, if there is one.
- **Add a test for a fix.** Ideally the test fails without your change and
  passes with it.
- **Add a CHANGELOG entry.** Add one line under `## [Unreleased]` in
  [CHANGELOG.md](CHANGELOG.md), in the section for your kind of change:
  Breaking, Added, Changed, Fixed or Security. Write it for the people using
  the app, saying what they will notice rather than how the code changed.
- **Leave the version alone.** Do not change `version` in `package.json`.
  The version only changes when a release is cut, with
  `npm run release:prepare`, which moves the Unreleased entries under the new
  version.
- **Respect the security boundaries.** The window and anything it shows are
  treated as untrusted. Tauri commands refuse any request that is not from
  the app's own page, and input from the window is checked with the schemas
  in `src/shared/schema.ts`. New commands should do the same. A coding run
  only reads inside its project and its grant, and edits only a copy of the
  project, never the project itself. Changes that weaken any of this need a very good reason and a
  conversation in an issue first. [SECURITY.md](SECURITY.md) lists what is in
  scope.
- **Do not add telemetry.** Lowerbeam has none. If your change makes a new
  network connection, update [PRIVACY.md](PRIVACY.md) in the same pull
  request.

### Commit messages

Write the subject as one short sentence in the imperative that says what the
change does, ending with a full stop. If it relates to an issue, put the
number at the end:

```
Let a slow official llama.cpp download finish. (#194)
```

### Using AI tools

AI-assisted contributions are welcome. You are responsible for every line you
submit, however it was written, so please read, run and understand the code
before you open the pull request, and be ready to explain it in review.

## Reporting a security issue

Please do not open a public issue for a vulnerability. Report it privately
through the repository's **Security** tab, under **Report a vulnerability**.
[SECURITY.md](SECURITY.md) explains what to include and what to expect.

## Licence

Lowerbeam is released under the [MIT Licence](LICENSE). By contributing, you
agree that your contribution is licensed under the same terms.
