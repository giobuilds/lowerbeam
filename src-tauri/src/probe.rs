//! Discover and probe llama.cpp, matching Electron's `probe.ts`.

use crate::types::{BinaryInfo, FlagDoc, GpuDevice};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

pub struct Candidate {
    pub path: String,
    pub kind: String,
}

/// The file name of a program: `llama.exe` on Windows.
pub fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub fn discover_binaries(explicit: Option<&str>) -> Vec<Candidate> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(path) = explicit.filter(|p| !p.is_empty()) {
        if is_executable(path) {
            found.push(Candidate {
                path: path.to_string(),
                kind: guess_kind(path),
            });
            seen.insert(path.to_string());
        }
    }
    let included = crate::store::llama().filter(|path| is_executable(path) && !seen.contains(path)).map(|path| Candidate { path, kind: "unified".into() });
    let dirs = crate::platform::folders::llama_dirs();
    for (name, kind) in [("llama", "unified"), ("llama-server", "llama-server")] {
        for dir in &dirs {
            let path = Path::new(dir).join(exe(name));
            let path = path.to_string_lossy().into_owned();
            if !seen.contains(&path) && is_executable(&path) {
                found.push(Candidate {
                    path: path.clone(),
                    kind: kind.into(),
                });
                seen.insert(path);
            }
        }
    }
    with_included(found, included, explicit, crate::store::package().is_some())
}

/// The first one is used when none was chosen. The Store's version is made
/// around its own; elsewhere a person's own build, perhaps for CUDA or ROCm,
/// must not be left for the included one.
fn with_included(mut found: Vec<Candidate>, included: Option<Candidate>, chosen: Option<&str>, store: bool) -> Vec<Candidate> {
    if let Some(included) = included {
        let after_chosen = usize::from(found.first().is_some_and(|first| Some(first.path.as_str()) == chosen));
        found.insert(if store { after_chosen } else { found.len() }, included);
    }
    found
}

fn guess_kind(path: &str) -> String {
    if Path::new(path).file_name().is_some_and(|name| name.eq_ignore_ascii_case(exe("llama-server"))) {
        "llama-server".into()
    } else {
        "unified".into()
    }
}

fn is_executable(path: &str) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() {
        return false;
    }
    crate::perms::may_run(&meta)
}

pub fn capture(bin: &str, args: &[String]) -> Result<String, String> {
    capture_from(crate::process::command(bin), args)
}

pub fn capture_from(mut cmd: std::process::Command, args: &[String]) -> Result<String, String> {
    crate::process::quiet(&mut cmd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    // Drained while it runs: a help text bigger than the pipe (llama's is 66 KB)
    // otherwise blocks the binary on write until the timeout kills it.
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = drain(child.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let stderr = drain(child.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>));
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(30) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("The binary did not answer in time.".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(err) => return Err(err.to_string()),
        }
    }
    let mut text = String::from_utf8_lossy(&stdout.join().unwrap_or_default()).into_owned();
    text.push_str(&String::from_utf8_lossy(&stderr.join().unwrap_or_default()));
    Ok(text)
}

pub fn parse_flags(help: &str) -> Vec<String> {
    let mut flags = std::collections::BTreeSet::new();
    let bytes = help.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'-' && bytes[i + 1] == b'-' {
            let start = i;
            i += 2;
            if i < bytes.len() && (bytes[i] as char).is_ascii_alphanumeric() {
                i += 1;
                while i < bytes.len() {
                    let c = bytes[i] as char;
                    if c.is_ascii_alphanumeric() || c == '-' {
                        i += 1;
                    } else {
                        break;
                    }
                }
                flags.insert(help[start..i].to_string());
                continue;
            }
        }
        i += 1;
    }
    flags.into_iter().collect()
}

pub fn parse_devices(text: &str) -> Vec<GpuDevice> {
    let mut devices = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some((id, rest)) = line.split_once(':') else { continue };
        let id = id.trim();
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        let Some(open) = rest.rfind('(') else { continue };
        let Some(close) = rest.rfind(')') else { continue };
        if close <= open {
            continue;
        }
        let name = rest[..open].trim();
        let inside = &rest[open + 1..close];
        let parts: Vec<&str> = inside.split(',').collect();
        if parts.len() < 2 {
            continue;
        }
        let total = parts[0].split_whitespace().next().and_then(|n| n.parse::<f64>().ok());
        let free = parts[1].split_whitespace().next().and_then(|n| n.parse::<f64>().ok());
        if let (Some(total_mi_b), Some(free_mi_b)) = (total, free) {
            devices.push(GpuDevice {
                id: id.to_string(),
                name: name.to_string(),
                total_mi_b,
                free_mi_b,
            });
        }
    }
    devices
}

pub fn parse_version(text: &str) -> String {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("version:") {
            return rest.trim().to_string();
        }
    }
    "unknown".into()
}

/// The llama.cpp build number in a version string. Shared-profile matching
/// compares it, and that is not ported yet (`profiles_shared` is a stub), so
/// nothing calls it until then.
#[allow(dead_code)]
pub fn parse_build_number(version: &str) -> Option<i64> {
    let lower = version.to_ascii_lowercase();
    let idx = lower.find("build ")?;
    let rest = &version[idx + 6..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

pub fn parse_flash_attn_style(help: &str) -> String {
    let lower = help.to_ascii_lowercase();
    if lower.contains("--flash-attn") && (lower.contains("on|off") || lower.contains("on | off") || lower.contains("[on|off")) {
        "value".into()
    } else {
        "bare".into()
    }
}

pub fn detect_kind(bare_help: &str, fallback: &str) -> String {
    let has_commands = bare_help.lines().any(|l| l.to_ascii_lowercase().contains("available commands:"));
    let has_serve = bare_help.lines().any(|l| l.trim_start().starts_with("serve"));
    if has_commands && has_serve {
        "unified".into()
    } else {
        fallback.to_string()
    }
}

/// How a unified `llama` binary runs one server in the foreground. Since build
/// 13499 `llama serve` hands the model to a detached `llama service` that
/// outlives it and refuses the next launch on another port; `serve-child` is
/// the plain server, so it is used whenever `help all` lists it.
pub fn argv_prefix_for(kind: &str, help_all: &str) -> Vec<String> {
    if kind != "unified" {
        Vec::new()
    } else if help_all.lines().any(|l| l.trim_start().split_whitespace().next() == Some("serve-child")) {
        vec!["serve-child".into()]
    } else {
        vec!["serve".into()]
    }
}

pub fn parse_flag_docs(help: &str) -> Vec<FlagDoc> {
    let mut docs = Vec::new();
    let mut section = "general".to_string();
    let mut current: Option<FlagDoc> = None;
    let push = |current: &mut Option<FlagDoc>, docs: &mut Vec<FlagDoc>| {
        if let Some(mut doc) = current.take() {
            doc.description = doc.description.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some(start) = doc.description.find("(env:") {
                if let Some(end) = doc.description[start..].find(')') {
                    let env = doc.description[start + 5..start + end].trim().to_string();
                    doc.env = Some(env);
                    doc.description = format!("{}{}", &doc.description[..start], &doc.description[start + end + 1..])
                        .trim()
                        .to_string();
                }
            }
            if !doc.names.is_empty() {
                docs.push(doc);
            }
        }
    };
    for raw in help.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("--") && trimmed.ends_with("--") && trimmed.len() > 4 {
            push(&mut current, &mut docs);
            section = trimmed.trim_matches('-').trim().to_string();
            continue;
        }
        if raw.starts_with('-') {
            push(&mut current, &mut docs);
            current = Some(FlagDoc {
                names: trimmed.to_string(),
                argument: String::new(),
                description: String::new(),
                section: section.clone(),
                env: None,
            });
            continue;
        }
        if let Some(doc) = current.as_mut() {
            if raw.starts_with(' ') && !trimmed.is_empty() {
                if !doc.description.is_empty() {
                    doc.description.push(' ');
                }
                doc.description.push_str(trimmed);
            }
        }
    }
    push(&mut current, &mut docs);
    docs
}

pub fn probe_binary(candidate: &Candidate) -> Result<BinaryInfo, String> {
    let bare_help = capture(&candidate.path, &["--help".into()])?;
    let kind = detect_kind(&bare_help, &candidate.kind);
    let help_all = if kind == "unified" { capture(&candidate.path, &["help".into(), "all".into()]).unwrap_or_default() } else { String::new() };
    let prefix = argv_prefix_for(&kind, &help_all);
    let version_text = capture(&candidate.path, &["--version".into()]).unwrap_or_default();
    let help_text = if prefix.is_empty() {
        bare_help
    } else {
        let mut args = prefix.clone();
        args.push("--help".into());
        capture(&candidate.path, &args).unwrap_or_default()
    };
    let mut list_args = prefix.clone();
    list_args.push("--list-devices".into());
    let list_text = capture(&candidate.path, &list_args).unwrap_or_default();
    let version = parse_version(&version_text);
    Ok(BinaryInfo {
        path: candidate.path.clone(),
        kind: kind.clone(),
        argv_prefix: prefix,
        version: version.clone(),
        flags: parse_flags(&help_text),
        flag_docs: parse_flag_docs(&help_text),
        flash_attn_style: parse_flash_attn_style(&help_text),
        devices: parse_devices(&list_text),
        processor_only: false,
        label: format!(
            "{} — {version}",
            if kind == "unified" { "llama serve" } else { "llama-server" }
        ),
    })
}

pub fn probe_all(explicit: Option<&str>) -> Vec<BinaryInfo> {
    discover_binaries(explicit)
        .into_iter()
        .filter_map(|candidate| probe_binary(&candidate).ok())
        .collect()
}

pub fn read_devices(binary: &BinaryInfo) -> Vec<GpuDevice> {
    if binary.path.is_empty() || binary.processor_only {
        return Vec::new();
    }
    let mut args = binary.argv_prefix.clone();
    args.push("--list-devices".into());
    capture(&binary.path, &args)
        .map(|text| parse_devices(&text))
        .unwrap_or_default()
}

pub fn missing_binary() -> BinaryInfo {
    BinaryInfo::missing()
}

#[allow(dead_code)]
fn _p(p: PathBuf) -> PathBuf {
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_included_build_is_left_for_a_persons_own_but_in_the_store() {
        let one = |path: &str| Candidate { path: path.into(), kind: "unified".into() };
        let order = |found: &[&str], chosen, store| {
            let found = found.iter().map(|path| one(path)).collect();
            with_included(found, Some(one("in")), chosen, store).into_iter().map(|c| c.path).collect::<Vec<_>>()
        };
        assert_eq!(order(&[], None, false), ["in"]);
        assert_eq!(order(&["own"], None, false), ["own", "in"]);
        assert_eq!(order(&["chosen", "own"], Some("chosen"), false), ["chosen", "own", "in"]);
        assert_eq!(order(&["own"], None, true), ["in", "own"]);
        assert_eq!(order(&["chosen", "own"], Some("chosen"), true), ["chosen", "in", "own"]);
    }

    #[test]
    fn a_help_text_bigger_than_the_pipe_is_read_whole_and_at_once() {
        let started = std::time::Instant::now();
        let script = "head -c 200000 /dev/zero | tr '\\0' a; head -c 100000 /dev/zero | tr '\\0' b >&2";
        let text = capture("sh", &["-c".into(), script.into()]).unwrap();
        assert_eq!(text.len(), 300000);
        assert!(text.starts_with('a') && text.ends_with('b'));
        assert!(started.elapsed() < Duration::from_secs(5), "took {:?}", started.elapsed());
    }

    #[test]
    fn parses_devices_version_and_flags() {
        let devices = parse_devices("  ROCm0: AMD Radeon RX 6600 (8176 MiB, 8142 MiB free)\n");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].id, "ROCm0");
        assert_eq!(devices[0].total_mi_b, 8176.0);
        assert_eq!(parse_version("version: 0.6.0-dev (build 11429, commit d81235049)\n"), "0.6.0-dev (build 11429, commit d81235049)");
        assert_eq!(parse_build_number("0.6.0-dev (build 11429, commit d81235049)"), Some(11429));
        let flags = parse_flags("  -c, --ctx-size N\n  --flash-attn [on|off|auto]\n");
        assert!(flags.iter().any(|f| f == "--ctx-size"));
        assert_eq!(parse_flash_attn_style("--flash-attn [on|off|auto]"), "value");
        assert_eq!(detect_kind("Available commands:\n  serve\n", "llama-server"), "unified");
        assert_eq!(argv_prefix_for("unified", "Available commands:\n  serve           HTTP API server\n"), vec!["serve"]);
        assert_eq!(
            argv_prefix_for("unified", "Available commands:\n  serve           HTTP API server\n  serve-child     HTTP API server instance started by a router\n"),
            vec!["serve-child"]
        );
        assert!(argv_prefix_for("llama-server", "  serve-child\n").is_empty());
    }
}
