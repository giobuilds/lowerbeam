//! Stop a coding run that repeats itself.
//!
//! The same call with the same result is nudged once and stopped the next
//! time. The same error three times in a row stops the run even when the
//! arguments differ, and so does the same stretch of prose. A successful
//! write clears the count for that path: the file changed, so the next
//! read is a new question.
//!
//! The idea is the one in Gemini CLI's loop detection, OpenHands' stuck
//! detector and Goose's tool monitor. This is a new implementation.

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// The second identical call and result is a note, not a stop.
pub const REPEAT_NUDGE_AT: u32 = 2;
/// The third identical call and result ends the run.
pub const REPEAT_STOP_AT: u32 = 3;
/// The same error text, this many times in a row, ends the run.
pub const REPEAT_ERROR_STREAK: u32 = 3;
/// A stretch of prose at least this long, seen this many times, ends the run.
pub const REPEAT_TEXT_CHARS: usize = 200;
pub const REPEAT_TEXT_TIMES: u32 = 3;
/// How many replies the prose check remembers. Older ones drop off.
pub const REPEAT_PROSE_KEEP: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Nudge,
    Stop,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Nudge => "nudge",
            Action::Stop => "stop",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    SameCall,
    SameError,
    SameText,
}

impl Rule {
    pub fn as_str(self) -> &'static str {
        match self {
            Rule::SameCall => "same_call",
            Rule::SameError => "same_error",
            Rule::SameText => "same_text",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub action: Action,
    pub rule: Rule,
    /// The canonical call, the error text, or the repeated stretch of prose.
    pub key: String,
    pub count: u32,
    /// The run's outcome, when the action is a stop.
    pub reason: Option<&'static str>,
    /// What the model is told, when the action is a nudge.
    pub note: Option<String>,
}

impl Notice {
    /// The journal's `repeat_guard` event.
    pub fn event(&self) -> Value {
        serde_json::json!({
            "type": "repeat_guard",
            "action": self.action.as_str(),
            "rule": self.rule.as_str(),
            "key": self.key,
            "count": self.count
        })
    }

    /// The run's closing answer, when the action is a stop.
    pub fn stop_answer(&self) -> &'static str {
        match self.rule {
            Rule::SameText => "Stopped because the same text was repeated.",
            Rule::SameError => "Stopped because the same error kept coming back.",
            Rule::SameCall => "Stopped because the same tool call was made again.",
        }
    }
}

/// JSON with object keys sorted at every level, so argument order does not matter.
pub fn canonical_json(value: &Value) -> String {
    sorted(value).to_string()
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for key in keys {
                out.insert(key.clone(), sorted(&map[key]));
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

pub fn call_key(name: &str, args: &Value) -> String {
    format!("{name}:{}", canonical_json(args))
}

fn result_hash(content: &str) -> String {
    Sha256::digest(content.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Seen {
    hash: String,
    count: u32,
    /// The string arguments of the call, so a write to one of them clears it.
    strings: Vec<String>,
}

struct Streak {
    hash: String,
    count: u32,
}

/// One run's memory of what it already tried.
///
/// Counts live here, not in the loop, so a test can feed calls without a model.
#[derive(Default)]
pub struct RepeatGuard {
    seen: HashMap<String, Seen>,
    /// Paths a write has changed and whose call counts have not been used since.
    changed: HashSet<String>,
    error_streak: Option<Streak>,
    prose: Vec<String>,
}

fn path_of(args: &Value) -> &str {
    args.get("path").and_then(Value::as_str).unwrap_or("")
}

fn string_values(args: &Value) -> Vec<String> {
    args.as_object()
        .map(|map| map.values().filter_map(|value| value.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

impl RepeatGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// A write that landed. The next identical call on this path starts again.
    pub fn note_write(&mut self, name: &str, args: &Value) {
        if name != "edit_file" && name != "write_file" {
            return;
        }
        let path = path_of(args);
        if path.is_empty() {
            return;
        }
        self.changed.insert(path.to_string());
        self.seen.retain(|_, seen| !seen.strings.iter().any(|value| value == path));
    }

    /// One finished tool call.
    ///
    /// `ok` is the tool's own flag. An error is a result that was not ok, and
    /// the streak is the same error text, whatever the arguments were.
    pub fn observe_call(&mut self, name: &str, args: &Value, content: &str, ok: bool) -> Option<Notice> {
        let path = path_of(args);
        let key = call_key(name, args);
        if !path.is_empty() && self.changed.remove(path) {
            self.seen.remove(&key);
        }
        let hash = result_hash(content);
        let count = match self.seen.get(&key) {
            Some(prior) if prior.hash == hash => prior.count + 1,
            _ => 1,
        };
        self.seen.insert(key.clone(), Seen { hash: hash.clone(), count, strings: string_values(args) });

        if count >= REPEAT_STOP_AT {
            return Some(Notice { action: Action::Stop, rule: Rule::SameCall, key, count, reason: Some("repeating"), note: None });
        }

        if !ok {
            let streak = match &self.error_streak {
                Some(held) if held.hash == hash => held.count + 1,
                _ => 1,
            };
            self.error_streak = Some(Streak { hash, count: streak });
            if streak >= REPEAT_ERROR_STREAK {
                let sample: String = content.lines().next().unwrap_or(content).chars().take(200).collect();
                return Some(Notice {
                    action: Action::Stop,
                    rule: Rule::SameError,
                    key: sample,
                    count: streak,
                    reason: Some("repeating_error"),
                    note: None,
                });
            }
        } else {
            self.error_streak = None;
        }

        if count >= REPEAT_NUDGE_AT {
            let shown = if content.chars().count() > 400 {
                format!("{}…", content.chars().take(400).collect::<String>())
            } else {
                content.to_string()
            };
            return Some(Notice {
                action: Action::Nudge,
                rule: Rule::SameCall,
                key,
                count,
                reason: None,
                note: Some(format!("You already called {name} with these arguments. It returned:\n{shown}\nTry something different.")),
            });
        }
        None
    }

    /// The model's own words, besides any tool call. A repeated stretch ends the run.
    pub fn observe_prose(&mut self, content: &str) -> Option<Notice> {
        let text = content.trim();
        if text.chars().count() < REPEAT_TEXT_CHARS {
            return None;
        }
        self.prose.push(text.to_string());
        if self.prose.len() > REPEAT_PROSE_KEEP {
            let extra = self.prose.len() - REPEAT_PROSE_KEEP;
            self.prose.drain(..extra);
        }
        let chunk: String = text.chars().take(REPEAT_TEXT_CHARS).collect();
        let exact = self.prose.iter().filter(|item| item.as_str() == text).count() as u32;
        if exact >= REPEAT_TEXT_TIMES {
            return Some(Notice { action: Action::Stop, rule: Rule::SameText, key: chunk, count: exact, reason: Some("repeating_text"), note: None });
        }
        let all = self.prose.join("\n");
        let mut times = 0u32;
        let mut from = 0usize;
        while from < all.len() {
            let Some(at) = all[from..].find(&chunk) else { break };
            times += 1;
            from += at + chunk.len();
        }
        if times >= REPEAT_TEXT_TIMES {
            return Some(Notice { action: Action::Stop, rule: Rule::SameText, key: chunk, count: times, reason: Some("repeating_text"), note: None });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(path: &str) -> Value {
        json!({ "path": path })
    }

    #[test]
    fn the_same_call_and_result_is_nudged_then_stopped() {
        let mut guard = RepeatGuard::new();
        assert!(guard.observe_call("read", &read("a.rs"), "text", true).is_none());
        let nudge = guard.observe_call("read", &read("a.rs"), "text", true).unwrap();
        assert_eq!((nudge.action, nudge.rule, nudge.count), (Action::Nudge, Rule::SameCall, 2));
        assert!(nudge.note.unwrap().contains("Try something different"));
        let stop = guard.observe_call("read", &read("a.rs"), "text", true).unwrap();
        assert_eq!((stop.action, stop.reason), (Action::Stop, Some("repeating")));
    }

    #[test]
    fn argument_order_does_not_hide_a_repeat() {
        let mut guard = RepeatGuard::new();
        guard.observe_call("search", &json!({ "query": "x", "path": "." }), "none", true);
        let second = guard.observe_call("search", &json!({ "path": ".", "query": "x" }), "none", true).unwrap();
        assert_eq!(second.count, 2);
    }

    #[test]
    fn a_different_result_starts_the_count_again() {
        let mut guard = RepeatGuard::new();
        guard.observe_call("read", &read("a.rs"), "one", true);
        assert!(guard.observe_call("read", &read("a.rs"), "two", true).is_none());
    }

    #[test]
    fn a_write_to_a_path_makes_the_next_read_a_new_question() {
        let mut guard = RepeatGuard::new();
        guard.observe_call("read", &read("a.rs"), "text", true);
        guard.observe_call("read", &read("a.rs"), "text", true);
        guard.note_write("edit_file", &json!({ "path": "a.rs", "find": "x", "replace": "y" }));
        assert!(guard.observe_call("read", &read("a.rs"), "text", true).is_none());
        // Another path is not affected.
        guard.observe_call("read", &read("b.rs"), "text", true);
        guard.note_write("write_file", &json!({ "path": "a.rs", "content": "" }));
        assert!(guard.observe_call("read", &read("b.rs"), "text", true).is_some());
    }

    #[test]
    fn the_same_error_three_times_stops_whatever_the_arguments() {
        let mut guard = RepeatGuard::new();
        assert!(guard.observe_call("read", &read("a"), "Not found.\nmore", false).is_none());
        assert!(guard.observe_call("read", &read("b"), "Not found.\nmore", false).is_none());
        let stop = guard.observe_call("read", &read("c"), "Not found.\nmore", false).unwrap();
        assert_eq!((stop.rule, stop.reason, stop.key.as_str()), (Rule::SameError, Some("repeating_error"), "Not found."));
    }

    #[test]
    fn a_success_breaks_an_error_streak() {
        let mut guard = RepeatGuard::new();
        guard.observe_call("read", &read("a"), "bad", false);
        guard.observe_call("read", &read("b"), "bad", false);
        guard.observe_call("read", &read("c"), "fine", true);
        assert!(guard.observe_call("read", &read("d"), "bad", false).is_none());
    }

    #[test]
    fn repeated_prose_stops_and_short_text_never_does() {
        let mut guard = RepeatGuard::new();
        for _ in 0..10 {
            assert!(guard.observe_prose("ok").is_none());
        }
        let long = "I will look at the file next. ".repeat(10);
        assert!(guard.observe_prose(&long).is_none());
        assert!(guard.observe_prose(&long).is_none());
        let stop = guard.observe_prose(&long).unwrap();
        assert_eq!((stop.rule, stop.reason), (Rule::SameText, Some("repeating_text")));
        assert_eq!(stop.stop_answer(), "Stopped because the same text was repeated.");
    }

    #[test]
    fn a_repeated_opening_is_caught_when_the_ending_differs() {
        let mut guard = RepeatGuard::new();
        let opening = "x".repeat(REPEAT_TEXT_CHARS);
        assert!(guard.observe_prose(&format!("{opening} first")).is_none());
        assert!(guard.observe_prose(&format!("{opening} second")).is_none());
        assert!(guard.observe_prose(&format!("{opening} third")).is_some());
    }

    #[test]
    fn prose_with_multibyte_characters_is_counted_in_characters() {
        let mut guard = RepeatGuard::new();
        let text = "é".repeat(REPEAT_TEXT_CHARS - 1);
        assert!(guard.observe_prose(&text).is_none(), "199 characters is under the floor");
        let long = "日本語".repeat(100);
        guard.observe_prose(&long);
        guard.observe_prose(&long);
        assert!(guard.observe_prose(&long).is_some());
    }

    #[test]
    fn the_event_has_the_journal_shape() {
        let mut guard = RepeatGuard::new();
        guard.observe_call("read", &read("a"), "t", true);
        let event = guard.observe_call("read", &read("a"), "t", true).unwrap().event();
        assert_eq!(event["type"], "repeat_guard");
        assert_eq!(event["action"], "nudge");
        assert_eq!(event["rule"], "same_call");
        assert_eq!(event["count"], 2);
    }
}
