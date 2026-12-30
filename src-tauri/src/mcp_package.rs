//! MCP servers that come as packages, started with `npx` or `uvx`.
//!
//! Those two look for a newer version at each start and run what they find. A
//! server in the sandbox is instead downloaded once, at one exact version, in
//! a box of its own that has the internet and none of the person's folders,
//! with install scripts off. From then on that version is run, read only, and
//! needs no network to start. A newer one is looked for when the person asks,
//! and is downloaded beside the one in use, which stays until that has worked.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MARK: &str = "lowerbeam.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Npm,
    Uv,
}

/// What a command asks for: a package, and which of its programs to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub tool: Tool,
    /// The package's name.
    pub name: String,
    /// The package as asked for, with a version if there was one.
    pub spec: String,
    /// The program in it, when it was named.
    pub program: Option<String>,
    /// More for uv: which Python, and packages to add.
    pub options: Vec<String>,
}

/// A package that is there to be run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub request: Request,
    pub version: String,
    pub program: PathBuf,
    /// Packages whose install scripts were left out.
    pub scripts: Vec<String>,
}

/// Read a command as a package and the arguments for its program. None when it
/// is not `npx` or `uvx`, and an error when it is but asks for something that
/// cannot be held to one version.
pub fn read(command: &str, args: &[String]) -> Result<Option<(Request, Vec<String>)>, String> {
    let called = Path::new(command).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let (tool, args) = match (called.as_str(), args) {
        ("npx", _) => (Tool::Npm, args),
        ("uvx", _) => (Tool::Uv, args),
        ("uv", [first, second, rest @ ..]) if first == "tool" && second == "run" => (Tool::Uv, rest),
        _ => return Ok(None),
    };
    let mut package = None;
    let mut options = Vec::new();
    let mut rest = args.iter();
    let first = loop {
        let Some(arg) = rest.next() else { return Err(format!("Not started: the command names no package for {called} to run.")) };
        let (flag, joined) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = || joined.clone().or_else(|| rest.next().cloned()).ok_or_else(|| format!("Not started: {flag} needs a value."));
        match (tool, flag) {
            (_, "--") => {}
            (Tool::Npm, "-y" | "--yes" | "-q" | "--quiet") | (Tool::Uv, "-q" | "--quiet") => {}
            (Tool::Npm, "-p" | "--package") | (Tool::Uv, "--from") if package.is_none() => package = Some(value()?),
            (Tool::Uv, "-p" | "--python" | "--with") => {
                let given = value()?;
                if flag == "--with" && name_of(tool, &given).is_none() {
                    return Err(unpinned(&given));
                }
                options.extend([if flag == "-p" { "--python".into() } else { flag.to_string() }, given]);
            }
            _ if flag.starts_with('-') => {
                return Err(format!("Not started: in the sandbox, Lowerbeam downloads the package itself and does not know {called}'s option {flag}. Leave it out, or run the server outside the sandbox."))
            }
            _ => break arg.clone(),
        }
    };
    let (spec, program) = match package {
        Some(spec) => (spec, Some(first)),
        None => (first, None),
    };
    let name = name_of(tool, &spec).ok_or_else(|| unpinned(&spec))?;
    if program.as_ref().is_some_and(|program| program.contains('/') || program.starts_with('.')) {
        return Err("Not started: the program to run must be one of the package's own.".into());
    }
    Ok(Some((Request { tool, name, spec, program, options }, rest.cloned().collect())))
}

fn unpinned(spec: &str) -> String {
    format!("Not started: {spec} is not a package of the npm or Python registry, so it cannot be kept at one version. In the sandbox, use a name, or a name and version.")
}

/// The package's name, when `spec` is a name in a registry with or without a
/// version. Not an address, a folder or a git repository.
fn name_of(tool: Tool, spec: &str) -> Option<String> {
    let plain = |text: &str| !text.is_empty() && !text.starts_with(['.', '-', '_']) && text.chars().all(|c| c.is_ascii_alphanumeric() || "-._~".contains(c));
    let (scope, rest) = match (tool, spec.strip_prefix('@')) {
        (Tool::Npm, Some(scoped)) => scoped.split_once('/').map(|(scope, rest)| (Some(scope), rest))?,
        _ => (None, spec),
    };
    let ends: &[char] = if tool == Tool::Npm { &['@'] } else { &['@', '[', '=', '<', '>', '!', '~', ';'] };
    let end = rest.find(ends).unwrap_or(rest.len());
    let (name, version) = rest.split_at(end);
    if !plain(name) || !scope.is_none_or(plain) || version.contains(['/', ':', ';']) || version.contains(char::is_whitespace) || version == "@" {
        return None;
    }
    Some(scope.map_or(name.to_string(), |scope| format!("@{scope}/{name}")))
}

/// Where everything downloaded for the server called `id` is.
pub fn folder(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join("mcp-packages").join(id)
}

/// Where in there the package `request` asks for is. Each has a folder of its
/// own, since a Python package cannot be moved once it is installed.
pub fn place(folder: &Path, request: &Request) -> PathBuf {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(serde_json::to_string(request).unwrap_or_default());
    folder.join(hash.iter().take(6).map(|byte| format!("{byte:02x}")).collect::<String>())
}

/// The package in `dir`, when it is the one asked for and all of it is there.
pub fn installed(dir: &Path, request: &Request) -> Option<Installed> {
    let installed: Installed = serde_json::from_str(&fs::read_to_string(dir.join(MARK)).ok()?).ok()?;
    (installed.request == *request && installed.program.starts_with(dir) && installed.program.exists()).then_some(installed)
}

/// A program to run, with its arguments and variables.
pub type Run = (&'static str, Vec<String>, HashMap<String, String>);

/// What of a server's own variables npm and uv are given: where to find them,
/// and their settings, which can name another registry. Nothing else, such as
/// its tokens, is any business of theirs.
fn settings(own: &HashMap<String, String>) -> HashMap<String, String> {
    let theirs = |name: &str| name == "PATH" || name.to_ascii_lowercase().starts_with("npm_config_") || name.starts_with("UV_");
    own.iter().filter(|(name, _)| theirs(name)).map(|(name, value)| (name.clone(), value.clone())).collect()
}

/// What downloads the package into `dir`.
pub fn download(request: &Request, dir: &Path, own: &HashMap<String, String>) -> Run {
    let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let mut env = settings(own);
    match request.tool {
        Tool::Npm => {
            let args = ["install", "--ignore-scripts", "--save-exact", "--no-audit", "--no-fund", "--no-update-notifier", "--loglevel=error", "--prefix"];
            let args = args.iter().map(|arg| arg.to_string()).chain([dir.to_string_lossy().into_owned(), "--".into(), request.spec.clone()]).collect();
            ("npm", args, env)
        }
        Tool::Uv => {
            for (name, value) in [("UV_TOOL_DIR", "tools"), ("UV_TOOL_BIN_DIR", "bin"), ("UV_CACHE_DIR", "cache"), ("UV_PYTHON_INSTALL_DIR", "python")] {
                env.insert(name.into(), at(value));
            }
            let args = ["tool", "install", "--no-build", "--no-config", "--no-progress"].iter().map(|arg| arg.to_string());
            ("uv", args.chain(request.options.iter().cloned()).chain(["--".into(), request.spec.clone()]).collect(), env)
        }
    }
}

/// What asks the registry for the newest version of the package in `dir`, with
/// `home` to work in. `update_in` reads the answer.
pub fn ask_newest(installed: &Installed, dir: &Path, home: &Path, own: &HashMap<String, String>) -> Result<Run, String> {
    let request = &installed.request;
    let mut env = settings(own);
    let words = |line: &str| line.split(' ').map(str::to_string).collect::<Vec<_>>();
    if request.tool == Tool::Npm {
        let mut args = words("view --json --loglevel=error --no-update-notifier --");
        args.extend([request.name.clone(), "dist-tags.latest".into(), "time".into()]);
        return Ok(("npm", args, env));
    }
    // Asked for the Python it runs on: a version that needs a later one is no update.
    let tools = fs::read_dir(dir.join("tools")).into_iter().flatten().flatten();
    let python = tools.map(|tool| tool.path().join("bin/python")).find(|python| python.exists()).ok_or("The download is not complete: its Python is not in it.")?;
    let wanted = home.join("wanted.in");
    fs::create_dir_all(home).and_then(|()| fs::write(&wanted, &request.name)).map_err(|e| e.to_string())?;
    env.insert("UV_CACHE_DIR".into(), home.join("cache").to_string_lossy().into_owned());
    let mut args = words("pip compile --quiet --no-config --no-deps --no-header --no-annotate --no-build --python");
    args.extend([python, wanted].map(|path| path.to_string_lossy().into_owned()));
    Ok(("uv", args, env))
}

/// The version to update to in an answer to `ask_newest`, or None when `have`
/// is the newest. An error when the answer names no version.
pub fn update_in(tool: Tool, said: &str, have: &str) -> Result<Option<String>, ()> {
    if tool == Tool::Uv {
        let line = said.lines().map(str::trim).rfind(|line| !line.is_empty()).ok_or(())?;
        let version = line.split_once("==").and_then(|(_, rest)| rest.split([' ', ';']).next()).filter(|version| is_version(version)).ok_or(())?;
        return Ok(is_newer(version, have).then(|| version.to_string()));
    }
    let said: Value = serde_json::from_str(said).map_err(|_| ())?;
    // Some versions of npm put the one answer in a list.
    let about = said.get(0).unwrap_or(&said);
    let latest = about["dist-tags.latest"].as_str().filter(|version| is_version(version)).ok_or(())?;
    // A package can start counting anew: the servers of the protocol's own
    // makers went from 2025.8.21 to 2.0. So the dates count as well, except for
    // a test version, which is ahead of the latest release on purpose.
    let released = |version: &str| about["time"][version].as_str();
    let after = !is_test(have) && released(latest).zip(released(have)).is_some_and(|(latest, have)| latest > have);
    Ok((latest != have && (after || is_newer(latest, have))).then(|| latest.to_string()))
}

fn is_test(version: &str) -> bool {
    stage(version.split('+').next().unwrap_or_default()) == 0
}

/// 0 for a test version, 1 for a release, 2 for what Python calls a post-release.
fn stage(version: &str) -> u8 {
    match version.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.') {
        "" => 1,
        rest if rest.contains("post") => 2,
        _ => 0,
    }
}

fn is_version(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit()) && text.len() <= 100 && text.chars().all(|c| c.is_ascii_alphanumeric() || ".-+!".contains(c))
}

/// Whether version `a` comes after `b` by its numbers.
pub fn is_newer(a: &str, b: &str) -> bool {
    // The numbers, then its stage, then the name and the numbers of that.
    let parts = |version: &str| {
        let version = version.split('+').next().unwrap_or_default();
        let end = version.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(version.len());
        let (release, rest) = version.split_at(end);
        let numbers = |text: &str| text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<u64>().ok()).collect::<Vec<_>>();
        let mut release = numbers(release);
        while release.last() == Some(&0) {
            release.pop();
        }
        let name: String = rest.chars().filter(char::is_ascii_alphabetic).collect();
        (release, stage(version), name, numbers(rest))
    };
    parts(a) > parts(b)
}

/// The arguments of a command, with its package at exactly `version`.
pub fn at_version(command: &str, args: &[String], version: &str) -> Result<Vec<String>, String> {
    let cannot = || format!("The command cannot be changed to version {version}.");
    let (request, _) = read(command, args)?.filter(|_| is_version(version)).ok_or_else(cannot)?;
    // What comes before the version: the name, and for Python its extras.
    let extras = request.spec.find(']').filter(|_| request.tool == Tool::Uv).map(|end| &request.spec[request.name.len()..=end]).unwrap_or_default();
    // uvx takes name@version by itself, and name==version after --from.
    let sign = if request.tool == Tool::Uv && request.program.is_some() { "==" } else { "@" };
    let spec = format!("{}{extras}{sign}{version}", request.name);
    let mut out = args.to_vec();
    let arg = out.iter_mut().find(|arg| **arg == request.spec || arg.starts_with("--") && arg.split_once('=').is_some_and(|(_, value)| value == request.spec));
    let arg = arg.ok_or_else(cannot)?;
    *arg = match arg.split_once('=') {
        Some((flag, _)) if flag.starts_with("--") => format!("{flag}={spec}"),
        _ => spec.clone(),
    };
    let now = read(command, &out)?.ok_or_else(cannot)?.0;
    if now != (Request { spec, ..request }) {
        return Err(cannot());
    }
    Ok(out)
}

/// Look at what was downloaded, and mark it as whole.
pub fn settle(request: &Request, dir: &Path) -> Result<Installed, String> {
    for cache in [".npm", "cache", ".cache"] {
        let _ = fs::remove_dir_all(dir.join(cache));
    }
    let (version, program, scripts) = match request.tool {
        Tool::Npm => npm_parts(request, dir)?,
        Tool::Uv => uv_parts(request, dir)?,
    };
    if !program.exists() {
        return Err(format!("Not started: {} has no program called {}.", request.name, program.file_name().unwrap_or_default().to_string_lossy()));
    }
    let installed = Installed { request: request.clone(), version, program, scripts };
    let text = serde_json::to_string_pretty(&installed).map_err(|e| e.to_string())?;
    fs::write(dir.join(MARK), text).map_err(|e| format!("The download could not be saved: {e}"))?;
    Ok(installed)
}

type Parts = (String, PathBuf, Vec<String>);

fn json_at(path: &Path) -> Result<Value, String> {
    fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).ok_or_else(|| format!("The download is not complete: {} cannot be read.", path.display()))
}

fn npm_parts(request: &Request, dir: &Path) -> Result<Parts, String> {
    let modules = dir.join("node_modules");
    let package = json_at(&modules.join(&request.name).join("package.json"))?;
    let short = request.name.rsplit('/').next().unwrap_or_default().to_string();
    // As npx chooses: the one program there is, or else the one named like the package.
    let program = request.program.clone().unwrap_or_else(|| match package["bin"].as_object() {
        Some(bin) if bin.len() == 1 || (!bin.is_empty() && bin.values().all(|path| Some(path) == bin.values().next())) => bin.keys().next().cloned().unwrap_or(short),
        _ => short,
    });
    let lock = json_at(&dir.join("package-lock.json"))?;
    let scripts = lock["packages"].as_object().into_iter().flatten().filter(|(_, about)| about["hasInstallScript"] == true);
    let scripts = scripts.map(|(path, _)| path.rsplit("node_modules/").next().unwrap_or(path).to_string()).collect();
    Ok((package["version"].as_str().unwrap_or_default().to_string(), modules.join(".bin").join(program), scripts))
}

fn uv_parts(request: &Request, dir: &Path) -> Result<Parts, String> {
    let program = dir.join("bin").join(request.program.as_deref().unwrap_or(&request.name));
    let same = |name: &str| name.to_ascii_lowercase().replace(['-', '.'], "_");
    let wanted = same(&request.name);
    let inside = |dir: &Path| fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect::<Vec<_>>();
    let version = inside(&dir.join("tools"))
        .iter()
        .flat_map(|tool| inside(&tool.join("lib")))
        .flat_map(|python| inside(&python.join("site-packages")))
        .filter_map(|path| path.file_name()?.to_str()?.strip_suffix(".dist-info")?.rsplit_once('-').map(|(name, version)| (same(name), version.to_string())))
        .find_map(|(name, version)| (name == wanted).then_some(version));
    Ok((version.ok_or("The download is not complete: the package is not in it.")?, program, Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Result<Option<(Request, Vec<String>)>, String> {
        let mut words = line.split(' ').map(str::to_string);
        let command = words.next().unwrap();
        read(&command, &words.collect::<Vec<_>>())
    }

    #[test]
    fn a_command_is_read_as_a_package_and_its_arguments() {
        let parts = |line: &str| {
            let (request, args) = asked(line).unwrap().unwrap();
            (request.name, request.spec, request.program, args.join(" "))
        };
        let of = |name: &str, spec: &str, program: Option<&str>, args: &str| (name.to_string(), spec.to_string(), program.map(str::to_string), args.to_string());
        assert_eq!(parts("npx -y @scope/server@1.2.3 -y /notes"), of("@scope/server", "@scope/server@1.2.3", None, "-y /notes"));
        assert_eq!(parts("/opt/bin/npx --package=server run-it --port 1"), of("server", "server", Some("run-it"), "--port 1"));
        assert_eq!(parts("uvx --from server[cli]==1.0 run-it"), of("server", "server[cli]==1.0", Some("run-it"), ""));
        assert_eq!(parts("uv tool run mcp-server-time@latest --utc"), of("mcp-server-time", "mcp-server-time@latest", None, "--utc"));
        assert_eq!(asked("uvx -p 3.12 --with extra server").unwrap().unwrap().0.options, ["--python", "3.12", "--with", "extra"]);
        for other in ["node server.js", "uv run server.py", "docker run x"] {
            assert_eq!(asked(other), Ok(None), "{other}");
        }
    }

    #[test]
    fn what_cannot_be_kept_at_one_version_is_refused() {
        for spec in ["github:a/b", "a/b", "./server", "../server", "/opt/server", "https://example.com/x.tgz", "server@npm:other", "server@https://x", "@scope", "server@", "server@file:x"] {
            assert!(asked(&format!("npx -y {spec}")).unwrap_err().contains("cannot be kept at one version"), "{spec}");
        }
        for spec in ["git+https://example.com/x", "./server", "server@git+https://x"] {
            assert!(asked(&format!("uvx {spec}")).unwrap_err().contains("cannot be kept at one version"), "{spec}");
        }
        assert!(asked("uvx --with git+https://x server").is_err());
        assert!(asked("npx -c anything").unwrap_err().contains("option -c"));
        assert!(asked("npx -y").unwrap_err().contains("names no package"));
        assert!(asked("npx -p server ../../bin/sh").unwrap_err().contains("package's own"));
    }

    #[test]
    fn a_download_runs_no_install_scripts_and_gets_no_tokens() {
        let own = HashMap::from([("TOKEN".to_string(), "x".to_string()), ("NPM_CONFIG_REGISTRY".to_string(), "https://r".to_string())]);
        let (program, args, env) = download(&asked("npx server@1").unwrap().unwrap().0, Path::new("/p"), &own);
        assert_eq!((program, args.last().unwrap().as_str()), ("npm", "server@1"));
        assert!(args.contains(&"--ignore-scripts".to_string()));
        assert_eq!(env, HashMap::from([("NPM_CONFIG_REGISTRY".to_string(), "https://r".to_string())]));
        let (program, args, env) = download(&asked("uvx server").unwrap().unwrap().0, Path::new("/p"), &own);
        assert_eq!(program, "uv");
        assert!(args.contains(&"--no-build".to_string()));
        assert_eq!(env["UV_TOOL_DIR"], Path::new("/p").join("tools").to_string_lossy());
    }

    #[test]
    fn a_download_is_used_only_when_it_is_whole_and_the_one_asked_for() {
        let dir = std::env::temp_dir().join(format!("lb-package-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let put = |path: &str, text: &str| {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        let (request, _) = asked("npx -y @scope/server").unwrap().unwrap();
        put("node_modules/@scope/server/package.json", r#"{"version":"1.2.3","bin":{"serve":"x.js"}}"#);
        put("package-lock.json", r#"{"packages":{"":{},"node_modules/a/node_modules/sharp":{"hasInstallScript":true},"node_modules/b":{}}}"#);
        assert!(settle(&request, &dir).unwrap_err().contains("no program called serve"));
        assert_eq!(installed(&dir, &request), None);
        put("node_modules/.bin/serve", "");
        let got = settle(&request, &dir).unwrap();
        assert_eq!((got.version.as_str(), got.scripts.as_slice()), ("1.2.3", ["sharp".to_string()].as_slice()));
        assert_eq!(installed(&dir, &request), Some(got));
        assert_eq!(installed(&dir, &asked("npx -y @scope/server@2").unwrap().unwrap().0), None, "another version");

        let (request, _) = asked("uvx mcp-server-time").unwrap().unwrap();
        put("tools/mcp-server-time/lib/python3.14/site-packages/mcp_server_time-2026.1.2.dist-info/METADATA", "");
        put("bin/mcp-server-time", "");
        assert_eq!(settle(&request, &dir).unwrap().version, "2026.1.2");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_newest_version_is_read_and_offered_only_when_it_is_later() {
        let npm = |latest: &str, have: &str| {
            let times = r#"{"2025.8.21":"2025-08-21T0","2.6.0":"2026-12-25T0","3.0.0-beta.1":"2026-12-01T0","1.0.0":"2024-01-01T0"}"#;
            update_in(Tool::Npm, &format!(r#"[{{"dist-tags.latest":"{latest}","time":{times}}}]"#), have)
        };
        let to = |version: &str| Ok(Some(version.to_string()));
        assert_eq!(npm("2.6.0", "1.0.0"), to("2.6.0"));
        assert_eq!(npm("2.6.0", "2025.8.21"), to("2.6.0"), "it started counting anew");
        assert_eq!(npm("2.6.0", "2.6.0"), Ok(None));
        assert_eq!(npm("2.6.0", "3.0.0-beta.1"), Ok(None), "a test version is ahead on purpose");
        assert_eq!(npm("1.0.0", "2.6.0"), Ok(None));
        assert_eq!(update_in(Tool::Npm, r#"{"dist-tags.latest":"1.1.0"}"#, "1.0.0"), to("1.1.0"), "without dates");
        assert_eq!(update_in(Tool::Uv, "mcp-server-time==2026.12.25\n", "2025.9.25"), to("2026.12.25"));
        assert_eq!(update_in(Tool::Uv, "a==1.0 ; python_version > '3'", "1.0"), Ok(None));
        for (tool, nothing) in [(Tool::Npm, ""), (Tool::Npm, "[]"), (Tool::Npm, r#"{"dist-tags.latest":"--flag"}"#), (Tool::Uv, ""), (Tool::Uv, "a==--flag")] {
            assert_eq!(update_in(tool, nothing, "1.0"), Err(()), "{nothing}");
        }
        for (later, earlier) in [("1.10.0", "1.9.9"), ("2.0.0", "2.0.0-beta.3"), ("2.0.0-beta.10", "2.0.0-beta.3"), ("1.0.post1", "1.0"), ("1.0", "1.0rc1"), ("1.0rc1", "1.0b2"), ("2026.1.1", "2025.12.18")] {
            assert!(is_newer(later, earlier), "{later} {earlier}");
            assert!(!is_newer(earlier, later), "{earlier} {later}");
        }
        assert!(!is_newer("1.0", "1.0.0") && !is_newer("1.0.0", "1.0") && !is_newer("1.0.0+b", "1.0.0"));
    }

    #[test]
    fn a_command_is_changed_to_an_exact_version_and_nothing_else_in_it() {
        let at = |line: &str| {
            let words: Vec<String> = line.split(' ').map(str::to_string).collect();
            at_version(&words[0], &words[1..], "2.0").map(|args| args.join(" "))
        };
        assert_eq!(at("npx -y @scope/server /notes").unwrap(), "-y @scope/server@2.0 /notes");
        assert_eq!(at("npx -y server@1.0 server@1.0").unwrap(), "-y server@2.0 server@1.0");
        assert_eq!(at("npx --package=server@latest run").unwrap(), "--package=server@2.0 run");
        assert_eq!(at("uvx server==1.0 --utc").unwrap(), "server@2.0 --utc");
        assert_eq!(at("uvx --from server[cli]>=1 run").unwrap(), "--from server[cli]==2.0 run");
        assert_eq!(at("uv tool run server[cli]").unwrap(), "tool run server[cli]@2.0");
        assert!(at("node server.js").is_err());
        assert!(at_version("npx", &["server".into()], "2.0 --registry=x").is_err());
        assert!(at_version("npx", &["server".into()], "latest").is_err());
    }
}
