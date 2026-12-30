//! What a run did, held against the model saying it is done.
//!
//! A small model says "all tests passed" after running something that tests
//! nothing, or after the tests the task named went on failing. The record of
//! the run knows better. When it does not bear the model out, the answer says
//! so first. If the task is about tests, the model is told before that, and
//! may go on. Otherwise it is not: sent to run tests nobody asked about, a small
//! model goes on to "fix" whatever it finds failing.
//!
//! Only facts are used: which commands ran, how each ended, and whether a file
//! was changed after. Which commands are tests is read from their words, so a
//! runner with an unusual name is missed unless the task names it.

use std::collections::BTreeSet;

use crate::evidence::normalise_command;

struct Ran {
    /// As it was run, and with a trailing `| tail` and the like left out.
    shown: String,
    command: String,
    at: u32,
    exit: Option<i64>,
    timed_out: bool,
    /// It ended well, but shows no sign of having run a test.
    empty: bool,
    /// It ended well, but only because something after the tests did.
    hidden_failure: bool,
}

pub struct WorkCheck {
    task: String,
    clock: u32,
    ran: Vec<Ran>,
    changed: BTreeSet<String>,
    /// When a file that a test could depend on was last changed.
    last_change: Option<u32>,
}

/// Commands that name a test file without running it.
const NOT_RUNNERS: &[&str] = &[
    "awk", "cat", "cd", "chmod", "cp", "diff", "echo", "find", "git", "grep", "head", "less", "ls", "mkdir", "mv", "rg", "rm", "sed", "tail", "test",
    "touch", "tree", "wc", "which",
    // The same in PowerShell and Windows.
    "add-content", "copy-item", "dir", "findstr", "gc", "gci", "get-childitem", "get-content", "get-item", "move-item", "new-item", "out-file",
    "remove-item", "select-string", "set-content", "set-location", "sls", "test-path", "type", "where", "write-host", "write-output",
];
const TEST_WORDS: &[&str] =
    &["test", "tests", "unittest", "pytest", "jest", "vitest", "mocha", "ava", "rspec", "spec", "tox", "nox", "ctest", "phpunit", "nextest"];

fn is_test_command(command: &str) -> bool {
    command.split(['&', ';', '|', '\n']).any(|part| {
        runs_a_program(part)
            && part.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|word| TEST_WORDS.contains(&word))
    })
}

/// Whether a command starts something other than the usual file commands.
fn runs_a_program(command: &str) -> bool {
    let first = command.split_whitespace().find(|word| !word.contains('='));
    first.is_some_and(|program| !NOT_RUNNERS.contains(&program.rsplit('/').next().unwrap_or(program).to_ascii_lowercase().as_str()))
}

/// The command without what only changes how much it prints.
fn key(command: &str) -> String {
    let normal = normalise_command(command);
    normal.split(' ').filter(|word| !["-v", "-vv", "--verbose", "-q", "--quiet"].contains(word)).collect::<Vec<_>>().join(" ")
}

/// Whether the task names this command. One plain word, such as `make`, is
/// also an ordinary word, so it has to be a test runner.
fn is_named(task: &str, command: &str) -> bool {
    let part_of_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '/');
    runs_a_program(command)
        && (command.contains(' ') || is_test_command(command))
        && task.match_indices(command).any(|(at, _)| {
            !task[..at].chars().next_back().is_some_and(part_of_word) && !task[at + command.len()..].chars().next().is_some_and(part_of_word)
        })
}

/// A runner's own words for a failed test. Asked only when the exit code is
/// not the runner's, as in `npm test; echo done` or `npm test || true`.
fn shows_a_failure(output: &str) -> bool {
    output.lines().any(|line| {
        let line = line.trim();
        let words: Vec<&str> = line.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
        ["FAILED", "FAIL ", "FAIL:", "not ok "].iter().any(|start| line.starts_with(start))
            || words.windows(2).any(|pair| pair[1] == "failed" && pair[0].parse::<u32>().is_ok_and(|n| n > 0))
    })
}

fn no_runner(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    ["no module named pytest", "could not read package.json", "missing script:", "could not find `cargo.toml`"].iter().any(|sign| lower.contains(sign))
}

fn ran_no_test(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    output.trim().is_empty() || ["ran 0 tests", "no tests ran", "no tests found", "no test files found"].iter().any(|sign| lower.contains(sign))
}

fn is_prose(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [".md", ".txt", ".rst", ".adoc"].iter().any(|end| lower.ends_with(end))
}

impl WorkCheck {
    pub fn new(task: &str) -> Self {
        Self { task: key(task), clock: 0, ran: Vec::new(), changed: BTreeSet::new(), last_change: None }
    }

    pub fn changed(&mut self, path: &str) {
        self.clock += 1;
        self.changed.insert(path.trim_start_matches("./").to_string());
        if !is_prose(path) {
            self.last_change = Some(self.clock);
        }
    }

    pub fn ran(&mut self, command: &str, exit: Option<i64>, timed_out: bool, output: &str) {
        self.clock += 1;
        // The runner is not here: that says nothing about the work.
        if matches!(exit, Some(126 | 127)) || (exit != Some(0) && no_runner(output)) {
            return;
        }
        let normal = key(command);
        self.ran.retain(|ran| ran.command != normal);
        self.ran.push(Ran { shown: command.to_string(), command: normal, at: self.clock, exit, timed_out, empty: ran_no_test(output), hidden_failure: exit == Some(0) && command.contains(['|', ';', '\n']) && is_test_command(command) && shows_a_failure(output) });
    }

    /// Whether the task is about tests, or names a command to run.
    pub fn asked_for(&self) -> bool {
        self.task.to_ascii_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|word| TEST_WORDS.contains(&word))
            || self.ran.iter().any(|ran| is_named(&self.task, &ran.command))
    }

    pub fn changed_files(&self) -> &BTreeSet<String> {
        &self.changed
    }

    /// Moves on with every change and command, so a reply can be told from one after more work.
    pub fn clock(&self) -> u32 {
        self.clock
    }

    /// Why the run's record does not show the work to be done, or None when it does.
    /// A run that changed nothing is not judged: a failing test can be what it was asked to find.
    pub fn problem(&self) -> Option<String> {
        if self.changed.is_empty() {
            return None;
        }
        let since = self.last_change.unwrap_or(0);
        let named: Vec<&Ran> = self.ran.iter().filter(|ran| is_named(&self.task, &ran.command)).collect();
        // What the task asks for is what counts. Without it, any test since the last change does.
        let counts: Vec<&Ran> = if named.is_empty() {
            self.ran.iter().filter(|ran| ran.at > since && is_test_command(&ran.command)).collect()
        } else {
            named
        };
        if let Some(ran) = counts.iter().find(|ran| ran.at > since && (ran.timed_out || ran.exit != Some(0))) {
            let how = match (ran.timed_out, ran.exit) {
                (true, _) => "timed out".to_string(),
                (_, Some(code)) => format!("failed with exit code {code}"),
                _ => "did not end normally".to_string(),
            };
            return Some(format!("`{}` {how} the last time it ran", ran.shown));
        }
        if let Some(ran) = counts.iter().find(|ran| ran.hidden_failure) {
            return Some(format!("`{}` showed failing tests the last time it ran", ran.shown));
        }
        if let Some(ran) = counts.iter().find(|ran| ran.at < since) {
            return Some(format!("`{}` was not run again after the last change", ran.shown));
        }
        if counts.is_empty() {
            return self.last_change.map(|_| "no test was run after the last change".to_string());
        }
        let nothing_ran = counts.iter().all(|ran| ran.empty && is_test_command(&ran.command));
        nothing_ran.then(|| format!("`{}` ended without an error but shows no sign of having run a test", counts[0].shown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK: &str = "Fix the code and make all tests pass. Run them with: python3 -m unittest";

    fn after(task: &str, steps: &[(&str, i64, &str)]) -> Option<String> {
        let mut check = WorkCheck::new(task);
        for (what, exit, output) in steps {
            match what.strip_prefix("edit ") {
                Some(path) => check.changed(path),
                None => check.ran(what, Some(*exit), false, output),
            }
        }
        check.problem()
    }

    /// The run this is for: the named tests failed, and a file with no runner in it "passed".
    #[test]
    fn the_tests_the_task_names_are_the_ones_that_count() {
        let edit = ("edit shop/utils.py", 0, "");
        let run = "python3 -m unittest";
        let said = after(TASK, &[(run, 1, "FAILED"), edit, (run, 1, "FAILED"), ("python3 tests/test_shop.py", 0, "")]);
        assert_eq!(said.as_deref(), Some("`python3 -m unittest` failed with exit code 1 the last time it ran"));
        let said = after(TASK, &[(run, 1, "FAILED"), edit, ("python3 tests/test_shop.py", 0, "ok")]);
        assert_eq!(said.as_deref(), Some("`python3 -m unittest` was not run again after the last change"));
        assert_eq!(after(TASK, &[(run, 1, "FAILED"), edit, ("python3 -m unittest 2>&1 | tail -5", 0, "OK")]), None);
    }

    #[test]
    fn without_a_named_command_any_test_since_the_last_change_counts() {
        let edit = ("edit src/a.js", 0, "");
        let task = "Fix the rounding.";
        assert_eq!(after(task, &[("npm test", 1, "FAIL"), edit, ("npm test", 0, "4 passed")]), None);
        // An earlier failure of a narrower command is past.
        assert_eq!(after(task, &[("npm test -- a", 1, "FAIL"), edit, ("npm test", 0, "4 passed")]), None);
        assert!(after(task, &[edit, ("cd app && npm test", 1, "FAIL")]).unwrap().contains("exit code 1"));
        assert_eq!(after(task, &[edit]).as_deref(), Some("no test was run after the last change"));
        // Reading a test is not running it, and a runner that is not installed says nothing.
        assert_eq!(after(task, &[edit, ("cat tests/a.js", 0, "x"), ("pytest", 127, "not found")]).as_deref(), Some("no test was run after the last change"));
        assert!(after(task, &[edit, ("python3 tests/test_a.py", 0, "")]).unwrap().contains("no sign of having run a test"));
        assert!(after(task, &[edit, ("python3 -m unittest", 0, "Ran 0 tests in 0.000s\n\nOK")]).unwrap().contains("no sign"));
    }

    #[test]
    fn a_runner_that_is_not_there_is_not_a_failing_test() {
        let said = after("Add type hints.", &[("edit a.py", 0, ""), ("npm test", 254, "npm error enoent Could not read package.json: Error: ENOENT")]);
        assert_eq!(said.as_deref(), Some("no test was run after the last change"));
        assert!(WorkCheck::new(TASK).asked_for() && WorkCheck::new("Write a test for it").asked_for());
        assert!(!WorkCheck::new("Add type hints to the latest functions.").asked_for());
    }

    #[test]
    fn an_ordinary_word_of_the_task_is_not_a_command_it_names() {
        let edit = ("edit a.py", 0, "");
        let task = "Use the tools to make all tests pass, see cat notes.txt";
        let pass = ("pytest -q", 0, "3 passed");
        assert_eq!(after(task, &[("ls", 0, "a"), ("make", 2, "no rule"), ("cat notes.txt", 1, ""), edit, pass]), None);
        // How much it prints does not make it another command.
        assert_eq!(after(TASK, &[("python3 -m unittest", 1, "FAILED"), edit, ("python3 -m unittest -v", 0, "OK")]), None);
    }

    #[test]
    fn a_failure_hidden_behind_another_command_is_seen() {
        let edit = ("edit a.py", 0, "");
        assert!(after(TASK, &[edit, ("python3 -m unittest 2>&1 | tail -3", 0, "Ran 2 tests\n\nFAILED (failures=1)")]).unwrap().contains("showed failing tests"));
        assert!(after("Fix it", &[edit, ("npx jest; echo done", 0, "Tests: 1 failed, 3 passed\ndone")]).unwrap().contains("showed failing tests"));
        assert_eq!(after("Fix it", &[edit, ("cargo test | tail -2", 0, "test result: ok. 4 passed; 0 failed")]), None);
    }

    #[test]
    fn what_needs_no_test_is_left_alone() {
        assert_eq!(after("Why does it fail?", &[("npm test", 1, "FAIL")]), None, "nothing was changed");
        assert_eq!(after("Write a README.", &[("edit README.md", 0, "")]), None);
        assert_eq!(after(TASK, &[("edit a.py", 0, ""), ("python3 -m unittest", 0, "OK"), ("edit README.md", 0, "")]), None);
    }
}
