//! Bounded llama-server log, matching Electron's `logBuffer.ts`.

use crate::types::LogLine;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct LogBuffer {
    lines: Vec<LogLine>,
    next_seq: u64,
    capacity: usize,
}

impl LogBuffer {
    pub fn new() -> Self {
        Self::with_capacity(5000)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            lines: Vec::new(),
            next_seq: 1,
            capacity: capacity.max(1),
        }
    }

    pub fn append(&mut self, stream: &str, text: impl Into<String>) -> LogLine {
        let line = LogLine {
            seq: self.next_seq,
            ts: now_ms(),
            stream: stream.to_string(),
            text: text.into(),
        };
        self.next_seq += 1;
        self.lines.push(line.clone());
        if self.lines.len() > self.capacity {
            let drop = self.lines.len() - self.capacity;
            self.lines.drain(0..drop);
        }
        line
    }

    pub fn since(&self, after_seq: u64) -> Vec<LogLine> {
        if after_seq == 0 {
            return self.lines.clone();
        }
        let idx = self.lines.partition_point(|line| line.seq <= after_seq);
        self.lines[idx..].to_vec()
    }

    pub fn latest_seq(&self) -> u64 {
        self.next_seq.saturating_sub(1)
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

impl Default for LogBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// Splits a byte stream into lines. `\r` is a break, as llama-server uses it
/// for load progress.
pub struct LineSplitter {
    pending: String,
}

impl LineSplitter {
    pub fn new() -> Self {
        Self {
            pending: String::new(),
        }
    }

    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.pending.push_str(chunk);
        let mut parts: Vec<String> = self
            .pending
            .split(|c| c == '\n' || c == '\r')
            .map(|s| s.to_string())
            .collect();
        self.pending = parts.pop().unwrap_or_default();
        parts.into_iter().filter(|line| !line.is_empty()).collect()
    }

    pub fn flush(&mut self) -> Vec<String> {
        let rest = self.pending.trim().to_string();
        self.pending.clear();
        if rest.is_empty() {
            Vec::new()
        } else {
            vec![rest]
        }
    }
}

impl Default for LineSplitter {
    fn default() -> Self {
        Self::new()
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitter_holds_a_partial_line_and_treats_cr_as_a_break() {
        let mut splitter = LineSplitter::new();
        assert!(splitter.push("abc").is_empty());
        assert_eq!(splitter.push("def\nghi"), vec!["abcdef".to_string()]);
        assert_eq!(splitter.flush(), vec!["ghi".to_string()]);

        let mut splitter = LineSplitter::new();
        assert_eq!(
            splitter.push("a\rb\r\nc\n"),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
    }

    #[test]
    fn buffer_respects_capacity_and_since() {
        let mut buf = LogBuffer::with_capacity(10);
        for i in 0..50 {
            buf.append("stderr", format!("line {i}"));
        }
        assert_eq!(buf.since(0).len(), 10);
        assert_eq!(buf.latest_seq(), 50);

        let mut buf = LogBuffer::with_capacity(100);
        for i in 0..20 {
            buf.append("stderr", format!("l{i}"));
        }
        let delta = buf.since(15);
        assert_eq!(delta.len(), 5);
        assert_eq!(delta[0].seq, 16);
    }
}
