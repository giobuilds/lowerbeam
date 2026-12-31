//! What a compiler found, one line for each error, for the model.
//!
//! rustc draws every error over ten lines or more, and a type check of a
//! larger project says the same thing about many files. The model gets the
//! place and the message of the first errors instead, those in files it changed
//! first, and warnings only as a count. As with a test run (`test_summary`),
//! what is not clearly understood is left to the end of the output, and the
//! whole output is kept either way.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use crate::evidence::strip_ansi;
use crate::test_summary::{inside, is_single};

const MAX_CHARS: usize = 2000;
const MAX_ERRORS: usize = 8;
const MAX_LINE_CHARS: usize = 300;

struct Problem {
    /// `src/lib.rs:4:5`. An error of the linker has none.
    place: Option<String>,
    message: String,
}

#[derive(Default)]
struct Report {
    errors: Vec<Problem>,
    warnings: usize,
}

/// The summary of a finished command that compiles or checks code. The caller
/// leaves out commands that timed out and output that was cut off.
pub fn summarise(command: &str, exit: Option<i64>, output: &str, workspace: &Path, changed: &BTreeSet<String>) -> Option<String> {
    if !is_single(command) {
        return None;
    }
    let clean: Vec<String> = output.lines().map(|line| strip_ansi(line).trim_end().to_string()).collect();
    let lines: Vec<&str> = clean.iter().map(String::as_str).collect();
    let tool = Tool::of(command)?;
    let mut report = match tool {
        Tool::Cargo { .. } => rustc(&lines),
        Tool::TypeScript | Tool::Script => typescript(&lines),
    };
    if exit? == 0 {
        let done = match tool {
            Tool::Cargo { only_checks } => only_checks && lines.iter().any(|line| line.trim_start().starts_with("Finished ")),
            // It says nothing at all when all is well.
            Tool::TypeScript => lines.iter().all(|line| line.is_empty()),
            Tool::Script => false,
        };
        return (done && report.errors.is_empty()).then(|| format!("no errors{}", warnings(&report)));
    }
    for problem in &mut report.errors {
        problem.place = problem.place.take().map(|place| inside(&place, workspace));
    }
    // A library and its tests are compiled apart, and say the same.
    let mut seen = HashSet::new();
    report.errors.retain(|problem| seen.insert((problem.place.clone(), problem.message.clone())));
    if !report.errors.iter().any(|problem| problem.place.is_some()) {
        return None;
    }
    let is_changed = |problem: &Problem| problem.place.as_deref().and_then(file_of).is_some_and(|file| changed.contains(file.trim_start_matches("./")));
    report.errors.sort_by_key(|problem| !is_changed(problem));
    Some(render(&report))
}

#[derive(Clone, Copy)]
enum Tool {
    Cargo { only_checks: bool },
    TypeScript,
    /// `npm run typecheck`: only what it printed says what it ran.
    Script,
}

impl Tool {
    fn of(command: &str) -> Option<Self> {
        let words: Vec<&str> = command.split_whitespace().skip_while(|word| word.contains('=')).collect();
        let program = |word: &str| word.rsplit(['/', '\\']).next().unwrap_or(word).trim_end_matches(".cmd").trim_end_matches(".exe").to_ascii_lowercase();
        match program(words.first()?).as_str() {
            "cargo" => match *words[1..].iter().find(|word| !word.starts_with(['+', '-']))? {
                "check" | "c" | "clippy" => Some(Tool::Cargo { only_checks: true }),
                "build" | "b" | "test" | "t" | "run" | "r" => Some(Tool::Cargo { only_checks: false }),
                _ => None,
            },
            "tsc" => Some(Tool::TypeScript),
            "npx" | "pnpm" | "yarn" | "bun" | "bunx" if words[1..].iter().find(|word| !word.starts_with('-')).is_some_and(|word| program(word) == "tsc") => Some(Tool::TypeScript),
            "npm" | "pnpm" | "yarn" | "bun" => Some(Tool::Script),
            _ => None,
        }
    }
}

fn warnings(report: &Report) -> String {
    match report.warnings {
        0 => String::new(),
        1 => ", 1 warning".into(),
        n => format!(", {n} warnings"),
    }
}

fn render(report: &Report) -> String {
    let total = report.errors.len();
    let mut out = format!("{total} error{}{}", if total == 1 { "" } else { "s" }, warnings(report));
    let mut shown = 0;
    // Room for the line that says how many are left out.
    let room = MAX_CHARS - 60;
    for problem in report.errors.iter().take(MAX_ERRORS) {
        let line = match &problem.place {
            Some(place) => format!("{place}: {}", problem.message),
            None => problem.message.clone(),
        };
        let line = if line.chars().count() > MAX_LINE_CHARS { format!("{}…", line.chars().take(MAX_LINE_CHARS).collect::<String>()) } else { line };
        if out.chars().count() + line.chars().count() + 1 > room {
            break;
        }
        out.push('\n');
        out.push_str(&line);
        shown += 1;
    }
    match total - shown {
        0 => {}
        1 => out.push_str("\n1 more error is not shown."),
        more => out.push_str(&format!("\n{more} more errors are not shown.")),
    }
    out
}

/// The file in `src/lib.rs:4:5`.
fn file_of(place: &str) -> Option<&str> {
    let (rest, _) = place.rsplit_once(':')?;
    rest.rsplit_once(':').map(|(file, _)| file)
}

/// What rustc and clippy print: a heading, the place, and the code with marks under it.
fn rustc(lines: &[&str]) -> Report {
    let mut report = Report::default();
    for (at, line) in lines.iter().enumerate() {
        let (is_error, rest) = match (line.strip_prefix("error"), line.strip_prefix("warning")) {
            (Some(rest), _) => (true, rest),
            (_, Some(rest)) => (false, rest),
            _ => continue,
        };
        let (code, message) = match rest.strip_prefix('[').and_then(|rest| rest.split_once("]: ")) {
            Some((code, message)) => (Some(code), message),
            None => match rest.strip_prefix(": ") {
                Some(message) => (None, message),
                None => continue,
            },
        };
        let end = (at + 1..lines.len()).find(|&i| lines[i].is_empty() || lines[i].starts_with("error") || lines[i].starts_with("warning")).unwrap_or(lines.len());
        let block = &lines[at + 1..end];
        let place = block.first().and_then(|line| line.trim_start().strip_prefix("--> ")).map(str::to_string);
        // Closing lines: how many there were, and which command to run again.
        let is_closing = place.is_none() && ["could not compile", "aborting due to", "test failed", "build failed"].iter().any(|start| message.starts_with(start));
        if !is_error {
            report.warnings += usize::from(place.is_some());
        } else if !is_closing {
            let mut message = message.to_string();
            // `mismatched types` alone does not say which.
            if let Some(label) = block.iter().find_map(|line| label(line)) {
                message.push_str(&format!(": {label}"));
            }
            if let Some(code) = code {
                message.push_str(&format!(" [{code}]"));
            }
            report.errors.push(Problem { place, message });
        }
    }
    report
}

/// The words after the marks in `  |     ^^^^ expected `String`, found `usize``.
fn label(line: &str) -> Option<&str> {
    let (margin, rest) = line.split_once('|')?;
    if !margin.trim().is_empty() {
        return None;
    }
    let said = rest.trim_start().strip_prefix('^')?.trim_start_matches('^').trim();
    // More marks on the same line: which words belong to which is not clear.
    (!said.is_empty() && !said.starts_with(['-', '^', '|'])).then_some(said)
}

/// `src/a.ts(2,3): error TS2322: Type …`, with more of the message on indented lines.
fn typescript(lines: &[&str]) -> Report {
    let mut report = Report::default();
    for (at, line) in lines.iter().enumerate() {
        let Some((place, message)) = line.split_once("): error TS") else { continue };
        let Some((code, message)) = message.split_once(": ") else { continue };
        let Some((file, position)) = place.rsplit_once('(') else { continue };
        let Some((row, column)) = position.split_once(',') else { continue };
        if [row, column, code].iter().any(|number| number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        let mut message = message.to_string();
        for more in lines[at + 1..].iter().take_while(|line| line.starts_with("  ")) {
            message.push(' ');
            message.push_str(more.trim());
        }
        report.errors.push(Problem { place: Some(format!("{file}:{row}:{column}")), message: format!("{message} [TS{code}]") });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARGO: &str = include_str!("diagnostics/cargo.txt");
    const CARGO_OK: &str = include_str!("diagnostics/cargo-ok.txt");
    const TSC: &str = include_str!("diagnostics/tsc.txt");

    /// The same with the line endings of Linux and of Windows, and in colour.
    fn read_after(changed: &[&str], command: &str, exit: i64, output: &str) -> Option<String> {
        let changed = changed.iter().map(|path| path.to_string()).collect();
        let output = output.replace("\r\n", "\n");
        let said = summarise(command, Some(exit), &output, Path::new("/work"), &changed);
        assert_eq!(said, summarise(command, Some(exit), &output.replace('\n', "\r\n"), Path::new("/work"), &changed), "with CRLF");
        let coloured: String = output.lines().map(|line| format!("\x1b[1m{line}\x1b[0m\n")).collect();
        assert_eq!(said, summarise(command, Some(exit), &coloured, Path::new("/work"), &changed), "in colour");
        if let Some(said) = &said {
            assert!(said.chars().count() <= MAX_CHARS, "{}", said.chars().count());
        }
        said
    }

    fn read(command: &str, exit: i64, output: &str) -> Option<String> {
        read_after(&[], command, exit, output)
    }

    #[test]
    fn rust_errors_are_one_line_each() {
        let said = "3 errors, 1 warning\n\
             src/lib.rs:9:23: cannot find value `missing` in this scope: not found in this scope [E0425]\n\
             src/lib.rs:4:5: mismatched types: expected `String`, found `usize` [E0308]\n\
             src/lib.rs:10:5: this function takes 1 argument but 2 arguments were supplied [E0061]";
        for command in ["cargo check --offline", "cargo +nightly clippy", "cargo test 2>&1", "RUSTFLAGS=-g cargo build"] {
            assert_eq!(read(command, 101, CARGO).unwrap(), said, "{command}");
        }
        // The tests of a library are compiled apart from it.
        assert_eq!(read("cargo test", 101, &format!("{CARGO}\n{CARGO}")).unwrap().replace("2 warnings", "1 warning"), said);
    }

    #[test]
    fn typescript_errors_are_one_line_each() {
        let said = read("npx tsc --noEmit", 2, TSC).unwrap();
        assert!(said.starts_with("7 errors\nsrc/a.ts:2:3: Type 'number' is not assignable to type 'string'. [TS2322]\n"), "{said}");
        assert!(said.ends_with("is not assignable to type 'P'. The types of 'y.z' are incompatible between these types. Type 'number' is not assignable to type 'string'. [TS2322]"), "{said}");
        for command in ["tsc", "node_modules/.bin/tsc -p .", "node_modules\\.bin\\tsc.cmd", "pnpm tsc", "npm run typecheck"] {
            assert_eq!(read(command, 2, TSC).unwrap(), said, "{command}");
        }
        assert_eq!(read("tsc", 2, "C:\\app\\src\\a.ts(2,3): error TS1005: ';' expected.\n").unwrap(), "1 error\nC:/app/src/a.ts:2:3: ';' expected. [TS1005]");
        assert_eq!(read("tsc", 2, "/work/src/a.ts(2,3): error TS1005: ';' expected.\n").unwrap(), "1 error\nsrc/a.ts:2:3: ';' expected. [TS1005]");
    }

    #[test]
    fn errors_in_changed_files_come_first() {
        let said = read_after(&["src/c.ts"], "tsc", 2, TSC).unwrap();
        assert!(said.starts_with("7 errors\nsrc/c.ts:2:34: ") && said.contains("\nsrc/a.ts:2:3: "), "{said}");
        let many: String = (1..=20).map(|n| format!("src/f{n}.ts({n},1): error TS2304: Cannot find name 'x'.\n")).collect();
        let said = read_after(&["src/f19.ts"], "tsc", 2, &many).unwrap();
        assert!(said.starts_with("20 errors\nsrc/f19.ts:19:1: Cannot find name 'x'. [TS2304]\nsrc/f1.ts:1:1: "), "{said}");
        assert!(said.ends_with("\nsrc/f7.ts:7:1: Cannot find name 'x'. [TS2304]\n12 more errors are not shown."), "{said}");
        let long: String = (1..=20).map(|n| format!("src/f{n}.ts({n},1): error TS2304: {}\n", "é".repeat(900))).collect();
        assert!(read("tsc", 2, &long).unwrap().ends_with("more errors are not shown."));
    }

    #[test]
    fn a_clean_check_is_one_line() {
        assert_eq!(read("cargo check --offline", 0, CARGO_OK).unwrap(), "no errors, 1 warning");
        assert_eq!(read("cargo check", 0, "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.01s\n").unwrap(), "no errors");
        assert_eq!(read("npx tsc", 0, "").unwrap(), "no errors");
        // These do more than check, and what they print can matter.
        assert_eq!(read("cargo build", 0, CARGO_OK), None);
        assert_eq!(read("cargo run", 0, CARGO_OK), None);
        assert_eq!(read("npm run build", 0, ""), None);
        assert_eq!(read("tsc --version", 0, "Version 6.0.2\n"), None);
    }

    #[test]
    fn what_is_not_clearly_a_compiler_s_is_left_to_the_end_of_the_output() {
        for (command, exit, output) in [
            ("cargo check | tail -5", 101, CARGO),
            ("cd app && cargo check", 101, CARGO),
            ("cat log.txt", 1, CARGO),
            ("cargo fmt", 1, CARGO),
            // Not there, or a dependency that is not.
            ("cargo check", 127, "bash: line 1: cargo: command not found\n"),
            ("cargo check --offline", 101, "error: no matching package named `serde` found\nlocation searched: crates.io index\n"),
            ("npx tsc", 1, "npm error could not determine executable to run\n"),
            ("npm run lint", 1, "/work/src/a.js\n  1:7  error  'a' is assigned a value but never used  no-unused-vars\n"),
            // An exit code that does not go with the words.
            ("tsc", 0, TSC),
            ("cargo check", 101, CARGO_OK),
        ] {
            assert_eq!(read(command, exit, output), None, "{command}: {output}");
        }
        assert_eq!(summarise("tsc", None, TSC, Path::new("/work"), &BTreeSet::new()), None);
    }

    #[test]
    fn an_error_of_the_linker_is_kept_beside_the_others() {
        let said = read("cargo build", 101, &format!("error: linking with `cc` failed: exit status: 1\n  |\n  = note: ld: cannot find -lfoo\n\n{CARGO}")).unwrap();
        assert!(said.starts_with("4 errors, 1 warning\nlinking with `cc` failed: exit status: 1\nsrc/lib.rs:9:23: "), "{said}");
        // Alone, its notes say more than its heading.
        assert_eq!(read("cargo build", 101, "error: linking with `cc` failed: exit status: 1\n  |\n  = note: ld: cannot find -lfoo\n\nerror: could not compile `chk` (bin \"chk\") due to 1 previous error\n"), None);
    }
}
