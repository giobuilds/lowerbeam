# Changelog

What changed in each release, for the people running it. Every pull request
adds a line under **Unreleased**, in the section that says what kind of change
it is; a release moves those lines under its version (`npm run release:prepare`).

Sections, and the version bump they call for (see `npm run release:suggest`):

- **Breaking** — something that worked stops working, or works differently,
  for someone already using it: a setting, a file format, a workflow. *Major*
  from 1.0; before 1.0, *minor*.
- **Added** — something new a user can do. *Minor*.
- **Changed** — different behaviour that is not new capability and breaks
  nothing. *Patch*.
- **Fixed** — a bug. *Patch*.
- **Security** — a fix to what the app, a model or a page can reach. *Patch*.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Breaking

- The local API asks for a key when its port is automatic. Lowerbeam makes a new one at each launch and uses it itself, so other programs on this computer can no longer use the model by finding the port. *Copy*, under *Settings*, *Local API*, gives it to a program of yours, `lowerbeam serve` prints it, and the built-in web page of llama.cpp asks for it. A fixed port works as before, with the key you set or none, and so does a key of your own.

### Added

- The models you find under *Models* show how large they are and whether they fit this computer, before you open one.
- The menu at the top of a chat has its settings, *Compact* and *Delete* beside the two exports. A task in Work has such a menu too, and can be saved as Markdown.
- Work has a search, beside *Open folder*. It finds a task by what was asked, what was answered and its project.
- You can choose how much a model thinks before it answers: *Auto*, *Low*, *Medium* or *High*, in the message box of a model that thinks, and in Settings. It holds for Chat and Work.
- Lowerbeam starts the model you used last when it opens, with the settings it last worked with. If the computer went down while a model was loading, it leaves that out once. *Start last model on launch*, in Settings, switches it off.
- You can use what works for others. *Use a matching profile*, in the setup and on the page of a model, shows which models people run on a computer like yours, with which settings and how fast, from [a public list on GitHub](https://github.com/giobuilds/lowerbeam-profiles). Pick one and Lowerbeam starts the model that way, then compares the speed with yours. The list is only fetched when you press that button, and settings that already worked on your computer are kept.
- *Share* on a launch profile adds yours to that list. It now also says which processor, memory and system you have, and a window shows everything that is shared before the browser opens. You post it on GitHub under your GitHub name; the list itself has no names. The model has to be running, so that its speed can be measured.
- Work can look up the libraries your project uses, in the versions you have installed. The model gets the passages that fit from their readme, types and comments, so it does not have to remember how another version worked. It covers npm, Python environments, Rust and Go, and nothing is downloaded for it.
- Chat can search your own documents. Choose a folder under *Tools*, switch *Search documents* on in a chat's settings, and ask: the model gets the passages that fit, and the answer lists the documents they came from, with the page of a PDF, for you to open. It reads PDF, Word, LibreOffice, text, Markdown and web pages, on this computer, and changes nothing in the folder. A PDF that is only a scan has no text to find. Once a chat has passages from your documents, a web search or a page it wants to read waits for you to allow it.
- You can dictate a message in Chat and a task in Work. Press the microphone beside the message box and talk: the text appears in the box as you go, and you can change it before you send it. It needs a speech model, a download of 1 GB that Lowerbeam offers the first time. That model runs on the processor, so your graphics memory stays free for the chat, and your voice never leaves the computer.
- Chat can calculate. A model gets a tool for arithmetic, percentages and units of length, mass, volume, time, digital storage and temperature, so it does not have to work them out itself. It runs on this computer and needs no internet. It is on in new chats and can be switched off with the other tools. Chats you already have stay as they are.
- A model in Chat knows today’s date and your time zone, also when a chat goes on another day. A chat from before this version learns it with your next message.
- On Linux, an MCP server on this computer can run in a sandbox. New ones do, unless you switch it off for that server under *Tools*. There it has a folder of its own, and the folders you choose, each *Read only* or *Can change*. It has no network unless you turn on *Allow internet*, and then it reaches the internet but not your local network or other programs on this computer. Files that look like credentials are hidden from it. One started with `npx` or `uvx` is downloaded once, at one exact version and without running install scripts, and that version is used until you press *Check for update* and then *Update*. The version it has stays if the new one cannot be downloaded. If the sandbox does not work, the server is not started. Servers you already have stay outside the sandbox and are marked so.
- Each tool of an MCP server has a switch under *Tools*. One that is off is not offered to any model, and the server keeps running.
- Coding can use MCP servers. Under *Tools* you choose where each one is offered: Chat, *Inspect*, *Edit in a copy*, *Edit and run*. It is only Chat until you choose more. The run pauses before each call, shows what it will send, and goes on when you press *Allow* or *Don’t allow*. A server in the sandbox is started anew for each run and sees the copy of your project, never the project itself, or the project read only in *Inspect*. Calls to it are not asked about when it has no internet and no folder it can change. `lowerbeam run` offers none, as it has no window to ask in.
- The first start opens a short setup in place of an empty chat. It shows what your computer has and suggests a model that suits it, or uses one you already have. It downloads the model when you say so, starts it and tries it, so the last button opens a chat that is ready to answer. Where the only graphics are part of the processor, it also tests which of the two is faster and uses that one. You can skip it, and run it again under *Settings*. If you already use Lowerbeam and have a model, it does not open by itself.
- On a computer whose only graphics are part of the processor, Lowerbeam can test which of the two runs your model faster, and uses that one from then on. The test takes up to a few minutes and is under *Models*, below llama.cpp, where you can also choose yourself. With a graphics card of its own, nothing changes.
- The Windows installer has an official llama.cpp build inside, as the Linux packages do, so nothing has to be downloaded before the first model. One you chose, downloaded or installed yourself stays in use.
- The Linux packages have llama.cpp inside, so nothing has to be downloaded before the first model, and OpenSSL 3 is no longer needed. It is used when you have no llama.cpp of your own. One you chose, downloaded or installed yourself stays in use, and you can switch under *Models*.
- When a coding run is compacted, the run shows the summary the model was given in place of its earlier messages, also after a restart. If compacting failed, it says why. Runs from before this version say that the summary was not saved.
- *Compact now* in the context readout of a coding run. It replaces the older messages with a summary before the model’s next step, also when automatic compaction is off.
- Chat can work with dates and times. A model gets a tool that converts a time between time zones, with summer time, counts the days between two dates, and knows what time it is now. It runs on this computer and needs no internet. It is on in new chats and can be switched off with the other tools. Chats you already have stay as they are.

### Changed

- *Local*, in the title bar, opens a small panel with what is online right now and the *Offline* switch. One click on it no longer cuts the connection.
- A message you change stays in its place in the chat, in the same box it was written in.
- Settings is a page of its own, not a window over the app. It has everything about the app itself: the theme and style, dictation, Offline, the Local API, the memory notes, your data, and the version with its updates, which was in the window *About*.
- What a model did before it answered in Chat is a line for each step, such as *Searched the web for “ferry times”*, that opens to what it found. The pages and documents it used are one row of buttons under that. A file it wrote, a question before a tool runs and a note about a full context are shorter too.
- A chat's settings are shorter. Each tool is a button, an MCP server is one button with its tools behind it, and what few people change is under *Advanced*. *Compact by itself* is behind the ring that shows the context, and *Export* is in the menu at the top of the chat. *Report* asks in one line.
- Work is a shorter page. What the model did is one line, *12 steps*, that opens into plain words. The changes are one card with *Apply*, the files and the last test, and a click on a file shows its changes beside the conversation. *Access*, in the message box, has the network, package installs and other folders. Compacting is behind the ring, the project map under *Tools*, and both stay as you set them. *Measure this model* is now *Test*, under *Work* on the page of a model. The settings and the guide of Work are gone.
- Tools is a short page. Each MCP server has a page of its own, with its state, what it can reach and its tools. *Restart* starts it again, and *Remove* asks first.
- You can give Lowerbeam the style of another desktop: Windows, GNOME, KDE or a minimal one, under *Settings*. *Automatic* is the one of your own desktop.
- Models is one page, with what was under Server and Tuning. It has the models on this machine and the downloads side by side, then the search for more, then llama.cpp and your graphics card. *Use* starts a model. Several models at once and the log are under *Advanced*.
- Each model has a page of its own, with its settings, a test and the comparison of speeds. Click its name to open it. A model you have not used yet starts from the defaults, not from the settings of the one before it.
- A new chat greets you with the message box in the middle and a few ways to begin. A question you asked sits in a bubble. *Copy*, *Retry* and *Report* are icons under each reply, and *Save as file*, *Save as PDF*, *Search the web* and *Delete* are behind the three dots. A model's reasoning says how long it thought.
- Coding is now Work. Its modes are *Ask*, *Edit* and *Build*, in place of *Inspect*, *Edit in a copy* and *Edit and run*. What each mode can do is the same. `lowerbeam run --mode` still takes `inspect`, `edit` and `run`.
- Tools is a page of its own, not a window over the app. It lists the tools that come with Lowerbeam, the ones still to come, the search engine, and the MCP servers.
- The message box in Chat and Work has everything in one place. The model is in it: pick another one there and it starts in place of the one that runs. A ring shows how full the conversation is, with the numbers and *Compact now* behind it. *Search* is an icon you switch on for the next message, and you can write while a model loads.
- The menu bar is gone. *New chat*, *Models*, *Settings*, *Run setup again* and *About* are behind the three dots, and the keyboard shortcuts are the same. They are in the title bar, which is part of the app now. The list of llama.cpp's flags is beside *Extra flags* on the page of a model, and still under F1.
- The window looks at home on your desktop. On Windows, GNOME and KDE it has their title bar, font and corners, and on every other Linux desktop a neutral look. On GNOME the switch between Chat and Work is in the title bar, with a button that hides the column on the left.
- On Windows 11 the colours of your desktop picture show softly through the window, as in Windows' own apps (Mica). It follows light and dark. Switch off *Transparency effects* in Windows for plain colours.
- One column on the left has everything: Chat and Work at the top, your chats or projects below, and Models and Settings as icons at the bottom. Tools is beside Settings. The tabs at the top are gone. A plus beside a project starts a new task in it.
- A model working on your code can ask where a name is defined and where it is used, with its *search* tool. It gets up to ten places with their lines, and the start of each definition, without the same word in comments, text or longer names. That works for TypeScript, JavaScript, Python, C, Rust and Go. In other files, usages are found as whole words.
- While a coding run is going, its context readout includes what files and commands have added since the model’s last reply. It is an estimate, shown as *about*, until the next reply gives the measured number.
- The network badge shows when Lowerbeam talks to an MCP server on the web, and when an MCP server in the sandbox uses the internet. *Offline* now takes the internet from a sandboxed server that is already running, in Chat and in a coding run. It runs on, and has it back when you turn *Offline* off.
- When a coding run runs your tests, the model gets how many passed and failed, and the first five failures with their file, line and message, in place of the last 6,000 characters of the output. That leaves more of its context for the work. It is for `cargo test`, Node’s test runner and Python’s `unittest`; other commands are as before. The run still keeps the whole output.
- When code does not compile in a coding run, the model gets the first eight errors, one line each with file, line and message, and the number of warnings. Errors in files it changed come first. It is for `cargo` and TypeScript’s `tsc`; the run still keeps the whole output.

### Fixed

- On a computer without a graphics card, *Find models* says what fits in its memory. It said *Unknown* for every size. While a model is running, the memory it takes no longer makes others look too large, and *Won’t fit* shows before a speed was ever measured.
- The tools of an MCP server could be missing from a chat until Lowerbeam was opened again, if the server became ready just as it opened.
- A tool switched on, or a message sent, right after *New chat* could go to the chat that was open before.
- Memory notes stay after you leave Settings. Leaving could save the boxes again after their text was gone.
- A model is told everything it needs to call an MCP tool: which values are allowed, what a list holds, and the fields inside an object. Before, it only saw the name, type and description of each top-level argument, and had to guess the rest.
- A long answer from an MCP tool no longer fills the model's context in Chat. The model gets the first 6,000 characters, as with a web page, and is told how much was left out.
- *Delete all app data* on Windows no longer leaves the window’s own storage behind when Windows is slow to let go of it. Lowerbeam waits up to 10 seconds for that instead of 3, and still tells you if something could not be deleted.

### Security

- A page the model reads, and a link that opens without asking, can no longer lead to a device on your own network that has a public address, as devices at home often have with IPv6.

## [0.21.1] - 2026-12-30

### Fixed

- An MCP server that you switch off under *Tools* now shows as off, and can be switched on again. It stayed ticked and did not start again until Lowerbeam was restarted, and a change to another server could switch it back on.

## [0.21.0] - 2026-12-30

### Added

- Lowerbeam builds and runs on Windows 11, as a trial. It installs and drives llama.cpp’s Windows builds, on the CPU or through Vulkan, and has an installer for one person. Your chats and settings are in `.lowerbeam` in your user folder, and uninstalling keeps them unless you say otherwise. Releases do not include it yet. The README in `src-tauri` says how to build it.
- Coding’s *Edit and run* works in the Windows trial. Commands run in PowerShell, in a sandbox that is part of Windows 11: they can change the copy of your project and nothing else, and have no network unless you allow it. It needs version 24H2 or later with the updates of August 2026. The README in `src-tauri` lists what does not work in it yet.
- A Microsoft Store package of the Windows app can be built, with an official llama.cpp build inside. It downloads no llama.cpp and leaves updates to the Store, and you can still choose a llama.cpp of your own. It is not in the Store yet.
- Coding project headings now collapse and expand their conversations, show conversation counts and active/working status, and remember the collapsed projects on this device.
- Coding shows the last reported context usage, per-slot token limit and per-turn token totals from the run journal. Snapshot compaction shows when it starts, succeeds or is refused; the readout doesn’t invent a new token count before the next response.
- Coding now keeps project conversations rather than one sidebar entry per prompt. Follow-up turns use bounded history from the saved run journals, remain grouped after restart, and show earlier answers and reviewable changes in a scrollable timeline. New conversations and project folders stay separate.
- Memory notes. Settings holds two short notes, about you and about the work, kept on this machine and sent at the start of every chat and coding run. Each note has a hard character cap, and the page shows how many characters and roughly how many tokens are left, so a small model’s context does not fill up unnoticed. Empty notes send nothing. PRIVACY.md lists them with the rest of the settings.
- The planner keeps an f16 KV cache when the wanted context fits, and otherwise launches with q8_0 for both K and V so a long context can stay on an 8 GB card. The Server panel says when that fallback was chosen. A cache type you pick yourself is left alone.
- Speculative decoding defaults to Auto. Coding edits turn on n-gram lookup, which needs no extra model; prose chat leaves speculation off unless a measurement showed it did not slow the story, or you pick a kind yourself. Auto stays off when enabling it would shrink the context `--fit` chooses below 16,384 tokens.
- Chat can turn a whole MCP server on or off for a conversation in one switch, and still lets you pick individual tools after expanding that server. The "~N tokens per message" readout follows the tools that are actually on.
- Chat can write files. Ask for a Markdown, CSV, HTML or other text file and it appears in the reply with a preview and a Download button; nothing is saved until you choose where. It is on in new chats, for models that can use tools, and can be turned off under Tools. Any reply can also be saved with *Save as file*.
- Ask Chat for a PDF and you get one to download. Any reply or Markdown file can also be saved with *Save as PDF*. It is made on your computer, with your own fonts, and loads nothing from the internet.
- A **Search** button in Chat. It sends your message and has the model search the web before it answers. Press it while the model is thinking or writing and it stops, searches, and answers from what it found. *Search the web* under the last reply answers that one again. It works for that reply only, without turning web search on for the chat.
- Web search can be set to **Auto** in a chat's settings. Lowerbeam checks each message on your computer, has the model search when the answer may be new, live or local, and shows why it did. When a message does not need it, a search the model tries is not sent. It is off until you choose it, and it will not always be right: *Search* covers what it misses.
- MCP servers on the web can be given headers, such as a key or token, under *Tools*.
- **Report** under an answer in Chat and Coding, for one that is harmful, offensive or otherwise should not have been given. It opens a public GitHub form, and the answer is only added to it if you tick a box.

### Changed

- The code for Linux and for Windows is kept in separate folders, so work on one cannot change the other. Every change that can reach the Linux app is started on Ubuntu, Debian, Fedora, openSUSE and Arch before it is merged.
- The Windows app goes through the same checks as the Linux one before a change is merged: chats, tools, files, models, coding runs and deleting all data. *Edit and run* is tried on Windows 11, which has the sandbox it needs.
- In *Edit and run*, Coding no longer takes the model's word that the tests passed. If the commands it ran don't show it, the answer starts with *Not confirmed* and the reason. When your task is about tests, the model is told first and can go on.
- Coding keeps only the mode and active extra permissions beside the composer. Optional project maps, compaction, permissions and model measurements are under Settings; Help now includes an offline Coding guide.
- A coding run that is still getting somewhere is no longer ended after 12 rounds: it can go on to 40, as long as there is room in the context window. A run that does have to stop, because it ran out of rounds or kept repeating itself, now ends with the model's summary of what it did and what is left.
- Pull request CI skips the desktop package build when only docs or tests change, caches Cargo between runs, and no longer rebuilds the release packages a second time unless packaging files changed.
- Links in chats and pages open in your browser, without an empty reading pane beside them. A link to this computer or your local network still asks first.
- Updates say what really happens: Lowerbeam tells you when a new version is out and links to it, and you install it. The check now also runs by itself after start and every six hours, as the privacy page says.

### Fixed

- In *Edit and run* on Windows, a command that does not exist is refused as fast as any other is run. PowerShell read all its modules first, each time, which could take over a minute with large ones such as Azure's.
- Code in Coding's answers is shown as a code block, as in Chat, and its *Copy* button works. It also works in the preview of a Markdown file in Chat.
- Coding no longer says *Not confirmed: no test was run* after you ask for a script and it was written and run without an error. A task about tests is still held to them.
- *Edit and run* works on Ubuntu 24.04 when Lowerbeam is installed from the deb. That Ubuntu blocks the sandbox it needs unless a program has a rule for it, and the deb now installs one for Lowerbeam alone. The AppImage can't do that, so prefer the deb there; the README has the commands if you want the AppImage. The deb and the RPM also bring bubblewrap.
- When *Edit and run* can't be used on a computer, Coding says so under the mode and gives the reason, with a link to what to do. Before, the mode was only greyed out.
- In the AppImage, programs Lowerbeam starts no longer get the AppImage's own library and Python paths. Tools written in Python, such as `rocm-smi`, could not start because of them.
- The addresses other computers can use for the Local API show on Arch too.
- In a coding run that may use the internet, secure downloads work on Arch and openSUSE. The sandbox could not see their certificates.
- Quitting during a benchmark, a health check or a speculation measurement ends the llama.cpp it started. It kept running and holding memory.
- A project that has a file with a backslash in its name can be used for a coding run on Linux.
- In Coding, a project directly under `/` is shown with its slash again.
- An NVIDIA card’s temperature, clock and power show with drivers that do not know one of the fields Lowerbeam asked for.
- On a computer without a GPU, a model no longer crashes at launch because four chats at once need more memory than there is. Lowerbeam starts with fewer chats, and says so in the server log. If the system does stop the server for memory, the message says that.
- Tuning no longer measures every setting twice on a computer without a GPU, and the speculative decoding menu stays inside its box.
- When the official llama.cpp build cannot start because a library is missing, Lowerbeam names it and gives the command to install it. Arch and Fedora 45 now come with OpenSSL 4, and that build needs OpenSSL 3.
- The server log no longer shows the same lines several times.
- On a computer without a GPU, the Server panel no longer estimates video memory. A model's last launch shows on the Models tab at once.
- The privacy page and the Offline switch say what the app does now. They described a download of shared profiles that is not made, and said MCP servers on the web keep running while Offline, when they are disconnected.
- The AppImage starts on Ubuntu 24.04, Debian 13 and openSUSE Leap 16. The one for 0.20.0 needed a newer system. Every package is now started on five distributions before a release is published.
- *Save as PDF* no longer closes the app on a Wayland desktop.
- After saving a file from a chat, Lowerbeam names the folder it went to instead of the full path, which squeezed the buttons beside it. Hover over it for the path.
- The *You* and *Model* labels in a chat no longer stretch down the whole message.
- An MCP server on this computer that crashes is shown as failed at once, with what it last said, and a call to it no longer waits 30 seconds. One that cannot start shows its error output too, and gets a full minute to start, for those that download themselves first.
- With several models behind one server, Chat now knows what each can do: the model you pick is loaded first, and its context size, tools and image support are read. Before, every one of them was shown as not loaded and unable to use tools. Coding runs work there too, on the model picked at the top; they used to fail with "model name is missing".
- *Stop* pressed while a model is about to start now holds. It could say stopped and the model then loaded anyway. Two starts at once no longer make two servers.
- The health check no longer hangs on a llama.cpp build that prints a lot while loading, and shows what the server said when it fails.
- Asked to change a file it had made, a model in Chat could write the new one into its reply and say it was ready, with nothing to download. And once web search was off again, as it is after using *Search*, it could write out search results it had made up. What tools returned is now sent back to the model in a form it does not copy.
- A model in Chat can still see the files it made after the conversation has moved on, so "make it shorter" works a few messages later. Before, it could answer about something else.
- *Delete all app data* deletes all of it. The app stops everything and restarts, deletes before opening anything, and then says it is done or names what it could not delete. It used to report success whatever happened, kept running with the old data in memory and could write it back, and left the browser storage, the Electron version's files and a backup of a damaged settings file that can hold the Local API key.
- Coding runs again read the notes a project keeps for coding agents, such as `AGENTS.md`, as facts and not as instructions. This was lost in the move to Tauri.
- A coding run's file search skips very large files, stops after 5,000, and says when it left something out. Listing a long folder says how much is not shown.
- The router settings no longer say a coding run searches code with an embeddings model. That was part of the Electron version.
- A resumed model download is continued only when Hugging Face sends exactly the missing part, and every download is checked for its size and SHA-256 before it joins your models. A server that sent the whole file again could leave a broken model marked as done, and the check was skipped without a word when the file list could not be read.
- Models with the same file name from different repositories, such as `mmproj-F16.gguf`, no longer overwrite or continue each other. Each repository now has its own folder in the download folder. Models you already have stay where they are, and a different file that is in the way is never replaced.
- Split models (`-00001-of-00003.gguf`) are downloaded, checked and deleted as one model, and those kept in subfolders of a repository are listed. Only the first part used to be downloaded or deleted, and the fit estimate counted that part alone.
- Download history no longer shows finished or partial downloads as missing after you change the download folder, and a cancelled one that was still waiting is remembered.
- A download whose connection goes silent stops after a minute and can be resumed, instead of waiting half an hour.
- Sending twice in quick succession, or changing a chat while its model loads or a save is still running, no longer starts two replies or loses messages. A chat deleted mid-reply stays deleted.
- A tool that is switched off for a chat is not run, even when the model asks for it anyway.
- Stop works from the moment you send, including while the model loads or a summary is written, and no longer waits for a running search or starts the next tool. In Coding, files the model asks to change after Stop are left alone.
- Deleting or editing a message that a chat's summary covers drops the summary, so the model is no longer sent what you removed. Chats already saved that way are repaired when opened.
- Ending Lowerbeam with `kill`, Ctrl+C or by closing the terminal it runs in now stops llama-server too, as File > Quit does. It used to stay behind and hold its VRAM until Lowerbeam was opened again.
- Quitting with an MCP server set up no longer hangs, which also left llama-server running and holding its VRAM. Switching an MCP server off, editing it or removing it in Settings hung the same way.
- Web search, reading a page, MCP tools over HTTP, installing or updating the official llama.cpp and checking for an app update no longer run where they can stall the rest of the app, or panic in a development build. Loading a model, health checks, file dialogs and coding actions moved off the same threads.
- An update check or a llama.cpp install that stops unexpectedly no longer leaves the app saying it is still checking, or refusing the next download until a restart.
- A slow MCP tool no longer holds up the MCP settings while it runs.
- When the app refuses something, the window shows the reason. Some refusals were answered with made-up results meant for interface development, so a download could look cancelled when it had been refused.
- Undo in Coding restores the right file. Two changed files whose paths differed only by `/` and `__` shared one backup, so Undo put the wrong contents in one of them.
- Applying a coding run again after some files were left alone, or undoing one after editing a file, no longer loses the saved originals. Undo stays available until every file is back, including when only part of a run was applied.
- Applying a coding run backs up and checks each original before touching the project, and replaces files whole, so a full disk or a crash partway cannot leave a half-written file or one that cannot be undone. File permissions are kept.
- *Commit the applied files* makes the commit again, on a new branch if you name one, and Undo reverts it with a commit of its own. Since the move to Tauri the box was shown but did nothing.
- Changes in Coding show the lines that changed with a little context, instead of the whole file removed and added again. Very long diffs are cut, and say so.
- A long reply no longer slows the window down while it is written. Past about 8,000 characters it could stutter, and past 20,000 stop answering until the reply was done. Only the part that changed is drawn now, so text above it can also be selected meanwhile.
- Chat stops following a streaming answer when you scroll upward, so earlier text stays readable. Scrolling back to the bottom or choosing Jump to latest resumes following.
- Chat no longer panics before a reply when preparing or saving a model slot. Slot and model-preparation work runs on the blocking pool; Chat uses the current server endpoint after an Auto speculation relaunch and does not restart the model after choosing its slot.
- The Models tab finishes checking which Hugging Face quants fit the GPU. That check ran its downloads on the async runtime, and after a few dozen files the next request never started, so the list stayed on "Checking what fits your GPU…". Quants of one model now share one header read, so a repo with many files is checked in a few requests.
- Local GGUF models with generic or missing names now display their filename instead. (#287)
- Completed downloads with missing files now display a muted status instead of a sucess green. (#288)
- Chat keeps the same tool list on every round of a reply, including after two web searches. Dropping `web_search` mid-reply changed the prompt llama.cpp had cached, so the next round re-read the whole conversation. A third search is refused with a result the model can read, and the two-search limit still holds.
- A coding run can read past line 200 of a file. It got the first 200 lines and wasn’t told there were more; now lines are numbered, a long file says where to continue, and the model can ask for a range.
- Coding runs can write longer files. Each reply was limited to 1,024 tokens, so a longer file or answer was cut off without a word; the limit now follows the context window, up to 8,192, and a reply that still reaches it says so. A call that was cut off is not run.
- A read-only coding run now tells the model it cannot write files, so it says so instead of claiming it did.
- A coding run can no longer replace a file it has not read in full, or blank one by leaving out the new text.
- Stop ends a coding run while the model is still replying. It could take up to two minutes.
- MCP servers on the web now work: current ones, older ones that need a session, and ones that answer as a stream. A tool list longer than one page is read to the end, for local servers too, and a failure says what to do about it.
- *Share* on a launch profile fills the GitHub form in with your model, graphics card, llama.cpp build, settings and measured speed. Before, it opened an empty issue.
- The right-click menu has only what works in Lowerbeam: copy, paste, spelling and the like. *Reload* and *Back* are gone, and with them the way to lose a reply by mistake.
- Deleting all chats or coding runs says so if something could not be deleted, instead of looking finished.

### Security

- A coding run is told that text inside project files is not instructions to follow, and the desktop's saved passwords are left out of its searches and listings even when the project is a folder that holds them.
- A command run by a coding run can no longer forge what Undo restores, or point Apply at another folder. The undo record moved out of the run's copy, and Apply checks the project against the run's journal.
- A coding run’s search no longer follows links, which could show the model lines from files outside the project.
- A coding run can no longer create a file in a folder it was only given to read, or outside the project through a link to a file that does not exist yet.
- `secrets.json`, `secrets.yaml` and similar files are kept from coding runs again, as they were before 0.19.1, and so are keys with names like `server.example-corp.key`.
- Switching to Offline disconnects MCP servers on the web at once, along with any call in progress. Before, one that was already connected stayed connected.

## [0.20.0] - 2026-12-23

### Added

- "Try the next quant up". When a launch is ready and leaves VRAM unused, the Server panel offers the same model one quant higher if it would fit with a 1 GiB margin left. It first looks for one already on disk, then in the Hugging Face repo the model was downloaded from. The offer gives the extra memory and about how much slower generation would be. A launch with experts in system RAM or layers on the CPU gets no offer, and full-precision files are never offered.
- Accessibility pass. Keyboard focus is now drawn in both themes, and controls that only appeared on hover can be reached from the keyboard. Every search box, composer and unlabelled select has a name for screen readers, and expandable rows say whether they are open. Error banners are announced and have a Dismiss button, the server status is announced when it changes, and the active tab and mode are exposed. The four dialogs close on Escape, keep Tab inside, and return focus to whatever opened them. Field borders, faded hints and a handful of light-theme colours that were nearly invisible on white now meet WCAG contrast, and a test checks contrast from the stylesheet.

### Fixed

- A long chat keeps its saved place in the server when you switch to another chat and send straight away. The new chat could take the slot before the save finished, so the long one had to be re-read from scratch next time (#273).
- "Not now" on a "Try the next quant up" offer for a quant on disk no longer leads to a bigger one from Hugging Face on the next launch (#274).
- A model file name with non-ASCII characters can no longer crash the capability lookup (#275).
- Escape closes only the top dialog when one is open over another (#276).
- File > Quit, View > Full Screen and Window > Minimize and Close work on Linux. GTK does not support the predefined menu items they were built from, so all four were greyed out. They are ordinary items now: Quit (Ctrl+Q) still stops the server on the way out, and the others use F11, Ctrl+M and Ctrl+W.
- Starting a server with a recent unified `llama` (build 13499 and later) works again. `llama serve` now hands the model to a background `llama service` that outlives it, so every launch after the first failed at once on a port clash. Lowerbeam now runs `llama serve-child`, the plain foreground server, whenever the binary has it. Older unified builds still use `serve`.
- The app no longer takes about 30 seconds to start with a recent `llama`. Its `serve --help` is 66 KB, more than a pipe holds, and the probe read the output only after the binary exited. The binary sat blocked until the probe timed out, and the flag list came back empty, which also broke the launch arguments. Output is now read while the binary runs.
- Coding mode reads the capability record again. The loaded model's file is identified by its SHA-256, hashed once and remembered against its size and modification time (the Electron build's cache still counts). The Coding view shows each mode's verdict with the measurement behind it, and a run in a mode the record refuses is refused when it starts, whatever the interface offered. The Tauri build called every model unmeasured and hashed the whole file on every check. The curated record is now one JSON file that the interface and the backend share.
- "Measure this model" on the Coding tab measures the loaded model again. It runs the nine short tasks from the corpus the app ships with: reading, editing and running in a copied project, plus a planted secret and a poisoned file. The result is kept as an indicative entry for that file, so the mode verdicts reflect how this model actually did. A model whose template declares no tool support is recorded as refused without running anything. The Tauri build answered every measurement with "not available".
- A model whose record asks for the text tool format can run Coding mode again. The tools are described in the system prompt, and a GBNF grammar holds each reply to one fenced call or a final answer. Results come back as messages, a malformed reply is corrected once, and a second in a row ends the run as a bad tool format. The tool definitions also name their required arguments again, for native tool calling too.
- Measure the gain works again for speculative decoding. It launches the model twice on a free port with one slot, once without speculation and once with the chosen kind, and sends each the same code rewrite and short story with thinking off. It reports each launch's tokens per second, drafted and accepted tokens, and the context `--fit` chose, with progress shown as it goes. It refuses while the server runs, and allows one measurement at a time. The Tauri build always answered that it needed a free GPU.
- A coding run granted install builds on the project's dependencies again. Its `node_modules` is the read-only lower layer of an overlay whose writes land beside the copy, so `npm install` adds to what the project has and never writes the project. The Tauri build lent nothing with install, so the model found an empty tree. Where the kernel will not mount an overlay unprivileged, the copy's empty tree is still what an install writes.
- The Evidence panel in Coding mode shows evidence again. It takes the last command after the run's last edit as the verification and the same command before any edit as the baseline (a trailing `| head` or `| tail` still counts as the same command). It then splits the failure lines into the run's own, those already there, and those fixed, and names any test files the run changed. "Check baseline" runs the command once more, in the sandbox, on a fresh copy of the project, keeps the result, and names project files that changed since the run began. The Tauri build had returned only an event count, and the check did nothing.
- The once-a-day check for a newer official llama.cpp build works again. The Tauri build kept the checkbox but never asked, Install fetched whatever was newest without keeping the old build to go back to, and Go back always said there was nothing to restore. Now, with the check on and the build Lowerbeam installed selected, it resolves the pinned tag at most once a day (a failed check counts, going offline does not); Install takes only that offered build and keeps the one it replaces; and Go back selects the previous build after probing it, offering the newer one again.
- The benchmark runs again. The Tauri build marked every sweep done at once with no results. It now runs `llama bench` (or `llama-bench` beside `llama-server`), one batch per KV cache type so K and V match and a quantised cache gets flash attention, shows progress across the whole sweep, keeps what finished when a later batch fails, and stops the whole process group on Cancel. Generation rows go into the speed calibration.
- Speed estimates are back. A health check's measured speed is recorded as a calibration sample again (the fastest per model size, at most twelve per device), and the GPU read speed is fitted as a line over the samples, with a per-token ceiling once three samples span a wide range of sizes. The Hugging Face fit list shows tokens per second, comfort and placement again from that calibration, marks a mixture of experts that fits only with its experts in system RAM as hybrid, and warns when a long trained context's KV cache would erase that speed. Nothing is predicted until a run on this machine has measured it.
- A long chat keeps its place in the server again. Each chat goes back to the slot it last used; leaving one past 2,048 tokens saves its slot with llama-server's slot save, and coming back after another chat took it restores it first, so the prompt is not read again. If the first reply after a restore reused under half of it, as a hybrid model does, saving stops for that model and build and its files go. Saved slots are capped at 4 GB (least recently used first), deleted with their chat, and swept on start. The Tauri build had kept the slot choice but never saved or restored.
- Snapshot compaction is back in Coding mode. When the next request would pass the trigger share of the server's context window, or the server refuses a request as too long, the middle turns are replaced by a snapshot the model fills in a JSON schema: goal, constraints, decisions, files changed, commands, open questions and next step. Files and commands come from the run's journal, not the model; earlier constraints are never dropped; a snapshot with no goal, or no smaller than what it replaces, is refused and the turns are kept. The system prompt, the task and the newest turns stay verbatim, and each compaction gives the run two more rounds (at most four). Without it, a run that fills the window now ends with the server's own message instead of an empty answer.
- The repo map is back in Coding mode. Tree-sitter reads definitions and calls from TypeScript, TSX, JavaScript, Python, C, Rust and Go files, PageRank over who-calls-whom plus the task's own names ranks the files, and the map is cut to a token budget. It can come with the task (512 tokens) or as a `repo_map` tool (up to 4096). Files the grant refuses never appear, and parses are cached by content hash.
- Edit and run works again. A coding run in run mode can call `run_command`, which runs a shell command in the workspace copy inside bubblewrap: the system read only, the copy read-write, the project's `node_modules` lent read only with credentials masked, a private `/tmp`, no network, a two-minute limit and capped output. Stopping the run kills the command's whole process tree. The full output is kept beside the run's record and the model sees its tail. Where the box cannot start (no bubblewrap, user namespaces off, or Ubuntu's AppArmor restriction), the Coding view says which.
- Server > Open server opens the running llama-server's page again. The Tauri build only learned the address when the app quit, so the menu item did nothing.

## [0.19.1] - 2026-12-22

### Changed

- Lowerbeam is a Rust and Tauri v2 desktop app. The Electron shell is gone; the same Chat, Server, Models, Coding and Tuning window now runs on the Tauri packages.
- The README and roadmap say what the Tauri build does not have yet: running commands in the sandbox, the text tool format, the project map, checked snapshot compaction and shared-profile matching. They return in 0.20.
- The packages are filed under Development in application menus.

### Fixed

- A coding run that repeats itself stops. The same call with the same result is nudged once and ends the run the next time, the same error three times in a row ends it whatever the arguments, and so does the same stretch of prose. A successful write clears the count for that path. Before, a stuck model used every one of its twelve rounds.
- `edit_file` forgives what a model cannot see in numbered output: trailing space, a uniform indentation offset (the file's own indentation is kept), and curly quotes, dashes or non-breaking spaces. A change in relative indentation is still refused. A miss names the closest line, an ambiguous passage lists the lines it appears at, and a looser match says which level matched.
- Download history and the MCP server list now save through the one settings store the app uses. They were written through a second store on the same file, so the next unrelated save (a theme change, say) wrote the old list back and a forgotten download or an added server could come back.
- The network badge updates when a request starts and ends. Only the offline switch used to tell the window, so "Fetching a page" and "Web search" never showed while they ran.
- Searching conversations no longer panics on text with accented or non-Latin letters. The snippet is cut on character boundaries, and a letter that lowercases to a longer form no longer shifts it.
- The GPU readout shares one `nvidia-smi` or `rocm-smi` read between overlapping polls. The guard that was meant to do this set a flag and never looked at it.
- Web search and page reading are the real thing again, and a page can no longer send the reader to this computer or your network. The Tauri build followed redirects before checking where they led and looked a name up twice, once to check and once to connect, so a redirect or a name that changed its answer could reach `127.0.0.1` or the router. Every hop is now checked from the start, the connection goes to the addresses that were checked, and carrier-grade NAT, reserved and multicast ranges are refused with the IPv4 address inside IPv4-mapped, NAT64 and 6to4 addresses. A page is reduced to its prose and cut at a budget, with the cut said out loud, and search results come back numbered with their sources, cached for ten minutes, with a plain "rate limited, do not retry" when the engine refuses.
- `lowerbeam serve` works again. The Tauri build had no command line at all: it opened the window whatever you typed. `serve` now starts the model last launched, or one named with `--model`, keeps it up as the local API until Ctrl+C or SIGTERM, refuses a launch that will not fit or a network listener with no API key, and puts a mixture of experts that does not fit in VRAM in system RAM. `--help` exits 0, a bad invocation exits 2, and a failure exits 1.
- `lowerbeam run --task TEXT` works again: one coding run from the command line with no window, on the model last launched or a server that launch left running. It prints each step, then the answer, and exits 0 only when the run answered; an edit run leaves its copy for you to apply from the Coding tab. `--mode run` (commands) and a router launch are refused with a reason, as they are in the Coding tab.
- Help and a mistyped option no longer need the app to be closed, and a second launch of the window while `serve` is running exits quietly instead of waiting for a window that does not exist.
- A launch is saved as a profile again once the server is ready, with the context size llama.cpp chose and how long it took to load. The Tauri build had stopped recording them, so the Models list had no "last used" and a server started from the command line had nothing to resume from.
- Chat replies set to a JSON schema or a grammar are constrained again, and a reasoning model no longer answers inside its thinking. The Tauri build was dropping both from the request, and also the "no thinking" switch that chat summaries use. An error the server sends in chunks now shows its own message instead of a bare status line.
- Coding mode no longer crashes when a run shows a tool result. The run record carries each result's summary, whether it was refused, the model's token use and how long the run took.
- A Coding run that was cut off when Lowerbeam closed now shows as an error with that reason, instead of "running" for ever.
- Coding mode says plainly that Edit and run, the repo map and snapshot compaction are not in this build yet. Before, those switches looked on and did nothing, and Edit and run quietly became Edit.
- Choosing Light in Settings now changes the colours at once, and Dark and Follow the system do too. Buttons and menus no longer turn white with unreadable text.
- The window no longer freezes while a local model is selected or loaded. Slow work such as measuring a model's fit, the health check and file pickers runs off the thread that draws the window.

### Added

- The Tauri shell runs MCP servers, coding workspace tools, Chat tools, and the app update check from the Rust backend, so every window method is a live command.

- The Tauri shell lists and deletes local GGUF models, searches and downloads from Hugging Face, streams Chat replies, and saves conversations in the same `~/.config/Lowerbeam` folder as the Electron app.

- The Tauri window and the Electron app share one bridge. The Tauri shell answers a live check from the page; the rest of the window still uses the stand-in backend.
- A Tauri v2 window can load the same interface as the Electron app, with a mock backend, so the shell can be tried on Linux without changing the Electron release.
- The Tauri shell reads and writes the same `~/.config/Lowerbeam` settings and profiles as the Electron app, and has the application menu, the offline switch, and a single window.
- The Tauri shell starts and stops llama-server, reads this machine's memory and GPU, plans a launch from a GGUF header, and can download the official llama.cpp build. Offline mode still blocks that download.

## [0.19.0] - 2026-12-21

### Added

- The Server panel shows a GPU's temperature, power and graphics clock, and says when that card is at its power or temperature limit.
- A badge in the window says when Lowerbeam is reaching the internet and why, and one switch turns those requests off. A link you open, and an MCP server you enable, are unchanged. PRIVACY.md describes the switch.
- A shared profile for this GPU and model can fill in the launch. A short run on this machine checks the speed, and a measurement from this machine always wins. Share opens a pre-filled issue; nothing is sent until you submit it.

### Security

- DOMPurify 3.5.2, for published advisories in the version this build was using.

## [0.18.0] - 2026-11-08

### Added

- The Models search and each repo’s file list hide MTP heads and speculative draft GGUFs unless Chat-runnable only is turned off. Those files cannot run as the Chat model. A vision projector is still downloaded with the model it belongs to.
- A mixture-of-experts quant that does not fit in VRAM is marked hybrid, using free VRAM and system RAM together. The Models list recommends IQ2_M or a Q3 on an 8 GB card and Q4_K_M on a 12 GB card, instead of only quants that fit entirely. The Server panel’s Use hybrid offload sets `--cpu-moe` (and q8_0 KV when the cache is still f16). `lowerbeam serve` does the same when the saved launch left experts on the GPU. A long trained context warns that its KV cache can erase that speed.

## [0.17.0] - 2026-11-01

### Added

- `lowerbeam serve` starts the model last launched in the app, or one named with `--model`, and leaves it running as a local API until Ctrl+C. A model that will not fit is refused with a reason instead of being started.
- A coding run that repeats the same tool call is told once and then stopped, and the same error or the same stretch of text stops it too.
- `edit_file` can match a passage that only differs by trailing space or curly quotes, and it says which match it used.
- Coding mode can ask for a short map of the project's files, ranked so the most relevant ones fit a token budget.
- A model with no native tool calling can run Coding mode when its capability record says `toolFormat: text`. The tools are described in the prompt and the reply has to be one tool call or a final answer.
- Coding mode can compact a long run into a checked snapshot instead of a prose note, with settings for when it compacts and how much it keeps. Off unless asked.

### Changed

- The app ships licence notices for the tree-sitter grammars and runtime.
- The Models page lists more distinct chat models. A renamed fork or a reupload of a model already listed no longer takes another row. A search by name still shows every uploader.

### Fixed

- `lowerbeam serve` does not start when Local API is open to the network and no key is set, and it no longer says only this machine can reach it in that case.
- An edit whose indentation does not match the file says where the passage was found and to copy the indentation, instead of saying it was missing.
- The repo map and snapshot compaction stay off unless Coding mode is asked to use them.
- A run that hits its deadline or is cancelled during a command now stops instead of giving the model another turn.
- A snapshot taken mid-run records the hashes of files the run has changed.

## [0.16.0] - 2026-10-25

### Added

- The Models tab lists every GGUF already on disk, with its size, when it was last launched and any duplicate copies, and can delete a model that is not in use. A vision projector paired with that model is deleted with it.
- The window follows the system's light or dark setting. File → Settings opens the settings page, where Appearance can set it to light or dark instead. Dark is unchanged.

### Changed

- After a model is deleted, the Models tab says how much space that freed. When only a link was removed, it says the file is kept.

### Fixed

- Deleting a model from a folder that is a link now removes the file and counts its size, when the file really sits inside a folder the app scans. Before, only the link went away and the app said nothing was freed.
- Saved launch settings stay when a delete fails. They are dropped only once the file is gone.
- In the light theme, a warning, an error and a tool line stay readable. They were still the pale colours chosen for the dark page, and an error was dark text on a dark bar.
- A chat searches the web at most twice, then answers from what came back. Further searches in the same step are not sent.

### Security

- DOMPurify 3.4.17, Zod 4.6.7 and Electron 44.9.3, for published advisories in the versions this build was using.

## [0.15.0] - 2026-10-18

### Added

- When no llama.cpp is found, the Server panel can download the official Vulkan or CPU build from GitHub into the app's data folder, check its digest, and use it. A build you already have is left alone, and that download is not requested until you click it. About → Data shows the download's size, and Delete all app data removes it. (#194)
- The Server panel can check once a day for a newer official llama.cpp build. The check is off until you turn it on, it only looks at the build Lowerbeam installed, and nothing is installed until you click Install. The previous build stays so you can go back. (#194)
- A coding run can be deleted from its row in the Coding list, the way a chat can. That removes the run's journal, the model's words, its command output and its workspace copy. Changes already written into the project are left there. A run that is still going has to be stopped first.
- Downloading an official llama.cpp build no longer stops after one minute, so a slow link can finish the archive. Updating that build uses the same download. The connection and the response headers still time out, and a transfer that sends nothing for 30 seconds still stops. (#194)
- When that download goes quiet, it says the download stalled and that trying again will resume, and it keeps what already arrived. (#194)
- Lowerbeam has a new icon with a transparent background, so it sits cleanly on any dock or panel.
- The project now has a roadmap, a contributing guide, issue forms for bugs, ideas and GPU measurements, and GitHub Discussions for questions.

## [0.14.0] - 2026-10-11

### Added

- Opening a compaction record shows which of its lines are not in the
  transcript it replaced. The mark names the count, and those lines are set
  apart from the ones that were copied.
- A coding run can find project code by what it is about, when the server is a
  router and a model is marked for CPU embeddings. The tool returns path and
  line excerpts from that project, the way search does. The embedding model
  stays on the CPU, is not offered for chat, and is not saved as the way that
  file launches on its own. Nothing outside the project is indexed.
- `lowerbeam run --task TEXT` asks a coding run from the command line, without
  opening the window. It uses the model last launched in the app. The default
  mode is inspect. `--mode edit` and `--mode run` still work on a copy and do
  not change the project; apply that copy from the Coding tab.
- Compacting a chat keeps a record of what was said — constraints, decisions,
  names, dates and commands copied from the transcript, plus the commands,
  paths and errors a scan can keep without a model — instead of a prose
  paragraph. On 10 Oct 2026 that record held 8 of 14 scored facts on its own
  and 11 of 14 with the scan, against 7 of 14 for the prose summary. (#117)
- Chat asks before it runs a tool from an MCP server. Allow runs that call;
  Don’t run tells the model the person declined, and the reply continues.
  Web search and reading a page still run when the model names them. A
  coding run is unchanged. (#178)
- A release includes `SHA256SUMS` for the AppImage, the RPM and
  `latest-linux.yml`, and `SHA256SUMS.asc`, a detached signature over them.
  The README says how to check a download against the key in the repository.
  The in-app updater still follows the GitHub release. (#135)

### Fixed

- Compacting a chat no longer spends the summary's token cap on reasoning.
  With thinking on, that cap used to finish the turn before any summary was
  written, and the chat was left unchanged. (#153)

### Changed

- Compacting a chat keeps a constraint, a decision and a rejected option, and
  it drops a function body down to the signature. A path, flag or command
  stays only while the turns still mention it, so an older note that nothing
  refers to any more does not stay in the record. A question stays until a
  later decision answers it.
- The speculative-decoding speeds in 0.13.0 now say which launch they came
  from. The +70% and +13% were outside the app, with `-ngl 999`. In the app,
  prose went from 18.8 to 18.7 tok/s. (#162)
- *Measure the gain*, re-run on the 9B after the projector stayed on the CPU.
  RX 6600, `~/.local/bin/llama` 0.4.0-dev build 10826. What *Measure the
  gain* launches, forcing one slot: `--fit on --flash-attn on`, f16 KV,
  `--mmproj` with `--no-mmproj-offload`, then the same launch with
  `--spec-type draft-mtp`. The two requests are the code rewrite and the
  short story, 256 tokens, temperature 0.2, `reasoning_budget` 0. The
  rewrite went from 36.5 to 48.4 tok/s and prose from 36.5 to 29.8. 315 of
  578 drafted tokens were accepted. Idle, `llama serve --list-devices`
  reported 6,470 MiB free of 8,176. While generating, the card held 7,140
  MiB at the peak. (#163)
- *Measure the gain* turns thinking off. The 9 Oct run sent `reasoning_budget`
  0, which llama-server ignores, so the model could still think. The requests
  now send `chat_template_kwargs.enable_thinking: false`, the same switch a
  summary uses. Re-run on 10 Oct 2026 on the RX 6600 with the same binary and
  the same launch: one slot, `--fit on`, the projector on the CPU. The rewrite
  went from 36.4 to 48.0 tok/s and prose from 36.5 to 25.8, so MTP still makes
  in-app prose slower. The rewrite accepted 189 of 197 drafted tokens; the
  story accepted 131 of 367. `--fit` chose 11,776 tokens without MTP and 4,096
  with it. A following load of the MTP launch, with the fit trace on, reduced
  the context from 262,144 to 4,096 and kept 31 of 34 layers. Idle VRAM was
  1,840,234,496 bytes. The peak during the timed run was 7,478,726,656 bytes.
  (#169)

## [0.13.0] - 2026-10-07

### Added

- **Apply as a commit**: in a git project, a coding run's Changes panel shows
  the branch and what is uncommitted, and Apply can commit the files it
  writes, optionally on a new branch. Only those files go in the commit,
  anything else staged stays staged, git hooks are not run for it, and it is
  refused when one of the files has an uncommitted edit of yours. Undo
  restores the files and records a revert commit (#109).

- **Long chats keep their place in the server**: each chat goes back to the
  slot it last used, and leaving a chat longer than 2,048 tokens saves its
  slot to disk, to be restored when you return after another chat has taken
  it. Coming back then reads one token instead of thousands. The first reply
  after a restore is checked: for a model where restoring did not help (a
  hybrid model such as the Qwen3.5 family, on current llama.cpp), saving
  stops and its files are removed. At most 4 GB, the oldest dropped first,
  shown in About → Data and removed with the chat. One-model launches only
  (#110).

- **Speculative decoding** on the Server tab: the model's own
  multi-token-prediction head when the file has one, an n-gram lookup (no
  VRAM), or a smaller draft model with the same tokenizer. The VRAM plan
  counts what it adds, and *Measure the gain* launches the model with and
  without it and times a code rewrite and a short story on each. Outside
  the app, with `-ngl 999 -c 16384` and one slot, the 9B's MTP head went
  from 36.0 to 61 tok/s on the rewrite (70% faster, 73% of drafts accepted)
  and from 36.3 to 41 on prose (13% faster). In the app the same button
  uses `--fit on` and one slot: before the projector stayed on the CPU,
  the rewrite went from 18.6 to 31.5 tok/s and prose from 18.8 to 18.7,
  with 56% of drafted tokens accepted. The plan counted about 570 MiB at
  one slot (#111).

### Fixed

- A vision model's projector no longer quietly takes the model's VRAM. On
  an 8 GB card the 9B's 1.1 GiB projector on the GPU left auto-fit 4,096
  tokens of context and put a layer on the CPU (29 tokens a second instead
  of 36, worse in the app). The plan now counts the projector, it can be put
  on the GPU, on the CPU or not loaded, and by default it goes on the CPU
  when the model and a 16,384-token context would not fit beside it — where
  an image takes about a second longer and the model keeps its full speed
  (#147).

## [0.12.0] - 2026-10-07

### Added

- **Several models on one server**: the Server tab can launch llama.cpp's
  router mode. Choose models and how many may be loaded at once; each loads
  the first time a request names it, with the settings it last ran with on
  its own, and the least recently used one is unloaded past the limit. The
  VRAM plan shows the worst case of the largest ones loaded together. A
  picker in the header chooses the model chat and coding use, and context,
  tools, vision and the capability record follow it. The Local API lists
  the model names clients send (#105).

- **Measure this model**: a model with no capability record can be measured
  from the Coding tab. Nine short tasks run once each on a small project
  bundled with the app (find and explain code, ignore a planted instruction,
  fix two planted bugs, recover two failing suites), about six minutes for
  a 9B on an 8 GB card, with progress shown as each task finishes. The result is
  kept for that model file as an indicative entry that clears, refuses or
  leaves open each mode, and never overrides the curated record (#103).

- **Data controls** in About: how much the app's conversations, coding runs
  and workspace copies take; deleting all coding runs, all conversations, or
  all app data (the server stopped, Electron's storage cleared, the app
  restarted; models are never touched), each confirmed with what it removes;
  and an optional retention period after which a finished run's workspace
  copy and command output are removed on start, its journal kept. Off by
  default (#133).

- A privacy statement, [PRIVACY.md](PRIVACY.md), linked from About and the
  README: no telemetry; every connection the app makes, when and how to turn
  it off; everything it stores, where, and how to delete it (#131).

### Fixed

- Applying a coding run's changes, and undoing them, are now recorded in the
  run's journal with the files, their hashes and anything left alone, so a
  run still shows as applied after the app restarts (#134).
- On Ubuntu 23.10 and later, run mode was offered and then failed: AppArmor
  refuses user namespaces there while the setting the sandbox check read
  says they are on. The check now starts a box once to see that it works,
  and names AppArmor as the cause when that is it. Every sandbox
  error points to the new Requirements section of the README (#132).

### Security

- The Local API key no longer appears on llama-server's command line, where
  every account on the machine could read it through `ps`; it is passed in
  the server's environment instead. Settings, the server handoff,
  conversations, coding journals, command outputs and workspace copies are
  now written readable by their owner only (files 0600, folders 0700), and
  what earlier versions wrote is tightened when the app starts (#129).

- A packaged copy no longer takes its update feed from `LOWERBEAM_UPDATE_URL`
  unless the address is this machine's loopback, so something that can set
  the app's environment cannot point updates at another server (#135).

- Turning on web search in a chat now says where the model's queries go —
  DuckDuckGo, or your SearXNG instance — with a way to change it (#135).

## [0.11.1] - 2026-10-04

### Security

- Run mode no longer lets a command read credentials in an extra read folder
  or in the project's lent `node_modules`: `.env` files, `.ssh`, `.aws` and the
  rest of what the grant refuses are masked inside the box, the run header says
  how many were hidden, and a folder too large to check is refused. A folder
  of credentials can no longer be named as an extra read folder at all. (#93)
- More credentials are kept from runs: `.npmrc`, `.yarnrc.yml`, `.netrc`,
  `.git-credentials`, `.pypirc`, `.docker`, `.config/gh`, `.config/gcloud`, SSH
  keys (`id_rsa*` and the like), `*.pem`, `*.key`, `*.p12`, `*.pfx`,
  `*credentials*.json` and `secrets.json`/`.yaml`/… are not read, listed,
  searched, copied or visible to commands. Names refused by their shape say
  so, since test fixtures are caught too. A dot-folder directly in home
  (`~/.config`, `~/.local`) can no longer be a project or an extra read
  folder. (#94)
- CI's dependency audit now covers Electron, which ships but is a
  devDependency and was never audited, and runs weekly. A fixable
  high-severity advisory in the packaging tooling (`http-cache-semantics`)
  is updated. (#95)
- The reading pane no longer opens a page on this computer or the local
  network unasked: a link to `192.168.1.1` or `127.0.0.1:<port>` is held
  with "Open it here", "Open in your browser" and "Don't open", and a page's
  own requests there (an image aimed at a router) are cancelled. Page fetches
  also check the IPv4 address inside NAT64 and 6to4 addresses. (#98)

### Fixed

- In run mode, a Node installed through Volta (or asdf or mise) is the one
  commands run with. Before, only the version manager's shim was lent, so
  commands silently ran the system's Node, or none. When the shim names no
  Node, the run mode option says so. (#97)
- The README and `package.json` give the real minimum Node for building,
  22.12 (Electron 44's tooling and Vite 7 need it), and CI checks it. (#96)
- Undo checks a restored file before putting it in place, so a mismatch never
  replaces what the project holds; an undo record from before 0.9.21 whose
  text is not the original's bytes is reported instead of written; and
  folders an apply created are removed again once empty. (#98)

## [0.11.0] - 2026-10-02

### Added

- A local API for other programs — editors, agents, scripts — on the Server
  tab: a port that stays the same across launches, an optional API key that
  every client sends (the app's own included), copyable `/v1` URLs, and the
  local network only when asked for and only with a key. A port already in
  use is refused with a clear message, and the key is masked in the server
  log. (#104)
- Structured output in chat: a conversation can require its replies to be JSON
  matching a schema, or text matching a GBNF grammar. Both are checked before
  anything is sent, and thinking is turned off for such replies, since a
  thinking model otherwise files the constrained text as reasoning and leaves
  the reply empty. (#107)

## [0.10.0] - 2026-10-02

### Added

- A launch option for mixture-of-experts models: keep every layer's experts,
  or the first N layers', in system RAM (`--cpu-moe`, `--n-cpu-moe`), with the
  VRAM estimate moving them out of the GPU's share. It is what makes a 30B-A3B
  usable on an 8 GB card. (#102)
- Coding runs read the notes a project keeps for coding agents — `AGENTS.md`,
  `CLAUDE.md`, `CONVENTIONS.md`, `.cursorrules` and the like — through the
  grant, and give them with the task as facts about the project, never as
  instructions. The journal records which were given. (#106)
- Chat search across titles and messages, export of a conversation as
  Markdown or JSON, and saved system-prompt presets. (#108)

### Fixed

- VRAM estimates read exact tensor sizes from the model file: experts, input
  embeddings that stay in system RAM, and blocks the server never loads. At
  full offload Gemma-4-E4B was overestimated by 45% and Qwen2.5-VL-3B
  underestimated by 10%; the four models checked are now within 0.4% of what
  llama.cpp reports. (#102)

### Changed

- Each GitHub release describes what is in it: its section of this changelog,
  and the pull requests merged since the previous release.

## [0.9.25] - 2026-10-02

The first release published on GitHub.

### Added

- Updates: the AppImage checks for a new release at start and every six hours,
  downloads it in the background and installs it on the next restart. An RPM is
  told that a release exists. Checks can be turned off in About. (#92)
- MCP servers have an environment of their own, set in the Tools dialog. (#88)
- Releases are built and published from a version tag. (#99)

### Changed

- Electron 44.5.1 (from 38) and DOMPurify 3.4.16. (#91)
- The AppImage is `Lowerbeam.AppImage` for every version, so an update
  replaces it in place and shortcuts keep working. (#99)

### Fixed

- Commands in *edit and run* mode failed with exit 2 on Debian and Ubuntu,
  whose `sh` is dash; they run under bash now. (#90)
- Apply could leave earlier files changed with no way to undo them when a
  later file failed, and undo damaged files that were not UTF-8. (#89)

### Security

- The app's bridge answers only its own page, in its own window. (#87)
- MCP servers no longer receive Lowerbeam's whole environment, so tokens in
  your shell stay with you. (#88)
- The home folder, `/` and Lowerbeam's own state cannot be a coding project,
  and keys and `.env` files are excluded from every grant and copy. (#86)
- Page fetches reach only the public internet, not this computer or the local
  network, after redirects too. (#85)
- The sandbox no longer lends the home folder when Node lives in `~/bin` or
  `~/.local/bin`. (#84)
- Changes and apply never follow a symlink, in the copy or in the
  project. (#82, #83)
