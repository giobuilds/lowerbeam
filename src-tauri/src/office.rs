//! The text of a Word (.docx) or LibreOffice (.odt) document.
//!
//! Both are a ZIP with the text in one XML file. It comes out as Markdown, so
//! headings are still headings. A file is somebody else's work and may be
//! broken on purpose: nothing here trusts a number that stands in it.

use std::io::Read;

/// A small ZIP can hold a very large file. No document has this much text.
const MOST: u64 = 64 * 1024 * 1024;

pub fn docx(file: &[u8]) -> Result<String, String> {
    Ok(text_of(&unzip(file, "word/document.xml")?, &WORD))
}

pub fn odt(file: &[u8]) -> Result<String, String> {
    Ok(text_of(&unzip(file, "content.xml")?, &LIBRE))
}

fn number(bytes: &[u8], at: usize, size: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(size)?)?;
    Some(bytes.iter().rev().fold(0, |sum, byte| sum << 8 | usize::from(*byte)))
}

/// One file out of a ZIP, by its name.
fn unzip(file: &[u8], wanted: &str) -> Result<String, String> {
    let entry = || {
        // The list of files is at the end, before a comment of at most 64 KB.
        let tail = file.len().saturating_sub(65_557);
        let end = tail + file.get(tail..)?.windows(4).rposition(|four| four == b"PK\x05\x06")?;
        let mut at = number(file, end + 16, 4)?;
        for _ in 0..number(file, end + 10, 2)? {
            if file.get(at..at.checked_add(4)?)? != b"PK\x01\x02" {
                return None;
            }
            let name_length = number(file, at + 28, 2)?;
            let name = file.get(at + 46..at + 46 + name_length)?;
            if name == wanted.as_bytes() {
                let (locked, method, size, start) = (number(file, at + 8, 2)? & 1, number(file, at + 10, 2)?, number(file, at + 20, 4)?, number(file, at + 42, 4)?);
                let data = start.checked_add(30)?.checked_add(number(file, start.checked_add(26)?, 2)?)?.checked_add(number(file, start.checked_add(28)?, 2)?)?;
                return Some((locked, method, file.get(data..data.checked_add(size)?)?));
            }
            at += 46 + name_length + number(file, at + 30, 2)? + number(file, at + 32, 2)?;
        }
        None
    };
    let (locked, method, data) = entry().ok_or("it is not a document of the kind its name says, or it is damaged")?;
    let mut text = Vec::new();
    match (locked, method) {
        (0, 0) => text.extend_from_slice(data),
        (0, 8) => {
            flate2::read::DeflateDecoder::new(data).take(MOST).read_to_end(&mut text).map_err(|_| "it is damaged")?;
        }
        _ => return Err("it needs a password".into()),
    }
    Ok(String::from_utf8_lossy(&text).into_owned())
}

struct Kind {
    /// The element the document's text is in.
    body: &'static str,
    /// Text counts only inside this one, where the format has such an element.
    text: Option<&'static str>,
    paragraph: &'static str,
    row: &'static str,
    cell: &'static str,
    tab: &'static str,
    line: &'static str,
    /// What is in these is not part of the text: old versions, comments.
    without: &'static [&'static str],
}

const WORD: Kind = Kind { body: "w:body", text: Some("w:t"), paragraph: "w:p", row: "w:tr", cell: "w:tc", tab: "w:tab", line: "w:br", without: &["w:del"] };
const LIBRE: Kind = Kind {
    body: "office:text",
    text: None,
    paragraph: "text:p",
    row: "table:table-row",
    cell: "table:table-cell",
    tab: "text:tab",
    line: "text:line-break",
    without: &["text:tracked-changes", "office:annotation", "text:note-citation"],
};

/// `w:val` out of `<w:pStyle w:val="Heading1"/>`.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let from = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    tag[from..].split('"').next()
}

/// How deep a heading is, from the name of its style. Word translates it.
fn word_heading(style: &str) -> Option<usize> {
    let style = style.to_lowercase();
    let name = style.trim_end_matches(|c: char| c.is_ascii_digit());
    let level = style[name.len()..].parse().ok()?;
    ["heading", "berschrift", "überschrift", "titre", "titolo", "ttulo", "título", "kop", "rubrik", "overskrift"].contains(&name).then_some(level)
}

fn text_of(xml: &str, kind: &Kind) -> String {
    let mut out = String::new();
    // Text stands between the tags, so it is what is before each of them.
    let (mut in_body, mut in_text, mut in_row, mut without) = (false, false, false, None::<&str>);
    let mut paragraph = String::new();
    let mut heading = 0;
    for piece in xml.split('<').skip(1) {
        let Some((tag, after)) = piece.split_once('>') else { continue };
        let (closes, alone) = (tag.starts_with('/'), tag.ends_with('/'));
        let name = tag.trim_start_matches('/').split([' ', '/', '\n', '\r', '\t']).next().unwrap_or("");
        if let Some(outer) = without {
            if closes && name == outer {
                without = None;
            } else {
                continue;
            }
        } else if in_body && !closes && !alone && kind.without.contains(&name) {
            without = Some(name);
            continue;
        }
        if name == kind.body {
            in_body = !closes;
        }
        if !in_body {
            continue;
        }
        if Some(name) == kind.text {
            in_text = !closes && !alone;
        } else if name == kind.tab || name == kind.line {
            paragraph.push(if name == kind.tab { '\t' } else { '\n' });
        } else if name == "text:s" {
            paragraph.push(' ');
        } else if name == "w:pStyle" {
            heading = attribute(tag, "w:val").and_then(word_heading).unwrap_or(0);
        } else if name == "text:h" && !closes {
            heading = attribute(tag, "text:outline-level").and_then(|level| level.parse().ok()).unwrap_or(1);
        } else if name == kind.row {
            in_row = !closes;
            if closes {
                out.push_str("\n\n");
            }
        } else if name == kind.cell && closes {
            out.push_str(" | ");
        }
        if (name == kind.paragraph || name == "text:h") && (closes || alone) {
            let text = crate::web::decode_entities(paragraph.trim());
            if !text.is_empty() {
                if (1..=6).contains(&heading) && !in_row {
                    out.push_str(&"#".repeat(heading));
                    out.push(' ');
                }
                out.push_str(&text);
                out.push_str(if in_row { " " } else { "\n\n" });
            }
            paragraph.clear();
            heading = 0;
        }
        if in_text || kind.text.is_none() {
            paragraph.push_str(after);
        }
    }
    out
}

/// A ZIP with one file in it, for tests.
#[cfg(test)]
pub fn zipped(name: &str, text: &str) -> Vec<u8> {
    use std::io::Write;
    let mut deflate = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    deflate.write_all(text.as_bytes()).unwrap();
    let data = deflate.finish().unwrap();
    let sizes = [data.len() as u32, text.len() as u32].map(u32::to_le_bytes).concat();
    let mut file = [b"PK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0".as_slice(), &sizes, &(name.len() as u16).to_le_bytes(), &[0, 0], name.as_bytes(), &data].concat();
    let list = file.len() as u32;
    file.extend([b"PK\x01\x02\x14\0\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0".as_slice(), &sizes, &(name.len() as u16).to_le_bytes(), &[0; 16], name.as_bytes()].concat());
    let length = file.len() as u32 - list;
    file.extend([b"PK\x05\x06\0\0\0\0\x01\0\x01\0".as_slice(), &length.to_le_bytes(), &list.to_le_bytes(), &[0, 0]].concat());
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCX: &str = r#"<?xml version="1.0"?><w:document><w:body>
        <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>House &amp; garden</w:t></w:r></w:p>
        <w:p><w:r><w:t xml:space="preserve">The rent is </w:t></w:r><w:del><w:r><w:t>900</w:t></w:r></w:del><w:r><w:t>950 euros.</w:t></w:r></w:p><w:p/>
        <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Gas</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>40</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        <w:p><w:r><w:instrText>PAGE 1</w:instrText></w:r><w:r><w:t>End</w:t><w:br/><w:t>line</w:t></w:r></w:p></w:body></w:document>"#;

    #[test]
    fn a_word_document_keeps_its_headings_and_tables() {
        let text = docx(&zipped("word/document.xml", DOCX)).unwrap();
        assert_eq!(text, "# House & garden\n\nThe rent is 950 euros.\n\nGas  | 40  | \n\nEnd\nline\n\n");
        for (style, level) in [("Heading2", Some(2)), ("berschrift1", Some(1)), ("Titre3", Some(3)), ("Normal", None), ("Heading", None), ("List2", None)] {
            assert_eq!(word_heading(style), level, "{style}");
        }
    }

    #[test]
    fn a_libreoffice_document_does_too() {
        let xml = r#"<office:document-content><office:automatic-styles><style:p>no</style:p></office:automatic-styles><office:body><office:text>
            <text:tracked-changes><text:p>an old line</text:p></text:tracked-changes><text:h text:style-name="x" text:outline-level="2">Pets</text:h>
            <text:p text:style-name="P1">Dogs<text:s text:c="2"/><text:span>need</text:span> consent.<office:annotation><text:p>ask Kim</text:p></office:annotation></text:p></office:text></office:body></office:document-content>"#;
        assert_eq!(odt(&zipped("content.xml", xml)).unwrap(), "## Pets\n\nDogs need consent.\n\n");
    }

    #[test]
    fn a_broken_file_is_refused_and_never_ends_the_app() {
        let whole = zipped("word/document.xml", DOCX);
        assert!(docx(b"").is_err() && docx(b"PK\x05\x06").is_err() && odt(&whole).is_err());
        for length in 0..whole.len() {
            let _ = docx(&whole[..length]);
        }
        for at in 0..whole.len() {
            for byte in [0, 0x7f, 0xff] {
                let mut broken = whole.clone();
                broken[at] = byte;
                let _ = docx(&broken);
            }
        }
        let mut locked = whole.clone();
        let list = whole.windows(4).position(|four| four == b"PK\x01\x02").unwrap();
        locked[list + 8] = 1;
        assert_eq!(docx(&locked).unwrap_err(), "it needs a password");
    }
}
