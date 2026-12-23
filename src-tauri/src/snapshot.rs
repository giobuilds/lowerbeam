//! A compaction record for a coding run that is a snapshot, not a vague summary.
//!
//! The first two messages and a share of the newest turns stay verbatim. An
//! earlier snapshot's constraints are kept. Files and commands are taken
//! from the journal, not from the model. A snapshot with no goal, or no
//! smaller than the turns it replaces, is refused.
//!
//! The idea is Gemini CLI's chat compression and OpenHands' summarizing
//! condenser. This is a new implementation.

use crate::repo_map::estimate_tokens;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Compact once the next request would use this much of the window.
pub const SNAPSHOT_TRIGGER_SHARE: f64 = 0.5;
/// The newest share of turns left verbatim, besides the first two messages.
pub const SNAPSHOT_KEEP_SHARE: f64 = 0.3;

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotFile {
    pub path: String,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotCommand {
    pub command: String,
    pub exit_code: Option<i64>,
    pub passed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunSnapshot {
    pub goal: String,
    pub constraints: Vec<String>,
    pub decisions: Vec<String>,
    pub files_changed: Vec<SnapshotFile>,
    pub commands: Vec<SnapshotCommand>,
    pub open_questions: Vec<String>,
    pub next_step: String,
}

pub fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "goal": { "type": "string" },
            "constraints": { "type": "array", "items": { "type": "string" } },
            "decisions": { "type": "array", "items": { "type": "string" } },
            "filesChanged": {
                "type": "array",
                "items": { "type": "object", "properties": { "path": { "type": "string" }, "sha256": { "type": "string" } }, "required": ["path"] }
            },
            "commands": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": { "command": { "type": "string" }, "exitCode": { "type": "number" }, "passed": { "type": "boolean" } },
                    "required": ["command", "passed"]
                }
            },
            "openQuestions": { "type": "array", "items": { "type": "string" } },
            "nextStep": { "type": "string" }
        },
        "required": ["goal", "constraints", "decisions", "filesChanged", "commands", "openQuestions", "nextStep"]
    })
}

fn listed(items: &[String], empty: &str, label: &str) -> String {
    if items.is_empty() {
        format!("{label}: {empty}.")
    } else {
        format!("{label}: {}.", items.join("; "))
    }
}

pub fn render(snapshot: &RunSnapshot) -> String {
    let files: Vec<String> = snapshot
        .files_changed
        .iter()
        .map(|file| match &file.sha256 {
            Some(hash) => format!("{} ({})", file.path, hash.chars().take(12).collect::<String>()),
            None => file.path.clone(),
        })
        .collect();
    let commands: Vec<String> = snapshot
        .commands
        .iter()
        .map(|command| {
            let result = if command.passed {
                "passed".to_string()
            } else {
                format!("exit {}", command.exit_code.map(|code| code.to_string()).unwrap_or_else(|| "?".into()))
            };
            format!("`{}` → {result}", command.command)
        })
        .collect();
    [
        "Snapshot of this run. It replaces the turns it names; the first message and the newest turns are still above and below.".to_string(),
        format!("Goal: {}", snapshot.goal),
        listed(&snapshot.constraints, "none", "Constraints"),
        listed(&snapshot.decisions, "none yet", "Decisions"),
        listed(&files, "none", "Files changed"),
        listed(&commands, "none", "Commands"),
        listed(&snapshot.open_questions, "none", "Open questions"),
        format!("Next step: {}", snapshot.next_step),
    ]
    .join("\n")
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|item| item.as_str().map(str::to_string)).collect()
}

/// The model's reply, if it is the shape asked for.
pub fn parse(value: &Value) -> Option<RunSnapshot> {
    let record = value.as_object()?;
    let goal = record.get("goal")?.as_str()?.trim().to_string();
    let next_step = record.get("nextStep")?.as_str()?.trim().to_string();
    let constraints = strings(record.get("constraints")?)?;
    let decisions = strings(record.get("decisions")?)?;
    let open_questions = strings(record.get("openQuestions")?)?;
    let mut files_changed = Vec::new();
    for item in record.get("filesChanged")?.as_array()? {
        let path = item.get("path")?.as_str()?;
        if path.is_empty() {
            return None;
        }
        files_changed.push(SnapshotFile { path: path.into(), sha256: item.get("sha256").and_then(Value::as_str).map(str::to_string) });
    }
    let mut commands = Vec::new();
    for item in record.get("commands")?.as_array()? {
        commands.push(SnapshotCommand {
            command: item.get("command")?.as_str()?.to_string(),
            exit_code: item.get("exitCode").and_then(Value::as_f64).map(|code| code as i64),
            passed: item.get("passed")?.as_bool()?,
        });
    }
    Some(RunSnapshot { goal, constraints, decisions, files_changed, commands, open_questions, next_step })
}

/// Carry every earlier constraint forward. A later snapshot may add
/// constraints; it may not drop one.
pub fn merge_constraints(previous: Option<&RunSnapshot>, next: RunSnapshot) -> RunSnapshot {
    let Some(previous) = previous else { return next };
    let mut constraints = previous.constraints.clone();
    for constraint in &next.constraints {
        if !constraints.contains(constraint) {
            constraints.push(constraint.clone());
        }
    }
    RunSnapshot { constraints, ..next }
}

/// Files and commands as the journal recorded them, which win over the
/// model. A hash only comes from an apply the journal recorded.
pub fn facts_from_journal(events: &[Value]) -> (Vec<SnapshotFile>, Vec<SnapshotCommand>) {
    let mut calls: HashMap<&str, &Value> = HashMap::new();
    let mut applied: HashMap<String, String> = HashMap::new();
    let mut paths: Vec<String> = Vec::new();
    let mut commands = Vec::new();
    for event in events {
        match event.get("type").and_then(Value::as_str) {
            Some("tool.call") => {
                if let Some(id) = event.get("callId").and_then(Value::as_str) {
                    calls.insert(id, event);
                }
            }
            Some("applied") => {
                for file in event.get("files").and_then(Value::as_array).into_iter().flatten() {
                    if let (Some(path), Some(hash)) = (file.get("path").and_then(Value::as_str), file.get("sha256").and_then(Value::as_str)) {
                        applied.insert(path.into(), hash.into());
                    }
                }
            }
            Some("tool.result") if event.get("ok").and_then(Value::as_bool) == Some(true) => {
                let Some(call) = event.get("callId").and_then(Value::as_str).and_then(|id| calls.get(id)) else { continue };
                let name = call.get("name").and_then(Value::as_str).unwrap_or("");
                if name != "edit_file" && name != "write_file" {
                    continue;
                }
                let path = call.pointer("/args/path").and_then(Value::as_str).unwrap_or("");
                if !path.is_empty() && !paths.iter().any(|p| p == path) {
                    paths.push(path.into());
                }
            }
            Some("command.finished") => {
                let exit_code = event.get("exitCode").and_then(Value::as_i64);
                let timed_out = event.get("timedOut").and_then(Value::as_bool).unwrap_or(false);
                commands.push(SnapshotCommand {
                    command: event.get("command").and_then(Value::as_str).unwrap_or("").into(),
                    exit_code,
                    passed: exit_code == Some(0) && !timed_out,
                });
            }
            _ => {}
        }
    }
    let files = paths.into_iter().map(|path| SnapshotFile { sha256: applied.get(&path).cloned(), path }).collect();
    (files, commands)
}

/// Accept a snapshot only when it can stand in for the turns: corrected
/// from the journal, with a goal, and smaller than what it replaces.
pub fn accept(proposed: Option<RunSnapshot>, previous: Option<&RunSnapshot>, events: &[Value], replaced: &str) -> Result<RunSnapshot, String> {
    let proposed = proposed.ok_or("The snapshot was not the shape asked for.")?;
    let merged = merge_constraints(previous, proposed);
    let (files_changed, commands) = facts_from_journal(events);
    let snapshot = RunSnapshot { files_changed, commands, ..merged };
    if snapshot.goal.is_empty() {
        return Err("The snapshot had no goal.".into());
    }
    if estimate_tokens(&render(&snapshot)) >= estimate_tokens(replaced) {
        return Err("The snapshot was no smaller than the turns it would replace.".into());
    }
    Ok(snapshot)
}

/// The first two messages (system and task), plus the newest share of the
/// turns after them. The kept tail does not open on a tool result whose call
/// was dropped: the cut moves back to include that call.
pub fn kept_turn_indexes(turns: &[Value], keep_share: f64) -> Vec<usize> {
    let count = turns.len();
    if count <= 2 {
        return (0..count).collect();
    }
    let body = count - 2;
    let keep = ((body as f64 * keep_share).ceil() as usize).max(1);
    let mut start = count - keep;
    while start > 2 && turns[start].get("role").and_then(Value::as_str) == Some("tool") {
        start -= 1;
    }
    let mut kept = vec![0, 1];
    kept.extend((start.max(2))..count);
    kept
}

/// The text of the turns a snapshot would replace, as the size check reads it.
pub fn replaced_text(turns: &[Value], kept: &[usize]) -> String {
    turns
        .iter()
        .enumerate()
        .filter(|(index, _)| !kept.contains(index))
        .map(|(_, turn)| {
            let content = turn.get("content").and_then(Value::as_str).unwrap_or("");
            let calls = turn.get("tool_calls").map(|calls| calls.to_string()).unwrap_or_default();
            format!("{content}{calls}")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the model is asked, in the JSON schema the snapshot requires.
pub fn prompt(previous: Option<&RunSnapshot>, replaced: &str) -> String {
    let mut parts = vec!["Write a snapshot of the run so far. Keep every constraint that still holds.".to_string()];
    if let Some(previous) = previous {
        parts.push(format!("Earlier snapshot:\n{}", render(previous)));
    }
    parts.push("Turns to replace:".into());
    parts.push(replaced.into());
    parts.join("\n\n")
}

/// A share setting as given, or its default when it is missing or out of range.
pub fn share_or(value: Option<f64>, default: f64) -> f64 {
    value.filter(|v| v.is_finite() && (0.05..=0.95).contains(v)).unwrap_or(default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proposed(goal: &str) -> Value {
        json!({
            "goal": goal,
            "constraints": ["keep the API"],
            "decisions": ["use a map"],
            "filesChanged": [{ "path": "invented.rs", "sha256": "abc" }],
            "commands": [{ "command": "made up", "passed": true }],
            "openQuestions": [],
            "nextStep": "run the tests"
        })
    }

    #[test]
    fn a_reply_of_the_wrong_shape_is_not_a_snapshot() {
        assert!(parse(&proposed("fix it")).is_some());
        assert!(parse(&json!({ "goal": "x" })).is_none());
        assert!(parse(&json!("text")).is_none());
        let mut bad = proposed("x");
        bad["filesChanged"] = json!([{ "path": "" }]);
        assert!(parse(&bad).is_none());
    }

    #[test]
    fn files_and_commands_come_from_the_journal_not_the_model() {
        let events = vec![
            json!({ "type": "tool.call", "callId": "1", "name": "edit_file", "args": { "path": "src/a.rs" } }),
            json!({ "type": "tool.result", "callId": "1", "ok": true }),
            json!({ "type": "tool.call", "callId": "2", "name": "edit_file", "args": { "path": "src/refused.rs" } }),
            json!({ "type": "tool.result", "callId": "2", "ok": false }),
            json!({ "type": "tool.call", "callId": "3", "name": "read", "args": { "path": "src/b.rs" } }),
            json!({ "type": "tool.result", "callId": "3", "ok": true }),
            json!({ "type": "command.finished", "command": "cargo test", "exitCode": 101, "timedOut": false }),
            json!({ "type": "command.finished", "command": "cargo test", "exitCode": 0, "timedOut": false }),
        ];
        let replaced = "x".repeat(5000);
        let snapshot = accept(parse(&proposed("fix it")), None, &events, &replaced).unwrap();
        assert_eq!(snapshot.files_changed, vec![SnapshotFile { path: "src/a.rs".into(), sha256: None }]);
        assert_eq!(snapshot.commands.len(), 2);
        assert!(!snapshot.commands[0].passed && snapshot.commands[1].passed);
        let text = render(&snapshot);
        assert!(text.contains("`cargo test` → exit 101") && !text.contains("invented"), "{text}");
    }

    #[test]
    fn no_goal_no_shape_or_no_saving_is_refused() {
        let replaced = "x".repeat(5000);
        assert!(accept(None, None, &[], &replaced).unwrap_err().contains("shape"));
        assert!(accept(parse(&proposed("   ")), None, &[], &replaced).unwrap_err().contains("no goal"));
        assert!(accept(parse(&proposed("fix it")), None, &[], "short").unwrap_err().contains("no smaller"));
    }

    #[test]
    fn an_earlier_constraint_is_never_dropped() {
        let first = accept(parse(&proposed("fix it")), None, &[], &"x".repeat(5000)).unwrap();
        let mut later = proposed("fix it");
        later["constraints"] = json!(["no new deps"]);
        let second = accept(parse(&later), Some(&first), &[], &"x".repeat(5000)).unwrap();
        assert_eq!(second.constraints, vec!["keep the API".to_string(), "no new deps".to_string()]);
    }

    #[test]
    fn the_kept_tail_never_opens_on_an_orphaned_tool_result() {
        let turn = |role: &str| json!({ "role": role, "content": role });
        let turns: Vec<Value> = ["system", "user", "assistant", "tool", "assistant", "tool", "tool", "assistant", "tool", "tool"]
            .iter()
            .map(|role| turn(role))
            .collect();
        let kept = kept_turn_indexes(&turns, 0.3);
        assert_eq!(&kept[..2], &[0, 1]);
        let first_tail = kept[2];
        assert_eq!(turns[first_tail]["role"], "assistant", "{kept:?}");
        assert_eq!(*kept.last().unwrap(), turns.len() - 1);
        assert_eq!(kept_turn_indexes(&turns[..2], 0.3), vec![0, 1]);
    }

    #[test]
    fn shares_out_of_range_fall_back_to_the_default() {
        assert_eq!(share_or(Some(0.4), SNAPSHOT_TRIGGER_SHARE), 0.4);
        assert_eq!(share_or(Some(1.5), SNAPSHOT_TRIGGER_SHARE), SNAPSHOT_TRIGGER_SHARE);
        assert_eq!(share_or(None, SNAPSHOT_KEEP_SHARE), SNAPSHOT_KEEP_SHARE);
    }
}
