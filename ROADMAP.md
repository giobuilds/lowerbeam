# Lowerbeam roadmap

Lowerbeam is the local AI workbench for small (8 GB) GPUs. It works with the official llama.cpp and never forks it.

This page shows what we're working on and roughly in what order. Releases come out weekly-ish on Sundays, and plans may change as we learn more. Nothing here is a promise or a date, only what's planned.

## 0.15 "First five minutes" (released 18 Oct)

- Lowerbeam finds llama.cpp on your machine, or offers to download the official build for you, with the download checked before it's installed.
- Get from downloading the AppImage to your first chat reply without opening a terminal.
- Clearer project pages: a contributing guide, issue and PR templates, and Discussions.

## 0.16 "Engine inside" (released 25 Oct)

- Chat compaction now runs through one shared engine, with no change to how chat works for you. It's the groundwork for `lowerbeam serve`.
- A bigger, fairer test set for compaction (10 chats, 62 questions) that reports a median and a range, so results come with honest ranges.
- **Model cleanup.** The Models tab lists every model already on disk with its size, when you last launched it and any duplicate copies, and deletes the ones you don't need, along with a vision projector paired with them.
- **Light theme.** The window follows your system's light or dark setting, or you can pick one in Settings. Dark is unchanged.

## 0.17 `lowerbeam serve` (released 1 Nov)

- `lowerbeam serve` starts the model last launched in the app, or one named with `--model`, and leaves it running as a local API until you stop it. A model that will not fit is refused with a reason.
- If Local API is open to the network, it does not start without a key.
- Coding mode stops a run that repeats itself. A model with no native tool calling can still run it when its capability record says to use a text tool format.
- Coding mode can ask for a short map of the project's files, and can compact a long run into a checked snapshot. Both stay off unless asked.
- The Tauri build in 0.19 does not have the text tool format, the project map or the snapshot yet. See 0.20.

## 0.18 "Hybrid" (released 8 Nov)

- A mixture-of-experts quant that does not fit in VRAM is marked hybrid, using free VRAM and system RAM together. The Models list recommends IQ2_M or a Q3 on an 8 GB card and Q4_K_M on a 12 GB card.
- *Experts in the computer’s memory*, on the page of a model, puts the experts in system RAM. `lowerbeam serve` does the same when the saved launch left them on the GPU. A long trained context warns when its KV cache would erase that speed.
- The Models search hides MTP heads and speculative draft GGUFs unless Chat-runnable only is turned off. A vision projector is still downloaded with the model it belongs to.

## 0.19 "Profiles v0" (released 21 Dec)

- A shared, public database of GPU and model profiles: launch settings and speeds people have measured on real cards.
- When there's a match for your GPU and model, Lowerbeam uses it as a starting point, then confirms it with a quick run on your machine.
- Your own measured settings always win over the shared ones.
- Share your numbers through a pre-filled issue form. Nothing is sent automatically.
- The shared database and the matching were not in the app after the move to Tauri. See *Shared GPU profiles* under Later.
- **GPU readout.** Live power, temperature and clock speed for AMD and NVIDIA cards, so you can see when a small card is throttling and why a run got slower.
- **Network badge and offline switch.** A badge shows when Lowerbeam is reaching the internet and why, and one switch turns all of it off. Running locally should be easy to check, not just a claim.

## 0.20 "Easier for everyone" (released 23 Dec)

- **Catching up after the move to Tauri.** `lowerbeam serve` and `lowerbeam run` are back in 0.19.1. Edit and run (with commands in a bubblewrap sandbox), the project map, checked snapshot compaction, saved chat slots, the capability record, the text tool format and "Measure this model" are back on `main`. Web pages open in your browser: the Electron build's in-app reader is not coming back in 0.20, because a page inside the app can still load from this computer or your network. Matching your card against the shared profiles waits for the public catalog, which is not published yet.
- **Rust + Tauri v2 desktop app (landed on `main`).** Replaced Electron with a native Rust + Tauri v2 backend for much smaller packages, faster startup and lower idle memory, while keeping the same UI and local-first architecture.
- **Accessibility pass (landed on `main`).** Labels for screen readers, keyboard focus you can see, and checked contrast in both themes, so the app works for more people.
- **"Try the next quant up" (landed on `main`).** After a launch, if there's VRAM to spare, Lowerbeam suggests the next higher-quality version of the same model that would still fit. A free quality gain on a card where every gigabyte counts.

## 0.21 "Codex-style Chat & Coding" (next)

- **File creation and editing tools.** Give local models reliable tools to create, read and edit files in a workspace, with clear diffs and tool-call feedback, so Chat and Coding mode feel like a focused coding agent rather than plain text chat.
- **Better tool and MCP reliability for small models.** Stricter tool-call handling and recovery when a smaller model mangles a tool call or MCP server schema, so local models actually complete multi-step tasks instead of promising to do them.
- **Project-based conversations.** Create, resume and manage coding conversations within projects. Follow-up prompts stay in the same conversation and retain relevant context across restarts.
- **Redesigned Coding workspace.** A conversation sidebar, scrollable chat timeline, bottom composer, live progress and collapsible tool activity.
- **File creation and editing.** Reliable workspace tools, reviewable diffs, sandboxed tests and explicit approval before applying changes.
- **Small-model tool and MCP reliability.** Validate tool arguments, recover from malformed calls, prevent loops and verify completed work.

## Later

- **Shared GPU profiles (landed on `main`).** A public list on GitHub of how models run on people's computers: processor, graphics card, memory, model, settings and speed, without names. *Use a matching profile* finds the computers most like yours, and *Share* adds yours after you have seen what is in it.
- **Windows support.** First a trial run to check what works, then a proper port. *Edit and run* works in the trial, in a sandbox that is part of Windows 11.
- **A simpler, more polished look.** A redesign of the whole app: fewer words and explanations on screen, icons where they say it better, and an easier switch between Chat and Coding. This comes before the app goes into any store.
- **First-run setup (landed on `main`).** The first start opens a few short screens instead of an empty chat. They look at your graphics card, processor and memory and suggest a model that fits, which you can take or skip. Then they try the model and start it, so the last button opens a chat that is ready to answer.
- **App stores.** Install Lowerbeam and get its updates the way you do for other apps. The Microsoft Store for Windows, then COPR for Fedora and the AUR for Arch. Debian and Ubuntu, AppImageHub and Flathub are looked at after those. The packages on GitHub stay until a store has replaced them.
- **Ask your documents (landed on `main`).** Point Lowerbeam at a folder and chat about what is in it. Every passage comes with its document and page.
- **Voice.** Dictation in Chat and Work landed on `main`: press the microphone, speak, and your words appear in the message box to check before you send them. A small speech model writes them down, so it works with every chat model. Then spoken replies. All of it runs fully on your machine.
- **Compaction research.** Keep long chats useful on small cards by keeping facts rather than a vague summary, and publish the results with their limits.
- **Memory across chats.** Keep the important facts outside the context window so small models stop losing track. Built in this order, and each step has to beat plain compaction before the next one starts:
  1. **Task journal.** The goal, decisions, files changed, test results and next step, saved as records that survive compaction and restarts.
  2. **Project note and chat search.** A short note of key project facts at the start of each chat, plus one tool to search past chats and quote them exactly. Built on SQLite full-text search.
  3. **Smarter Coding mode search.** Reuse the existing search and mark entries as stale when a file's hash changes.
  4. **Context budget.** Fit relevant memory, code and recent messages into a fixed token budget, with links back to the source.
  5. **Through `lowerbeam serve`.** Let apps like Chevron use the same memory.

  Saved only after a chat ends, kept on your machine, and you can see, correct, turn off and delete everything. Secrets are never kept. Measured against compaction for task completion, repeated failures, tokens and speed, including a forced compaction partway through a task.
- **Mobile companion app.** Lightweight native apps for Android and iOS that connect remotely to your home PC running `lowerbeam serve` (for example over Tailscale), so you can pick or start a model, send prompts or tasks, and watch responses and tool calls stream live while away from home.

## Ideas

Worth doing, not yet scheduled. Tell us in Discussions if one matters to you.

- **Usage dashboard.** Tokens and speed per model over time, kept on your machine, so you can see which models are actually worth the space.
- **Answer arena.** Ask two models the same question, one after the other so they share one small card, and compare the answers blind.
- **Lessons from past runs.** Remember what worked and what failed in earlier tool runs and bring it up when relevant. Parked until the task journal proves itself, because a model recording its own lessons can repeat its own mistakes.

## Not planned

- Forking or patching llama.cpp. Lowerbeam uses the official builds. The Windows installer and the Microsoft Store version have one inside, so that nothing has to be downloaded before the first model. The Linux packages have one too, which Lowerbeam builds from the same unchanged source, without OpenSSL: the official one needs OpenSSL 3, which some systems no longer come with.
- Fine-tuning or training models.
- A plugin system. MCP servers already let you add tools.

## How to help

Found a bug, have an idea, or want to share how Lowerbeam runs on your GPU? Open an issue at https://github.com/giobuilds/lowerbeam/issues.
