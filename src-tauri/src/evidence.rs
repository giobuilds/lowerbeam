//! Test evidence: what a run's command output shows, read against the record.
//!
//! A green suite after an edit proves less than it looks. Failures that were
//! there before the run began are not the run's, and a pass that came from
//! editing the tests is not a pass. The verification is the last command after
//! the last edit; the baseline is the same command before any edit, from the
//! run's own record or from one rerun on a copy of the project as it was.
//! Failure lines are matched by a heuristic over common runners' vocabulary and
//! compared as sets; that is stated in the panel, and the outputs are kept.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const FAILURE_WORDS: &[&str] = &["FAIL", "FAILED", "FAILURE", "ERROR", "Error", "error", "AssertionError", "not ok", "Traceback", "panic"];

/// A file a test runner would treat as a test, by the conventions most runners share.
pub fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let in_test_dir = ["tests/", "test/", "__tests__/", "specs/", "spec/", "testdata/", "fixtures/"]
        .iter()
        .any(|dir| lower.starts_with(dir) || lower.contains(&format!("/{dir}")));
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower_name = name.to_ascii_lowercase();
    let js_test = [".test.", ".spec."].iter().any(|mark| {
        lower_name.rfind(mark).is_some_and(|at| {
            let ext = &lower_name[at + mark.len()..];
            ["js", "jsx", "ts", "tsx", "mjs", "cjs", "mts", "cts"].contains(&ext)
        })
    });
    let py_test = name.starts_with("test_") && name.ends_with(".py");
    let suffix_test = ["go", "py", "rb", "rs", "c", "cc", "cpp"].iter().any(|ext| name.ends_with(&format!("_test.{ext}")));
    let rb_spec = name.ends_with("spec.rb") && name.len() > 7 && matches!(name.as_bytes()[name.len() - 8], b'.' | b'_' | b'-');
    in_test_dir || js_test || py_test || suffix_test || rb_spec
}

fn looks_like_failure(line: &str) -> bool {
    if ['✗', '✖', '✘'].iter().any(|mark| line.contains(*mark)) {
        return true;
    }
    let bytes = line.as_bytes();
    FAILURE_WORDS.iter().any(|word| {
        line.match_indices(word).any(|(at, _)| {
            let before = at.checked_sub(1).map(|i| bytes[i]);
            let after = bytes.get(at + word.len()).copied();
            !before.is_some_and(|b| b.is_ascii_alphabetic()) && !after.is_some_and(|b| b.is_ascii_alphabetic())
        })
    })
}

pub fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `[12:03:04.5] ` at the start of a line.
fn strip_stamp(line: &str) -> &str {
    let body = line.strip_prefix('[').unwrap_or(line);
    let digits = |s: &str| s.chars().take_while(char::is_ascii_digit).count();
    let h = digits(body);
    if !(1..=2).contains(&h) || body.as_bytes().get(h) != Some(&b':') {
        return line;
    }
    let rest = &body[h + 1..];
    if digits(rest) != 2 || rest.as_bytes().get(2) != Some(&b':') || digits(&rest[3..]) != 2 {
        return line;
    }
    let mut end = &rest[5..];
    if let Some(fraction) = end.strip_prefix('.') {
        end = &fraction[digits(fraction)..];
    }
    end.strip_prefix(']').unwrap_or(end).trim_start()
}

/// ` (12 ms)` or ` 1.5s` at the end of a line.
fn strip_timing(line: &str) -> &str {
    let trimmed = line.strip_suffix(')').unwrap_or(line);
    let Some(unit) = trimmed.strip_suffix('s') else { return line };
    let unit = unit.strip_suffix('m').unwrap_or(unit).trim_end();
    let number_start = unit.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').len();
    if number_start == unit.len() || !unit[number_start..].starts_with(|c: char| c.is_ascii_digit()) {
        return line;
    }
    let head = &unit[..number_start];
    if head.ends_with(|c: char| c.is_ascii_alphanumeric()) {
        return line;
    }
    let head = head.strip_suffix('(').unwrap_or(head);
    head.trim_end()
}

/// The lines of a command's output that look like failures, normalised so runs compare.
pub fn failure_lines(output: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in output.lines() {
        let clean = strip_ansi(raw);
        let line = strip_timing(strip_stamp(&clean)).split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() || !looks_like_failure(&line) {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        // Summary counts are not failures: "0 errors", "no failures".
        if ["0 error", "no error", "0 failure", "no failure"].iter().any(|start| lower.starts_with(start)) {
            continue;
        }
        if seen.insert(line.clone()) {
            out.push(line);
        }
    }
    out
}

/// What is new after, what was already there, and what went away.
pub fn classify_failures(before: &[String], after: &[String]) -> Value {
    let b: HashSet<&String> = before.iter().collect();
    let a: HashSet<&String> = after.iter().collect();
    json!({
        "newFailures": after.iter().filter(|l| !b.contains(l)).collect::<Vec<_>>(),
        "preexisting": after.iter().filter(|l| b.contains(l)).collect::<Vec<_>>(),
        "fixed": before.iter().filter(|l| !a.contains(l)).collect::<Vec<_>>()
    })
}

/// A trailing `| head -50`, `2>&1 | tail -30` or PowerShell's `| Select-Object -Last 30`
/// does not make it a different test run.
pub fn same_command(a: &str, b: &str) -> bool {
    normalise_command(a) == normalise_command(b)
}

pub(crate) fn normalise_command(command: &str) -> String {
    let mut text = command.trim_end().to_string();
    if let Some(pipe) = text.rfind('|') {
        let tail = text[pipe + 1..].trim().to_ascii_lowercase();
        let words: Vec<&str> = tail.split_whitespace().collect();
        let shortens = match words[..] {
            ["select-object" | "select", "-first" | "-last", count] => count.parse::<u32>().is_ok(),
            [first, ..] => (first.starts_with("head") || first.starts_with("tail")) && !first[4..].starts_with(|c: char| c.is_alphanumeric()),
            [] => false,
        };
        if shortens {
            text.truncate(pipe);
            text = text.trim_end().to_string();
        }
    }
    if let Some(stripped) = text.strip_suffix("2>&1") {
        text = stripped.trim_end().to_string();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn command_evidence(event: &Value, output: Option<&String>) -> Value {
    json!({
        "command": event.get("command").and_then(Value::as_str).unwrap_or(""),
        "exitCode": event.get("exitCode").cloned().unwrap_or(Value::Null),
        "timedOut": event.get("timedOut").and_then(Value::as_bool).unwrap_or(false),
        "failures": output.map(|o| failure_lines(o)).unwrap_or_default(),
        "outputAvailable": output.is_some()
    })
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().map(|items| items.iter().filter_map(|i| i.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// The evidence a run's record holds. `outputs` is keyed by the command's
/// position among the run's commands, from 1; a missing key means the
/// output was not kept.
pub fn evidence_from(events: &[Value], outputs: &HashMap<usize, String>, changed: &[String]) -> Value {
    let mut calls: HashMap<&str, &str> = HashMap::new();
    let mut commands: Vec<(usize, u64, &Value)> = Vec::new();
    let (mut first_edit, mut last_edit) = (None::<u64>, None::<u64>);
    for event in events {
        let seq = event.get("seq").and_then(Value::as_u64).unwrap_or(0);
        match event.get("type").and_then(Value::as_str) {
            Some("tool.call") => {
                if let (Some(id), Some(name)) = (event.get("callId").and_then(Value::as_str), event.get("name").and_then(Value::as_str)) {
                    calls.insert(id, name);
                }
            }
            Some("tool.result") if event.get("ok").and_then(Value::as_bool) == Some(true) => {
                let name = event.get("callId").and_then(Value::as_str).and_then(|id| calls.get(id)).copied();
                if matches!(name, Some("edit_file" | "write_file")) {
                    first_edit.get_or_insert(seq);
                    last_edit = Some(seq);
                }
            }
            Some("command.finished") => commands.push((commands.len() + 1, seq, event)),
            _ => {}
        }
    }
    let test_files: Vec<&String> = changed.iter().filter(|p| is_test_path(p)).collect();
    let empty = json!({
        "edited": last_edit.is_some(), "verification": null, "baseline": null,
        "newFailures": [], "preexisting": [], "fixed": [], "testFilesChanged": test_files, "drifted": []
    });
    let (Some(first), Some(last)) = (first_edit, last_edit) else { return empty };
    let Some(&(index, _, after)) = commands.iter().rev().find(|(_, seq, _)| *seq > last) else { return empty };
    let verification = command_evidence(after, outputs.get(&index));
    let command = after.get("command").and_then(Value::as_str).unwrap_or("");
    let before = commands
        .iter()
        .rev()
        .find(|(_, seq, event)| *seq < first && same_command(event.get("command").and_then(Value::as_str).unwrap_or(""), command));
    let baseline = before.map(|&(i, _, event)| {
        let mut evidence = command_evidence(event, outputs.get(&i));
        evidence["source"] = json!("record");
        evidence
    });
    let classes = match &baseline {
        Some(b) if b["outputAvailable"] == true && verification["outputAvailable"] == true => classify_failures(&strings(&b["failures"]), &strings(&verification["failures"])),
        _ => json!({ "newFailures": [], "preexisting": [], "fixed": [] }),
    };
    json!({
        "edited": true, "verification": verification, "baseline": baseline,
        "newFailures": classes["newFailures"], "preexisting": classes["preexisting"], "fixed": classes["fixed"],
        "testFilesChanged": test_files, "drifted": []
    })
}

/// The evidence with a baseline rerun in place of whatever the record had.
pub fn with_rerun(mut evidence: Value, rerun: &Value) -> Value {
    let output = rerun.get("output").and_then(Value::as_str).unwrap_or("");
    let failures = failure_lines(output);
    let baseline = json!({
        "command": rerun.get("command").cloned().unwrap_or(Value::Null),
        "exitCode": rerun.get("exitCode").cloned().unwrap_or(Value::Null),
        "timedOut": rerun.get("timedOut").and_then(Value::as_bool).unwrap_or(false),
        "failures": failures,
        "outputAvailable": true,
        "source": "rerun"
    });
    let classes = if evidence["verification"]["outputAvailable"] == true {
        classify_failures(&failures, &strings(&evidence["verification"]["failures"]))
    } else {
        json!({ "newFailures": [], "preexisting": [], "fixed": [] })
    };
    evidence["baseline"] = baseline;
    evidence["newFailures"] = classes["newFailures"].clone();
    evidence["preexisting"] = classes["preexisting"].clone();
    evidence["fixed"] = classes["fixed"].clone();
    evidence["drifted"] = rerun.get("drifted").cloned().unwrap_or(json!([]));
    evidence
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_files_are_recognised_by_the_usual_conventions() {
        for path in ["tests/a.rs", "src/__tests__/x.js", "a.test.ts", "b.spec.tsx", "pkg/test_util.py", "x_test.go", "lib/thing_spec.rb", "testdata/in.txt"] {
            assert!(is_test_path(path), "{path}");
        }
        for path in ["src/main.rs", "contest.py", "latest/a.js", "a.test.md"] {
            assert!(!is_test_path(path), "{path}");
        }
    }

    #[test]
    fn failure_lines_are_normalised_and_summaries_are_not_failures() {
        let output = "\x1b[31mFAIL\x1b[0m src/a.test.ts (12 ms)\n[10:01:02] FAIL src/a.test.ts\nok 1 passes\nnot ok 2 adds\n0 errors\nterror is a word\npanicked at src/lib.rs\n✗ checks bounds  1.5s\n";
        assert_eq!(failure_lines(output), vec!["FAIL src/a.test.ts", "not ok 2 adds", "✗ checks bounds"]);
        let runner = "  ok   unit/url  8 assertions\n FAIL  unit/command\n\x1b[31mAssertionError [ERR_ASSERTION]: Expected values to be strictly equal\x1b[0m\n[12:00:01] error: something broke (12ms)\n20 suites, 331 assertions passed\n0 errors\nno failures\nerrors were logged\n FAIL  unit/command";
        assert_eq!(
            failure_lines(runner),
            vec!["FAIL unit/command", "AssertionError [ERR_ASSERTION]: Expected values to be strictly equal", "error: something broke"]
        );
        assert!(failure_lines("").is_empty());
    }

    #[test]
    fn a_trailing_head_or_tail_is_the_same_command() {
        assert!(same_command("npm test 2>&1 | tail -30", "npm  test"));
        assert!(same_command("cargo test | head -50", "cargo test"));
        assert!(same_command("npm test 2>&1 | Select-Object -Last 30", "npm test"));
        assert!(!same_command("npm test | Select-Object Name", "npm test"));
        assert!(!same_command("cargo test | grep x", "cargo test"));
    }

    fn events() -> Vec<Value> {
        vec![
            json!({ "type": "command.finished", "seq": 1, "command": "npm test", "exitCode": 1, "timedOut": false }),
            json!({ "type": "tool.call", "seq": 2, "callId": "c1", "name": "edit_file" }),
            json!({ "type": "tool.result", "seq": 3, "callId": "c1", "ok": true }),
            json!({ "type": "command.finished", "seq": 4, "command": "npm test 2>&1 | tail -40", "exitCode": 1, "timedOut": false }),
        ]
    }

    #[test]
    fn the_runs_own_failures_are_told_from_those_that_were_already_there() {
        let outputs = HashMap::from([(1, "FAIL old one\nFAIL fixed one\n".to_string()), (2, "FAIL old one\nFAIL new one\n".to_string())]);
        let e = evidence_from(&events(), &outputs, &["src/a.ts".into(), "src/a.test.ts".into()]);
        assert_eq!(e["edited"], true);
        assert_eq!(e["baseline"]["source"], "record");
        assert_eq!(e["newFailures"], json!(["FAIL new one"]));
        assert_eq!(e["preexisting"], json!(["FAIL old one"]));
        assert_eq!(e["fixed"], json!(["FAIL fixed one"]));
        assert_eq!(e["testFilesChanged"], json!(["src/a.test.ts"]));
    }

    #[test]
    fn nothing_run_after_the_edit_is_nothing_to_verify_and_a_rerun_replaces_the_baseline() {
        let mut only_before = events();
        only_before.pop();
        let e = evidence_from(&only_before, &HashMap::new(), &[]);
        assert_eq!((e["edited"].as_bool(), e["verification"].is_null()), (Some(true), true));

        let mut no_baseline = events();
        no_baseline.remove(0);
        let outputs = HashMap::from([(1, "FAIL a\nFAIL b\n".to_string())]);
        let e = evidence_from(&no_baseline, &outputs, &[]);
        assert!(e["baseline"].is_null());
        let rerun = json!({ "command": "npm test", "exitCode": 1, "timedOut": false, "output": "FAIL a\n", "drifted": ["src/x.ts"] });
        let e = with_rerun(e, &rerun);
        assert_eq!(e["baseline"]["source"], "rerun");
        assert_eq!(e["newFailures"], json!(["FAIL b"]));
        assert_eq!(e["preexisting"], json!(["FAIL a"]));
        assert_eq!(e["drifted"], json!(["src/x.ts"]));
    }
}
