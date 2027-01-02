# Privacy

Lowerbeam runs models on your computer. It has **no telemetry, no analytics,
no crash reporting and no account**. Nothing about you or your use of it is
sent to the project or to anyone else.

What does leave the machine is listed below, each item with what triggers it,
what is sent, and how to turn it off. What stays on disk is listed after that.

## What goes over the network

One switch turns off every request in this table except the links you open and whatever MCP servers that run on this computer do themselves. The switch is the badge in the window, and Settings → Network is the same control. While it is off, those requests are not sent. The badge names a request while it is happening, and it says Local when nothing is leaving this machine.

| Connection | When | What is sent | How to stop it |
| --- | --- | --- | --- |
| **GitHub releases** (`github.com`, `api.github.com`) | After start, then every 6 hours, in a packaged build. The window is told when a newer release exists | A request for the latest GitHub release. GitHub sees your IP address and `User-Agent: Lowerbeam/<version>`. No token and no other data is sent | Settings → About → switch off *Check GitHub for new versions*, or the Offline switch. A development build never checks |
| **Official llama.cpp build** (`api.github.com`, `github.com`, `release-assets.githubusercontent.com`, `objects.githubusercontent.com`) | When you click Download or Install under *Models*. Also once a day, if you turn on *Look for newer builds* there. That check is off until you turn it on, and it only runs while the selected binary is the one Lowerbeam installed. A binary you chose yourself is never checked | Two or three requests to the GitHub API, and one archive download when you click Download or Install. The daily check is only those API requests, not the archive. GitHub sees your IP address and `User-Agent: Lowerbeam/<version>`. No token and no other data is sent. The archive is checked against the sha256 GitHub publishes for that asset | Leave the check off, or switch it off under *Models*. Don't click Download or Install. The Offline switch stops the check and the download. Use your own build, or leave the one already selected |
| **Hugging Face** (`huggingface.co`) | Only when you use the Models tab: looking through the list, where each model in view is checked for its size and whether it fits, opening one, downloading. And in the setup of the first start and for dictation, when you press *Download* | What you search for; the names of the models you look at and of their files; a byte-range request for the start of a GGUF file (its header) for the fit estimate; then the file itself. No token or account is sent | Don't use the Models tab, or use the Offline switch. Models already on disk are found without it. The switch stops a download that has started; a partial file is kept so it can resume |
| **Shared profiles** (`raw.githubusercontent.com`) | When you press *Use a matching profile*, in the setup or on the page of a model, once while the app is open | A request for the whole public list. GitHub sees your IP address and `User-Agent: Lowerbeam/<version>`. Nothing about your computer is sent: Lowerbeam finds the matching ones itself. A model you pick from it comes from Hugging Face, as above | Don't press it, or use the Offline switch |
| **Web search** (`html.duckduckgo.com`, or a SearXNG instance you set) | When web tools are enabled for a chat and the model calls the search tool, or when you press *Search*. On *Auto*, only for messages Lowerbeam judged to need it; that check runs on this computer | The query the model wrote. If you pressed *Search* and it wrote none, the start of your message. DuckDuckGo is the default; with a SearXNG URL set, queries go there instead. The site sees your IP address, and the `User-Agent` of a common web browser, not Lowerbeam's | Keep web tools off in the chat's tool settings (they are off by default), set your own SearXNG instance, or use the Offline switch |
| **Pages the model fetches** | Only when web tools are enabled and the model calls the page tool | A request for that URL. The site sees your IP address, and the `User-Agent` of a common web browser, not Lowerbeam's. Local and private addresses are refused | Keep web tools off, or use the Offline switch |
| **npm and the Python registry** (`registry.npmjs.org`; `pypi.org`, `files.pythonhosted.org`, and `github.com` when it needs a Python of its own) | On Linux, once, when you start an MCP server in the sandbox whose command is `npx` or `uvx`, and when you press *Check for update* or *Update* on it | The names and versions of the package and what it depends on. The registry sees your IP address and what `npm` or `uv` says about itself and your system. Nothing in the server's environment is sent, except settings for `npm` or `uv` themselves, such as another registry | Don't add such a server, or use the Offline switch, which stops a download that has started |
| **MCP servers you add** | When you enable one | Whatever that server does: they are third-party programs, run with the environment and arguments you give them, and may reach any service. On Linux, one you switch to *Run in the sandbox* has no network unless you turn on *Allow internet* for it, and then reaches the internet but not your local network or other programs on this computer. A command that is an `http://` or `https://` address is a remote server. It gets the headers you give it, what the model passes to its tools once you allow the call, in Chat or in a coding run, and `User-Agent: Lowerbeam/<version>`; its headers are not sent on to another address | Don't add or enable them; each is off until you turn it on. The Offline switch disconnects a remote HTTP MCP server at once, and takes the internet from one in the sandbox while it runs. One that runs outside the sandbox is not affected |
| **Links** | When you click a link, it opens in your browser. If it leads to this computer or the local network, Lowerbeam asks first. To find that out, it looks the site's name up | Whatever that site receives from a visit in your browser. *Share* on a launch profile first shows what is shared: processor, graphics card, memory, Windows or Linux, the model's file name, size and Hugging Face repository, the llama.cpp build, the launch settings with the names of extra flags, and the speed. *Continue on GitHub* then opens a GitHub form with exactly that in its address. Folders, computer and user names and the values of flags are never in it. If you post it, your GitHub name shows on the post, and not in the list it is added to. *Report* on an answer opens one with the Lowerbeam version and the model's name in its address, and the answer only if you tick *Include the answer* | Don't open links |
| **The Local API** | While a model is running | Nothing is sent. Programs on this computer can reach the server on the port shown, with the API key you set, or one made for each launch when the port is automatic. With a fixed port and no key, any of them can use it. Other machines can only if you turn on *Also listen on the local network*, which requires a key | Leave the network option off (the default) |

Your models, chats, prompts and projects are never uploaded anywhere by the
app. Inference happens in the llama.cpp server on your machine.

## Your documents

*Search documents* reads the folder you choose, and nothing outside it. Links in
it are not followed, and files that look like keys or passwords are left out.
What it finds goes to the model on your computer and is kept with the chat's
answer as the names of the documents. From then on, a web search or a page the
model wants to read in that chat waits until you allow it, and shows what it
would send. A tool of an MCP server always asks first.

In Work, *Library docs* reads the packages installed in your project, and those
of its Rust and Go packages that Cargo and Go keep in your user folder. It
downloads nothing.

## The microphone

Lowerbeam uses the microphone only for dictation, and only while its button is
lit: from your click until you click again, press Esc, send the message or leave
the page. It also turns itself off when nobody has said anything for about a
minute. What it hears goes to a speech model in llama.cpp on your computer. The
sound is kept in memory until it is written down, and is never saved or sent
anywhere.

## What is stored, and where

Everything but the window's browser storage is in one folder, `~/.config/Lowerbeam/`. Settings → Data shows the exact path. The folder is readable by your account
only: files are created 0600 and folders 0700, and anything older is
tightened when the app starts.

On Windows, which releases do not include yet, the folder is
`%USERPROFILE%\.lowerbeam`, the window's browser storage is in
`%LOCALAPPDATA%\dev.lowerbeam.tauri`, and who may read them is decided by the
permissions of your user folder. The Microsoft Store version, not released
either, is updated by the Store, llama.cpp included, so it makes neither of the
first two connections in the table above. Its window's browser storage is
deleted when you uninstall it.

| Path | What it holds | How to delete it |
| --- | --- | --- |
| `settings.json` | Your settings: model folders, MCP server configurations (including any environment values or headers you gave them), the SearXNG URL, the folder for *Search documents*, prompt presets, the memory notes sent at the start of a chat or coding run, download history, the theme and style, update and retention choices, whether the app's own network requests are switched off, the official llama.cpp build you downloaded (its tag, backend and digest), whether to look once a day for a newer one, the earlier build kept so you can go back, which of integrated graphics and the processor ran a model faster, and the **Local API key in plain text** | Settings → Data → *Delete all app data* |
| `llama.cpp/` | Official llama.cpp builds downloaded under *Models*, and a partial download if one was cancelled | *Remove the downloaded build*, behind the three dots beside llama.cpp, or *Delete all app data* |
| `documents/` | The text of the PDFs in the folder you chose for *Search documents*, so that they are not read again at each start. Other documents are only held in memory while the app runs. The folder itself is never changed | *Stop using it* under Tools → Search documents, or *Delete all app data* |
| `speech/` | The speech model for dictation, once you downloaded it, and a partial download if one was cancelled. No recordings | *Delete* under Settings → Chat → Dictation, or *Delete all app data* |
| `profiles.json` | The launch settings that last worked for each model, keyed by file name and size | *Delete all app data*, or *Forget* on a model's profile |
| `shared-profiles/`, `profile-hashes.json` | Left by version 0.19.0, if you used it: a public catalog of launch settings, and the SHA-256 of model files compared with it. Nothing reads or writes them now | *Delete all app data* |
| `server.json` | While a server runs: its process id, port, launch settings and API key, so a restart can reattach to it. Removed when it stops | Stops with the server |
| `router-presets.ini`, `router-cache/` | The router's per-model launch settings, and an empty folder it is pointed at | *Delete all app data* |
| `conversations/` | Every chat: your messages and attached images, the date and time zone you sent each message in, the model's replies and reasoning, its tool calls with their arguments, short summaries and sources, and the files it wrote for you. A tool's full result (a fetched page, search results) is kept only until the model has answered from it | The delete button beside a chat in the list, or Settings → Data → *Delete chats* |
| `slots/` | When you leave a chat longer than 2,048 tokens, llama-server's saved cache of it (its KV state: the conversation in a form the model reads, not text), so returning does not read it all again; and `index.json`, which model each belongs to. At most 4 GB, the oldest dropped first; not kept for models where restoring was measured not to help | Removed with its chat, by *Delete all conversations*, and by *Delete all app data* |
| `mcp/<server>/` | The folder of an MCP server that runs in the sandbox: whatever that server keeps there | *Remove* on the server, under Tools, or *Delete all app data* |
| `mcp-packages/<server>/` | The package of an MCP server that runs in the sandbox and is started with `npx` or `uvx` | *Remove* on the server, under Tools, or *Delete all app data* |
| `coding/<run>.jsonl` | Each coding run's journal: its conversation ID, project folder, the task, every tool call with its arguments (paths, searches, the text of each edit), short summaries of results, the start of what the model wrote each round, commands run, and the answer | The delete button beside its conversation in the Work list, or Settings → Data → *Delete Work runs* |
| `coding/<run>.words.jsonl` | Left by version 0.19.0 and older: the model's reasoning and prose for each round of a run. Runs no longer write it | The delete button beside its conversation, or *Delete all Work runs* |
| `coding/<run>.cmd-N.txt` | The full output of each command a run executed, which can include your project's source | The delete button beside its conversation, *Delete all Work runs*, or a retention period |
| `coding/workspaces/<run>/` | A full copy of the project an edit or run-mode run worked in, with its changes and the undo record | *Discard* on the run, the delete button beside its conversation, *Delete all Work runs*, or a retention period |
| `coding/measure/` | Journals and answers from *Test*, under *Work* on the page of a model (on the app's own small sample project, not yours) | *Delete all Work runs* |
| `coding/local-capability.json`, `coding/model-hashes.json` | Results of measuring a model, and the SHA-256 of model files so they are hashed once | *Delete all app data* |
| `~/.local/share/dev.lowerbeam.tauri/` (WebKitGTK storage), and `Local Storage`, `Cache`, `Cookies`, … in the data folder from the Electron version | Browser storage for the app's window: collapsed Work project headings, whether Work uses the project map and compacts by itself, and cookies and cache from pages opened in it | *Delete all app data* |

***Delete all app data*** stops everything and restarts the app, which deletes
all of the above before it opens anything, then says so, or names what it could
not delete. The app starts as new, so the Offline switch is off again. Models,
projects and files that are not the app's stay. So does the folder of the app's
old name, `~/.config/llama-gui`, if you still have one: it belongs to that
version, and is not carried across again.

**Retention.** Nothing is deleted automatically unless you choose to. Settings →
Data → *Keep the files of Work runs* can be set to 7, 14, 30 or 90 days; after
that a run keeps its journal and loses its workspace copy and command outputs.

**Outside that folder.** Models you download go to the first model
folder in Settings, or `~/models` if there is none, in a folder named after
their repository. They are your files: the app deletes one only when you
delete it from the model list. When you apply a coding run's changes, they are written
into your project, and committed to its git repository if you ask for that, with
your own git identity; the undo record and the originals it restores are kept beside the run's
workspace copy and go when it does.
Temporary copies for measurements and sandboxed commands are made under the
system's temporary folder and removed when they finish.

## Changes to this statement

A pull request that adds a network connection or a new kind of stored data
updates this file in the same change, and the CHANGELOG says so. The memory
notes stay in `settings.json` on this machine and are never uploaded.
