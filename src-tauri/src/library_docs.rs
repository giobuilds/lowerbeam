//! The documentation of the libraries a project has installed, in the versions
//! it has. A model remembers some version of a library; what is on the disk is
//! the one the code will run with, and it is there without the internet.
//!
//! npm's `node_modules`, Cargo's and Go's downloads and a Python environment
//! hold a readme, and the source or its declarations with their comments.
//!
//! The model names a library, never a path. Its word is compared with what is
//! installed, and a folder is only opened by the name found there. Names and
//! versions out of a lock file are the project's own and are checked too, and
//! a link in the project is not followed out of it.

use crate::outline::{lang_of, outline, Lang};
use crate::passages::{pieces, Library};
use serde_json::{json, Value};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const TOOL: &str = "library_docs";

/// How far into a project its parts are looked for, and how many folders that may take.
const PROJECT_DEEP: usize = 3;
const PROJECT_FOLDERS: usize = 2_000;
const MOST_HOMES: usize = 20;
/// What is read of one library, which for some is over 100 MB.
const MOST_BYTES: u64 = 12 * 1024 * 1024;
const MOST_PASSAGES: usize = 12_000;
const MOST_ENTRIES: usize = 30_000;
const FILE_BYTES: u64 = 4 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(5);
const ANSWERS: usize = 5;
/// Libraries kept ready, as a model asks about one more than once.
const KEPT: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Npm,
    Cargo,
    Python,
    Go,
}

/// A folder in the project whose libraries are known.
#[derive(Debug)]
struct Home {
    kind: Kind,
    dir: PathBuf,
}

#[derive(Debug)]
struct Package {
    name: String,
    version: String,
    place: Place,
}

#[derive(Debug)]
enum Place {
    /// `types` is npm's other package, with the declarations for this one.
    Folder { dir: PathBuf, types: Option<PathBuf> },
    /// Python puts the files of all packages together, and lists whose they are.
    Files { info: PathBuf, files: Vec<(String, PathBuf)> },
    /// Why it cannot be read.
    Nowhere(String),
}

struct Read {
    key: PathBuf,
    library: Library,
}

pub struct LibraryDocs {
    project: PathBuf,
    homes: Vec<Home>,
    cargo: PathBuf,
    go: PathBuf,
    kept: Vec<Read>,
}

pub fn definition() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": TOOL,
            "description": "Look up a library the project has installed, in the version it has: its readme, types and doc comments. Use it when unsure of a library's API.",
            "parameters": {
                "type": "object",
                "properties": {
                    "library": { "type": "string", "description": "Its name, such as react or serde_json" },
                    "query": { "type": "string", "description": "Names or words to look for" }
                },
                "required": ["library", "query"]
            }
        }
    })
}

impl LibraryDocs {
    /// None when the project has nothing installed that it could look in.
    pub fn of(project: &Path) -> Option<Self> {
        let home = crate::paths::home_dir().unwrap_or_default();
        let set = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|dir| dir.is_absolute());
        let cargo = set("CARGO_HOME").unwrap_or_else(|| home.join(".cargo")).join("registry").join("src");
        let go_path = std::env::var_os("GOPATH").and_then(|all| std::env::split_paths(&all).next()).filter(|dir| dir.is_absolute());
        let go = set("GOMODCACHE").unwrap_or_else(|| go_path.unwrap_or_else(|| home.join("go")).join("pkg").join("mod"));
        Self::with(project, cargo, go)
    }

    fn with(project: &Path, cargo: PathBuf, go: PathBuf) -> Option<Self> {
        let project = fs::canonicalize(project).ok()?;
        let homes = homes(&project);
        (!homes.is_empty()).then(|| Self { project, homes, cargo, go, kept: Vec::new() })
    }

    /// The `library_docs` tool: `(ok, content)`. `room` is how many bytes the answer may have.
    pub fn ask(&mut self, args: &Value, room: usize, abort: &AtomicBool) -> (bool, String) {
        let asked = args["library"].as_str().unwrap_or("").trim();
        if asked.is_empty() {
            return (false, "Give the name of a library in library.".into());
        }
        let mut found: Vec<(Package, String)> = Vec::new();
        for home in &self.homes {
            let Some((package, rest)) = self.package(home, asked) else { continue };
            let again = found.iter().any(|(other, _)| other.name == package.name && other.version == package.version);
            if !again && found.len() < 2 {
                found.push((package, rest));
            }
        }
        // One that is there says more than one that is not.
        let there = |(package, _): &(Package, String)| !matches!(package.place, Place::Nowhere(_));
        if found.iter().any(there) {
            found.retain(there);
        }
        if found.is_empty() {
            return (false, self.not_there(asked));
        }
        let room = room / found.len();
        let answers: Vec<(bool, String)> = found
            .iter()
            .map(|(package, rest)| {
                let query = format!("{rest} {}", args["query"].as_str().unwrap_or(""));
                self.look(package, query.trim(), room, abort)
            })
            .collect();
        (answers.iter().any(|(ok, _)| *ok), answers.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join("\n\n"))
    }

    fn package(&self, home: &Home, asked: &str) -> Option<(Package, String)> {
        match home.kind {
            Kind::Npm => npm(&home.dir, &self.project, asked),
            Kind::Cargo => cargo(&home.dir, &self.project, &self.cargo, asked),
            Kind::Python => python(&home.dir, &self.project, asked),
            Kind::Go => go(&home.dir, &self.project, &self.go, asked),
        }
    }

    fn not_there(&self, asked: &str) -> String {
        let mut uses: Vec<String> = self.homes.iter().flat_map(|home| uses(home, &self.project)).collect();
        uses.sort();
        uses.dedup();
        if let Some((name, _)) = pick(uses.iter().map(String::as_str), asked) {
            return format!("{name} is one of this project's dependencies, but it is not installed, so its documentation is not here.");
        }
        let more = uses.len().saturating_sub(60);
        uses.truncate(60);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        format!("No library called {asked} is installed for this project. It uses: {}{more}.", uses.join(", "))
    }

    fn look(&mut self, package: &Package, query: &str, room: usize, abort: &AtomicBool) -> (bool, String) {
        let title = format!("{} {}", package.name, package.version).trim().to_string();
        let key = match &package.place {
            Place::Nowhere(why) => return (false, format!("{title} {why}")),
            Place::Folder { dir, .. } => dir.clone(),
            Place::Files { info, .. } => info.clone(),
        };
        let mut part = false;
        let read = match self.kept.iter().position(|read| read.key == key) {
            Some(at) => self.kept.remove(at),
            None => {
                let (library, all) = read(package, &self.project, query, abort);
                part = !all;
                Read { key, library }
            }
        };
        let note = if part { "\n\nThis library is too large to read all of it. Name what you look for more exactly to have other parts of it read." } else { "" };
        let (ok, mut text) = answer(&title, &read.library, query, room.saturating_sub(note.len()));
        text.push_str(note);
        if !part {
            self.kept.insert(0, read);
            self.kept.truncate(KEPT);
        }
        (ok, text)
    }
}

fn answer(title: &str, library: &Library, query: &str, room: usize) -> (bool, String) {
    if library.passages() == 0 {
        return (false, format!("{title} is installed, but it comes without documentation."));
    }
    let mut found = library.search(query, ANSWERS, |_| true);
    let missed = found.is_empty();
    if missed {
        // The readme is the first text.
        found = library.start(1);
    }
    let mut out = match (missed, query.is_empty()) {
        (false, _) => format!("From the documentation of {title}:"),
        (true, true) => format!("The documentation of {title} starts with:"),
        (true, false) => format!("The documentation of {title} has nothing about \"{query}\". It starts with:"),
    };
    for (at, one) in found.iter().enumerate() {
        let heading = if one.piece.heading.is_empty() { String::new() } else { format!(", {}", one.piece.heading) };
        let next = format!("\n\n[{}:{}{heading}]\n{}", one.name, one.piece.line, one.piece.text);
        if at > 0 && out.len() + next.len() > room {
            break;
        }
        out.push_str(&next);
    }
    (true, out)
}

// ---------------------------------------------------------------- what is installed

fn homes(project: &Path) -> Vec<Home> {
    let mut out = Vec::new();
    let mut folders = std::collections::VecDeque::from([(project.to_path_buf(), 0)]);
    let mut seen = 0;
    while let Some((dir, deep)) = folders.pop_front() {
        seen += 1;
        if seen > PROJECT_FOLDERS || out.len() >= MOST_HOMES {
            break;
        }
        let mut add = |kind| out.push(Home { kind, dir: dir.clone() });
        if dir.join("node_modules").is_dir() {
            add(Kind::Npm);
        }
        if dir.join("Cargo.lock").is_file() {
            add(Kind::Cargo);
        }
        if dir.join("go.mod").is_file() {
            add(Kind::Go);
        }
        if dir.join("pyvenv.cfg").is_file() {
            add(Kind::Python);
            continue;
        }
        for (name, path) in inside(&dir) {
            let environment = matches!(name.as_str(), ".venv" | ".env") && path.join("pyvenv.cfg").is_file();
            let skipped = name.starts_with('.') || crate::workspace::skipped(&name) || matches!(name.as_str(), "target" | "build" | "vendor" | "__pycache__");
            if deep < PROJECT_DEEP && (environment || !skipped) && is_folder(&path) {
                folders.push_back((path, deep + 1));
            }
        }
    }
    out
}

/// A real folder, not a link to one.
fn is_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// What is in a folder, by name and in order.
fn inside(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path()))).collect();
    out.sort();
    out
}

/// Where a path in the project really is. None when that is outside of it.
fn within(project: &Path, path: &Path) -> Option<PathBuf> {
    fs::canonicalize(path).ok().filter(|real| real.starts_with(project))
}

/// The text of a file in the project, or nothing.
fn text_of(project: &Path, path: &Path) -> String {
    let small = |path: &PathBuf| fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= FILE_BYTES);
    let bytes = within(project, path).filter(small).and_then(|path| fs::read(path).ok()).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn json_of(project: &Path, path: &Path) -> Value {
    serde_json::from_str(&text_of(project, path)).unwrap_or_default()
}

/// A name as they are compared: `serde_json` is `serde-json`, and `Flask` is
/// `flask`. Every letter keeps its place.
fn same(name: &str) -> String {
    name.to_ascii_lowercase().replace(['_', '.'], "-")
}

/// The name that was asked for among `names`, and what was asked beyond it, as
/// in `react-dom/client` or `serde_json::Value`.
fn pick<'a>(names: impl Iterator<Item = &'a str> + Clone, asked: &str) -> Option<(&'a str, String)> {
    let asked = asked.trim();
    let wanted = same(asked);
    if let Some(name) = names.clone().find(|name| same(name) == wanted) {
        return Some((name, String::new()));
    }
    let starts = names.filter(|name| !name.is_empty() && wanted.starts_with(&same(name)) && asked[name.len()..].starts_with(['/', ':', '.', '@', ' ']));
    let name = starts.max_by_key(|name| name.len())?;
    let rest = asked[name.len()..].trim_start_matches(['/', ':', '.', ' ']);
    // `react@19` asks for a version, and there is only the one.
    Some((name, if rest.starts_with('@') { String::new() } else { rest.replace(['/', ':', '.'], " ") }))
}

const OWN: &str = "is part of this project: use search and read.";

/// One part of a path: no separator, no `..`, nothing that means something else.
fn plain_part(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.') && !part.ends_with('.') && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '~' | '!'))
}

fn npm(dir: &Path, project: &Path, asked: &str) -> Option<(Package, String)> {
    let modules = dir.join("node_modules");
    let mut names = Vec::new();
    for (name, path) in inside(&modules) {
        if name.starts_with('@') {
            names.extend(inside(&path).into_iter().map(|(inner, _)| format!("{name}/{inner}")));
        } else if !name.starts_with('.') {
            names.push(name);
        }
    }
    let (name, rest) = pick(names.iter().map(String::as_str), asked)?;
    // pnpm and workspaces link to it. Where it leads must still be in the project.
    let installed = |dir: &PathBuf| dir.components().any(|part| part.as_os_str() == "node_modules");
    let Some(dir) = within(project, &modules.join(name)) else {
        let place = Place::Nowhere("is a link to a folder outside the project, so it is not read.".into());
        return Some((Package { name: name.to_string(), version: String::new(), place }, rest));
    };
    let version = json_of(project, &dir.join("package.json"))["version"].as_str().unwrap_or("").to_string();
    let place = if installed(&dir) {
        let types = modules.join("@types").join(name.trim_start_matches('@').replace('/', "__"));
        Place::Folder { dir, types: within(project, &types).filter(installed) }
    } else {
        Place::Nowhere(OWN.into())
    };
    Some((Package { name: name.to_string(), version, place }, rest))
}

/// The packages of a `Cargo.lock`: name, version, where it is from, and what it needs.
fn locked(text: &str) -> Vec<(String, String, String, Vec<String>)> {
    let mut out: Vec<(String, String, String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        if line == "[[package]]" {
            out.push(Default::default());
            continue;
        }
        let Some(last) = out.last_mut() else { continue };
        if let Some((key, value)) = line.split_once(" = ") {
            let value = value.trim_matches('"').to_string();
            match key {
                "name" => last.0 = value,
                "version" => last.1 = value,
                "source" => last.2 = value,
                _ => {}
            }
        } else if let Some(need) = line.trim().strip_prefix('"') {
            last.3.push(need.trim_end_matches(['"', ',']).to_string());
        }
    }
    out
}

fn cargo(dir: &Path, project: &Path, registries: &Path, asked: &str) -> Option<(Package, String)> {
    let all = locked(&text_of(project, &dir.join("Cargo.lock")));
    let (name, rest) = pick(all.iter().map(|one| one.0.as_str()), asked)?;
    // There can be several versions. The project's own code sees the one it names itself.
    let used = all.iter().filter(|one| one.2.is_empty()).flat_map(|one| &one.3).find_map(|need| {
        let (needed, version) = need.split_once(' ')?;
        (needed == name).then(|| version.split(' ').next().unwrap_or(version))
    });
    let one = all.iter().filter(|one| one.0 == name).filter(|one| used.is_none_or(|used| one.1 == used)).next_back()?;
    let folder = format!("{}-{}", one.0, one.1);
    let place = if one.2.is_empty() {
        Place::Nowhere(OWN.into())
    } else if !one.2.starts_with("registry+") && !one.2.starts_with("sparse+") {
        Place::Nowhere("comes from a git repository, and only libraries from a registry can be looked up.".into())
    } else {
        let there = Some(folder).filter(|name| plain_part(name)).and_then(|name| inside(registries).into_iter().map(|(_, registry)| registry.join(&name)).find(|dir| is_folder(dir)));
        there.map_or_else(|| Place::Nowhere("is not downloaded, so its documentation is not here. `cargo fetch` downloads it.".into()), |dir| Place::Folder { dir, types: None })
    };
    Some((Package { name: one.0.clone(), version: one.1.clone(), place }, rest))
}

/// The folders with a Python environment's packages, on any system.
fn site_packages(dir: &Path, project: &Path) -> Vec<PathBuf> {
    let lib = dir.join("lib");
    let versions = inside(&lib).into_iter().filter(|(name, _)| name.starts_with("python")).map(|(_, path)| path.join("site-packages"));
    std::iter::once(lib.join("site-packages")).chain(versions).filter_map(|dir| within(project, &dir)).collect()
}

/// The files that a package put into an environment.
fn recorded(project: &Path, info: &Path) -> Vec<String> {
    let first = |line: &str| line.strip_prefix('"').map_or_else(|| line.split(',').next(), |rest| rest.split('"').next()).map(str::to_string);
    text_of(project, &info.join("RECORD")).lines().filter_map(first).collect()
}

fn python(dir: &Path, project: &Path, asked: &str) -> Option<(Package, String)> {
    let mut installed: Vec<(String, String, PathBuf, PathBuf)> = Vec::new();
    for site in site_packages(dir, project) {
        for (name, path) in inside(&site) {
            if let Some((name, version)) = name.strip_suffix(".dist-info").and_then(|name| name.rsplit_once('-')) {
                installed.push((name.to_string(), version.to_string(), path, site.clone()));
            }
        }
    }
    // Asked for by its own name, or by what it is imported as: `yaml` is in PyYAML.
    let own = pick(installed.iter().map(|one| one.0.as_str()), asked).map(|(name, rest)| (name.to_string(), rest));
    let (name, rest) = own.or_else(|| {
        let top = asked.trim().split(['.', '/', ' ']).next().unwrap_or("");
        let holds = |file: &String| file.strip_prefix(top).is_some_and(|rest| rest.starts_with('/') || rest == ".py");
        let one = installed.iter().filter(|_| !top.is_empty()).find(|one| recorded(project, &one.2).iter().any(holds))?;
        Some((one.0.clone(), asked.trim()[top.len()..].replace(['.', '/'], " ").trim().to_string()))
    })?;
    let (_, version, info, site) = installed.into_iter().find(|one| one.0 == name)?;
    let files = recorded(project, &info)
        .into_iter()
        .filter(|file| lang_of(file) == Some(Lang::Python) && Path::new(file).components().all(|part| matches!(part, Component::Normal(_))) && !aside(file))
        .filter_map(|file| Some((within(project, &site.join(&file))?, file)))
        .map(|(path, file)| (file, path))
        .collect();
    Some((Package { name, version, place: Place::Files { info, files } }, rest))
}

/// What a `go.mod` asks for: the module, its version, and whether another module asked.
fn required(text: &str) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let mut block = "";
    for line in text.lines() {
        let (line, note) = line.split_once("//").unwrap_or((line, ""));
        let words: Vec<&str> = line.split_whitespace().map(|word| word.trim_matches('"')).collect();
        let (what, words) = match words.as_slice() {
            [")"] => {
                block = "";
                continue;
            }
            [what, "("] => {
                block = if *what == "require" { "require" } else if *what == "replace" { "replace" } else { "other" };
                continue;
            }
            [what, rest @ ..] if block.is_empty() => (*what, rest.to_vec()),
            all => (block, all.to_vec()),
        };
        match (what, words.as_slice()) {
            ("require", [module, version, ..]) => out.push((module.to_string(), version.to_string(), note.trim() == "indirect")),
            ("replace", words) => {
                let Some(at) = words.iter().position(|word| *word == "=>") else { continue };
                let (Some(old), Some(new)) = (words.first(), words.get(at + 1)) else { continue };
                // The code still imports it by the old name. A folder has no version.
                out.iter_mut().filter(|one| one.0 == *old).for_each(|one| one.1 = words.get(at + 2).map_or_else(String::new, |version| format!("{new}@{version}")));
            }
            _ => {}
        }
    }
    out
}

fn go(dir: &Path, project: &Path, cache: &Path, asked: &str) -> Option<(Package, String)> {
    let all = required(&text_of(project, &dir.join("go.mod")));
    // People say `gin` for `github.com/gin-gonic/gin`, and `/v5` is not a name.
    let short = |module: &str| {
        let mut parts = module.rsplit('/');
        let last = parts.next().unwrap_or("");
        let version = last.strip_prefix('v').is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
        if version { parts.next().unwrap_or(last).to_string() } else { last.to_string() }
    };
    let (module, rest) = pick(all.iter().map(|one| one.0.as_str()), asked).map(|(name, rest)| (name.to_string(), rest)).or_else(|| {
        let shorts: Vec<String> = all.iter().map(|one| short(&one.0)).collect();
        let (name, rest) = pick(shorts.iter().map(String::as_str), asked)?;
        let at = shorts.iter().position(|one| one == name)?;
        Some((all[at].0.clone(), rest))
    })?;
    let version = &all.iter().find(|one| one.0 == module)?.1;
    let (source, version) = version.split_once('@').unwrap_or((&module, version));
    let plain = |path: &str| path.split('/').all(plain_part);
    // Capitals are written as `!c`, for systems that do not tell them apart.
    let escaped: String = source.chars().flat_map(|c| if c.is_ascii_uppercase() { vec!['!', c.to_ascii_lowercase()] } else { vec![c] }).collect();
    let place = if version.is_empty() {
        Place::Nowhere("is replaced by a folder: use search and read if it is in the project.".into())
    } else {
        let vendored = Some(dir.join("vendor").join(&module)).filter(|_| plain(&module)).and_then(|dir| within(project, &dir));
        let downloaded = Some(cache.join(format!("{escaped}@{version}"))).filter(|_| plain(&escaped) && plain_part(version));
        let there = [vendored, downloaded].into_iter().flatten().find(|dir| is_folder(dir));
        there.map_or_else(|| Place::Nowhere("is not downloaded, so its documentation is not here. `go mod download` downloads it.".into()), |dir| Place::Folder { dir, types: None })
    };
    Some((Package { name: module.clone(), version: version.to_string(), place }, rest))
}

/// The libraries that the project itself asks for.
fn uses(home: &Home, project: &Path) -> Vec<String> {
    match home.kind {
        Kind::Npm => {
            let about = json_of(project, &home.dir.join("package.json"));
            ["dependencies", "devDependencies"].iter().filter_map(|key| about[key].as_object()).flat_map(|all| all.keys().cloned()).collect()
        }
        Kind::Cargo => {
            let all = locked(&text_of(project, &home.dir.join("Cargo.lock")));
            let own: HashSet<&str> = all.iter().filter(|one| one.2.is_empty()).map(|one| one.0.as_str()).collect();
            let needs = all.iter().filter(|one| one.2.is_empty()).flat_map(|one| &one.3);
            needs.map(|need| need.split(' ').next().unwrap_or("")).filter(|name| !own.contains(name)).map(str::to_string).collect()
        }
        Kind::Python => site_packages(&home.dir, project).iter().flat_map(|site| inside(site)).filter_map(|(name, _)| Some(name.strip_suffix(".dist-info")?.rsplit_once('-')?.0.to_string())).collect(),
        Kind::Go => required(&text_of(project, &home.dir.join("go.mod"))).into_iter().filter(|one| !one.2).map(|one| one.0).collect(),
    }
}

// ---------------------------------------------------------------- reading one

struct Seen {
    name: String,
    path: PathBuf,
    size: u64,
    /// None for a text such as the readme.
    lang: Option<Lang>,
}

/// What is about the library's own making, not its use.
fn aside(path: &str) -> bool {
    path.split('/').any(|part| matches!(part.to_ascii_lowercase().as_str(), "node_modules" | "test" | "tests" | "__tests__" | "testing" | "testdata" | "fixtures" | "bench" | "benches" | "benchmark" | "benchmarks"))
}

fn is_text(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let (stem, end) = lower.rsplit_once('.').unwrap_or((&lower, ""));
    let about_making = ["change", "history", "license", "licence", "copying", "notice", "contributing", "code_of_conduct", "code-of-conduct", "security", "authors", "releas", "thirdparty", "governance", "maintainers"];
    (matches!(end, "md" | "markdown" | "mdx" | "rst") || stem == "readme" && matches!(end, "" | "txt")) && !about_making.iter().any(|word| stem.starts_with(word))
}

/// The files of a package that say something, and whether that is all of them.
fn files_in(folder: &Path, abort: &AtomicBool) -> (Vec<Seen>, bool) {
    let mut out = Vec::new();
    let mut folders = vec![(folder.to_path_buf(), String::new())];
    let mut entries = 0;
    while let Some((dir, before)) = folders.pop() {
        for (name, path) in inside(&dir) {
            entries += 1;
            if entries > MOST_ENTRIES || abort.load(Ordering::SeqCst) {
                return (out, false);
            }
            let rel = format!("{before}{name}");
            if name.starts_with('.') || aside(&name) {
                continue;
            }
            // Links are not followed: they may lead anywhere.
            let Ok(meta) = fs::symlink_metadata(&path) else { continue };
            if meta.is_dir() {
                folders.push((path, format!("{rel}/")));
                continue;
            }
            let lang = lang_of(&name);
            if meta.is_file() && (lang.is_some() || is_text(&name)) && meta.len() <= FILE_BYTES && !crate::platform::folders::only_online(&meta) && crate::grant::secret_reason(&path, &rel).is_none() {
                out.push(Seen { name: rel, path, size: meta.len(), lang });
            }
        }
    }
    (out, true)
}

/// Read a package, best files first, and say whether that was all of it.
fn read(package: &Package, project: &Path, query: &str, abort: &AtomicBool) -> (Library, bool) {
    let started = Instant::now();
    let mut library = Library::default();
    let (mut files, mut all) = match &package.place {
        Place::Folder { dir, types } => {
            let (mut files, all) = files_in(dir, abort);
            let has = |files: &[Seen], lang| files.iter().any(|file| file.lang == Some(lang));
            if let Some(types) = types.as_ref().filter(|_| !has(&files, Lang::Types)) {
                let beside = files_in(types, abort).0.into_iter().filter(|file| file.lang == Some(Lang::Types));
                files.extend(beside.map(|file| Seen { name: format!("@types/{}", file.name), ..file }));
            }
            if has(&files, Lang::Types) {
                files.retain(|file| file.lang != Some(Lang::Script));
            }
            (files, all)
        }
        Place::Files { info, files } => {
            let about = text_of(project, &info.join("METADATA"));
            // The headers end at the first empty line, and then comes the readme.
            let readme = about.replace("\r\n", "\n");
            library.put("README", pieces(readme.split_once("\n\n").map_or("", |(_, readme)| readme), true));
            let seen = |(name, path): &(String, PathBuf)| {
                let meta = fs::symlink_metadata(path).ok().filter(|meta| meta.is_file() && meta.len() <= FILE_BYTES)?;
                Some(Seen { name: name.clone(), path: path.clone(), size: meta.len(), lang: Some(Lang::Python) })
            };
            (files.iter().filter_map(seen).collect(), true)
        }
        Place::Nowhere(_) => (Vec::new(), true),
    };
    let words: Vec<String> = query.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 2).map(str::to_string).collect();
    files.sort_by_cached_key(|file| {
        let lower = file.name.to_lowercase();
        let deep = lower.matches('/').count();
        let fits = words.iter().filter(|word| lower.contains(word.as_str())).count();
        // The readme, what the question names, other texts, and then from the top down.
        (!(file.lang.is_none() && deep == 0 && lower.starts_with("readme")), std::cmp::Reverse(fits), file.lang.is_some(), deep, lower)
    });
    let mut bytes = 0;
    // The same declarations are often there twice, for two kinds of module.
    let mut seen: HashSet<u64> = HashSet::new();
    for file in files {
        if abort.load(Ordering::SeqCst) || started.elapsed() > PATIENCE || library.passages() > MOST_PASSAGES {
            all = false;
            break;
        }
        if bytes + file.size > MOST_BYTES {
            all = false;
            continue;
        }
        bytes += file.size;
        let Ok(content) = fs::read(&file.path) else { continue };
        let content = String::from_utf8_lossy(&content);
        let mut found = match file.lang {
            Some(lang) => outline(lang, &content),
            // Where a readme's links and badges lead says nothing.
            None => pieces(&content.lines().filter(|line| !(line.starts_with('[') && line.contains("]: "))).collect::<Vec<_>>().join("\n"), true),
        };
        found.retain(|piece| {
            let mut hasher = DefaultHasher::new();
            (&piece.heading, &piece.text).hash(&mut hasher);
            seen.insert(hasher.finish())
        });
        if !found.is_empty() {
            library.put(&file.name, found);
        }
    }
    (library, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Project(PathBuf);

    impl Project {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let base = std::env::temp_dir().join(format!("lowerbeam-library-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            fs::create_dir_all(base.join("project")).unwrap();
            let project = Self(fs::canonicalize(&base).unwrap());
            for (file, text) in files {
                project.write(file, text);
            }
            project
        }
        fn write(&self, file: &str, text: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fn open(&self) -> LibraryDocs {
            LibraryDocs::with(&self.0.join("project"), self.0.join("cargo"), self.0.join("go")).unwrap()
        }
        fn ask(&self, library: &str, query: &str) -> (bool, String) {
            self.open().ask(&json!({ "library": library, "query": query }), 8000, &AtomicBool::new(false))
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_package_of_npm_answers_from_its_readme_and_its_types() {
        let p = Project::new("npm", &[
            ("project/web/package.json", r#"{"dependencies":{"store":"^5","gone":"1"},"devDependencies":{"@scope/tool":"2"}}"#),
            ("project/web/node_modules/store/package.json", r#"{"name":"store","version":"5.0.8"}"#),
            ("project/web/node_modules/store/README.md", "# Store\n\nA small store.\n\n## Persisting\n\nWrap it in persist to keep it in localStorage.\n"),
            ("project/web/node_modules/store/CHANGELOG.md", "# 4\n\npersist was slow\n"),
            ("project/web/node_modules/store/index.d.ts", "/** Makes a store. */\nexport declare function createStore<T>(init: () => T): Store<T>;\n"),
            ("project/web/node_modules/store/esm/index.d.mts", "/** Makes a store. */\nexport declare function createStore<T>(init: () => T): Store<T>;\n"),
            ("project/web/node_modules/store/index.js", "/** createStore in code */\nfunction createStore() {}\n"),
            ("project/web/node_modules/store/node_modules/inner/README.md", "createStore inner\n"),
            ("project/web/node_modules/@scope/tool/package.json", r#"{"version":"2.1.0"}"#),
            ("project/web/node_modules/@scope/tool/index.js", "/** Hammers it. */\nexports.hammer = function (nail) {\n"),
            ("project/web/node_modules/@types/scope__tool/index.d.ts", "export function hammer(nail: Nail): void;\n"),
        ]);
        let (ok, text) = p.ask("store", "persist");
        assert!(ok && text.starts_with("From the documentation of store 5.0.8:\n\n[README.md:7, Store › Persisting]\nWrap it in persist"), "{text}");
        assert!(!text.contains("was slow"), "{text}");
        let (_, text) = p.ask("Store", "createStore");
        assert_eq!(text.matches("function createStore").count(), 1, "{text}");
        assert!(text.contains("index.d.ts") && text.contains("createStore<T>(init: () => T)"), "{text}");
        // What it is asked with beyond the name is part of the question.
        assert!(p.ask("store/persist", "").1.contains("[README.md:7"));
        assert!(p.ask("store@4", "persist").1.contains("store 5.0.8"));
        let (_, text) = p.ask("@scope/tool", "hammer");
        assert!(text.contains("[@types/index.d.ts:1") && text.contains("nail: Nail") && !text.contains("Hammers it"), "{text}");
        // Nothing found, or nothing asked: how it starts.
        let (ok, text) = p.ask("store", "quaternion");
        assert!(ok && text.contains("has nothing about \"quaternion\"") && text.contains("A small store."), "{text}");
        assert!(p.ask("store", "").1.starts_with("The documentation of store 5.0.8 starts with:"));

        let (ok, text) = p.ask("gone", "x");
        assert!(!ok && text.starts_with("gone is one of this project's dependencies, but it is not installed"), "{text}");
        let (ok, text) = p.ask("left-pad", "x");
        assert!(!ok && text.ends_with("It uses: @scope/tool, gone, store."), "{text}");
        assert!(!p.ask("", "x").0);
    }

    #[test]
    fn a_crate_answers_in_the_version_that_the_project_uses() {
        let lock = r#"version = 4

[[package]]
name = "app"
version = "0.1.0"
dependencies = [
 "forked",
 "http_kit 0.12.1",
 "missing",
]

[[package]]
name = "http_kit"
version = "0.12.1"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "http_kit"
version = "0.13.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "forked"
version = "1.0.0"
source = "git+https://example.org/forked"

[[package]]
name = "missing"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "../secret"
version = "1"
source = "registry+https://github.com/rust-lang/crates.io-index"
"#;
        let p = Project::new("cargo", &[
            ("project/Cargo.lock", lock),
            ("cargo/index/http_kit-0.12.1/src/client.rs", "/// Send it the old way.\npub fn send(url: &str) {}\n"),
            ("cargo/index/http_kit-0.12.1/tests/a.rs", "/// send in a test\npub fn send_test() {}\n"),
            ("cargo/index/http_kit-0.13.0/src/client.rs", "/// Send it the new way.\npub fn send(url: Url) {}\n"),
            ("cargo/secret-1/README.md", "private"),
        ]);
        let (ok, text) = p.ask("http-kit::client", "send");
        assert!(ok && text.contains("http_kit 0.12.1") && text.contains("the old way") && !text.contains("in a test"), "{text}");
        assert!(p.ask("forked", "x").1.contains("comes from a git repository"));
        assert!(p.ask("missing", "x").1.contains("is not downloaded"));
        assert!(p.ask("app", "x").1.contains("is part of this project"));
        let (ok, text) = p.ask("../secret", "private");
        assert!(!ok && text.contains("is not downloaded"), "{text}");
        assert!(p.ask("other", "x").1.ends_with("It uses: forked, http_kit, missing."));
    }

    #[test]
    fn a_python_package_is_known_by_what_it_is_imported_as() {
        for lib in ["lib/site-packages", "lib/python3.14/site-packages"] {
            let at = |file: &str| format!("project/.venv/{lib}/{file}");
            let p = Project::new("python", &[
                ("project/.venv/pyvenv.cfg", ""),
                (&at("PyYAML-6.0.2.dist-info/METADATA"), "Name: PyYAML\nVersion: 6.0.2\n\nPyYAML reads YAML.\n"),
                (&at("PyYAML-6.0.2.dist-info/RECORD"), "yaml/__init__.py,sha256=x,10\n\"yaml/loader.py\",,\n../../../../../secret.py,,\nyaml/tests/a.py,,\n"),
                (&at("yaml/__init__.py"), "def safe_load(stream):\n    \"\"\"Parse a document, and nothing that runs.\"\"\"\n    return 1\n"),
                (&at("yaml/loader.py"), "class Loader:\n    pass\n"),
                (&at("yaml/tests/a.py"), "def safe_load_test(): ...\n"),
                (&at("other-1.0.dist-info/RECORD"), "other.py,,\n"),
                ("secret.py", "def safe_load_secret(): ...\n"),
                ("project/secret.py", "def safe_load_secret(): ...\n"),
            ]);
            for name in ["yaml", "pyyaml", "yaml.loader"] {
                let (ok, text) = p.ask(name, "safe_load");
                assert!(ok && text.contains("PyYAML 6.0.2") && text.contains("[yaml/__init__.py:1, safe_load]\ndef safe_load(stream)"), "{name}: {text}");
                assert!(!text.contains("secret") && !text.contains("_test"), "{text}");
            }
            assert!(p.ask("nope", "x").1.ends_with("It uses: PyYAML, other."));
        }
    }

    #[test]
    fn a_go_module_is_known_by_its_last_name() {
        let p = Project::new("go", &[
            ("project/go.mod", "module example.org/app\n\ngo 1.24\n\nrequire github.com/BurntSushi/toml v1.4.0\n\nrequire (\n\tgithub.com/jackc/pgx/v5 v5.7.1\n\tgolang.org/x/net v0.30.0 // indirect\n\tgithub.com/x/moved v1.0.0\n\tgithub.com/x/local v1.0.0\n)\n\nreplace github.com/x/moved => github.com/y/fork v1.0.1\nreplace github.com/x/local => ../local\n"),
            ("go/github.com/!burnt!sushi/toml@v1.4.0/decode.go", "package toml\n\n// Decode reads TOML.\nfunc Decode(data string, v any) error {\n"),
            ("go/github.com/jackc/pgx/v5@v5.7.1/conn.go", "package pgx\n\n// Connect opens one.\nfunc Connect(url string) (*Conn, error) {\n"),
            ("go/github.com/y/fork@v1.0.1/a.go", "package moved\n\n// Forked is new.\nfunc Forked() {\n"),
        ]);
        let (ok, text) = p.ask("toml", "Decode");
        assert!(ok && text.contains("github.com/BurntSushi/toml v1.4.0") && text.contains("Decode reads TOML."), "{text}");
        assert!(p.ask("github.com/jackc/pgx/v5", "connect").1.contains("Connect opens one."));
        assert!(p.ask("pgx", "connect").1.contains("Connect opens one."));
        assert!(p.ask("moved", "forked").1.contains("Forked is new."));
        assert!(p.ask("local", "x").1.contains("is replaced by a folder"));
        assert!(p.ask("golang.org/x/net", "x").1.contains("is not downloaded"));
        assert!(p.ask("nope", "x").1.ends_with("It uses: github.com/BurntSushi/toml, github.com/jackc/pgx/v5, github.com/x/local, github.com/x/moved."));
    }

    #[test]
    fn a_link_out_of_the_project_is_not_read() {
        use crate::perms::symlink;
        let p = Project::new("links", &[
            ("project/node_modules/.pnpm/good@1.0.0/node_modules/good/README.md", "good words"),
            ("project/node_modules/plain/README.md", "plain words"),
            ("project/packages/own/README.md", "own words"),
            ("project/.venv/pyvenv.cfg", ""),
            ("project/.venv/lib/site-packages/bad-1.dist-info/RECORD", "bad/a.py,,\n"),
            ("outside/a.py", "def words(): ...\n"),
            ("outside/notes.md", "secret words"),
            ("outside/README.md", "secret words"),
        ]);
        let project = p.0.join("project");
        symlink(project.join("node_modules/.pnpm/good@1.0.0/node_modules/good"), project.join("node_modules/good")).unwrap();
        symlink(project.join("packages/own"), project.join("node_modules/own")).unwrap();
        symlink(p.0.join("outside"), project.join("node_modules/evil")).unwrap();
        symlink(p.0.join("outside"), project.join("node_modules/plain/docs")).unwrap();
        symlink(p.0.join("outside/notes.md"), project.join("node_modules/plain/notes.md")).unwrap();
        symlink(p.0.join("outside"), project.join(".venv/lib/site-packages/bad")).unwrap();
        symlink(p.0.join("outside/notes.md"), project.join(".venv/lib/site-packages/bad-1.dist-info/METADATA")).unwrap();
        assert!(p.ask("good", "words").1.contains("good words"));
        assert!(p.ask("own", "words").1.contains("is part of this project"));
        assert!(p.ask("evil", "words").1.contains("is a link to a folder outside the project"));
        for name in ["plain", "bad", "evil"] {
            let (_, text) = p.ask(name, "words");
            assert!(!text.contains("secret") && !text.contains("def words"), "{name}: {text}");
        }
    }

    #[test]
    fn only_a_project_with_libraries_has_the_tool() {
        let p = Project::new("none", &[("project/src/main.c", "int main() {}"), ("project/package.json", "{}")]);
        assert!(LibraryDocs::with(&p.0.join("project"), PathBuf::new(), PathBuf::new()).is_none());
        assert!(LibraryDocs::with(&p.0.join("not here"), PathBuf::new(), PathBuf::new()).is_none());
        // One that is not a library is no reason to stop.
        p.write("project/a/b/go.mod", "");
        assert!(LibraryDocs::with(&p.0.join("project"), PathBuf::new(), PathBuf::new()).is_some());
    }

    #[test]
    fn an_answer_keeps_to_its_room_and_stops_when_the_run_does() {
        let long = (0..200).map(|n| format!("## Part {n}\n\nwords {}\n\n", "of it ".repeat(100))).collect::<String>();
        let p = Project::new("room", &[("project/node_modules/big/README.md", &long)]);
        let args = json!({ "library": "big", "query": "words" });
        let ask = |room, stop| p.open().ask(&args, room, &AtomicBool::new(stop)).1;
        assert!(ask(8000, false).matches("[README.md").count() == 5);
        assert!(ask(1500, false).len() <= 1500);
        assert_eq!(ask(10, false).matches("[README.md").count(), 1);
        assert!(!ask(8000, true).contains("[README.md"));
    }
}
