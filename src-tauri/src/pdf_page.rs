//! The page a document is printed from, whichever web engine prints it.

const STYLE: &str = "
@page { margin: 18mm 16mm; }
body { font: 11pt/1.5 sans-serif; color: #111; margin: 0; overflow-wrap: anywhere; }
h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 1.2em 0 .4em; break-after: avoid; }
h1 { font-size: 20pt; } h2 { font-size: 15pt; } h3 { font-size: 12.5pt; } h4, h5, h6 { font-size: 11pt; }
body > :first-child { margin-top: 0; }
p, ul, ol, table, pre, blockquote { margin: 0 0 .8em; }
a { color: #1a4f9c; }
table { border-collapse: collapse; width: 100%; font-size: 10pt; }
th, td { border: 1px solid #bbb; padding: 4pt 6pt; text-align: left; vertical-align: top; }
th { background: #f0f0f0; } tr { break-inside: avoid; }
code { font-family: monospace; font-size: .92em; }
pre { background: #f6f6f6; border: 1px solid #ddd; padding: 6pt 8pt; white-space: pre-wrap; font-size: 9.5pt; line-height: 1.4; }
blockquote { border-left: 3px solid #ccc; padding-left: 10pt; color: #444; }
hr { border: 0; border-top: 1px solid #ccc; margin: 1em 0; }
img { max-width: 100%; }
.code-head { display: none; }
";

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The whole page to print, around the sanitised HTML the window made.
pub fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:\">\
         <title>{}</title><style>{STYLE}</style></head><body>{body}</body></html>",
        escape(title)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_loads_nothing_and_its_title_is_text() {
        let page = page("a</title><script>", "<p>hi</p>");
        assert!(page.contains("default-src 'none'") && page.contains("<title>a&lt;/title&gt;&lt;script&gt;</title>"), "{page}");
        assert!(page.contains("<body><p>hi</p></body>"));
    }
}
