//! Finding the passages in a pile of text that a question is about.
//!
//! Text is cut into passages of a few sentences, and those are ranked by the
//! words they share with the question (BM25). That needs no second model, no
//! download and no graphics memory, and it can say why it found something. What
//! a person or a model writes is rarely the exact word in the text, so other
//! forms of a word, words joined to it and accents left out count too, for less.

use std::collections::HashMap;

/// Long enough to answer from, short enough that five of them fit a small context.
const PASSAGE: usize = 900;

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// The line it starts on, from 1.
    pub line: usize,
    /// The headings it stands under, such as `Setup › Windows`.
    pub heading: String,
    pub text: String,
}

/// Cut text at its headings and paragraphs. Only Markdown has headings.
pub fn pieces(text: &str, markdown: bool) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut now = Piece { line: 1, heading: String::new(), text: String::new() };
    let mut fence = false;
    let mut close = |now: &mut Piece| {
        let text = now.text.trim_matches(['\n', '\r']).trim_end();
        if !text.trim().is_empty() {
            out.push(Piece { text: text.to_string(), ..now.clone() });
        }
        now.text.clear();
    };
    for (index, line) in text.lines().enumerate() {
        fence ^= markdown && line.trim_start().starts_with("```");
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if markdown && !fence && (1..=6).contains(&level) && line[level..].starts_with(' ') {
            close(&mut now);
            headings.retain(|(other, _)| *other < level);
            headings.push((level, line[level..].trim().trim_end_matches('#').trim_end().to_string()));
            // The title of a document is on all of it, so the nearest two say more.
            let near = &headings[headings.len().saturating_sub(2)..];
            now.heading = near.iter().map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(" › ");
            continue;
        }
        // A paragraph ends here, or this line would make the passage too long.
        let full = now.text.len() + line.len() > PASSAGE;
        if full || (line.trim().is_empty() && now.text.len() > PASSAGE / 2) {
            close(&mut now);
        }
        if now.text.is_empty() {
            if line.trim().is_empty() {
                continue;
            }
            now.line = index + 1;
        }
        for part in short_enough(line) {
            if !now.text.is_empty() && now.text.len() + part.len() > PASSAGE {
                close(&mut now);
            }
            now.text.push_str(part);
        }
        now.text.push('\n');
    }
    close(&mut now);
    out
}

/// A line longer than a passage, cut after a sentence where there is one.
fn short_enough(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line;
    while rest.len() > PASSAGE {
        let mut end = PASSAGE;
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let part = &rest[..end];
        let sentence = part.rmatch_indices(['.', '!', '?', '。', '！', '？']).map(|(at, mark)| at + mark.len()).find(|at| *at > end / 2);
        let at = sentence.or_else(|| part.rfind(' ').map(|at| at + 1)).filter(|at| *at > 0).unwrap_or(end);
        out.push(&rest[..at]);
        rest = &rest[at..];
    }
    out.push(rest);
    out
}

/// A letter as it is compared: `É` as `e`, the joined `ﬁ` of a PDF as `fi`.
fn plain(letter: char, out: &mut String) {
    for c in letter.to_lowercase() {
        out.push_str(match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => "c",
            'ď' | 'đ' | 'ð' => "d",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ì'..='ï' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ł' | 'ĺ' | 'ļ' | 'ľ' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'ŕ' | 'ř' => "r",
            'ś' | 'ş' | 'š' | 'ș' => "s",
            'ţ' | 'ť' | 'ț' => "t",
            'ù'..='ü' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            'ß' => "ss",
            'æ' => "ae",
            'œ' => "oe",
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            other => {
                out.push(other);
                continue;
            }
        });
    }
}

/// Written without spaces between words.
fn unspaced(c: char) -> bool {
    matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{2FFFF}')
}

/// An accent on its own after its letter, or a hyphen that only shows at the end of a line.
fn unseen(c: char) -> bool {
    matches!(c, '\u{0300}'..='\u{036F}' | '\u{00AD}' | '\u{200B}'..='\u{200D}')
}

/// The words of a text. A name from code is there whole and in its parts:
/// `readFile` is also `read` and `file`.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().filter(|c| !unseen(*c)).peekable();
    while let Some(first) = chars.next() {
        if unspaced(first) {
            // Two characters at a time, as nothing says where a word ends.
            let pair = chars.peek().copied().filter(|c| unspaced(*c));
            out.push([Some(first), pair].into_iter().flatten().collect());
            continue;
        }
        if !first.is_alphanumeric() {
            continue;
        }
        let mut run = String::from(first);
        while let Some(next) = chars.next_if(|c| (c.is_alphanumeric() || *c == '_') && !unspaced(*c)) {
            run.push(next);
        }
        let (mut whole, mut part, mut parts) = (String::new(), String::new(), Vec::new());
        let mut before = first;
        for c in run.chars() {
            if (c == '_' || (c.is_uppercase() && before.is_lowercase())) && !part.is_empty() {
                parts.push(std::mem::take(&mut part));
            }
            if c != '_' {
                plain(c, &mut whole);
                plain(c, &mut part);
            }
            before = c;
        }
        if !parts.is_empty() {
            parts.extend((!part.is_empty()).then_some(part));
            out.extend(parts);
        }
        out.push(whole);
    }
    out
}

/// Words that say little of what a question is about.
const FILLER: &[&str] = &[
    "a", "about", "an", "and", "any", "are", "as", "at", "be", "by", "can", "did", "do", "does", "for", "from", "had", "has", "have", "how", "i",
    "if", "in", "is", "it", "its", "may", "me", "must", "my", "not", "of", "on", "or", "our", "should", "so", "tell", "that", "the", "their", "there", "these", "this", "to", "was", "we",
    "were", "what", "when", "where", "which", "who", "why", "will", "with", "you", "your",
];

/// Endings that make another form of the same word, in the languages that have them.
const ENDINGS: &[&str] = &[
    "", "a", "as", "d", "e", "ed", "em", "en", "er", "ern", "ers", "es", "ies", "ing", "ings", "ion", "ions", "ly", "ment", "ments", "n", "o", "os", "s", "y",
];

/// How much a word in the text counts for a word that was asked for.
fn likeness(asked: &str, word: &str) -> f32 {
    if asked == word {
        return 1.0;
    }
    let same = asked.bytes().zip(word.bytes()).take_while(|(a, b)| a == b).count();
    if let (Some(left), Some(right)) = (asked.get(same..), word.get(same..)) {
        let short = left.is_empty() && ["s", "ed", "ing", "ment", "ments"].contains(&right);
        if (same >= 4 || (same == 3 && short)) && ENDINGS.contains(&left) && ENDINGS.contains(&right) {
            return 0.6;
        }
    }
    // `Heizung` in `Heizungsrechnung`.
    if asked.len() >= 5 && word.contains(asked) {
        return 0.4;
    }
    0.0
}

struct Entry {
    /// How often each word is in it, by the word's number.
    counts: Vec<(u32, u16)>,
    length: f32,
    piece: Piece,
}

struct Text {
    name: String,
    entries: Vec<Entry>,
}

/// Texts to search, by name.
#[derive(Default)]
pub struct Library {
    numbers: HashMap<String, u32>,
    texts: Vec<Text>,
}

#[derive(Debug)]
pub struct Found<'a> {
    pub name: &'a str,
    pub piece: &'a Piece,
}

impl Library {
    /// Add a text, or put a newer one in the place of the one with that name.
    pub fn put(&mut self, name: &str, pieces: Vec<Piece>) {
        let titles = words(name);
        let entries = pieces
            .into_iter()
            .map(|piece| {
                let own = words(&piece.text);
                let length = own.len() as f32;
                let mut counts: HashMap<u32, u16> = HashMap::new();
                // What it is called says what it is about, as if it were written in it once.
                for word in own.into_iter().chain(words(&piece.heading)).chain(titles.iter().cloned()) {
                    let next = self.numbers.len() as u32;
                    let count = counts.entry(*self.numbers.entry(word).or_insert(next)).or_default();
                    *count = count.saturating_add(1);
                }
                Entry { counts: counts.into_iter().collect(), length, piece }
            })
            .collect();
        self.remove(name);
        self.texts.push(Text { name: name.to_string(), entries });
    }

    pub fn remove(&mut self, name: &str) {
        self.texts.retain(|text| text.name != name);
    }

    pub fn passages(&self) -> usize {
        self.texts.iter().map(|text| text.entries.len()).sum()
    }

    /// The first passages of one text.
    pub fn start_of(&self, name: &str, most: usize) -> Vec<Found<'_>> {
        let text = self.texts.iter().find(|text| text.name == name);
        text.into_iter().flat_map(|text| text.entries.iter().take(most).map(|entry| Found { name: &text.name, piece: &entry.piece })).collect()
    }

    /// The first passages of all, in the order the texts were added.
    pub fn start(&self, most: usize) -> Vec<Found<'_>> {
        self.texts.iter().flat_map(|text| text.entries.iter().map(|entry| Found { name: &text.name, piece: &entry.piece })).take(most).collect()
    }

    /// The passages that fit best, best first. `only` keeps it to the texts it is true for.
    pub fn search(&self, question: &str, most: usize, only: impl Fn(&str) -> bool) -> Vec<Found<'_>> {
        let mut asked = words(question);
        asked.sort();
        asked.dedup();
        let filler: Vec<bool> = asked.iter().map(|word| FILLER.contains(&word.as_str())).collect();
        // `May` can be a month: such a word helps to choose, but finds nothing by itself.
        let all = filler.iter().all(|filler| *filler);
        let weight: Vec<f32> = filler.iter().map(|filler| if *filler && !all { 0.15 } else { 1.0 }).collect();
        // By a word's number: which asked words it answers, and how well.
        let mut wanted: HashMap<u32, Vec<(usize, f32)>> = HashMap::new();
        for (word, number) in &self.numbers {
            for (at, one) in asked.iter().enumerate() {
                let like = likeness(one, word);
                if like > 0.0 {
                    wanted.entry(*number).or_default().push((at, like));
                }
            }
        }
        let mut hits: Vec<(&str, &Entry, Vec<f32>)> = Vec::new();
        let mut within = vec![0f32; asked.len()];
        let (mut count, mut length) = (0f32, 0f32);
        for text in self.texts.iter().filter(|text| only(&text.name)) {
            for entry in &text.entries {
                count += 1.0;
                length += entry.length;
                let mut times = vec![0f32; asked.len()];
                for (number, often) in &entry.counts {
                    for (at, like) in wanted.get(number).into_iter().flatten() {
                        times[*at] += like * f32::from(*often);
                    }
                }
                within.iter_mut().zip(&times).for_each(|(within, times)| *within += f32::from(*times > 0.0));
                if times.iter().zip(&weight).any(|(times, weight)| *times > 0.0 && *weight == 1.0) {
                    hits.push((&text.name, entry, times));
                }
            }
        }
        let average = (length / count.max(1.0)).max(1.0);
        let telling: Vec<f32> = within.iter().zip(&weight).map(|(within, weight)| weight * (1.0 + (count - within + 0.5) / (within + 0.5)).ln()).collect();
        let mut ranked: Vec<(f32, &str, &Entry)> = hits
            .into_iter()
            .map(|(name, entry, times)| {
                let room = 1.2 * (0.25 + 0.75 * entry.length / average);
                (times.iter().zip(&telling).map(|(times, telling)| telling * times * 2.2 / (times + room)).sum(), name, entry)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        // The weak ones only share a common word with the question.
        let floor = ranked.first().map_or(0.0, |best| best.0 * 0.3);
        ranked.into_iter().take(most).take_while(|(score, ..)| *score >= floor).map(|(_, name, entry)| Found { name, piece: &entry.piece }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(texts: &[(&str, &str)]) -> Library {
        let mut library = Library::default();
        for (name, text) in texts {
            library.put(name, pieces(text, true));
        }
        library
    }

    fn best(library: &Library, question: &str) -> String {
        library.search(question, 5, |_| true).first().map(|found| format!("{} | {}", found.name, found.piece.heading)).unwrap_or_default()
    }

    #[test]
    fn text_is_cut_at_its_headings_and_paragraphs() {
        let text = format!("# Guide\n\nHello.\n\n## Windows\nFirst line\nsecond line\n\n```\n# not a heading\n```\n## Linux\n{}\n\n{}\n", "long ".repeat(120), "more ".repeat(120));
        let cut = pieces(&text, true);
        let shown: Vec<(usize, &str, usize)> = cut.iter().map(|piece| (piece.line, piece.heading.as_str(), piece.text.len())).collect();
        assert_eq!(shown, [(3, "Guide", 6), (6, "Guide › Windows", 47), (13, "Guide › Linux", 599), (15, "Guide › Linux", 599)]);
        assert!(cut[1].text.contains("# not a heading"));
        assert_eq!(pieces("# only a comment\nx = 1", false)[0].text, "# only a comment\nx = 1");
        assert!(pieces("\n  \n", true).is_empty());
    }

    #[test]
    fn a_line_without_end_is_cut_after_a_sentence() {
        let cut = pieces(&"A sentence of some words. ".repeat(100), false);
        assert!(cut.len() == 3 && cut.iter().all(|piece| piece.text.len() <= PASSAGE && piece.text.ends_with('.')), "{cut:?}");
        let joined: usize = pieces(&"語".repeat(1000), false).iter().map(|piece| piece.text.chars().count()).sum();
        assert_eq!(joined, 1000);
    }

    #[test]
    fn words_are_compared_without_accents_case_or_code_spelling() {
        assert_eq!(words("Élève, naïve ﬁne Straße"), ["eleve", "naive", "fine", "strasse"]);
        assert_eq!(words("cafe\u{301} co\u{ad}operate"), ["cafe", "cooperate"]);
        assert_eq!(words("readFile read_to_string HTTP2"), ["read", "file", "readfile", "read", "to", "string", "readtostring", "http2"]);
        assert_eq!(words("東京都"), ["東京", "京都", "都"]);
        assert!(words(" – … ").is_empty());
    }

    #[test]
    fn another_form_of_a_word_counts_for_less() {
        for (asked, word) in [("heating", "heater"), ("policy", "policies"), ("invoice", "invoices"), ("pay", "payment"), ("miete", "mieten")] {
            assert_eq!(likeness(asked, word), 0.6, "{asked} {word}");
        }
        assert_eq!(likeness("rechnung", "heizungsrechnung"), 0.4);
        for (asked, word) in [("contract", "contrast"), ("insure", "insult"), ("car", "care"), ("port", "important"), ("é", "è")] {
            assert_eq!(likeness(asked, word), 0.0, "{asked} {word}");
        }
    }

    #[test]
    fn the_passage_a_question_is_about_comes_first() {
        let library = library(&[
            ("lease.md", "# Lease\n## Deposit\nThe tenant pays a deposit of two months' rent, returned within 30 days.\n## Pets\nCats are allowed. Dogs need the landlord's written consent.\n## Notice\nEither side may end the lease with three months' notice."),
            ("dishwasher.md", "# Manual\n## Warranty\nThe warranty lasts 24 months from the day of purchase.\n## Error codes\nE15 means that there is water in the base."),
            ("recipes/bread.md", "# Bread\nMix flour, water and salt. Bake for 40 minutes at 230 degrees."),
        ]);
        for (question, place) in [
            ("Can I keep a dog in the flat?", "lease.md | Lease › Pets"),
            ("how long is the dishwasher under warranty", "dishwasher.md | Manual › Warranty"),
            ("E15", "dishwasher.md | Manual › Error codes"),
            ("deposits", "lease.md | Lease › Deposit"),
            ("baking temperature bread", "recipes/bread.md | Bread"),
        ] {
            assert_eq!(best(&library, question), place, "{question}");
        }
        assert_eq!(best(&library, "motorcycle insurance"), "");
        assert_eq!(best(&library, "is it on the"), "dishwasher.md | Manual › Error codes");
        assert_eq!(best(&library, "is it a motorcycle"), "");
        assert_eq!(library.search("water", 5, |name| name.starts_with("recipes/")).len(), 1);
    }

    #[test]
    fn a_newer_text_takes_the_place_of_the_older_one() {
        let mut library = library(&[("a.md", "The code is 1234."), ("b.md", "Nothing here.")]);
        library.put("a.md", pieces("The number is 9876.", true));
        assert_eq!((library.search("1234", 5, |_| true).len(), library.search("9876", 5, |_| true).len(), library.passages()), (0, 1, 2));
        library.remove("a.md");
        assert_eq!((library.search("9876", 5, |_| true).len(), library.passages()), (0, 1));
    }
}
