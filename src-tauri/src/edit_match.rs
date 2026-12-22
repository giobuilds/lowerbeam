//! Find the one place an edit should land when the model's copy is slightly off.
//!
//! Exact first, then trailing space, then leading and trailing space, then
//! the same with curly quotes, dashes and non-breaking spaces folded to
//! ASCII. More than one match is a refusal. A match that only differs in
//! leading space keeps the file's indentation; any other replacement is
//! written as given.
//!
//! The idea is Codex's seek-sequence and Gemini CLI's edit matching. This
//! is a new implementation.

use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// 1 exact, 2 trailing space, 3 leading and trailing space, 4 punctuation.
    pub level: u8,
    /// Byte offsets into the original text, which may use CRLF.
    pub start: usize,
    pub end: usize,
    /// 1-based line of the first matched line.
    pub line: usize,
}

#[derive(Debug, Default)]
pub struct Located {
    pub matches: Vec<Passage>,
    /// A nearby line when nothing matched, so the model has somewhere to look.
    pub closest_line: Option<usize>,
}

/// The sentence an edit result uses when a looser level matched.
pub fn level_note(level: u8) -> &'static str {
    match level {
        2 => "Edited using whitespace-tolerant match (level 2).",
        3 => "Edited using whitespace-tolerant match (level 3).",
        4 => "Edited using punctuation-tolerant match (level 4).",
        _ => "",
    }
}

struct Line<'a> {
    text: &'a str,
    start: usize,
    end: usize,
    /// Just after this line's break, or the end of the text.
    next: usize,
}

fn split_lines(content: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        match content[start..].find('\n') {
            Some(offset) => {
                let newline = start + offset;
                let end = if newline > start && content.as_bytes()[newline - 1] == b'\r' { newline - 1 } else { newline };
                lines.push(Line { text: &content[start..end], start, end, next: newline + 1 });
                start = newline + 1;
            }
            None => {
                lines.push(Line { text: &content[start..], start, end: content.len(), next: content.len() });
                return lines;
            }
        }
    }
}

/// The passage as lines, without its closing break.
fn wanted(find: &str) -> Vec<String> {
    let unified = find.replace("\r\n", "\n");
    unified.strip_suffix('\n').unwrap_or(&unified).split('\n').map(str::to_string).collect()
}

/// Try each level and stop at the first that matches at least once.
///
/// `find` is compared as the model wrote it. The spans point at the original
/// file, including a CRLF line ending when the file has one.
pub fn locate(content: &str, find: &str) -> Located {
    if find.is_empty() {
        return Located::default();
    }
    let exact: Vec<Passage> = content
        .match_indices(find)
        .map(|(at, found)| Passage { level: 1, start: at, end: at + found.len(), line: content[..at].matches('\n').count() + 1 })
        .collect();
    if !exact.is_empty() {
        return Located { matches: exact, closest_line: None };
    }
    let lines = split_lines(content);
    let want = wanted(find);
    for level in [2u8, 3, 4] {
        let matches = matches_at(&lines, &want, level, find.ends_with('\n'));
        if !matches.is_empty() {
            return Located { matches, closest_line: None };
        }
    }
    Located { matches: Vec::new(), closest_line: closest(&lines, &want) }
}

fn matches_at(lines: &[Line], want: &[String], level: u8, keep_break: bool) -> Vec<Passage> {
    let mut hits = Vec::new();
    if want.is_empty() || lines.len() < want.len() {
        return hits;
    }
    for i in 0..=lines.len() - want.len() {
        let window = &lines[i..i + want.len()];
        if !window.iter().zip(want).all(|(line, needle)| same_line(line.text, needle, level)) {
            continue;
        }
        let last = &window[window.len() - 1];
        hits.push(Passage { level, start: window[0].start, end: if keep_break { last.next } else { last.end }, line: i + 1 });
    }
    hits
}

fn same_line(file: &str, needle: &str, level: u8) -> bool {
    match level {
        2 => file.trim_end() == needle.trim_end(),
        3 => file.trim() == needle.trim(),
        _ => fold(file).trim() == fold(needle).trim(),
    }
}

/// Curly quotes, dashes and non-breaking spaces become their ASCII forms. Nothing else moves.
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2015}' => '-',
            '\u{00A0}' => ' ',
            other => other,
        })
        .collect()
}

fn words(text: &str) -> HashSet<String> {
    fold(text)
        .to_lowercase()
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

fn closest(lines: &[Line], want: &[String]) -> Option<usize> {
    let mine: HashSet<String> = words(&want.join(" ")).into_iter().filter(|word| word.len() > 2).collect();
    if mine.is_empty() {
        return None;
    }
    let mut best = 0;
    let mut line = None;
    for (index, span) in lines.iter().enumerate() {
        let theirs = words(span.text);
        let score = mine.iter().filter(|word| theirs.contains(*word)).count();
        if score > best {
            best = score;
            line = Some(index + 1);
        }
    }
    line
}

fn lead(text: &str) -> &str {
    &text[..text.len() - text.trim_start_matches([' ', '\t']).len()]
}

/// Whether every non-blank line of the match differs in leading space by the
/// same amount. A relative indentation change is not that, and an edit that
/// would invent one is left for the caller to refuse.
pub fn uniform_leading_delta(content: &str, find: &str, passage: &Passage) -> bool {
    let lines = split_lines(content);
    let want = wanted(find);
    let Some(start) = lines.iter().position(|line| line.start == passage.start) else { return false };
    let mut delta: Option<i64> = None;
    for (i, needle) in want.iter().enumerate() {
        let file = lines.get(start + i).map(|line| line.text).unwrap_or("");
        if file.trim().is_empty() && needle.trim().is_empty() {
            continue;
        }
        let next = lead(file).len() as i64 - lead(needle).len() as i64;
        match delta {
            None => delta = Some(next),
            Some(held) if held != next => return false,
            _ => {}
        }
    }
    true
}

/// The shortest leading space among the non-blank lines.
pub fn common_indent(lines: &[&str]) -> String {
    let mut indent: Option<&str> = None;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let head = lead(line);
        if indent.map_or(true, |held| head.len() < held.len()) {
            indent = Some(head);
        }
    }
    indent.unwrap_or("").to_string()
}

/// The replacement, with the model's common indent swapped for the file's.
pub fn reindent(replace: &str, find: &str, indent: &str) -> String {
    let trailing = if replace.ends_with('\n') { "\n" } else { "" };
    let find_body = find.strip_suffix('\n').unwrap_or(find);
    let own = common_indent(&find_body.split('\n').collect::<Vec<_>>());
    let body = replace.strip_suffix('\n').unwrap_or(replace);
    let lines: Vec<String> = body
        .split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                String::new()
            } else {
                format!("{indent}{}", line.strip_prefix(own.as_str()).unwrap_or_else(|| line.trim_start()))
            }
        })
        .collect();
    format!("{}{trailing}", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level_of(content: &str, find: &str) -> Option<u8> {
        locate(content, find).matches.first().map(|m| m.level)
    }

    #[test]
    fn each_level_matches_what_it_says() {
        assert_eq!(level_of("alpha \nbeta\ngamma\n", "beta"), Some(1));
        assert_eq!(level_of("alpha \nbeta\ngamma\n", "alpha\nbeta"), Some(2));
        assert_eq!(level_of("  alpha\n    beta\n", "alpha\nbeta"), Some(3));
        assert_eq!(level_of("say \u{201C}hello\u{201D}\n", "say \"hello\""), Some(4));
        let twice = locate("alpha\nbeta\nalpha\n", "alpha");
        assert_eq!(twice.matches.iter().map(|m| m.line).collect::<Vec<_>>(), vec![1, 3]);
    }

    #[test]
    fn two_matches_at_a_loose_level_stay_ambiguous_with_their_lines() {
        let loose = locate("a \nb\na \nb\n", "a\nb");
        assert_eq!(loose.matches.iter().map(|m| (m.level, m.line)).collect::<Vec<_>>(), vec![(2, 1), (2, 3)]);
    }

    #[test]
    fn folding_does_not_touch_other_letters() {
        assert_eq!(fold("café — “x”"), "café - \"x\"");
        assert!(locate("colour\n", "color").matches.is_empty());
    }

    #[test]
    fn a_crlf_file_matches_a_line_and_the_span_is_the_original_text() {
        let crlf = "alpha\r\nbeta\r\n";
        let found = locate(crlf, "beta");
        assert_eq!(found.matches[0].line, 2);
        assert_eq!(&crlf[found.matches[0].start..found.matches[0].end], "beta");
        let loose = locate("alpha \r\nbeta\r\n", "alpha\nbeta");
        assert_eq!(loose.matches[0].level, 2);
        assert_eq!(&"alpha \r\nbeta\r\n"[loose.matches[0].start..loose.matches[0].end], "alpha \r\nbeta");
    }

    #[test]
    fn a_match_can_be_the_first_line_or_the_last() {
        assert_eq!(locate("alpha\nbeta", "alpha").matches[0].start, 0);
        assert_eq!(locate("alpha\nbeta", "beta").matches[0].end, "alpha\nbeta".len());
    }

    #[test]
    fn a_miss_names_a_nearby_line() {
        let found = locate("one\nconst name = 1\nthree\n", "const missing = 1");
        assert!(found.matches.is_empty());
        assert_eq!(found.closest_line, Some(2));
        assert_eq!(locate("a\nb\n", "zzzz qqqq").closest_line, None);
    }

    #[test]
    fn an_empty_find_matches_nothing() {
        assert!(locate("text", "").matches.is_empty());
    }

    #[test]
    fn a_uniform_indent_offset_is_accepted_and_a_relative_change_is_not() {
        let file = "    fn a() {\n        body();\n    }\n";
        let uniform = "fn a() {\n    body();\n}";
        let hit = &locate(file, uniform).matches[0];
        assert_eq!(hit.level, 3);
        assert!(uniform_leading_delta(file, uniform, hit));
        let relative = "fn a() {\nbody();\n}";
        let hit = &locate(file, relative).matches[0];
        assert!(!uniform_leading_delta(file, relative, hit));
    }

    #[test]
    fn reindent_puts_the_files_indent_on_the_replacement() {
        assert_eq!(reindent("fn b() {\n    go();\n}\n", "fn a() {\n    body();\n}\n", "    "), "    fn b() {\n        go();\n    }\n");
        assert_eq!(reindent("x\n\ny", "x", "  "), "  x\n\n  y");
    }

    #[test]
    fn multibyte_text_does_not_break_the_spans() {
        let file = "héllo wörld\n  日本語 text\n";
        let found = locate(file, "日本語 text");
        assert_eq!(&file[found.matches[0].start..found.matches[0].end], "日本語 text");
        let loose = locate(file, "日本語 text ");
        assert_eq!(loose.matches[0].level, 3);
        assert_eq!(&file[loose.matches[0].start..loose.matches[0].end], "  日本語 text");
    }
}
