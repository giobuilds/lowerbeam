//! What a source file says about itself: the names others can use, with their
//! comments, and without the code inside them.
//!
//! It goes by lines and how far they are indented, as published libraries are
//! formatted, and not by a real parse. A package can be megabytes, and a file
//! that is written in some other way loses a few names and nothing else.

use crate::passages::{pieces, Piece};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    Rust,
    /// TypeScript's declarations, which are nothing but names and comments.
    Types,
    /// JavaScript, for what its JSDoc says.
    Script,
    Python,
    Go,
}

/// The longest signature, and the longest type that is given whole.
const SIGNATURE_LINES: usize = 14;
const TYPE_LINES: usize = 60;
/// How far the end of a type is looked for.
const FAR: usize = 5_000;
/// Small neighbours are put together up to this.
const TOGETHER: usize = 600;

pub fn lang_of(name: &str) -> Option<Lang> {
    let name = name.to_ascii_lowercase();
    if [".d.ts", ".d.mts", ".d.cts"].iter().any(|end| name.ends_with(end)) {
        return Some(Lang::Types);
    }
    if name.contains(".min.") || name.ends_with("_test.go") {
        return None;
    }
    Some(match name.rsplit_once('.')?.1 {
        "rs" => Lang::Rust,
        "js" | "mjs" | "cjs" => Lang::Script,
        "py" | "pyi" => Lang::Python,
        "go" => Lang::Go,
        _ => return None,
    })
}

/// One name, or what a file says about itself when `name` is empty.
#[derive(Default)]
struct Part {
    line: usize,
    /// What it belongs to, such as the class of a method.
    place: String,
    name: String,
    text: String,
}

pub fn outline(lang: Lang, text: &str) -> Vec<Piece> {
    let lines: Vec<&str> = text.lines().collect();
    match lang {
        Lang::Rust => together(rust(&lines), "::"),
        Lang::Types => together(types(&lines), "."),
        Lang::Script => together(script(&lines), "."),
        Lang::Python => together(python(&lines), "."),
        Lang::Go => together(go(&lines), "."),
    }
}

fn together(parts: Vec<Part>, joint: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    // The place of the last piece, while more may be added to it.
    let mut open: Option<String> = None;
    for part in parts {
        let text = part.text.trim_matches('\n').trim_end();
        if text.trim().is_empty() {
            continue;
        }
        let heading = [part.place.as_str(), part.name.as_str()].into_iter().filter(|one| !one.is_empty()).collect::<Vec<_>>().join(joint);
        if text.len() > TOGETHER {
            open = None;
            out.extend(pieces(text, true).into_iter().map(|piece| Piece {
                line: part.line,
                heading: if piece.heading.is_empty() || heading.is_empty() { format!("{heading}{}", piece.heading) } else { format!("{heading} › {}", piece.heading) },
                text: piece.text,
            }));
            continue;
        }
        match (out.last_mut(), &open) {
            (Some(last), Some(place)) if *place == part.place && last.text.len() + text.len() <= TOGETHER => {
                last.text.push_str("\n\n");
                last.text.push_str(text);
                last.heading.clone_from(place);
            }
            _ => {
                out.push(Piece { line: part.line, heading, text: text.to_string() });
                open = Some(part.place);
            }
        }
    }
    out
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The name that `text` starts with.
fn name_at(text: &str) -> &str {
    let end = text.find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$'))).unwrap_or(text.len());
    &text[..end]
}

/// `text` after the first of `words` that it starts with, and that word.
fn after<'a, 'b>(text: &'a str, words: &[&'b str]) -> Option<(&'b str, &'a str)> {
    words.iter().find_map(|word| Some((*word, text.strip_prefix(word)?.strip_prefix(' ')?.trim_start())))
}

fn without<'a>(mut text: &'a str, words: &[&str]) -> &'a str {
    while let Some((_, rest)) = after(text, words) {
        text = rest;
    }
    text
}

/// The lines from `at` to the end of a signature, without the body that
/// follows, and the number of the last line.
fn signature(lines: &[&str], at: usize) -> (String, usize) {
    let mut out = String::new();
    let shift = indent(lines[at]);
    for (more, line) in lines[at..].iter().take(SIGNATURE_LINES).enumerate() {
        let line = line.get(shift.min(indent(line))..).unwrap_or(line).trim_end();
        let body = line.find(" {").filter(|at| !line[*at..].contains("} from")).or_else(|| (line == "{").then_some(0));
        let part = body.map_or(line, |at| &line[..at]);
        if !out.is_empty() && !part.is_empty() {
            out.push('\n');
        }
        // A constant can hold a table.
        let most = if part.contains("const ") && !part.contains("fn ") { 200 } else { 800 };
        match part.char_indices().nth(most) {
            Some((end, _)) => out.extend([&part[..end], " …"]),
            None => out.push_str(part),
        }
        if body.is_some() || line.ends_with([';', '}']) {
            return (out, at + more);
        }
    }
    (out, (at + SIGNATURE_LINES).min(lines.len()) - 1)
}

/// The lines of a type, up to the brace that closes it.
fn whole(lines: &[&str], at: usize) -> (String, usize) {
    let shift = indent(lines[at]);
    let (start, end) = signature(lines, at);
    // Closed on the line it was opened on, or it has no body.
    let last = lines[end].trim_end();
    if !last.ends_with(['{', '(']) {
        return (if last.ends_with('}') { lines[at..=end].iter().map(|line| line.get(shift.min(indent(line))..).unwrap_or(line)).collect::<Vec<_>>().join("\n") } else { start }, end);
    }
    let close = lines[end + 1..].iter().take(FAR).position(|line| indent(line) <= shift && line.trim_start().starts_with(['}', ')'])).map_or(end, |more| end + 1 + more);
    let upto = close.min(at + TYPE_LINES);
    let mut out: Vec<&str> = lines[at..=upto].iter().map(|line| line.get(shift.min(indent(line))..).unwrap_or(line).trim_end()).collect();
    if upto < close {
        out.push("    …");
    }
    (out.join("\n"), close)
}

/// A struct as others see it: the fields they cannot use are left out.
fn open_fields(text: &str) -> String {
    let (mut out, mut doc, mut hidden) = (Vec::new(), Vec::new(), false);
    let last = text.lines().count() - 1;
    for (at, line) in text.lines().enumerate() {
        let field = line.trim_start();
        if at == 0 || at == last || field.starts_with("pub ") || field.starts_with('…') {
            out.append(&mut doc);
            out.push(line);
        } else if field.starts_with("//") {
            doc.push(line);
        } else if !field.starts_with("#[") {
            doc.clear();
            hidden |= !field.is_empty();
        }
    }
    if hidden {
        out.insert(out.len() - 1, "    // and private fields");
    }
    out.join("\n")
}

fn documented(signature: String, doc: &[String]) -> String {
    if doc.is_empty() { signature } else { format!("{signature}\n\n{}", doc.join("\n")) }
}

/// A doc comment as it is shown: Rust hides the lines of an example that start
/// with `# `. Where its links lead says nothing here.
fn shown_lines(doc: Vec<String>) -> Vec<String> {
    let mut code = false;
    let mut out: Vec<String> = Vec::new();
    for line in doc {
        let start = line.trim_start();
        code ^= start.starts_with("```");
        let left_out = if code { start == "#" || start.starts_with("# ") } else { start.starts_with('[') && start.contains("]: ") };
        // Two empty lines, where something was between them.
        if !left_out && !(start.is_empty() && out.last().is_some_and(|last| last.trim().is_empty())) {
            out.push(line);
        }
    }
    out
}

fn rust(lines: &[&str]) -> Vec<Part> {
    let mut out = Vec::new();
    let (mut about, mut doc) = (Vec::new(), Vec::new());
    // Marked as not for others to use.
    let mut kept_out = false;
    // What the methods here belong to, how far in it stands, and whether all of them are public.
    let mut within: Option<(usize, String, bool)> = None;
    let mut at = 0;
    while at < lines.len() {
        let (line, deep, here) = (lines[at].trim(), indent(lines[at]), at);
        at += 1;
        if let Some(text) = line.strip_prefix("//!") {
            about.push(text.strip_prefix(' ').unwrap_or(text).to_string());
            continue;
        }
        if let Some(text) = line.strip_prefix("///").filter(|text| !text.starts_with('/')) {
            doc.push(text.strip_prefix(' ').unwrap_or(text).to_string());
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("#[") {
            while !lines[at - 1].trim_end().ends_with(']') && at < lines.len() && at - here < SIGNATURE_LINES {
                at += 1;
            }
            kept_out |= line.contains("doc(hidden)");
            continue;
        }
        if deep == 0 && (line.starts_with("mod tests") || line.starts_with("mod test ")) {
            break;
        }
        if line.starts_with('}') && within.as_ref().is_some_and(|(outer, ..)| deep <= *outer) {
            within = None;
        }
        let doc = shown_lines(std::mem::take(&mut doc));
        let kept_out = std::mem::take(&mut kept_out);
        let public = after(line, &["pub"]).map(|(_, rest)| rest);
        let all = within.as_ref().is_some_and(|(outer, _, all)| *all && deep > *outer);
        let item = without(public.unwrap_or(line), &["async", "unsafe", "default", "extern", "\"C\"", "\"system\""]);
        let item = after(item, &["const"]).map(|(_, rest)| without(rest, &["async", "unsafe", "extern", "\"C\""])).filter(|rest| rest.starts_with("fn ")).unwrap_or(item);
        if public.is_none() && (item.starts_with("impl ") || item.starts_with("impl<")) {
            let (head, end) = signature(lines, here);
            let of = head.split(" where ").next().unwrap_or("").replace('\n', " ");
            let of = of.rsplit_once(" for ").map_or_else(|| after_brackets(&of[of.find("impl").map_or(0, |at| at + 4)..]).to_string(), |(_, name)| name.to_string());
            within = Some((deep, name_at(of.trim().trim_start_matches(['&', '('])).to_string(), false));
            at = end + 1;
            continue;
        }
        if let Some(name) = line.strip_prefix("macro_rules! ").map(name_at) {
            if !doc.is_empty() && !kept_out {
                out.push(Part { line: here + 1, name: format!("{name}!"), text: documented(format!("macro {name}!"), &doc), ..Part::default() });
            }
            continue;
        }
        if public.is_none() && !all || kept_out {
            continue;
        }
        let Some((kind, rest)) = after(item, &["fn", "struct", "enum", "union", "trait", "type", "const", "static", "mod"]) else { continue };
        let name = name_at(without(rest, &["mut"])).to_string();
        // A macro writes `pub fn $name`, which is not a name.
        if name.is_empty() || name.starts_with('$') {
            continue;
        }
        let place = within.as_ref().filter(|(outer, ..)| deep > *outer).map(|(_, name, _)| name.clone()).unwrap_or_default();
        let (text, end) = if matches!(kind, "struct" | "enum" | "union") { whole(lines, here) } else { signature(lines, here) };
        let text = if kind == "struct" && text.contains(" {\n") { open_fields(&text) } else { text };
        if kind == "trait" {
            within = Some((deep, name.clone(), true));
        }
        at = end + 1;
        if kind != "mod" || !doc.is_empty() {
            out.push(Part { line: here + 1, place, name, text: documented(text, &doc) });
        }
    }
    out.insert(0, Part { line: 1, text: shown_lines(about).join("\n"), ..Part::default() });
    out
}

/// `text` after the `<…>` it starts with.
fn after_brackets(text: &str) -> &str {
    let mut deep = 0;
    for (at, c) in text.char_indices() {
        match c {
            '<' => deep += 1,
            '>' if !text[..at].ends_with('-') => deep -= 1,
            _ => {}
        }
        if deep == 0 {
            return if c == '>' { &text[at + 1..] } else { text };
        }
    }
    text
}

/// The words of a `/** … */` that starts on line `at`, and the line it ends on.
fn block_comment(lines: &[&str], at: usize) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    for (more, line) in lines[at..].iter().enumerate() {
        let line = line.trim();
        let end = line.contains("*/");
        let line = line.split("*/").next().unwrap_or("").trim_start_matches("/*").trim_start_matches('*');
        let line = line.strip_prefix(' ').unwrap_or(line).trim_end();
        if !line.is_empty() || !out.is_empty() {
            out.push(line.to_string());
        }
        if end {
            while out.last().is_some_and(String::is_empty) {
                out.pop();
            }
            return (out, at + more);
        }
    }
    (out, lines.len() - 1)
}

fn types(lines: &[&str]) -> Vec<Part> {
    let mut out: Vec<Part> = Vec::new();
    let mut within: Vec<(usize, String)> = Vec::new();
    let mut doc: Vec<String> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let (line, deep, here) = (lines[at].trim(), indent(lines[at]), at);
        at += 1;
        if line.starts_with("/*") {
            let (text, end) = block_comment(lines, here);
            at = end + 1;
            // Two in a row: the first is about the file.
            if !doc.is_empty() {
                out.push(Part { line: here + 1, place: place_of(&within), text: comment(&doc), ..Part::default() });
            }
            doc = if licence(&text) { vec![] } else { text };
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with('}') {
            within.retain(|(outer, _)| *outer < deep);
            doc.clear();
            continue;
        }
        let doc = std::mem::take(&mut doc);
        let item = without(line, &["export", "default", "declare", "abstract"]);
        if item.starts_with(['{', '*']) || after(item, &["import", "private", "protected"]).is_some() || item.starts_with('#') {
            // `export { … }` and `import { … }` can be many lines long.
            while !lines[at - 1].contains([';', '}']) && at < lines.len() {
                at += 1;
            }
            continue;
        }
        let holder = after(item, &["interface", "class", "namespace", "module", "enum", "const enum", "global"]);
        let place = place_of(&within);
        if let Some((_, rest)) = holder.filter(|_| lines[signature(lines, here).1].trim_end().ends_with('{')) {
            let (text, end) = signature(lines, here);
            let name = name_at(rest.trim_start_matches(['"', '\''])).to_string();
            at = end + 1;
            within.push((deep, name.clone()));
            // It leads its own members.
            out.push(Part { line: here + 1, place: place_of(&within), text: format!("{}{text}", comment(&doc)), ..Part::default() });
            continue;
        }
        let kind = after(item, &["function", "const", "let", "var", "type", "interface", "class", "enum"]);
        let (text, end) = declaration(lines, here);
        at = end + 1;
        let name = kind.map(|(_, rest)| name_at(rest).to_string()).unwrap_or_default();
        out.push(Part { line: here + 1, place, name, text: format!("{}{text}", comment(&doc)) });
    }
    out
}

fn place_of(within: &[(usize, String)]) -> String {
    within.iter().map(|(_, name)| name.as_str()).filter(|name| !name.is_empty()).collect::<Vec<_>>().join(".")
}

fn comment(doc: &[String]) -> String {
    doc.iter().filter(|line| !line.is_empty()).map(|line| format!("// {line}\n")).collect()
}

fn licence(doc: &[String]) -> bool {
    doc.iter().take(6).any(|line| ["@license", "@licstart", "@preserve", "Copyright", "Licensed under"].iter().any(|mark| line.contains(mark)))
}

/// A member or a type, to where its brackets are closed again.
fn declaration(lines: &[&str], at: usize) -> (String, usize) {
    let shift = indent(lines[at]);
    let (mut out, mut deep) = (Vec::new(), 0i32);
    for (more, line) in lines[at..].iter().enumerate() {
        deep += line.matches(['{', '(', '[']).count() as i32 - line.matches(['}', ')', ']']).count() as i32;
        if more < TYPE_LINES {
            out.push(line.get(shift.min(indent(line))..).unwrap_or(line).trim_end());
        }
        // A type can go on with `|` or `&` on the next line.
        let goes_on = lines.get(at + more + 1).is_some_and(|next| indent(next) > shift && next.trim_start().starts_with(['|', '&', '?', ':']));
        let open = line.trim_end().ends_with(['=', '|', '&', '<', ',', '?', ':']) && deep >= 0 && !line.trim_end().ends_with(';');
        if (deep <= 0 && !goes_on && !(open && more + 1 < TYPE_LINES && lines.get(at + more + 1).is_some_and(|next| indent(next) > shift))) || at + more + 1 == lines.len() {
            return (out.join("\n"), at + more);
        }
    }
    (out.join("\n"), lines.len() - 1)
}

fn script(lines: &[&str]) -> Vec<Part> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let here = at;
        at += 1;
        if !lines[here].trim_start().starts_with("/**") {
            continue;
        }
        let (doc, end) = block_comment(lines, here);
        at = end + 1;
        while lines.get(at).is_some_and(|line| line.trim().is_empty()) {
            at += 1;
        }
        if licence(&doc) || doc.iter().any(|line| line.starts_with("@private") || line.starts_with("@internal")) || doc.is_empty() {
            continue;
        }
        let (text, end) = if at < lines.len() { signature(lines, at) } else { (String::new(), at) };
        // The rest of it is code.
        let text = text.lines().next().unwrap_or("").to_string();
        let item = without(text.trim(), &["export", "default", "async", "static", "function", "const", "let", "var", "class", "get", "set"]);
        let target = item.split(['=', '(', ':', ' ']).next().unwrap_or("");
        let name = name_at(target.rsplit('.').next().unwrap_or("")).to_string();
        at = at.max(end.min(at));
        out.push(Part { line: here + 1, name, text: documented(text, &doc), ..Part::default() });
    }
    out
}

fn python(lines: &[&str]) -> Vec<Part> {
    struct Open {
        deep: usize,
        name: String,
        class: Option<usize>,
        public: bool,
    }
    let mut out: Vec<Part> = Vec::new();
    let mut within: Vec<Open> = Vec::new();
    let mut at = 0;
    let first = lines.iter().position(|line| !line.trim().is_empty() && !line.starts_with('#')).unwrap_or(0);
    if let Some((doc, end)) = docstring(lines, first) {
        out.push(Part { line: first + 1, text: doc, ..Part::default() });
        at = end + 1;
    }
    while at < lines.len() {
        let (line, deep, here) = (lines[at].trim(), indent(lines[at]), at);
        at += 1;
        if line.is_empty() || line.starts_with(['#', '@', ')']) {
            continue;
        }
        while within.last().is_some_and(|open| open.deep >= deep) {
            within.pop();
        }
        let item = without(line, &["async"]);
        let Some((kind, rest)) = after(item, &["def", "class"]) else {
            // What a data class or a settings class holds.
            let field = name_at(line);
            if let Some(Open { class: Some(class), public: true, .. }) = within.last() {
                if !field.is_empty() && !field.starts_with('_') && line[field.len()..].starts_with(": ") && out[*class].text.len() < 2000 {
                    out[*class].text.push_str(&format!("\n    {line}"));
                }
            }
            continue;
        };
        let name = name_at(rest).to_string();
        let called = matches!(name.as_str(), "__init__" | "__call__" | "__enter__" | "__getitem__" | "__iter__");
        let public = (called || !name.starts_with('_')) && within.iter().all(|open| open.class.is_some() && open.public);
        let mut end = here;
        let mut round = 0i32;
        while end < lines.len() {
            let line = lines[end].split(" #").next().unwrap_or("").trim_end();
            round += line.matches(['(', '[', '{']).count() as i32 - line.matches([')', ']', '}']).count() as i32;
            if round <= 0 && (line.ends_with(':') || line.contains(": ") && !line.ends_with(',')) || end - here > 60 {
                break;
            }
            end += 1;
        }
        let end = end.min(lines.len() - 1);
        at = end + 1;
        let next = (at..lines.len()).find(|at| !lines[*at].trim().is_empty());
        let doc = next.filter(|next| indent(lines[*next]) > deep).and_then(|next| docstring(lines, next));
        if let Some((_, end)) = &doc {
            at = end + 1;
        }
        let place = within.iter().map(|open| open.name.as_str()).collect::<Vec<_>>().join(".");
        let class = (kind == "class").then_some(out.len());
        if public {
            let text = lines[here..=end].iter().map(|line| line.get(deep.min(indent(line))..).unwrap_or(line).trim_end()).collect::<Vec<_>>().join("\n");
            let text = text.trim_end_matches(" ...").trim_end_matches(':').to_string();
            let doc: Vec<String> = doc.map(|(doc, _)| vec![doc]).unwrap_or_default();
            out.push(Part { line: here + 1, place, name: name.clone(), text: documented(text, &doc) });
        }
        within.push(Open { deep, name, class, public });
    }
    out
}

/// The string that line `at` starts with, and the line it ends on.
fn docstring(lines: &[&str], at: usize) -> Option<(String, usize)> {
    let start = lines.get(at)?.trim_start().trim_start_matches(['r', 'R', 'u', 'U']);
    let mark = ["\"\"\"", "'''"].into_iter().find(|mark| start.starts_with(mark))?;
    let start = &start[3..];
    if let Some((text, _)) = start.split_once(mark) {
        return Some((text.trim().to_string(), at));
    }
    let mut out = vec![start.trim()];
    let shift = lines[at + 1..].iter().find(|line| !line.trim().is_empty()).map_or(0, |line| indent(line));
    for (more, line) in lines[at + 1..].iter().enumerate() {
        let text = line.get(shift.min(indent(line))..).unwrap_or(line);
        if let Some((last, _)) = text.split_once(mark) {
            out.push(last.trim_end());
            return Some((out.join("\n").trim().to_string(), at + 1 + more));
        }
        out.push(text.trim_end());
    }
    None
}

fn go(lines: &[&str]) -> Vec<Part> {
    let mut out = Vec::new();
    let mut doc: Vec<String> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let (line, here) = (lines[at], at);
        at += 1;
        if line.starts_with("/*") {
            let (text, end) = block_comment(lines, here);
            at = end + 1;
            doc = text;
            continue;
        }
        if let Some(text) = line.strip_prefix("//") {
            // `//go:build` is for the compiler.
            if text.is_empty() || text.starts_with([' ', '\t']) {
                doc.push(text.strip_prefix(' ').unwrap_or(text).to_string());
            }
            continue;
        }
        let doc = std::mem::take(&mut doc);
        if line.starts_with("package ") && !licence(&doc) {
            out.push(Part { line: here + 1, text: doc.join("\n"), ..Part::default() });
        }
        let Some((kind, rest)) = after(line, &["func", "type", "const", "var"]) else { continue };
        let (place, rest) = match rest.strip_prefix('(').filter(|_| kind == "func").and_then(|rest| rest.split_once(')')) {
            Some((of, rest)) => (name_at(of.split_whitespace().last().unwrap_or("").trim_start_matches('*')), rest.trim_start()),
            None => ("", rest),
        };
        let name = name_at(rest);
        let (text, end) = if kind == "func" { signature(lines, here) } else { whole(lines, here) };
        at = end + 1;
        let public = |name: &str| name.is_empty() || name.starts_with(char::is_uppercase);
        // A group of constants has no name of its own.
        if public(name) && public(place) && !(kind == "func" && name.is_empty()) {
            out.push(Part { line: here + 1, place: place.to_string(), name: name.to_string(), text: documented(text, &doc) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each piece as `line heading | text`, with its line breaks as `/`.
    fn shown(lang: Lang, text: &str) -> Vec<String> {
        outline(lang, text).iter().map(|piece| format!("{} {} | {}", piece.line, piece.heading, piece.text.replace('\n', "/"))).collect()
    }

    #[test]
    fn rust_gives_its_public_items_without_their_code() {
        let text = r#"//! Talks to a server.
use std::fmt;

/// A client. Make one and keep it.
#[derive(
    Clone,
    Debug
)]
pub struct Client {
    /// Tried this often.
    pub retries: u32,
    inner: Inner,
}

impl<T: Into<Url>> Client<T> {
    /// Send a GET request.
    ///
    /// # Errors
    ///
    /// When the address is wrong.
    pub async fn get<U>(
        &self,
        url: U,
    ) -> Result<Reply, Error>
    where
        U: Into<Url>,
    {
        let secret = 1;
    }

    fn hidden(&self) {}
    pub(crate) fn also_hidden(&self) {}
}

impl fmt::Display for Client {
    fn fmt(&self) -> fmt::Result { Ok(()) }
}

/// Reads from it.
pub trait Source {
    /// The next one.
    fn next(&mut self) -> Option<u8>;
}
pub const fn most() -> usize { 10 }
pub const LIMIT: usize = 10;
#[doc(hidden)]
pub fn kept_out() {}

/// Say it.
///
/// ```
/// # fn main() {
/// say!();
/// # }
/// ```
///
/// [it]: crate::it
#[macro_export]
macro_rules! say { () => { pub fn $name() {} } }

#[cfg(test)]
mod tests {
    pub fn not_this() {}
}
"#;
        let got = shown(Lang::Rust, text).join("\n");
        for part in [
            "1  | Talks to a server.",
            "pub struct Client {/    /// Tried this often./    pub retries: u32,/    // and private fields/}//A client. Make one and keep it.",
            // The line is that of the signature.
            "21 Client::get | pub async fn get<U>(/    &self,/    url: U,/) -> Result<Reply, Error>/where/    U: Into<Url>,//Send a GET request.//# Errors",
            "42 Source::next | fn next(&mut self) -> Option<u8>;//The next one.",
            "pub const fn most() -> usize",
            "pub const LIMIT: usize = 10;",
            "macro say!//Say it.//```/say!();/```",
        ] {
            assert!(got.contains(part), "{part}\n\n{got}");
        }
        for part in ["secret", "hidden", "not_this", "fmt::Result", "$name", "Inner", "kept_out", "fn main", "crate::it"] {
            assert!(!got.contains(part), "{part}\n\n{got}");
        }
    }

    #[test]
    fn types_keep_each_comment_with_what_it_is_about() {
        let long = "word ".repeat(150);
        let text = format!(
            r#"/** @license MIT */
import {{
  a
}} from './a.js';
/** Makes a store. */
export declare function create<T>(init: () => T): Store<T>;
export type Mode =
  | 'read'
  | 'write';
export interface Store<T> {{
  /**
   * Change the state.
   *
   * @param next what to change
   */
  set(next: Partial<T>): void;
  /** {long} */
  get(): T;
  private hidden;
}}
declare namespace React {{
  /** One time. */
  function useState<S>(initial: S): [S, (next: S) => void];
}}
export {{ create as default }};
"#
        );
        let got = shown(Lang::Types, &text);
        assert!(got.iter().any(|one| one.starts_with("6 ") && one.contains("// Makes a store./export declare function create<T>(init: () => T): Store<T>;")), "{got:#?}");
        assert!(got.iter().any(|one| one.contains("export type Mode =/  | 'read'/  | 'write';")), "{got:#?}");
        assert!(got.iter().any(|one| one.contains(" Store | export interface Store<T>//// Change the state./// @param next what to change/set(next: Partial<T>): void;")), "{got:#?}");
        assert!(got.iter().any(|one| one.contains(" Store | get(): T;") || one.contains("get(): T;")), "{got:#?}");
        assert!(got.iter().any(|one| one.contains(" React | declare namespace React//// One time./function useState<S>")), "{got:#?}");
        assert!(!got.iter().any(|one| one.contains("hidden") || one.contains("license") || one.contains("as default") || one.contains("./a.js")), "{got:#?}");
    }

    #[test]
    fn a_script_gives_what_its_comments_say() {
        let text = "/** @license\n * Copyright */\n/**\n * Waits for a pause.\n *\n * @param {number} wait ms\n */\nfunction debounce(func, wait) {\n  var secret\n}\n/** Its cache. */\nmemoize.Cache = MapCache;\n/** @private */\nfunction inner() {}\nfunction bare() {}\n";
        let got = shown(Lang::Script, text);
        assert_eq!(got, ["3  | function debounce(func, wait)//Waits for a pause.//@param {number} wait ms//memoize.Cache = MapCache;//Its cache."]);
    }

    #[test]
    fn python_gives_signatures_and_docstrings() {
        let text = r#"# coding
"""Requests for people."""
import os

class Session(Base):
    """Keeps cookies.

    Use it as a context manager.
    """
    timeout: float = 5.0
    _own: int = 1

    def __init__(self) -> None:
        self.x: int = 1

    @overload
    def get(
        self, url: str,
        **kwargs,
    ) -> Response:
        r"""Sends a GET request."""
        def inner():
            """not this"""
        return 1

    def _hidden(self):
        """nor this"""

async def fetch(url): ...
def last(a, b):
    return a
"#;
        let got = shown(Lang::Python, text).join("\n");
        for part in [
            "2  | Requests for people.",
            "class Session(Base)//Keeps cookies.//Use it as a context manager./    timeout: float = 5.0",
            "def __init__(self) -> None",
            "def get(/    self, url: str,/    **kwargs,/) -> Response//Sends a GET request.",
            "async def fetch(url)//def last(a, b)",
        ] {
            assert!(got.contains(part), "{part}\n\n{got}");
        }
        for part in ["not this", "nor this", "_own", "inner", "self.x"] {
            assert!(!got.contains(part), "{part}\n\n{got}");
        }
    }

    #[test]
    fn go_gives_exported_names_with_their_comments() {
        let text = "// Copyright someone.\n\n//go:build linux\n\n// Package web serves pages.\npackage web\n\n// Engine is the whole of it.\ntype Engine struct {\n\tName string\n}\n\n// Run starts it.\nfunc (e *Engine) Run(addr ...string) (err error) {\n\tsecret()\n}\nfunc hidden() {}\nfunc (c *conn) Close() {}\nconst (\n\t// A is one.\n\tA = 1\n)\ntype Mode int\n";
        let got = shown(Lang::Go, text).join("\n");
        for part in ["Package web serves pages.", "type Engine struct {/\tName string/}//Engine is the whole of it.", "Engine.Run | func (e *Engine) Run(addr ...string) (err error)//Run starts it.", "const (/\t// A is one./\tA = 1/)", "type Mode int"] {
            assert!(got.contains(part), "{part}\n\n{got}");
        }
        assert!(!got.contains("secret") && !got.contains("hidden") && !got.contains("Close"), "{got}");
    }

    #[test]
    fn a_file_that_is_cut_off_or_not_what_it_says_is_no_trouble() {
        let odd = ["", "\n", "/**", "/** a", "pub fn", "pub fn a(", "impl", "impl<", "impl<T", "#[", "\"\"\"", "def", "def a(", "class A", "class A:", "type", "type A struct {", "func (", "func (a", "interface A {", "export", "export {", "const é = 'ü", "\u{feff}pub struct É {", "}", "  }", "type A =", "'''é", "pub const É: &str = \"é"];
        let long = format!("pub const A: &str = \"{}", "é".repeat(400));
        for lang in [Lang::Rust, Lang::Types, Lang::Script, Lang::Python, Lang::Go] {
            for one in odd.iter().copied().chain([long.as_str()]) {
                for other in odd {
                    outline(lang, &format!("{one}\n{other}"));
                    outline(lang, &format!("{one} {other}"));
                }
            }
        }
    }
}
