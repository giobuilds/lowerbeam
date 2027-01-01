# Lowerbeam

![Lowerbeam Banner](brand/banner.png)

<div align="center">
<b>The local AI workbench for small GPUs.</b>

[![CI](https://github.com/giobuilds/lowerbeam/actions/workflows/ci.yml/badge.svg)](https://github.com/giobuilds/lowerbeam/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/giobuilds/lowerbeam)](https://img.shields.io/github/v/release/giobuilds/lowerbeam)
[![License](https://img.shields.io/github/license/giobuilds/lowerbeam)](https://img.shields.io/github/license/giobuilds/lowerbeam)
[![Platform](https://img.shields.io/badge/platform-Linux%20x86__64-informational)](https://github.com/giobuilds/lowerbeam/releases)
</div>

Lowerbeam helps you get the most out of local models on an 8 GB card. It sets up the official [llama.cpp](https://github.com/ggml-org/llama.cpp) for you, or uses the one you already have, and gives you one desktop app to pick a model that fits, launch it well, and actually use it.

- **Fits your card.** VRAM and speed estimates before you download, tuned launch settings, and clear reasons when something won't fit. See how models run on computers like yours, and share how they run on yours.
- **Ready in five minutes.** llama.cpp is included, or it uses the one you have. No terminal needed.
- **Chat, tools and coding.** Chat with compaction for long conversations, web tools, MCP servers, and a coding mode that only ever edits a copy of your project.
- **Yours.** Everything runs locally, with no telemetry.

Lowerbeam uses llama.cpp as it is and never forks it. It runs on Linux (x86_64) today.

[Roadmap](ROADMAP.md) · [Contributing](CONTRIBUTING.md) · [Discussions](https://github.com/giobuilds/lowerbeam/discussions)

![Chats Window](brand/screenshots/chat-window.png)
---

## Install

Download `Lowerbeam.AppImage` from [Releases](https://github.com/giobuilds/lowerbeam/releases), make it executable, and run it:

```bash
chmod +x Lowerbeam.AppImage
./Lowerbeam.AppImage
```

Or install the RPM on Fedora, openSUSE and their relatives, or the `.deb` on Debian and Ubuntu.

llama.cpp is included: a Vulkan build, which also runs without a graphics card. Lowerbeam makes it from llama.cpp's unchanged source, without OpenSSL ([how](scripts/llama-linux.mjs)). If you have a llama.cpp of your own, that one is used, and you can switch under *Models*. There you can also download a newer official build into Lowerbeam's data folder. The official build needs glibc 2.34 or newer and OpenSSL 3, which Arch (`sudo pacman -S openssl-3`) and Fedora 45 (`sudo dnf install openssl3-libs`) no longer install by default. Checking for a newer official build is off until you turn it on.

## What you get

| Area | What it covers |
| --- | --- |
| **Setup** | The first start shows what your computer has, suggests a model that suits it, tries it and starts it. You can skip it |
| **Local API** | OpenAI-compatible endpoint for editors and agents, set up under *Settings*. `lowerbeam serve` starts the last launched model with no window |
| **Models** | The GGUF files on your disk, a Hugging Face search that says what fits before you download, and the llama.cpp that runs them, with its log and the temperature and memory of your graphics card |
| **Settings for each model** | Fitted to your computer by default, or your own, with an estimate of the graphics memory. What worked is remembered. `llama-bench` finds the fastest |
| **Chat** | Streaming markdown, files the model writes for you to download, search/export, images, JSON/GBNF constraints, compaction |
| **Your documents** | Choose a folder and ask about what is in it: PDF, Word, LibreOffice, text and Markdown. The answer says which document and page it is from |
| **Dictation** | Talk instead of typing, in Chat and Work. A speech model on your own computer writes it down |
| **Work** | Ask about a project, edit a copy you review and apply, or *Build* with sandboxed commands. It looks up your libraries in the versions you have installed. `lowerbeam run --task "..."` does a run from the terminal |
| **MCP** | Extra tools from stdin/stdout MCP servers |

## Requirements

**Linux on x86_64 only.** Releases are an AppImage, an RPM and a deb. Windows and macOS are not supported yet. The Windows app is a trial that you can [build yourself](src-tauri/README.md#windows).

| | Needed |
| --- | --- |
| Distro | Ubuntu 24.04, Debian 13, openSUSE Leap 16, or newer; or a current Fedora or Arch. Each release is started on Ubuntu, Debian, Fedora, openSUSE and Arch before it is published |
| glibc | 2.39 or newer, for every package |
| llama.cpp | Unified `llama` CLI or `llama-server`, or let Lowerbeam download one |
| GPU | Whatever your llama.cpp build supports (Vulkan, ROCm, CUDA, or CPU). With integrated graphics only, a short test under *Models* finds out whether they or the processor are faster |
| Memory | Enough for the model you use; *Models* says what fits before you download |

**For *Build*, and MCP servers in the sandbox**: bubblewrap (`bwrap`) and unprivileged user namespaces. Without them everything else still works, and the app says which part is missing.

- The deb and the RPM bring bubblewrap with them. For the AppImage, install it: `sudo dnf install bubblewrap`, `sudo pacman -S bubblewrap` or `sudo apt install bubblewrap`.
- **Ubuntu 24.04** has AppArmor refuse user namespaces to programs it has no rule for (26.04 has a rule for bubblewrap already). The deb installs a rule for Lowerbeam alone, so there is nothing to do. **On Ubuntu 24.04, prefer the deb**: an AppImage can't install one. To use the AppImage there, turn on Ubuntu's own rule for bubblewrap, then quit Lowerbeam and open it again:

  ```bash
  sudo apt install apparmor-profiles
  sudo cp /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/
  sudo apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict
  ```
- Commands get Node from the one on your `PATH`, lent to the box read-only; without one they run with the system's tools only.

## Build from source

```bash
npm install
npm run tauri:dev  # renderer hot-reload
npm test           # unit suites
npm run tauri:build  # AppImage, RPM and deb under src-tauri/target/release/bundle/
```

Node 22.12 or later, and Rust 1.92 or later. The Linux build needs WebKitGTK 4.1. On Fedora, `libxcrypt-compat` is needed for the RPM target.

## Privacy and security

No telemetry, analytics or account. [PRIVACY.md](PRIVACY.md) lists every network connection and how to turn each off. One switch turns the app's own network requests off. To report a vulnerability, use GitHub's private reporting (**Security** → **Report a vulnerability**). See [SECURITY.md](SECURITY.md).

## Licence

MIT. See [LICENSE](LICENSE).
