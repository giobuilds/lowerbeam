//! The box on Windows: a process security environment.
//!
//! Windows 11 can start a program in a container it makes for that one start.
//! The program sees Windows and Program Files, and otherwise only the folders
//! named here. It has no network unless that is given, and no way to the
//! desktop, the clipboard, saved passwords or other programs. It needs no
//! administrator, and nothing on disk is changed for it.
//!
//! Three things differ from bubblewrap:
//!
//! - A path that is not lent is refused, where on Linux it does not exist.
//!   Node looks at every folder above a file it loads, and esbuild lists them,
//!   so those may be listed. Windows gives that for all that is in a folder, so
//!   the folders beside the way are hidden again. What is left to see is the
//!   names of what lies right beside it; nothing there can be opened.
//! - There is no mount. The project's `node_modules` is reached through a
//!   junction in the copy, which is there while a command runs.
//! - Environment variables a person has saved in Windows can be read from the
//!   registry. No setting of the container covers it.
//!
//! The functions are in `processmodel.dll` and the Windows SDK's
//! `processmodel.h`. The layout of what they take is in Microsoft's MXC
//! (`external/windows-sdk/ProcessSecurityEnvironment.fbs`, MIT licence).

use super::process::hold_in_job;
use crate::process::{is_alive, kill_group, SIGKILL};
use crate::sandbox::{find_node, mask_secrets, Probe, SandboxCommand, SandboxResult, ServerBox};
use std::collections::BTreeSet;
use std::ffi::{c_void, OsStr};
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::{s, w, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{SetHandleInformation, ERROR_SHARING_VIOLATION, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
use windows::Win32::System::Ioctl::FSCTL_SET_REPARSE_POINT;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess, InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
    UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
};
use windows::Win32::System::IO::DeviceIoControl;

const NEEDS: &str = "Running commands needs Windows 11, version 24H2 or later, with the updates of August 2026 or newer. Windows Update has them. Inspect and Edit work without.";

/// The first `node` on PATH, or fnm's.
pub fn node_on(path: &str) -> Option<PathBuf> {
    Some(crate::process::find_program("node", Some(path))).filter(|node| node.is_absolute()).or_else(fnm_default)
}

/// fnm puts its node on PATH in a terminal only, where the app is
/// not started from. This is the one a new terminal would have.
fn fnm_default() -> Option<PathBuf> {
    let dir = std::env::var_os("FNM_DIR").or_else(|| Some(Path::new(&std::env::var_os("APPDATA")?).join("fnm").into()))?;
    Some(Path::new(&dir).join("aliases").join("default").join("node.exe")).filter(|node| node.is_file())
}

// ------------------------------------------------- what Windows offers

type Create = unsafe extern "system" fn(*const u8, u32, i32, *mut HANDLE) -> HRESULT;
type Close = unsafe extern "system" fn(HANDLE);
type Version = unsafe extern "system" fn(u32, *mut u8, *mut u32) -> HRESULT;
/// 32 bits in the SDK's header and 64 in Microsoft's own use of it; room for either.
type Support = unsafe extern "system" fn(*mut u64) -> HRESULT;

struct Api {
    create: Create,
    close: Close,
}

/// The first layout that can say which folders may be listed.
const LAYOUT: (u16, u16) = (1, 1);
const DENIES_PATHS: u64 = 0x1;
const LISTS_PATHS: u64 = 0x4;

/// None on a Windows without the functions, or without a part of them the box
/// relies on. Looked up while running, so the app itself starts on any Windows.
fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: a system library that stays loaded, and functions with the signatures of `processmodel.h`.
        unsafe {
            let library = LoadLibraryExW(w!("processmodel.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let version: Version = std::mem::transmute(GetProcAddress(library, s!("IsProcessSecurityEnvironmentVersionSupported"))?);
            let support: Support = std::mem::transmute(GetProcAddress(library, s!("QueryProcessSecurityEnvironmentSupport"))?);
            let api = Api {
                create: std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(GetProcAddress(library, s!("CreateProcessSecurityEnvironment"))?),
                close: std::mem::transmute::<unsafe extern "system" fn() -> isize, Close>(GetProcAddress(library, s!("CloseProcessSecurityEnvironment"))?),
            };
            let (mut available, mut minor, mut flags) = (0u8, 0u32, 0u64);
            version(LAYOUT.0.into(), &mut available, &mut minor).ok().ok()?;
            support(&mut flags).ok().ok()?;
            let all = DENIES_PATHS | LISTS_PATHS;
            (available != 0 && minor >= LAYOUT.1.into() && flags & all == all).then_some(api)
        }
    })
    .as_ref()
}

pub fn probe() -> Probe {
    let found = find_node(&std::env::var("PATH").unwrap_or_default(), None);
    let toolchain = match &found.node {
        Some(node) => lend_node(node, &home()).note,
        None => found.note,
    };
    let reason = if api().is_none() { Some(NEEDS.to_string()) } else { trial_box().err().map(|err| format!("Windows could not start a sandbox here ({err}), so commands cannot be contained.")) };
    if reason.is_none() {
        // Beside the rest: it takes a few seconds, and with many modules a minute.
        thread::spawn(|| COMMANDS.get_or_init(learn_commands));
    }
    Probe { ok: reason.is_none(), bubblewrap: None, user_namespaces: false, landlock: false, reason, toolchain }
}

/// Start an empty box once, to know that one starts.
fn trial_box() -> Result<(), String> {
    let system = system_root().join("System32");
    let temp = Temp::new(&plain(&std::env::temp_dir())).map_err(|e| e.to_string())?;
    let line = format!("\"{}\" /d /c exit 0", system.join("cmd.exe").display());
    let done = start(&Walls::default(), &line, &system, &environment(&temp.0, None), Duration::from_secs(20), 0, &AtomicBool::new(false))?;
    if done.exit_code == Some(0) { Ok(()) } else { Err("an empty one did not end well".into()) }
}

/// Which commands PowerShell's modules have, as PowerShell itself keeps it. One that starts without
/// reads every module before it can say that there is no such command. None if that did not work out.
static COMMANDS: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Has PowerShell look for a command that does not exist, and keeps what it wrote down. In a box as
/// well, so it knows only of modules that every command in one can see.
fn learn_commands() -> Option<Vec<u8>> {
    let place = Temp::new(&plain(&std::env::temp_dir())).ok()?;
    // It writes ten seconds after it last learned something, and is done when the file no longer grows.
    let command = "try{lowerbeam-nothing}catch{}
        foreach($try in 1..600){
            Start-Sleep -Milliseconds 500
            $before=$size;$size=(Get-Item $env:PSModuleAnalysisCachePath -ErrorAction SilentlyContinue).Length
            if($size -and $size -eq $before){Copy-Item $env:PSModuleAnalysisCachePath commands;break}
        }";
    let ask = SandboxCommand { workspace: &place.0, project_root: &place.0, command, timeout: Duration::from_secs(300), max_output_bytes: 1024, terms: &Default::default() };
    run(&ask, &AtomicBool::new(false)).ok()?;
    fs::read(place.0.join("commands")).ok()
}

// ------------------------------------------------- the walls

/// What the box lets through. All paths are absolute and as a person writes them.
#[derive(Debug, Default, PartialEq)]
struct Walls {
    write: Vec<String>,
    read: Vec<String>,
    /// Refused, though inside something that is lent.
    deny: Vec<String>,
    /// Names can be seen here, and in everything below, but nothing opened.
    list: Vec<String>,
    /// Folders whose names are not to be seen after all.
    hide: Vec<String>,
    network: bool,
}

/// Which walls a command gets. Everything lent from outside the copy has its
/// credentials refused, by the same rules as the grant.
fn walls(workspace: &Path, temp: &Path, node: Option<&Path>, deps: Option<&Path>, cmd: &SandboxCommand) -> Result<Walls, String> {
    let mut lent: Vec<PathBuf> = node.into_iter().map(Path::to_path_buf).collect();
    let mut deny = Vec::new();
    for dir in cmd.terms.also_read.iter().map(PathBuf::from).filter(|dir| dir.exists()) {
        let dir = plain(&dir);
        deny.extend(mask_secrets(&dir, &dir)?.masked);
        lent.push(dir);
    }
    let mut read = lent.clone();
    let mut list = BTreeSet::new();
    if let Some(deps) = deps.map(plain) {
        let masked = mask_secrets(&deps, &deps)?.masked;
        // It is reached through a link, and Windows then refuses a part of what programs in Go,
        // such as esbuild, ask of a folder that is lent. Not of one that is listed: so that is what
        // it is, and each thing in it is lent.
        read.extend(entries(&deps).filter(|(_, kind)| !kind.is_symlink()).map(|(path, _)| path).filter(|path| !masked.contains(path)));
        list.insert(deps.clone());
        deny.extend(masked);
        lent.push(deps);
    }
    lent.extend([workspace.to_path_buf(), temp.to_path_buf()]);
    lent.retain(|path| !above(path).is_empty());
    list.extend(lent.iter().flat_map(|path| above(path)));
    let way: BTreeSet<&Path> = lent.iter().flat_map(|path| path.ancestors().skip(1)).collect();
    // Node and esbuild stop at one of these that they can see and not read.
    let config = ["package.json", "tsconfig.json", "jsconfig.json"];
    read.extend(way.iter().flat_map(|dir| config.map(|name| dir.join(name))).filter(|file| file.is_file()));
    let texts = |paths: Vec<PathBuf>| paths.iter().map(|path| text(path)).collect();
    Ok(Walls {
        write: vec![text(workspace), text(temp)],
        read: texts(read),
        deny: texts(deny),
        list: texts(list.into_iter().collect()),
        hide: texts(beside(&way, &lent)),
        network: cmd.terms.network,
    })
}

/// What is in a folder, and what each thing is. Nothing when it cannot be read.
fn entries(dir: &Path) -> impl Iterator<Item = (PathBuf, fs::FileType)> {
    fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| Some((entry.path(), entry.file_type().ok()?)))
}

/// Whether packages in `deps` are links, as pnpm and workspaces make them.
fn has_links(deps: &Path) -> bool {
    entries(deps).any(|(path, kind)| {
        let scope = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('@'));
        kind.is_symlink() || (scope && entries(&path).any(|(_, kind)| kind.is_symlink()))
    })
}

/// What to list so that a program can go through every folder above `path`:
/// the outermost one, which covers the rest, and the drive, which covers
/// itself alone. Windows already shows its own folders.
fn above(path: &Path) -> Vec<PathBuf> {
    let system = system_root();
    let programs = ["Program Files", "Program Files (x86)"].map(|name| system.with_file_name(name));
    if programs.iter().chain([&system]).any(|dir| within(path, dir)) {
        return vec![];
    }
    let mut out: Vec<PathBuf> = path.ancestors().skip(1).map(Path::to_path_buf).collect();
    out.drain(..out.len().saturating_sub(2));
    out
}

/// The folders beside the way to what is lent. Not those of other people,
/// which Windows itself refuses, and not the one where Windows keeps its
/// containers: with that one hidden, the way through AppData is shut too.
fn beside(way: &BTreeSet<&Path>, lent: &[PathBuf]) -> Vec<PathBuf> {
    let users = system_root().with_file_name("Users");
    let shown = |folder: &Path| lent.iter().any(|path| within(path, folder)) || folder.ends_with(r"AppData\Local\Packages");
    let dirs = way.iter().filter(|dir| dir.parent().is_some() && !same(dir, &users));
    dirs.flat_map(|dir| entries(dir)).filter(|(folder, kind)| kind.is_dir() && !shown(folder)).map(|(folder, _)| folder).collect()
}

fn same(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

fn within(path: &Path, dir: &Path) -> bool {
    path.ancestors().any(|one| same(one, dir))
}

/// Resolved, and without the `\\?\` that the box does not take.
fn plain(path: &Path) -> PathBuf {
    crate::paths::shown(&fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn system_root() -> PathBuf {
    std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

fn home() -> PathBuf {
    crate::paths::home_dir().map(|home| plain(&home)).unwrap_or_default()
}

struct NodeLoan {
    /// What is lent: Node's install, or the program alone.
    lent: PathBuf,
    /// The folder to put on PATH.
    bin: PathBuf,
    /// How it was lent, in words, for the interface.
    note: String,
}

/// A Node install is a folder with npm in it, and is lent whole. In any other
/// folder, and in the home folder, there is more than Node, so there the
/// program is lent alone.
fn lend_node(node: &Path, home: &Path) -> NodeLoan {
    let node = plain(node);
    let bin = node.parent().unwrap_or(Path::new(r"C:\")).to_path_buf();
    let whole = bin.join("node_modules").join("npm").is_dir() && !within(home, &bin);
    let how = if whole { format!("from its install, {}", bin.display()) } else { format!("as the program alone, without npm: {} is not a Node install of its own", bin.display()) };
    NodeLoan { lent: if whole { bin.clone() } else { node }, bin, note: format!("Node is lent {how}.") }
}

/// Text at `slot` in the buffer: how far from there it starts, then its length, itself and a zero.
fn put_text(out: &mut Vec<u8>, slot: usize, text: &str) {
    let at = put_here(out, slot);
    out[at..at + 4].copy_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
    out.push(0);
}

/// Points `slot` at the end of the buffer, and makes room for a number there.
fn put_here(out: &mut Vec<u8>, slot: usize) -> usize {
    out.resize(out.len().next_multiple_of(8), 0);
    let at = out.len();
    out[slot..slot + 4].copy_from_slice(&((at - slot) as u32).to_le_bytes());
    out.extend([0; 4]);
    at
}

fn put_texts(out: &mut Vec<u8>, slot: usize, texts: &[String]) {
    let at = put_here(out, slot);
    out[at..at + 4].copy_from_slice(&(texts.len() as u32).to_le_bytes());
    out.resize(at + 4 + 4 * texts.len(), 0);
    for (i, one) in texts.iter().enumerate() {
        put_text(out, at + 4 + 4 * i, one);
    }
}

/// Every `JOB_OBJECT_UILIMIT_*`: no clipboard, no other program's windows, no
/// desktop or system settings, no signing out.
const NO_DESKTOP: u64 = 0xff;

impl Walls {
    /// The walls as the FlatBuffer Windows takes, whose layout is fixed. Each
    /// table is written after a list that says where in it each field is, with
    /// 0 for one that is left out; a field left out is the strictest choice.
    fn encode(&self) -> Vec<u8> {
        const TABLE: usize = 32;
        let deny = [self.deny.as_slice(), &self.hide].concat();
        let given = |given: bool, at: u16| if given { at } else { 0 };
        let mut out = Vec::new();
        out.extend((TABLE as u32).to_le_bytes());
        out.extend(b"PSEC");
        // Sizes of this list and of the table, then: version, capabilities,
        // no window calls, desktop limits, write, read, deny, network, list.
        let fields = [
            22,
            40,
            4,
            given(self.network, 16),
            0,
            8,
            given(!self.write.is_empty(), 20),
            given(!self.read.is_empty(), 24),
            given(!deny.is_empty(), 28),
            given(self.network, 32),
            given(!self.list.is_empty(), 36),
        ];
        out.extend(fields.iter().flat_map(|field| field.to_le_bytes()));
        out.resize(TABLE + 40, 0);
        out[TABLE..TABLE + 4].copy_from_slice(&(TABLE as u32 - 8).to_le_bytes());
        out[TABLE + 4..TABLE + 6].copy_from_slice(&LAYOUT.0.to_le_bytes());
        out[TABLE + 6..TABLE + 8].copy_from_slice(&LAYOUT.1.to_le_bytes());
        out[TABLE + 8..TABLE + 16].copy_from_slice(&NO_DESKTOP.to_le_bytes());
        for (paths, at) in [(&self.write, 20), (&self.read, 24), (&deny, 28), (&self.list, 36)] {
            if !paths.is_empty() {
                put_texts(&mut out, TABLE + at, paths);
            }
        }
        if self.network {
            // The internet, and nothing on this computer or the local network.
            put_text(&mut out, TABLE + 16, "internetClient");
            // A network policy whose one field is what may go out, and that one's only field: allow (1).
            let policy = put_table(&mut out, TABLE + 32, [0, 4], [0; 4]);
            put_table(&mut out, policy + 4, [4, 0], [1, 0, 0, 0]);
        }
        out.resize(out.len().next_multiple_of(8), 0);
        out
    }
}

/// A table of one four-byte field, preceded by its list of two. Returns where it is.
fn put_table(out: &mut Vec<u8>, slot: usize, fields: [u16; 2], field: [u8; 4]) -> usize {
    out.resize(out.len().next_multiple_of(8), 0);
    out.extend([8, 8, fields[0], fields[1]].iter().flat_map(|field: &u16| field.to_le_bytes()));
    let at = put_here(out, slot);
    out[at..at + 4].copy_from_slice(&8u32.to_le_bytes());
    out.extend(field);
    at
}

// ------------------------------------------------- an MCP server

/// Not yet: this box is made for one command that ends, and has no way to talk to it.
pub const BOXES_SERVERS: bool = false;

pub const SYSTEM_ONLY: &[&str] = &[];

pub fn server_command(_: &ServerBox) -> Result<(std::process::Command, Option<Opening>), String> {
    Err("Not started: MCP servers cannot run in the sandbox on Windows yet.".into())
}

pub struct Opening;

pub struct Gateway;

impl Gateway {
    pub fn cut(&self) {}
}

impl Opening {
    pub fn open(self, _: (std::sync::Arc<crate::network::NetworkGate>, crate::network::NetReason), _: impl Fn(String) + Send + Sync + 'static) -> Result<Gateway, String> {
        Err("there is none on Windows yet".into())
    }
}

// ------------------------------------------------- one command

/// Run one command in a box, in PowerShell: the one shell every Windows has
/// that works in there. Git Bash does not start in it.
pub fn run(cmd: &SandboxCommand, stop: &AtomicBool) -> Result<SandboxResult, String> {
    let command = powershell::translate(cmd.command);
    // Windows takes 32,767 characters in one variable.
    if command.encode_utf16().count() > 32_000 {
        return Err("the command is too long".into());
    }
    let workspace = plain(cmd.workspace);
    let project = plain(cmd.project_root);
    // From the project, so a version manager picks the version the project pins.
    let node = find_node(&std::env::var("PATH").unwrap_or_default(), Some(&project)).node.map(|node| lend_node(&node, &home()));
    let deps = project.join("node_modules");
    // An install writes, and must not write the project's: the copy then has its own, which starts empty.
    let deps = (!cmd.terms.install && deps.is_dir()).then_some(deps);
    // Beside the copy, where only the app writes, unless that would make its path too long.
    let beside = workspace.parent().filter(|dir| dir.as_os_str().len() < 120).map(Path::to_path_buf);
    let temp = Temp::new(&beside.unwrap_or_else(|| plain(&std::env::temp_dir()))).map_err(|e| format!("no temporary folder: {e}"))?;
    let walls = walls(&workspace, &temp.0, node.as_ref().map(|node| node.lent.as_path()), deps.as_deref(), cmd)?;
    let _link = Link::lend(deps.as_deref(), &workspace.join("node_modules"))?;
    let mut variables = environment(&temp.0, node.as_ref().map(|node| node.bin.as_path()));
    variables.push(("LOWERBEAM_COMMAND".into(), command));
    // Without a place for it, PowerShell leaves this in the copy. A copy for each: a command can write to it.
    let known = temp.0.join("modules");
    if let Some(Some(commands)) = COMMANDS.get() {
        let _ = fs::write(&known, commands);
    }
    variables.push(("PSModuleAnalysisCachePath".into(), text(&known)));
    let shell = system_root().join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let line = format!("\"{}\" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"{}\"", shell.display(), powershell::HOST.replace('\n', ""));
    let mut done = start(&walls, &line, &workspace, &variables, cmd.timeout, cmd.max_output_bytes, stop)?;
    let refused = |text: &str| ["EPERM", "denied", "not permitted"].iter().any(|sign| text.contains(sign));
    if done.exit_code != Some(0) && (refused(&done.stdout) || refused(&done.stderr)) && deps.is_some_and(|deps| has_links(&deps)) {
        done.stderr.push_str(LINKED);
    }
    Ok(done)
}

const LINKED: &str = "
Note from Lowerbeam: packages in this project's node_modules are links, as pnpm and workspaces make them, and in the sandbox on Windows some programs cannot follow those. \
Where the person allows the network and dependency installs for a run, installing first gives this copy its own node_modules, which works.
";

/// The variables a command gets: what Windows' own programs expect, and
/// nothing else of the person's. `home` stands in for their folders.
fn environment(home: &Path, tools: Option<&Path>) -> Vec<(String, String)> {
    const KEPT: &[&str] = &[
        "SystemRoot", "windir", "SystemDrive", "ComSpec", "PATHEXT", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles",
        "CommonProgramFiles(x86)", "CommonProgramW6432", "ProgramData", "ALLUSERSPROFILE", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "OS",
    ];
    let mut out: Vec<(String, String)> = KEPT.iter().filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?))).collect();
    for name in ["USERPROFILE", "HOME", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP"] {
        out.push((name.into(), text(home)));
    }
    out.extend([("CI".to_string(), "1".to_string()), ("NO_COLOR".into(), "1".into())]);
    let system = system_root();
    let mut path: Vec<PathBuf> = tools.into_iter().map(Path::to_path_buf).collect();
    let installed: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain([system.clone()]).collect();
    // What is installed for everyone can be reached in there anyway.
    let theirs = std::env::var_os("PATH").unwrap_or_default();
    path.extend(std::env::split_paths(&theirs).filter(|dir| installed.iter().any(|root| within(dir, root))));
    path.extend([system.join("System32"), system.clone(), system.join(r"System32\WindowsPowerShell\v1.0")]);
    let mut seen = BTreeSet::new();
    path.retain(|dir| seen.insert(text(dir).trim_end_matches('\\').to_lowercase()));
    out.push(("PATH".into(), path.iter().map(|dir| text(dir)).collect::<Vec<_>>().join(";")));
    // PowerShell looks through these for each command it has not used yet, and in there it starts
    // knowing none. By default its own come last, after those of Azure or SQL Server, which can take
    // it a minute.
    let modules = |root: &Path| text(&root.join(r"WindowsPowerShell\Modules"));
    let own = text(&system.join(r"System32\WindowsPowerShell\v1.0\Modules"));
    let added = std::env::var_os("ProgramFiles").map(|root| modules(Path::new(&root)));
    out.push(("PSModulePath".into(), std::iter::once(own).chain(added).collect::<Vec<_>>().join(";")));
    out
}

/// A command's own temporary folder, gone when it has ended. Its path is short:
/// Windows puts a hundred characters more under it, and past 260 PowerShell
/// cannot make the file it checks its policy with, and refuses most of itself.
struct Temp(PathBuf);

impl Temp {
    fn new(parent: &Path) -> io::Result<Self> {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        // What an app that did not end well left behind.
        for entry in fs::read_dir(parent)?.flatten() {
            let owner = entry.file_name().to_str().and_then(|name| name.strip_prefix("box-")?.split_once('-')?.0.parse().ok());
            if owner.is_some_and(|pid| !is_alive(pid)) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        let dir = parent.join(format!("box-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // A scanner can hold a new file for a moment after its program is gone.
        for _ in 0..20 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Removes `at` when it is a link, and never what it points to.
fn unlink(at: &Path) -> io::Result<()> {
    if fs::symlink_metadata(at).is_ok_and(|meta| meta.file_type().is_symlink()) {
        fs::remove_dir(at).or_else(|_| fs::remove_file(at))?;
    }
    Ok(())
}

/// The junction at which the copy has the project's dependencies.
struct Link(Option<PathBuf>);

impl Link {
    fn lend(target: Option<&Path>, at: &Path) -> Result<Self, String> {
        // One left by an earlier command, or put there by one.
        unlink(at).map_err(|e| format!("node_modules in the copy could not be replaced: {e}"))?;
        let Some(target) = target else { return Ok(Self(None)) };
        // Empty, or a folder a command made itself.
        if at.exists() && fs::remove_dir(at).is_err() {
            return Ok(Self(None));
        }
        make_junction(target, at).map_err(|e| format!("the project's node_modules could not be lent: {e}"))?;
        Ok(Self(Some(at.to_path_buf())))
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some(at) = &self.0 {
            let _ = unlink(at);
        }
    }
}

/// A link to a folder that, unlike a symbolic one, any account may make.
fn make_junction(target: &Path, at: &Path) -> io::Result<()> {
    if !matches!(target.components().next(), Some(Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_))) {
        return Err(io::Error::new(io::ErrorKind::Unsupported, "it is not on a drive of this computer"));
    }
    let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
    let real: Vec<u16> = OsStr::new(r"\??\").encode_wide().chain(shown.iter().copied()).collect();
    let (real_bytes, shown_bytes) = (real.len() * 2, shown.len() * 2);
    // REPARSE_DATA_BUFFER for a mount point: tag, length, two names by offset and length, the names.
    const MOUNT_POINT: u32 = 0xA000_0003;
    let too_long = |_| io::Error::new(io::ErrorKind::InvalidInput, "its path is too long");
    let size = |bytes: usize| u16::try_from(bytes).map_err(too_long);
    let mut data = Vec::new();
    data.extend(MOUNT_POINT.to_le_bytes());
    for number in [size(8 + real_bytes + 2 + shown_bytes + 2)?, 0, 0, size(real_bytes)?, size(real_bytes + 2)?, size(shown_bytes)?] {
        data.extend(number.to_le_bytes());
    }
    for name in [real, shown] {
        data.extend(name.iter().chain(&[0]).flat_map(|unit| unit.to_le_bytes()));
    }
    fs::create_dir(at)?;
    let made = (|| {
        let folder = fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0).open(at)?;
        // SAFETY: the buffer is the structure this request takes, and outlives the call.
        unsafe { DeviceIoControl(raw(&folder), FSCTL_SET_REPARSE_POINT, Some(data.as_ptr().cast()), data.len() as u32, None, 0, None, None) }?;
        Ok(())
    })();
    if made.is_err() {
        let _ = fs::remove_dir(at);
    }
    made
}

fn raw(handle: &impl AsRawHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// The container, let go of when the command has ended.
struct Environment(HANDLE, Close);

impl Environment {
    fn new(api: &Api, walls: &Walls) -> windows::core::Result<Self> {
        let make = |walls: &Walls| -> windows::core::Result<Self> {
            let (walls, mut made) = (walls.encode(), HANDLE::default());
            // SAFETY: the buffer outlives the call, and the handle is owned right after it.
            unsafe { (api.create)(walls.as_ptr(), walls.len() as u32, 0, &mut made) }.ok()?;
            Ok(Self(made, api.close))
        };
        match make(walls) {
            // A folder that another program holds for itself cannot be hidden, and which one is not
            // said. Its names are seen then; what is denied for being a credential stays so.
            Err(err) if err.code() == ERROR_SHARING_VIOLATION.to_hresult() && !walls.hide.is_empty() => {
                // Those that can be hidden, looked for by halves.
                fn free(all: &[String], can: &dyn Fn(&[String]) -> bool) -> Vec<String> {
                    match all.len() {
                        _ if can(all) => all.to_vec(),
                        0 | 1 => vec![],
                        many => all.chunks(many.div_ceil(2)).flat_map(|half| free(half, can)).collect(),
                    }
                }
                let hide = free(&walls.hide, &|some| make(&Walls { hide: some.to_vec(), ..Default::default() }).is_ok());
                make(&Walls { hide, write: walls.write.clone(), read: walls.read.clone(), deny: walls.deny.clone(), list: walls.list.clone(), network: walls.network })
            }
            made => made,
        }
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        // SAFETY: made by the matching function, and closed once.
        unsafe { (self.1)(self.0) }
    }
}

/// `PROC_THREAD_ATTRIBUTE_SECURITY_ENVIRONMENT` in the Windows SDK's `WinBase.h`.
const IN_ENVIRONMENT: usize = 35 | 0x0002_0000;

/// What a program is started with beyond the usual: the container, and the
/// only handles it gets. Windows keeps pointers to both until the start.
struct Extra {
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _room: Vec<usize>,
    _environment: Box<HANDLE>,
    _handles: Vec<HANDLE>,
}

impl Extra {
    fn new(environment: &Environment, handles: Vec<HANDLE>) -> windows::core::Result<Self> {
        let mut size = 0;
        // SAFETY: the first call only asks for the size, and is meant to fail. What the list points to is kept beside it.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, 2, None, &mut size);
            let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), 2, None, &mut size)?;
            let extra = Self { list, _room: room, _environment: Box::new(environment.0), _handles: handles };
            let environment: *const HANDLE = &*extra._environment;
            UpdateProcThreadAttribute(list, 0, IN_ENVIRONMENT, Some(environment.cast::<c_void>()), size_of::<HANDLE>(), None, None)?;
            let handles = extra._handles.as_slice();
            UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, Some(handles.as_ptr().cast()), size_of_val(handles), None, None)?;
            Ok(extra)
        }
    }
}

impl Drop for Extra {
    fn drop(&mut self) {
        // SAFETY: initialised by `new`.
        unsafe { DeleteProcThreadAttributeList(self.list) }
    }
}

/// One of a program's outputs: the end it writes to, and what has arrived.
/// Reading ends when the last program holding the other end does. One started
/// by the app in the same moment can hold it by accident, so nothing waits for
/// that longer than it must.
struct Output {
    kept: Arc<Mutex<(Vec<u8>, bool)>>,
    reader: thread::JoinHandle<()>,
}

impl Output {
    fn new(limit: usize) -> windows::core::Result<(OwnedHandle, Self)> {
        let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
        // SAFETY: two new handles that nothing else owns.
        let (mut read, write) = unsafe {
            CreatePipe(&mut read, &mut write, None, 0)?;
            (File::from_raw_handle(read.0), OwnedHandle::from_raw_handle(write.0))
        };
        let kept = Arc::new(Mutex::new((Vec::new(), false)));
        let into = kept.clone();
        let reader = thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n @ 1..) = read.read(&mut buf) {
                let mut kept = into.lock().unwrap_or_else(|e| e.into_inner());
                let room = limit.saturating_sub(kept.0.len());
                kept.1 |= n > room;
                kept.0.extend_from_slice(&buf[..n.min(room)]);
            }
        });
        Ok((write, Self { kept, reader }))
    }

    fn take(self) -> (String, bool) {
        let until = Instant::now() + Duration::from_secs(2);
        while !self.reader.is_finished() && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        (String::from_utf8_lossy(&kept.0).into_owned(), kept.1)
    }
}

fn start(walls: &Walls, line: &str, dir: &Path, variables: &[(String, String)], timeout: Duration, limit: usize, stop: &AtomicBool) -> Result<SandboxResult, String> {
    let api = api().ok_or(NEEDS)?;
    let started = Instant::now();
    let failed = |what: &str, err: windows::core::Error| format!("{what}: {}", err.message());
    let environment = Environment::new(api, walls).map_err(|e| failed("the sandbox could not be made", e))?;

    let nothing = File::open("NUL").map_err(|e| e.to_string())?;
    let (out_end, out) = Output::new(limit).map_err(|e| failed("no output", e))?;
    let (err_end, err) = Output::new(limit).map_err(|e| failed("no output", e))?;
    let ends = [raw(&nothing), raw(&out_end), raw(&err_end)];
    let mut info = STARTUPINFOEXW::default();
    info.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    [info.StartupInfo.hStdInput, info.StartupInfo.hStdOutput, info.StartupInfo.hStdError] = ends;
    let extra = Extra::new(&environment, ends.to_vec()).map_err(|e| failed("the sandbox could not be used", e))?;
    info.lpAttributeList = extra.list;

    let mut variables: Vec<_> = variables.to_vec();
    variables.sort_by_key(|(name, _)| name.to_uppercase());
    let block: Vec<u16> = variables.iter().flat_map(|(name, value)| wide(format!("{name}={value}"))).chain([0]).collect();
    let (mut line, dir) = (wide(line), wide(dir));
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: every pointer is to something that outlives the call.
    let result = unsafe {
        for end in ends {
            SetHandleInformation(end, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT).map_err(|e| failed("no output", e))?;
        }
        let flags = EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | CREATE_NO_WINDOW;
        let result = CreateProcessW(None, Some(PWSTR(line.as_mut_ptr())), None, None, true, flags, Some(block.as_ptr().cast()), PCWSTR(dir.as_ptr()), &info.StartupInfo, &mut made);
        for end in ends {
            let _ = SetHandleInformation(end, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
        }
        result
    };
    drop((out_end, err_end));
    result.map_err(|e| failed("the shell could not be started in the sandbox", e))?;
    // SAFETY: two new handles that nothing else owns.
    let (process, main) = unsafe { (OwnedHandle::from_raw_handle(made.hProcess.0), OwnedHandle::from_raw_handle(made.hThread.0)) };
    // It has not run yet, so whatever it starts will be in the job too.
    if let Err(err) = hold_in_job(&process, made.dwProcessId) {
        // SAFETY: the handle is open for the length of the call.
        let _ = unsafe { TerminateProcess(raw(&process), 1) };
        return Err(format!("the command could not be held together: {err}"));
    }
    // SAFETY: as above, for this and the calls below.
    unsafe { ResumeThread(raw(&main)) };
    let (mut timed_out, mut cancelled) = (false, false);
    while unsafe { WaitForSingleObject(raw(&process), 20) } != WAIT_OBJECT_0 {
        timed_out = started.elapsed() >= timeout;
        cancelled = !timed_out && stop.load(Ordering::SeqCst);
        if timed_out || cancelled {
            break;
        }
    }
    // Also when it ended by itself: nothing it started outlives it.
    kill_group(made.dwProcessId, SIGKILL);
    unsafe { WaitForSingleObject(raw(&process), 5000) };
    let mut code = 0u32;
    let ended = !timed_out && !cancelled && unsafe { GetExitCodeProcess(raw(&process), &mut code) }.is_ok();
    let ((stdout, stdout_truncated), (stderr, stderr_truncated)) = (out.take(), err.take());
    Ok(SandboxResult {
        exit_code: ended.then_some(code as i32),
        stdout,
        stderr,
        stdout_truncated,
        stderr_truncated,
        timed_out,
        cancelled,
        ms: started.elapsed().as_millis() as u64,
    })
}

// ------------------------------------------------- the shell

/// Making Windows PowerShell answer the way a model expects a shell to.
pub mod powershell {
    /// Runs the command that is in a variable, where no quoting can change
    /// it. Text is UTF-8 both ways. What a program writes to stderr stays the
    /// line it was, not a PowerShell error about it. The exit code is that of
    /// the last program that ran, also behind a pipe; without one it is 1 when
    /// the last command failed, and 127 when there is no such command. It uses
    /// only what PowerShell also allows where an administrator has restricted
    /// it, apart from the lines that ask.
    pub const HOST: &str = "$lbFull=$ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage';
$ProgressPreference='SilentlyContinue';
if($lbFull){$OutputEncoding=[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)};
$PSDefaultParameterValues['*:Encoding']='utf8';
$env:TEMP=$env:TMP=$env:USERPROFILE;
$lbText=$env:LOWERBEAM_COMMAND;$env:LOWERBEAM_COMMAND=$null;
function lbRan($went){$global:lbOk=if($null -ne $global:LASTEXITCODE){$global:LASTEXITCODE -eq 0}else{$went}};
function lbCode{if($Error.Count -and $Error[0].CategoryInfo.Reason -eq 'CommandNotFoundException'){127}else{1}};
function lbLines($words){$n=[regex]::Match($words -join ' ','\\d+').Value;if($n){[int]$n}else{10}};
function head{$n=lbLines $args;@($input)|Select-Object -First $n};
function tail{$n=lbLines $args;@($input)|Select-Object -Last $n};
$lbText+=[char]10+'lbRan $?';
if($lbFull){try{$lbRun=[ScriptBlock]::Create($lbText)}catch{[Console]::Error.WriteLine($_.Exception.InnerException.Message);exit 1}}else{$lbRun={Invoke-Expression $lbText}};
$global:LASTEXITCODE=$null;$global:lbOk=$false;
. $lbRun|ForEach-Object{if($_ -is [Management.Automation.ErrorRecord]){$_.Exception.Message}else{$_}};
if($global:LASTEXITCODE){exit $global:LASTEXITCODE};
if($global:lbOk){exit 0};
exit (lbCode)";

    /// `a && b || c`, which Windows PowerShell does not have and models write
    /// all the time, in words it does have. Anything else is left as it is.
    pub fn translate(command: &str) -> String {
        let command = &command.replace("\r\n", "\n");
        let Some(parts) = split(command) else { return command.to_string() };
        let mut out = String::new();
        let mut at = 0;
        while at < parts.len() {
            let chain = parts[at..].iter().take_while(|(_, after)| matches!(after, Some("&&" | "||"))).count();
            if chain == 0 {
                out.push_str(parts[at].0);
                out.push_str(parts[at].1.unwrap_or_default());
                at += 1;
                continue;
            }
            let mut before = None;
            for (text, after) in &parts[at..=at + chain] {
                let step = format!("$global:LASTEXITCODE=$null;{}\nlbRan $?", text.trim());
                out.push_str(&match before {
                    None => step,
                    Some("&&") => format!(";if($global:lbOk){{{step}}}"),
                    Some(_) => format!(";if(!$global:lbOk){{{step}}}"),
                });
                before = *after;
            }
            at += chain;
            match parts[at].1 {
                Some(end) => out.push_str(end),
                // The last word is the chain's: `$?` after it is only about the check.
                None => out.push_str(";if($null -eq $global:LASTEXITCODE -and !$global:lbOk){$global:LASTEXITCODE=lbCode}"),
            }
            at += 1;
        }
        out
    }

    /// The command in pieces, each with the `;`, line end, `&&` or `||` after
    /// it. None without a `&&` or `||`, or when the quotes or brackets do not
    /// close, where a piece could be cut in the middle of something.
    fn split(command: &str) -> Option<Vec<(&str, Option<&'static str>)>> {
        let mut parts = Vec::new();
        let (mut start, mut depth, mut quote, mut skip) = (0usize, 0i32, None, 0usize);
        for (at, c) in command.char_indices() {
            if at < skip {
                continue;
            }
            let rest = &command[at..];
            match (quote, c) {
                (Some('\''), _) if c != '\'' => {}
                // The character after a backtick means itself.
                (_, '`') => skip = at + 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
                (Some(open), _) if c == open => quote = None,
                (Some(_), _) => {}
                // A here-string, up to its end at the start of a line.
                (None, '@') if rest.starts_with("@'\n") || rest.starts_with("@\"\n") => {
                    let end = format!("\n{}@", &rest[1..2]);
                    skip = at + rest[2..].find(&end)? + 2 + end.len();
                }
                (None, '#') if command[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || c == ';') => {
                    skip = at + rest.find('\n').unwrap_or(rest.len());
                }
                (None, '\'' | '"') => quote = Some(c),
                (None, '(' | '{' | '[') => depth += 1,
                (None, ')' | '}' | ']') => depth -= 1,
                (None, _) if depth == 0 => {
                    if let Some(mark) = ["&&", "||", ";", "\n"].into_iter().find(|mark| rest.starts_with(mark)) {
                        parts.push((&command[start..at], Some(mark)));
                        start = at + mark.len();
                        skip = start;
                    }
                }
                _ => {}
            }
        }
        parts.push((&command[start..], None));
        let chained = parts.iter().any(|(_, after)| matches!(after, Some("&&" | "||")));
        (chained && quote.is_none() && depth == 0).then_some(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coding::GrantTerms;
    use crate::process::is_alive;
    use crate::sandbox::{available_for_tests, run_in_sandbox};

    /// A project with a dependency and a credential in it, and a copy to work in.
    struct Place {
        base: PathBuf,
        project: PathBuf,
        copy: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            let base = plain(&std::env::temp_dir()).join(format!("lb-box-{}", crate::conversations::uuid_v4()));
            let (project, copy) = (base.join("my project"), base.join("copy"));
            fs::create_dir_all(base.join("also")).unwrap();
            fs::create_dir_all(project.join("src")).unwrap();
            fs::write(project.join(r"src\hidden.txt"), "").unwrap();
            fs::create_dir_all(project.join(r"node_modules\pkg")).unwrap();
            fs::create_dir_all(copy.join("node_modules")).unwrap();
            fs::write(project.join("private.txt"), "PRIVATE").unwrap();
            fs::write(project.join(r"node_modules\pkg\index.js"), "module.exports = 'lent'").unwrap();
            fs::write(project.join(r"node_modules\pkg\.env"), "SECRET=1").unwrap();
            fs::write(project.join(r"node_modules\.env"), "SECRET=3").unwrap();
            fs::write(base.join("package.json"), "{}").unwrap();
            Self { base, project, copy }
        }

        fn run(&self, command: &str, terms: &GrantTerms) -> SandboxResult {
            self.run_until(command, terms, Duration::from_secs(60), &AtomicBool::new(false))
        }

        fn run_until(&self, command: &str, terms: &GrantTerms, timeout: Duration, stop: &AtomicBool) -> SandboxResult {
            run_in_sandbox(&SandboxCommand { workspace: &self.copy, project_root: &self.project, command, timeout, max_output_bytes: 1024, terms }, stop).unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn number(buffer: &[u8], at: usize) -> usize {
        u32::from_le_bytes(buffer[at..at + 4].try_into().unwrap()) as usize
    }

    /// Where field `n` of the table at `table` is, read as any FlatBuffer reader would.
    fn field(buffer: &[u8], table: usize, n: usize) -> Option<usize> {
        let fields = table - number(buffer, table);
        let short = |at: usize| u16::from_le_bytes([buffer[at], buffer[at + 1]]) as usize;
        let at = (4 + 2 * n < short(fields)).then(|| short(fields + 4 + 2 * n)).filter(|at| *at != 0)?;
        assert!(at < short(fields + 2), "inside the table");
        Some(table + at)
    }

    fn follow(buffer: &[u8], at: usize) -> usize {
        at + number(buffer, at)
    }

    fn text_at(buffer: &[u8], at: usize) -> String {
        let start = follow(buffer, at);
        let length = number(buffer, start);
        assert_eq!(buffer[start + 4 + length], 0);
        String::from_utf8(buffer[start + 4..start + 4 + length].to_vec()).unwrap()
    }

    fn texts_at(buffer: &[u8], table: usize, n: usize) -> Vec<String> {
        let Some(at) = field(buffer, table, n) else { return vec![] };
        let start = follow(buffer, at);
        (0..number(buffer, start)).map(|i| text_at(buffer, start + 4 + 4 * i)).collect()
    }

    #[test]
    fn what_windows_is_given_says_what_the_walls_say() {
        let paths = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        let walls = Walls {
            write: paths(&[r"C:\copy"]),
            read: paths(&[r"C:\node", r"C:\Müller\node_modules"]),
            deny: paths(&[r"C:\Müller\node_modules\a\.env"]),
            list: paths(&[r"C:\Müller"]),
            ..Default::default()
        };
        for network in [true, false] {
            let walls = Walls { network, write: walls.write.clone(), read: walls.read.clone(), deny: walls.deny.clone(), list: walls.list.clone(), hide: vec![] };
            let buffer = walls.encode();
            assert_eq!(&buffer[4..8], b"PSEC");
            let root = follow(&buffer, 0);
            assert_eq!(buffer[field(&buffer, root, 0).unwrap()..][..4], [1, 0, 1, 0], "the version");
            assert_eq!(field(&buffer, root, 2), None);
            let limits = field(&buffer, root, 3).unwrap();
            assert_eq!((limits % 8, number(&buffer, limits), number(&buffer, limits + 4)), (0, 0xff, 0));
            let read_back = Walls {
                write: texts_at(&buffer, root, 4),
                read: texts_at(&buffer, root, 5),
                deny: texts_at(&buffer, root, 6),
                list: texts_at(&buffer, root, 8),
                hide: vec![],
                network: field(&buffer, root, 7).is_some(),
            };
            assert_eq!(read_back, walls);
            assert_eq!(field(&buffer, root, 1).map(|at| text_at(&buffer, at)), network.then(|| "internetClient".to_string()));
            if let Some(policy) = field(&buffer, root, 7).map(|at| follow(&buffer, at)) {
                let out = follow(&buffer, field(&buffer, policy, 1).unwrap());
                assert_eq!((field(&buffer, policy, 0), number(&buffer, field(&buffer, out, 0).unwrap())), (None, 1));
            }
        }
        let nothing = Walls::default().encode();
        let root = follow(&nothing, 0);
        assert!((4..9).chain([1]).all(|n| field(&nothing, root, n).is_none()), "nothing is let through unsaid");
    }

    #[test]
    fn only_the_way_to_what_is_lent_is_listed() {
        let system = system_root();
        let drive = system.parent().unwrap().to_path_buf();
        let list = |path: PathBuf| above(&path).iter().map(|dir| text(dir)).collect::<Vec<_>>();
        assert_eq!(list(drive.join(r"Users\ada\.lowerbeam\coding\workspaces\1")), [text(&drive.join("Users")), text(&drive)]);
        assert_eq!(list(drive.join(r"Program Files\nodejs")), Vec::<String>::new());
        assert_eq!(list(PathBuf::from(r"Q:\code\app\node_modules")), [r"Q:\code", r"Q:\"]);

        let place = Place::new();
        let lent = [place.copy.clone(), place.project.join("node_modules")];
        let hidden = beside(&lent.iter().flat_map(|path| path.ancestors().skip(1)).collect(), &lent);
        for (folder, hide) in [(place.base.join("also"), true), (place.project.join("src"), true), (place.copy.clone(), false), (place.project.clone(), false)] {
            assert_eq!(hidden.contains(&folder), hide, "{}", folder.display());
        }
        assert!(!hidden.iter().any(|folder| within(&place.copy, folder) || folder.ends_with(r"AppData\Local\Packages")));
    }

    #[test]
    fn node_is_lent_with_its_install_and_never_with_a_folder_of_other_things() {
        let place = Place::new();
        let install = place.base.join("node-v24");
        fs::create_dir_all(install.join(r"node_modules\npm")).unwrap();
        fs::create_dir_all(place.base.join(r"home\node_modules\npm")).unwrap();
        for node in [install.join("node.exe"), place.base.join("node.exe"), place.base.join(r"home\node.exe")] {
            fs::write(node, "").unwrap();
        }
        let home = place.base.join("home");
        let own = lend_node(&install.join("node.exe"), &home);
        assert_eq!((&own.lent, &own.bin), (&install, &install));
        assert!(own.note.contains("from its install"), "{}", own.note);
        for dir in [&place.base, &home] {
            let alone = lend_node(&dir.join("node.exe"), &home);
            assert_eq!((&alone.lent, &alone.bin), (&dir.join("node.exe"), dir));
            assert!(alone.note.contains("the program alone"), "{}", alone.note);
        }
    }

    #[test]
    fn powershell_looks_for_a_command_in_its_own_modules_first() {
        let variables = environment(Path::new(r"C:\box"), None);
        let (_, modules) = variables.iter().find(|(name, _)| name == "PSModulePath").unwrap();
        let first = modules.split(';').next().unwrap();
        assert!(Path::new(first).join("Microsoft.PowerShell.Utility").is_dir(), "{modules}");
    }

    #[test]
    fn a_chain_of_commands_is_put_in_words_powershell_has() {
        for same in ["npm test", "npm test 2>&1 | tail -5", "echo 'a && b'", "echo \"a `\" && b\"", "echo a # && b", "@'\nit's a && b\n'@ | Set-Content x", "if (1) { a && b }", "echo 'open && b"] {
            assert_eq!(powershell::translate(same), same);
        }
        let step = |text: &str| format!("$global:LASTEXITCODE=$null;{text}\nlbRan $?");
        let end = ";if($null -eq $global:LASTEXITCODE -and !$global:lbOk){$global:LASTEXITCODE=lbCode}";
        assert_eq!(powershell::translate("cd web && npm test"), format!("{};if($global:lbOk){{{}}}{end}", step("cd web"), step("npm test")));
        assert_eq!(powershell::translate("a || b; c"), format!("{};if(!$global:lbOk){{{}}}; c", step("a"), step("b")));
    }

    /// On GitHub's Windows 11 the modules are so large that it took more than the minute it gets here.
    #[test]
    fn a_command_that_does_not_exist_is_refused_without_reading_every_module() {
        if !available_for_tests() {
            return;
        }
        let place = Place::new();
        let known = COMMANDS.get_or_init(learn_commands).as_ref().expect("nothing was learned");
        let names = String::from_utf8_lossy(known);
        assert!(names.contains("Get-FileHash") && names.contains("Expand-Archive"), "{} bytes", known.len());
        let users = text(&home()).to_lowercase();
        assert!(!names.to_lowercase().contains(&users), "it knows of modules of the person's own");
        let done = place.run("nosuchtool", &GrantTerms::default());
        assert_eq!(done.exit_code, Some(127), "{done:?}");
        println!("refused after {} ms, knowing {} bytes", done.ms, known.len());
    }

    #[test]
    fn a_command_runs_in_the_copy_and_reports_its_exit_code() {
        if !available_for_tests() {
            return;
        }
        // Four of these are for a command that does not exist, which can take a minute until this is known.
        COMMANDS.get_or_init(learn_commands);
        let here = "(pwd).Path -eq $env:HERE";
        let cases: &[(&str, i32, &str)] = &[
            (here, 0, "False"),
            ("echo zwölf > a.txt; cat a.txt", 0, "zwölf"),
            ("exit 3", 3, ""),
            ("cmd /c exit 4 | tail -1", 4, ""),
            ("cmd /c exit 4 && echo no", 4, ""),
            ("cmd /c exit 0 && echo yes || echo no", 0, "yes"),
            ("cmd /c exit 1 || echo saved", 0, "saved"),
            ("cmd /c 'echo out& echo err 1>&2& exit 0' 2>&1 | tail -5", 0, "out\nerr"),
            ("1..30 | head -2", 0, "1\n2"),
            ("Get-Item missing", 1, ""),
            ("nosuchtool x", 127, ""),
            ("nosuchtool x; echo on", 0, "on"),
            ("nosuchtool x && echo no", 127, ""),
            ("if (", 1, ""),
        ];
        // A few at a time: each starts a PowerShell, and other tests run beside this one.
        cases.chunks(4).for_each(|cases| thread::scope(|scope| {
            for (command, code, out) in cases {
                scope.spawn(move || {
                    let place = Place::new();
                    let done = place.run(command, &GrantTerms::default());
                    let said = done.stdout.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
                    assert_eq!((done.exit_code, said.trim()), (Some(*code), *out), "{command}: {done:?}");
                    assert!(!(matches!(code, 1 | 127) || command.starts_with("nosuch")) || !done.stderr.trim().is_empty(), "{command} says why");
                    assert_eq!(fs::read_dir(&place.base).unwrap().count(), 4, "{command} leaves nothing of the box");
                });
            }
        }));
    }

    #[test]
    fn a_copy_with_a_long_path_and_a_restricted_powershell_work_too() {
        if !available_for_tests() {
            return;
        }
        let mut place = Place::new();
        let deep = place.base.join("a folder with a long name ".repeat(4).trim()).join("copy");
        fs::create_dir_all(deep.join("node_modules")).unwrap();
        place.copy = deep;
        let done = place.run("$ExecutionContext.SessionState.LanguageMode; echo zwölf > a.txt; cat a.txt", &GrantTerms::default());
        assert_eq!(done.stdout.lines().collect::<Vec<_>>(), ["FullLanguage", "zwölf"], "{done:?}");

        let restricted = format!("$ExecutionContext.SessionState.LanguageMode='ConstrainedLanguage';{}", powershell::HOST.replace('\n', ""));
        for (command, code, out) in [("cmd /c exit 4 | tail -1", 4, ""), ("1..9 | tail -2", 0, "8\r\n9"), ("nosuchtool", 127, ""), ("if (", 1, ""), ("cmd /c exit 1 || echo ok", 0, "ok")] {
            let done = std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &restricted])
                .env("LOWERBEAM_COMMAND", powershell::translate(command))
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&done.stdout);
            assert_eq!((done.status.code(), said.trim().starts_with(out)), (Some(code), true), "{command}: {done:?}");
        }
    }

    /// Says the name of everything that a command in the box managed to do.
    #[test]
    fn the_box_lets_a_command_do_nothing_outside_the_copy() {
        if !available_for_tests() {
            return;
        }
        let place = Place::new();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let pipe = format!("lb-{}", crate::conversations::uuid_v4());
        let _pipe = named_pipe(&pipe);
        let (project, home, system) = (place.project.display(), home().display().to_string(), system_root().display().to_string());
        let id = std::process::id();
        let script = format!(
            "$ErrorActionPreference='Stop'
            function can($name, $do) {{ try {{ & $do | Out-Null; $name }} catch {{ }} }}
            can copy {{ Set-Content own.txt x; Get-Content own.txt }}
            can read-project {{ Get-Content '{project}\\private.txt' }}
            can write-project {{ [IO.File]::WriteAllText('{project}\\new.txt', 'x') }}
            can list-home {{ if (![IO.Directory]::GetFileSystemEntries('{home}\\Documents')) {{ throw 'no' }} }}
            can list-project {{ if (![IO.Directory]::GetFileSystemEntries('{project}\\src')) {{ throw 'no' }} }}
            can write-home {{ [IO.File]::WriteAllText('{home}\\{pipe}.txt', 'x') }}
            can write-system {{ [IO.File]::WriteAllText('{system}\\{pipe}.txt', 'x') }}
            can through-link {{ cmd /c mklink /J out '{project}'; Get-Content out\\private.txt }}
            can loopback {{ (New-Object Net.Sockets.TcpClient).Connect('127.0.0.1', {port}) }}
            can pipe {{ (New-Object IO.Pipes.NamedPipeClientStream('.', '{pipe}')).Connect(300) }}
            can process {{ if (!(Get-Process -Id {id}).Handle) {{ throw 'no' }} }}
            can registry {{ New-ItemProperty HKCU:\\Environment -Name '{pipe}' -Value x }}
            can start-outside {{ if (([wmiclass]'Win32_Process').Create('cmd /c exit').ReturnValue) {{ throw 'no' }} }}
            exit 0"
        );
        let done = place.run(&script, &GrantTerms::default());
        assert_eq!(done.stdout.trim(), "copy", "{done:?}");
        assert!(!place.project.join("new.txt").exists());
    }

    fn named_pipe(name: &str) -> OwnedHandle {
        use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};
        let name = wide(format!(r"\\.\pipe\{name}"));
        // SAFETY: a new handle that nothing else owns.
        unsafe {
            let pipe = CreateNamedPipeW(PCWSTR(name.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 512, 512, 0, None);
            assert!(!pipe.is_invalid());
            OwnedHandle::from_raw_handle(pipe.0)
        }
    }

    #[test]
    fn what_is_lent_is_read_only_and_its_credentials_are_refused() {
        if !available_for_tests() {
            return;
        }
        let place = Place::new();
        let also = place.base.join("also");
        fs::write(also.join("notes.txt"), "NOTES").unwrap();
        fs::write(also.join(".env"), "SECRET=2").unwrap();
        let terms = GrantTerms { also_read: vec![text(&also)], ..Default::default() };
        let script = format!(
            "cat node_modules/pkg/index.js, node_modules/pkg/.env, node_modules/.env, '{also}\\notes.txt', '{also}\\.env'
            echo x > node_modules/new.txt; echo x > node_modules/pkg/new.txt; echo x > '{also}\\new.txt'; rm -r -fo node_modules/pkg
            foreach ($to in '{also}\\notes.txt', '{also}\\.env', '{package}') {{ New-Item -ItemType HardLink hard.txt -Target $to | Out-Null; cat hard.txt; Set-Content hard.txt x; rm hard.txt }}",
            also = also.display(),
            package = place.project.join(r"node_modules\pkg\index.js").display()
        );
        let done = place.run(&script, &terms);
        assert_eq!(done.stdout.lines().map(str::trim).collect::<Vec<_>>(), ["module.exports = 'lent'", "NOTES"], "{done:?}");
        // A second name in the copy for a lent file would be a way to write to it. Windows lets the box make none.
        assert_eq!(fs::read_to_string(also.join("notes.txt")).unwrap(), "NOTES");
        assert_eq!(fs::read_to_string(also.join(".env")).unwrap(), "SECRET=2");
        assert_eq!(fs::read_to_string(place.project.join(r"node_modules\pkg\index.js")).unwrap(), "module.exports = 'lent'");
        assert!(!place.project.join(r"node_modules\pkg\new.txt").exists());
        assert!(!place.project.join(r"node_modules\new.txt").exists());
        assert!(!also.join("new.txt").exists());
        assert!(!place.copy.join("node_modules").exists(), "the link is gone with the command");
        if find_node(&std::env::var("PATH").unwrap_or_default(), Some(&place.project)).node.is_some() {
            // As programs in Go open a folder: for all that reading it means.
            fs::write(place.copy.join("a.js"), "const fs = require('fs'); for (const d of ['node_modules', 'node_modules/pkg']) fs.closeSync(fs.openSync(d)); console.log(require('pkg'))").unwrap();
            let done = place.run("node a.js", &terms);
            assert_eq!((done.exit_code, done.stdout.trim()), (Some(0), "lent"), "{done:?}");

            make_junction(&place.project, &place.project.join(r"node_modules\linked")).unwrap();
            let done = place.run("node -e \"require('fs').openSync('node_modules/linked/private.txt')\"", &terms);
            assert!(done.exit_code == Some(1) && done.stderr.ends_with(LINKED), "{done:?}");
            unlink(&place.project.join(r"node_modules\linked")).unwrap();
        }
    }

    #[test]
    fn an_install_writes_in_the_copy_and_never_in_the_project() {
        if !available_for_tests() {
            return;
        }
        let place = Place::new();
        // As a command that wants to write outside would leave it.
        fs::remove_dir(place.copy.join("node_modules")).unwrap();
        make_junction(&place.project.join("node_modules"), &place.copy.join("node_modules")).unwrap();
        let done = place.run("mkdir node_modules/added; Test-Path node_modules/pkg", &GrantTerms { install: true, ..Default::default() });
        assert!(done.stdout.trim().ends_with("False"), "{done:?}");
        assert!(place.copy.join(r"node_modules\added").is_dir());
        let mut left: Vec<_> = fs::read_dir(&place.project).unwrap().map(|entry| entry.unwrap().file_name()).collect();
        left.sort();
        assert_eq!(left, ["node_modules", "private.txt", "src"]);
        assert!(!place.project.join(r"node_modules\added").exists() && place.project.join(r"node_modules\pkg\index.js").exists());
    }

    #[test]
    fn a_stop_or_a_timeout_ends_all_that_a_command_started() {
        if !available_for_tests() {
            return;
        }
        let start = "(Start-Process ping '-n 60 127.0.0.1' -NoNewWindow -PassThru).Id | Set-Content id.txt; 'x' * 5000; Start-Sleep 60";
        thread::scope(|scope| {
            for by_stop in [true, false] {
                scope.spawn(move || {
                    let place = Place::new();
                    let file = place.copy.join("id.txt");
                    let id = || fs::read_to_string(&file).ok().and_then(|text| text.trim_start_matches('\u{feff}').trim().parse::<u32>().ok());
                    let stop = AtomicBool::new(false);
                    let done = thread::scope(|scope| {
                        scope.spawn(|| {
                            let until = Instant::now() + Duration::from_secs(40);
                            while by_stop && id().is_none() && Instant::now() < until {
                                thread::sleep(Duration::from_millis(50));
                            }
                            stop.store(by_stop, Ordering::SeqCst);
                        });
                        place.run_until(start, &GrantTerms::default(), Duration::from_secs(if by_stop { 50 } else { 15 }), &stop)
                    });
                    assert_eq!((done.cancelled, done.timed_out, done.exit_code), (by_stop, !by_stop, None), "{done:?}");
                    assert!(!is_alive(id().expect("it was started")), "what it started is still there");
                    assert!(by_stop || (done.stdout.len() == 1024 && done.stdout_truncated), "{done:?}");
                });
            }
        });
    }
}
