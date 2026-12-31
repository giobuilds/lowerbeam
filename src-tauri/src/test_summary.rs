//! What a test run showed, in a few lines for the model.
//!
//! The end of a long test log is mostly stack frames and passing tests, and a
//! small context has no room for it. When the runner's own closing lines are
//! there and agree with its exit code, the model gets the counts and the first
//! failures instead. In every other case this returns None and the model gets
//! the end of the output, as for any command: a summary that might be wrong is
//! worse than none. The whole output is kept beside the journal either way.

use std::path::Path;

use crate::evidence::strip_ansi;
use crate::work_check::is_test_command;

const MAX_CHARS: usize = 2000;
const MAX_FAILURES: usize = 5;
const MAX_LINES: usize = 10;
const MAX_LINE_CHARS: usize = 200;

#[derive(Default)]
struct Report {
    passed: usize,
    failed: usize,
    skipped: usize,
    failures: Vec<Failure>,
}

#[derive(Default)]
struct Failure {
    name: String,
    /// `src/lib.rs:6`, when the runner says so.
    place: Option<String>,
    details: Vec<String>,
}

/// The summary of a finished test command. The caller leaves out commands that
/// timed out and output that was cut off, where the counts would be missing.
pub fn summarise(command: &str, exit: Option<i64>, output: &str, workspace: &Path) -> Option<String> {
    if !is_test_command(command) || !is_single(command) {
        return None;
    }
    let clean: Vec<String> = output.lines().map(|line| strip_ansi(line).trim_end().to_string()).collect();
    let lines: Vec<&str> = clean.iter().map(String::as_str).collect();
    // The output of two runners at once is not one test run.
    let mut reports = [cargo(&lines), node(&lines), unittest(&lines)].into_iter().flatten();
    let (report, None) = (reports.next()?, reports.next()) else { return None };
    match (exit?, report.failed) {
        (0, 0) => Some(counts(&report)),
        (0, _) | (_, 0) => None,
        // Nothing to say about any of them: the end of the output has more.
        _ if report.failures.iter().all(|failure| failure.details.is_empty()) => None,
        _ => Some(render(&report, workspace)),
    }
}

/// One program with its arguments. The exit code of a line that has more in it
/// can be another program's. `2>&1` only joins the two streams.
pub fn is_single(command: &str) -> bool {
    !command.replace("2>&1", "").contains(['|', ';', '&', '\n', '`', '<', '>', '(', '{'])
}

fn counts(report: &Report) -> String {
    let mut parts = Vec::new();
    if report.failed > 0 {
        parts.push(format!("{} failed", report.failed));
    }
    parts.push(format!("{} passed", report.passed));
    if report.skipped > 0 {
        parts.push(format!("{} skipped", report.skipped));
    }
    let none = if report.failed + report.passed == 0 { ". No test ran." } else { "" };
    format!("{}{none}", parts.join(", "))
}

fn render(report: &Report, workspace: &Path) -> String {
    let mut out = counts(report);
    let mut shown = 0;
    // Room for the line that says how many are left out.
    let room = MAX_CHARS - 80;
    for failure in report.failures.iter().take(MAX_FAILURES) {
        let mut block = format!("\n\n{}", cut(&failure.name));
        if let Some(place) = &failure.place {
            block.push_str(&format!("\n  at {}", cut(&inside(place, workspace))));
        }
        for line in failure.details.iter().take(MAX_LINES) {
            block.push_str(&format!("\n  {}", cut(line)));
        }
        if failure.details.len() > MAX_LINES {
            block.push_str("\n  …");
        }
        let left = room.saturating_sub(out.chars().count());
        if block.chars().count() > left {
            if shown > 0 {
                break;
            }
            // One failure is always shown, as far as it fits.
            block = format!("{}…", block.chars().take(left.saturating_sub(1)).collect::<String>());
        }
        out.push_str(&block);
        shown += 1;
    }
    if report.failed > shown {
        out.push_str(&format!("\n\n{} more failed and {} not shown.", report.failed - shown, if report.failed - shown == 1 { "is" } else { "are" }));
    }
    out
}

fn cut(line: &str) -> String {
    if line.chars().count() <= MAX_LINE_CHARS { line.to_string() } else { format!("{}…", line.chars().take(MAX_LINE_CHARS).collect::<String>()) }
}

/// A path as the model's tools take it: from the project's folder, with `/`.
pub fn inside(place: &str, workspace: &Path) -> String {
    let place = place.replace('\\', "/");
    let root = format!("{}/", workspace.to_string_lossy().replace('\\', "/").trim_end_matches('/'));
    place.strip_prefix(&root).unwrap_or(&place).to_string()
}

fn is_place_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `src/lib.rs:6:20` without its column.
fn without_column(place: &str) -> &str {
    match place.rsplit_once(':') {
        Some((rest, column)) if is_place_number(column) && rest.rsplit_once(':').is_some_and(|(_, line)| is_place_number(line)) => rest,
        _ => place,
    }
}

/// Without empty lines at either end, and with the indentation they share gone.
fn tidy(lines: &[&str]) -> Vec<String> {
    let first = lines.iter().position(|line| !line.trim().is_empty());
    let last = lines.iter().rposition(|line| !line.trim().is_empty());
    let (Some(first), Some(last)) = (first, last) else { return Vec::new() };
    let lines = &lines[first..=last];
    let indent = |line: &&str| line.chars().take_while(|c| *c == ' ').count();
    let shared = lines.iter().filter(|line| !line.trim().is_empty()).map(indent).min().unwrap_or(0);
    lines.iter().filter(|line| !line.trim().is_empty()).map(|line| line[shared..].to_string()).collect()
}

fn number_before(text: &str, word: &str) -> Option<usize> {
    text.split([';', ',', '.']).find_map(|part| part.trim().strip_suffix(word)?.trim().parse().ok())
}

/// `cargo test`: one closing line for each test program.
fn cargo(lines: &[&str]) -> Option<Report> {
    let mut report = Report::default();
    let mut programs = 0;
    for line in lines {
        // A program that crashed has no closing line, so the counts lack its tests.
        if line.contains("process didn't exit successfully") && !line.contains("(exit status: 101)") && !line.contains("(exit code: 101)") {
            return None;
        }
        let Some(result) = line.strip_prefix("test result: ") else { continue };
        programs += 1;
        report.passed += number_before(result, "passed")?;
        report.failed += number_before(result, "failed")?;
        report.skipped += number_before(result, "ignored")?;
    }
    if programs == 0 {
        return None;
    }
    let mut at = 0;
    while at < lines.len() {
        let Some(name) = lines[at].strip_prefix("---- ").and_then(|rest| rest.strip_suffix(" stdout ----")) else {
            at += 1;
            continue;
        };
        let end = (at + 1..lines.len()).find(|&i| lines[i] == "failures:" || (lines[i].starts_with("---- ") && lines[i].ends_with(" stdout ----"))).unwrap_or(lines.len());
        let body = &lines[at + 1..end];
        let panic = body.iter().position(|line| line.starts_with("thread '") && line.contains(" panicked at ") && line.ends_with(':'));
        let place = panic.and_then(|i| body[i].rsplit_once(" panicked at ")).map(|(_, place)| without_column(place.trim_end_matches(':')).to_string());
        let said = &body[panic.map_or(0, |i| i + 1)..];
        let said = &said[..said.iter().position(|line| line.starts_with("note: run with `RUST_BACKTRACE") || *line == "stack backtrace:").unwrap_or(said.len())];
        report.failures.push(Failure { name: name.into(), place, details: tidy(said) });
        at = end;
    }
    Some(report)
}

/// `node --test`, in the form it has when nothing else is asked for.
fn node(lines: &[&str]) -> Option<Report> {
    let count = |name: &str| lines.iter().rev().find_map(|line| line.strip_prefix("ℹ ")?.strip_prefix(name)?.strip_prefix(' ')?.parse::<usize>().ok());
    let mut report = Report { passed: count("pass")?, failed: count("fail")? + count("cancelled")?, skipped: count("skipped")? + count("todo")?, failures: Vec::new() };
    let Some(start) = lines.iter().rposition(|line| *line == "✖ failing tests:") else { return Some(report) };
    let lines = &lines[start + 1..];
    let is_start = |i: usize| lines[i].starts_with("test at ") && lines.get(i + 1).is_some_and(|next| next.starts_with("✖ "));
    let starts: Vec<usize> = (0..lines.len()).filter(|&i| is_start(i)).collect();
    for (nth, &at) in starts.iter().enumerate() {
        let body = &lines[at + 2..starts.get(nth + 1).copied().unwrap_or(lines.len())];
        // A file that did not load. Why is further up, in no fixed form.
        if tidy(body).first().is_some_and(|line| line == "'test failed'") {
            return None;
        }
        let is_frame = |line: &&str| line.trim_start().starts_with("at ");
        let said = &body[..body.iter().position(|line| is_frame(&line)).unwrap_or(body.len())];
        let own = body.iter().filter(|line| is_frame(line)).find_map(|line| frame(line));
        let name = lines[at + 1].trim_start_matches("✖ ");
        let name = name.rsplit_once(" (").filter(|(_, time)| time.ends_with("ms)")).map_or(name, |(name, _)| name);
        report.failures.push(Failure {
            name: name.into(),
            place: Some(own.unwrap_or_else(|| without_column(lines[at].trim_start_matches("test at ")).to_string())),
            details: tidy(said),
        });
    }
    Some(report)
}

/// The place in a stack frame that is in a file of the project.
fn frame(line: &str) -> Option<String> {
    let (_, place) = line.split_once("file://")?;
    let place = without_column(place.trim_end_matches(['{', ' ', ')']));
    // file:///C:/work/a.mjs
    let place = if place.as_bytes().get(2) == Some(&b':') { &place[1..] } else { place };
    (!place.contains("/node_modules/")).then(|| place.replace("%20", " "))
}

/// `python -m unittest`.
fn unittest(lines: &[&str]) -> Option<Report> {
    let ran_at = lines.iter().rposition(|line| line.starts_with("Ran ") && line.contains(" test") && line.contains(" in "))?;
    let ran: usize = lines[ran_at].split(' ').nth(1)?.parse().ok()?;
    let verdict = lines[ran_at + 1..].iter().find(|line| !line.is_empty())?;
    if !["OK", "FAILED (", "NO TESTS RAN"].iter().any(|start| verdict.starts_with(start)) {
        return None;
    }
    let count = |name: &str| {
        let inside = verdict.split_once('(').map_or("", |(_, rest)| rest.trim_end_matches(')'));
        inside.split(", ").find_map(|part| part.strip_prefix(name)?.strip_prefix('=')?.parse::<usize>().ok()).unwrap_or(0)
    };
    let unexpected = count("unexpected successes");
    let mut report = Report { failed: count("failures") + count("errors") + unexpected, skipped: count("skipped"), ..Report::default() };
    let mut tests = std::collections::BTreeSet::new();
    let rule = |line: &str, of: char| line.len() >= 70 && line.chars().all(|c| c == of);
    for at in 0..ran_at {
        if !rule(lines[at], '=') || !lines.get(at + 2).is_some_and(|line| rule(line, '-')) {
            continue;
        }
        let Some(name) = lines[at + 1].strip_prefix("FAIL: ").or_else(|| lines[at + 1].strip_prefix("ERROR: ")) else { continue };
        let end = (at + 3..ran_at).find(|&i| rule(lines[i], '=') || rule(lines[i], '-')).unwrap_or(ran_at);
        let body = &lines[at + 3..end];
        // The last frame that is not Python's own, and what follows the last one of all.
        let frames: Vec<usize> = (0..body.len()).filter(|&i| body[i].starts_with("  File \"")).collect();
        let place = frames.iter().rev().find_map(|&i| {
            let (file, rest) = body[i].strip_prefix("  File \"")?.split_once("\", line ")?;
            let line = rest.split(',').next()?;
            (!is_library(file)).then(|| format!("{file}:{line}"))
        });
        let said = frames.last().map_or(0, |&i| (i + 1..body.len()).find(|&j| !body[j].is_empty() && !body[j].starts_with(' ')).unwrap_or(body.len()));
        // One test can fail several times over, in subtests. A class whose set-up failed is no test.
        if !name.starts_with("setUp") && !name.starts_with("tearDown") {
            tests.insert(name.split(") (").next().unwrap_or(name).trim_end_matches(')'));
        }
        report.failures.push(Failure { name: name.into(), place, details: tidy(&body[said..]) });
    }
    report.passed = ran.saturating_sub(tests.len() + report.skipped + unexpected);
    Some(report)
}

fn is_library(file: &str) -> bool {
    let file = file.replace('\\', "/").to_ascii_lowercase();
    ["/lib/python", "/lib64/python", "/site-packages/", "/lib/unittest/", "<frozen"].iter().any(|part| file.contains(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARGO: &str = include_str!("test_summary/cargo.txt");
    const NODE: &str = include_str!("test_summary/node.txt");
    const NODE_LOAD: &str = include_str!("test_summary/node-load.txt");
    const UNITTEST: &str = include_str!("test_summary/unittest.txt");
    const UNITTEST_SUB: &str = include_str!("test_summary/unittest-sub.txt");

    /// The same with the line endings of Linux and of Windows, and in colour.
    fn read(command: &str, exit: i64, output: &str) -> Option<String> {
        let output = output.replace("\r\n", "\n");
        let said = summarise(command, Some(exit), &output, Path::new("/work"));
        assert_eq!(said, summarise(command, Some(exit), &output.replace('\n', "\r\n"), Path::new("/work")), "with CRLF");
        let coloured: String = output.lines().map(|line| format!("\x1b[31m{line}\x1b[0m\n")).collect();
        assert_eq!(said, summarise(command, Some(exit), &coloured, Path::new("/work")), "in colour");
        if let Some(said) = &said {
            assert!(said.chars().count() <= MAX_CHARS, "{}", said.chars().count());
        }
        said
    }

    #[test]
    fn cargo_failures_are_told_with_their_place() {
        assert_eq!(
            read("cargo test --no-fail-fast", 101, CARGO).unwrap(),
            "3 failed, 2 passed, 1 skipped\n\n\
             tests::adds_up\n  at src/lib.rs:6\n  assertion `left == right` failed: two prices\n    left: 4\n   right: 3\n\n\
             tests::empty\n  at src/lib.rs:8\n  assertion failed: total(&[]) == 0\n\n\
             tests::missing\n  Error: \"no basket\""
        );
    }

    #[test]
    fn node_failures_are_told_with_their_place() {
        assert_eq!(
            read("node --test", 1, NODE).unwrap(),
            "3 failed, 1 passed, 1 skipped\n\n\
             adds up\n  at shop.test.mjs:6\n  AssertionError [ERR_ASSERTION]: Expected values to be strictly equal:\n  4 !== 3\n\n\
             is empty\n  at shop.test.mjs:7\n  AssertionError [ERR_ASSERTION]: Expected values to be strictly deep-equal:\n  + actual - expected\n    {\n  +   sum: 1\n  -   sum: 0\n    }\n\n\
             throws\n  at shop.test.mjs:9\n  TypeError: no basket"
        );
        // `npm test` can start any runner: what it printed says which.
        let through_npm = format!("\n> shop@1.0.0 test\n> node --test\n\n{NODE}");
        assert_eq!(read("npm test", 1, &through_npm), read("node --test", 1, NODE));
    }

    #[test]
    fn unittest_failures_are_told_with_their_place() {
        assert_eq!(
            read("python3 -m unittest", 1, UNITTEST).unwrap(),
            "3 failed, 1 passed, 1 skipped\n\n\
             test_type (test_shop.Shop.test_type)\n  at test_shop.py:4\n  TypeError: 'NoneType' object is not iterable\n\n\
             test_empty (test_shop.Shop.test_empty)\n  at test_shop.py:11\n  AssertionError: 1 != 0 : an empty basket costs nothing\n\n\
             test_total (test_shop.Shop.test_total)\n  at test_shop.py:8\n  AssertionError: 4 != 3"
        );
        // Two failures of one test, a class that was not set up, and an expected failure.
        let said = read("python -m unittest", 1, UNITTEST_SUB).unwrap();
        assert!(said.starts_with("3 failed, 2 passed\n\nsetUpClass (test_sub.S)\n  at test_sub.py:14\n  RuntimeError: no database\n\ntest_many (test_sub.T.test_many) (i=1)"), "{said}");
    }

    #[test]
    fn a_pass_is_one_line() {
        let cargo = "running 2 tests\ntest a ... ok\n\ntest result: ok. 40 passed; 0 failed; 1 ignored; 0 measured; 3 filtered out; finished in 0.00s\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        assert_eq!(read("cargo test", 0, cargo).unwrap(), "42 passed, 1 skipped");
        let node = "✔ fine (1ms)\nℹ tests 1\nℹ suites 0\nℹ pass 1\nℹ fail 0\nℹ cancelled 0\nℹ skipped 0\nℹ todo 0\nℹ duration_ms 87\n";
        assert_eq!(read("npm test 2>&1", 0, node).unwrap(), "1 passed");
        assert_eq!(read("python3 -m unittest", 0, &format!(".\n{}\nRan 1 test in 0.000s\n\nOK\n", "-".repeat(70))).unwrap(), "1 passed");
        assert_eq!(read("python3 -m unittest", 0, "Ran 4 tests in 0.1s\n\nOK (skipped=1)\n").unwrap(), "3 passed, 1 skipped");
    }

    #[test]
    fn a_run_of_no_tests_says_so() {
        assert_eq!(read("cargo test nope", 0, "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 9 filtered out; finished in 0.00s\n").unwrap(), "0 passed. No test ran.");
        // Python calls that an error, so it is shown as it came.
        assert_eq!(read("python3 -m unittest", 5, "Ran 0 tests in 0.000s\n\nNO TESTS RAN\n"), None);
    }

    #[test]
    fn many_failures_are_cut_and_counted() {
        let block = |n: usize, said: &str| format!("---- tests::t{n} stdout ----\n\nthread 'tests::t{n}' panicked at src/lib.rs:{n}:5:\n{said}\n\n");
        let run = |said: &str| {
            let blocks: String = (1..=30).map(|n| block(n, said)).collect();
            format!("failures:\n\n{blocks}\nfailures:\n    tests::t1\n\ntest result: FAILED. 0 passed; 30 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n")
        };
        let short = read("cargo test", 101, &run("boom")).unwrap();
        assert!(short.contains("tests::t5\n") && !short.contains("tests::t6\n") && short.ends_with("25 more failed and are not shown."), "{short}");
        // Long ones: fewer, each with the start of what it said.
        let long = read("cargo test", 101, &run(&vec!["é".repeat(900); 40].join("\n"))).unwrap();
        assert!(long.contains("tests::t1\n  at src/lib.rs:1\n  éé") && long.ends_with("29 more failed and are not shown."), "{long}");
    }

    #[test]
    fn what_is_not_a_clear_test_run_is_left_to_the_end_of_the_output() {
        for command in ["cargo test | tail -5", "cargo test; echo done", "cd app && cargo test", "cargo test || true", "cargo test > log", "cargo build", "cat test.txt", "echo $(cargo test)"] {
            assert_eq!(read(command, 101, CARGO), None, "{command}");
        }
        for (command, exit, output) in [
            // The exit code and the words do not agree.
            ("cargo test", 0, CARGO),
            ("cargo test", 101, "test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"),
            // It did not compile, it is not there, or it is another runner.
            ("cargo test", 101, "error[E0425]: cannot find value `x` in this scope\nerror: could not compile `shop`\n"),
            ("npm test", 1, "npm error Missing script: \"test\"\n"),
            ("python3 -m pytest", 1, "/usr/bin/python3: No module named pytest\n"),
            ("npx ava", 1, "  1 test failed\n"),
            ("npm test", 1, ""),
            // A test file that does not load: why is further up.
            ("node --test", 1, NODE_LOAD),
            // Two runners in one script.
            ("npm test", 1, &format!("{NODE}{CARGO}")),
            // One of the programs crashed, so its tests are in no count.
            ("cargo test", 101, &format!("{CARGO}\n  process didn't exit successfully: `/work/target/x` (signal: 11, SIGSEGV: invalid memory reference)\n")),
        ] {
            assert_eq!(read(command, exit, output), None, "{command}: {output}");
        }
        assert_eq!(summarise("cargo test", None, CARGO, Path::new("/work")), None);
    }

    #[test]
    fn a_path_is_given_from_the_project() {
        assert_eq!(inside("/work/src/a.py:3", Path::new("/work")), "src/a.py:3");
        assert_eq!(inside("/work/src/a.py:3", Path::new("/work/")), "src/a.py:3");
        assert_eq!(inside("/workshop/a.py:3", Path::new("/work")), "/workshop/a.py:3");
        assert_eq!(inside("src\\a.rs:3", Path::new("/work")), "src/a.rs:3");
        assert_eq!(inside("é", Path::new("/work")), "é");
        assert_eq!(frame("      at T.<anonymous> (file:///C:/my%20app/a.mjs:6:32) {").unwrap(), "C:/my app/a.mjs:6");
        assert_eq!(frame("      at file:///work/a.mjs:6:32").unwrap(), "/work/a.mjs:6");
        assert_eq!(frame("      at Test.run (node:internal/test:1:2)"), None);
    }
}
