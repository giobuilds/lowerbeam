//! Web access for the model.
//!
//! The governing constraint is context, not bandwidth. One page of raw HTML is
//! about 14,000 tokens, roughly 43% of a conversation's whole context, while
//! the same page extracted to text is about 1,300 and its search snippet about
//! 380. So the model is never shown a page: it is shown text, and only when a
//! snippet was not enough.
//!
//! A page fetch reaches the public internet and nothing else. Chat runs tool
//! calls without asking, so a page that says "now read 127.0.0.1:8080/slots" is
//! an instruction the model may follow, and llama-server there has no API key.
//! Every address a fetch connects to is checked, and the connection is made to
//! the addresses that were checked rather than to a second lookup of the name,
//! so a name that answers publicly once and privately the next time is caught.
//! Every redirect is checked again from the start.

use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// A budget in characters, converted to tokens at roughly four characters each.
#[derive(Clone, Debug)]
pub struct Limits {
    pub max_results: usize,
    /// Characters of snippet kept per result.
    pub snippet_chars: usize,
    /// Characters of extracted text returned by a page fetch.
    pub page_chars: usize,
    /// Bytes downloaded before giving up, so a huge page cannot stall a reply.
    pub max_download_bytes: u64,
    pub timeout: Duration,
}

pub const DEFAULT_LIMITS: Limits = Limits {
    max_results: 5,
    snippet_chars: 240,
    page_chars: 6000,
    max_download_bytes: 3_000_000,
    timeout: Duration::from_secs(20),
};

const MAX_REDIRECTS: usize = 5;
const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/125 Safari/537.36";

/// Why an address is somewhere a page fetch must not reach, or None when it is
/// public. Loopback, the private ranges, link-local (where cloud metadata
/// lives), carrier-grade NAT, and the reserved and multicast blocks, in both
/// families. An IPv4 address written as IPv6 is checked as IPv4, and so is the
/// one a NAT64 or 6to4 address carries inside.
pub fn blocked_address(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return blocked_v4(mapped);
            }
            let words = v6.segments();
            if v6 == Ipv6Addr::LOCALHOST {
                Some("on this computer")
            } else if v6 == Ipv6Addr::UNSPECIFIED {
                Some("an unspecified address")
            } else if words[0] & 0xfe00 == 0xfc00 {
                Some("on the local network")
            } else if words[0] & 0xffc0 == 0xfe80 {
                Some("a link-local address")
            } else if words[0] == 0x2001 && words[1] == 0x0db8 {
                Some("a reserved address")
            } else if words[0] & 0xff00 == 0xff00 {
                Some("a multicast address")
            } else {
                // NAT64 (64:ff9b::/96) and 6to4 (2002::/16) carry an IPv4
                // address a gateway on the way unwraps and connects to.
                // Blocking the prefixes whole would refuse every page on an
                // IPv6-only network behind NAT64, so the address inside is
                // what is checked.
                embedded_ipv4(v6).and_then(blocked_v4)
            }
        }
    }
}

fn blocked_v4(ip: Ipv4Addr) -> Option<&'static str> {
    let o = ip.octets();
    if o[0] == 127 {
        Some("on this computer")
    } else if o[0] == 0 {
        Some("an unspecified address")
    } else if o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168) {
        Some("on the local network")
    } else if o[0] == 169 && o[1] == 254 {
        Some("a link-local address")
    } else if o[0] == 100 && (64..=127).contains(&o[1]) {
        Some("a carrier-grade NAT address")
    } else if (o[0] == 192 && o[1] == 0 && o[2] == 0) || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) || o[0] >= 240 {
        Some("a reserved address")
    } else if (224..=239).contains(&o[0]) {
        Some("a multicast address")
    } else {
        None
    }
}

/// Why nothing the app reads for the model may come from `ip`, or None. Beside
/// the addresses that are private everywhere, those on a network this computer
/// is part of: with IPv6 the devices at home have public ones.
pub fn refused_address(ip: IpAddr) -> Option<&'static str> {
    blocked_address(ip).or_else(|| on_one_of(ip, &crate::platform::network::own_networks()).then_some("on the local network"))
}

/// Whether `ip` is in one of `networks`, each an address and how many of its
/// first bits are the network's. With no such bits it stands for itself alone.
fn on_one_of(ip: IpAddr, networks: &[(IpAddr, u32)]) -> bool {
    let ip = match ip.to_canonical() {
        IpAddr::V6(v6) => embedded_ipv4(v6).map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    networks.iter().any(|(own, prefix)| {
        ip == *own
            || *prefix > 0
                && match (ip, own) {
                    (IpAddr::V4(a), IpAddr::V4(b)) => (a.to_bits() ^ b.to_bits()).leading_zeros() >= *prefix,
                    (IpAddr::V6(a), IpAddr::V6(b)) => (a.to_bits() ^ b.to_bits()).leading_zeros() >= *prefix,
                    _ => false,
                }
    })
}

/// The IPv4 address a NAT64 or 6to4 address carries, or None for any other.
pub fn embedded_ipv4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let w = ip.segments();
    let quad = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    if w[0] == 0x64 && w[1] == 0xff9b && w[2..6].iter().all(|word| *word == 0) {
        return Some(quad(w[6], w[7]));
    }
    if w[0] == 0x2002 {
        return Some(quad(w[1], w[2]));
    }
    None
}

/// Why a URL's host is somewhere a page should not take the reader unasked,
/// this computer or the local network, or None. A literal address is checked as
/// it is; `localhost` and its subdomains are this computer whatever DNS says;
/// any other name is resolved and refused if any address it has is. A name that
/// does not resolve is not private: the load will fail on its own.
pub fn private_host_reason(url: &str) -> Option<String> {
    private_host_reason_with(url, &|host| {
        (host, 80).to_socket_addrs().map(|addrs| addrs.map(|a| a.ip()).collect()).unwrap_or_default()
    })
}

pub fn private_host_reason_with(url: &str, resolve: &dyn Fn(&str) -> Vec<IpAddr>) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return refused_address(ip).map(str::to_string);
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Some("on this computer".into());
    }
    resolve(&host).into_iter().find_map(refused_address).map(str::to_string)
}

// ---------------------------------------------------------------- fetching

#[derive(Debug, Clone, PartialEq)]
pub struct PageResult {
    pub url: String,
    pub title: String,
    pub text: String,
    /// True when the page was longer than the budget and was cut.
    pub truncated: bool,
    pub bytes: usize,
}

/// Fetch one page and reduce it to readable text.
///
/// What is returned is capped, and says so when it was cut: silently
/// truncating leaves the model reasoning about half a document without
/// knowing it.
pub fn fetch_page(url: &str, limits: &Limits) -> Result<PageResult, String> {
    fetch_page_with(url, limits, &refused_address)
}

/// `blocked` decides which addresses are refused. Tests stand a loopback
/// address in for "public" with it; the tool itself always uses `refused_address`.
pub fn fetch_page_with(
    url: &str,
    limits: &Limits,
    blocked: &dyn Fn(IpAddr) -> Option<&'static str>,
) -> Result<PageResult, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("Only http and https addresses can be fetched.".into());
    }
    let mut at = url::Url::parse(url).map_err(|_| "That is not a web address.".to_string())?;
    let mut hop = 0;
    let response = loop {
        let response = guarded_get(&at, limits, blocked)?;
        let status = response.status();
        let location = response.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).map(str::to_string);
        match location {
            Some(location) if status.is_redirection() => {
                if hop == MAX_REDIRECTS {
                    return Err(format!("The page redirected more than {MAX_REDIRECTS} times."));
                }
                hop += 1;
                at = at.join(&location).map_err(|_| "The page redirected to an address that cannot be read.".to_string())?;
                if at.scheme() != "http" && at.scheme() != "https" {
                    return Err("The page redirected to an address that is not http or https.".into());
                }
            }
            _ => break response,
        }
    };
    let status = response.status();
    if !status.is_success() {
        return Err(format!("The page returned HTTP {}.", status.as_u16()));
    }
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let readable = ["text/html", "text/plain", "application/xhtml", "application/json"].iter().any(|t| kind.contains(t));
    if !readable {
        let shown = kind.split(';').next().unwrap_or("").trim();
        return Err(format!(
            "That address is {}, which cannot be read as a page.",
            if shown.is_empty() { "not text" } else { shown }
        ));
    }

    // Stop reading once the cap is passed, so one huge page cannot stall a reply.
    let mut body = Vec::new();
    response
        .take(limits.max_download_bytes)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    let raw = String::from_utf8_lossy(&body).into_owned();
    let plain = kind.contains("text/plain") || kind.contains("application/json");
    let text = if plain { raw.clone() } else { extract_readable_text(&raw) };
    let title = tag_contents(&raw, "title").map(|t| strip_tags(&t)).unwrap_or_default();
    let truncated = text.chars().count() > limits.page_chars;
    let text = if truncated {
        format!("{}\n\n[cut here — the page continues]", text.chars().take(limits.page_chars).collect::<String>())
    } else {
        text
    };
    Ok(PageResult {
        url: at.to_string(),
        title: if title.is_empty() { url.to_string() } else { title.chars().take(160).collect() },
        text,
        truncated,
        bytes: raw.len(),
    })
}

/// One GET that connects only to an address `blocked` allows. A literal
/// address is checked as it is. A name is resolved once, every address checked,
/// and the connection pinned to exactly those addresses, so what is checked is
/// what is connected to.
fn guarded_get(
    url: &url::Url,
    limits: &Limits,
    blocked: &dyn Fn(IpAddr) -> Option<&'static str>,
) -> Result<reqwest::blocking::Response, String> {
    let host = url.host_str().ok_or("That address has no host.")?.trim_matches(|c| c == '[' || c == ']').to_string();
    let port = url.port_or_known_default().ok_or("That address has no port.")?;
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(limits.timeout)
        .redirect(reqwest::redirect::Policy::none())
        // A proxy would be the thing connected to, not the page, and so
        // would be the address that is checked.
        .no_proxy()
        .user_agent(UA);
    if let Ok(ip) = host.parse::<IpAddr>() {
        if let Some(why) = blocked(ip) {
            return Err(refusal(&host, &ip.to_string(), why));
        }
    } else {
        let addrs: Vec<SocketAddr> = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| format!("Could not look up {host}: {e}."))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("Could not look up {host}."));
        }
        for addr in &addrs {
            if let Some(why) = blocked(addr.ip()) {
                return Err(refusal(&host, &addr.ip().to_string(), why));
            }
        }
        builder = builder.resolve_to_addrs(&host, &addrs);
    }
    builder
        .build()
        .map_err(|e| e.to_string())?
        .get(url.as_str())
        .header("accept", "text/html,text/plain;q=0.9")
        .send()
        .map_err(|e| e.to_string())
}

fn refusal(host: &str, address: &str, why: &str) -> String {
    let shown = if host == address { address.to_string() } else { format!("{host} ({address})") };
    format!(
        "{shown} is {why}, so it was not fetched. Only pages on the public internet can be read; \
         an address on this computer or the local network is refused even when a page or a redirect points there."
    )
}

// -------------------------------------------------------------- extraction

pub fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let decoded = tail.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &tail[1..end];
            let value = match name.to_ascii_lowercase().as_str() {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                other => other
                    .strip_prefix("#x")
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| other.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()))
                    .and_then(char::from_u32),
            };
            value.map(|ch| (ch, end + 1))
        });
        match decoded {
            Some((ch, used)) => {
                out.push(ch);
                rest = &tail[used..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn collapse_spaces(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    collapse_spaces(&decode_entities(&out))
}

fn starts_tag(lower: &str, at: usize, name: &str) -> bool {
    lower[at..].starts_with(&format!("<{name}"))
        && matches!(lower.as_bytes().get(at + name.len() + 1), Some(b' ' | b'>' | b'/' | b'\n' | b'\t' | b'\r'))
}

/// Everything between `<name ...>` and the first `</name`, for the first such element.
fn tag_contents(html: &str, name: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(&format!("<{name}")) {
        let at = from + rel;
        if starts_tag(&lower, at, name) {
            let open_end = at + lower[at..].find('>')? + 1;
            let close = open_end + lower[open_end..].find(&format!("</{name}"))?;
            return Some(html[open_end..close].to_string());
        }
        from = at + 1;
    }
    None
}

/// The page without the elements that are not prose, and without comments.
fn remove_blocks(html: &str, names: &[&str]) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        let Some(rel) = lower[i..].find('<') else {
            out.push_str(&html[i..]);
            break;
        };
        let start = i + rel;
        out.push_str(&html[i..start]);
        if lower[start..].starts_with("<!--") {
            if let Some(end) = lower[start + 4..].find("-->") {
                out.push(' ');
                i = start + 4 + end + 3;
                continue;
            }
        }
        let mut skipped = false;
        for name in names {
            if !starts_tag(&lower, start, name) {
                continue;
            }
            let close = format!("</{name}");
            if let Some(rel_close) = lower[start..].find(&close) {
                let after_close = start + rel_close + close.len();
                let end = lower[after_close..].find('>').map(|g| after_close + g + 1).unwrap_or(lower.len());
                out.push(' ');
                i = end;
                skipped = true;
                break;
            }
        }
        if !skipped {
            out.push('<');
            i = start + 1;
        }
    }
    out
}

/// Prose lines from HTML, keeping the shape of the page: blocks are lines,
/// list items are bullets, and consecutive repeats are dropped.
pub fn extract_readable_text(html: &str) -> String {
    let mut working = remove_blocks(
        html,
        &["script", "style", "noscript", "template", "svg", "canvas", "iframe", "nav", "header", "footer", "aside", "form"],
    );
    // If the page marks its content, trust it and drop the rest of the chrome.
    let first = ["article", "main"]
        .iter()
        .filter_map(|name| {
            let lower = working.to_ascii_lowercase();
            let mut from = 0;
            while let Some(rel) = lower[from..].find(&format!("<{name}")) {
                let at = from + rel;
                if starts_tag(&lower, at, name) {
                    return Some((at, *name));
                }
                from = at + 1;
            }
            None
        })
        .min_by_key(|(at, _)| *at);
    if let Some((_, name)) = first {
        if let Some(inner) = tag_contents(&working, name) {
            if strip_tags(&inner).chars().count() > 400 {
                working = inner;
            }
        }
    }
    render_lines(&working)
}

fn render_lines(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut chars = html.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        if ch != '<' {
            out.push(ch);
            continue;
        }
        let rest = &html[at + 1..];
        let looks_like_tag = rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!');
        let Some(end) = rest.find('>').filter(|_| looks_like_tag) else {
            out.push(' ');
            continue;
        };
        let tag = &rest[..end];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        let heading = name.len() == 2 && name.starts_with('h') && name.as_bytes()[1].is_ascii_digit() && name != "h0";
        let block = matches!(name.as_str(), "p" | "div" | "section" | "li" | "tr" | "blockquote" | "pre") || heading;
        if closing && block {
            out.push('\n');
        } else if name == "br" {
            out.push('\n');
        } else if !closing && name == "li" {
            out.push_str("\n• ");
        } else if !closing && heading {
            out.push_str("\n\n");
        } else {
            out.push(' ');
        }
        // Skip the tag body.
        for _ in 0..rest[..=end].chars().count() {
            chars.next();
        }
    }
    let mut lines: Vec<String> = Vec::new();
    for line in out.split('\n') {
        let line = collapse_spaces(&decode_entities(line));
        if !line.is_empty() && lines.last() != Some(&line) {
            lines.push(line);
        }
    }
    lines.join("\n")
}

// ------------------------------------------------------------------ search

#[derive(Debug, Clone, PartialEq)]
pub struct SearchResult {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[derive(Debug, PartialEq)]
pub enum SearchError {
    /// The engine refused, which is not the same as finding nothing.
    RateLimited,
    Failed(String),
}

impl From<String> for SearchError {
    fn from(message: String) -> Self {
        SearchError::Failed(message)
    }
}

const SEARCH_URL: &str = "https://html.duckduckgo.com/html/";
/// Identical queries within this window are answered from memory.
const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// DuckDuckGo starts refusing after roughly two rapid requests.
const MIN_GAP: Duration = Duration::from_millis(1500);
const RETRY_PAUSE: Duration = Duration::from_millis(2500);

/// Search without an API key, so the feature works out of the box.
///
/// DuckDuckGo's HTML endpoint is scraped rather than called as an API, so its
/// markup can change; a page with no results reads as nothing found, and a
/// refusal page as being rate limited.
pub struct Engine {
    endpoint: String,
    gap: Duration,
    retry_pause: Duration,
    cache: Mutex<HashMap<String, (Instant, Vec<SearchResult>)>>,
    last_request: Mutex<Option<Instant>>,
}

impl Engine {
    pub fn new(endpoint: &str, gap: Duration, retry_pause: Duration) -> Self {
        Self {
            endpoint: endpoint.into(),
            gap,
            retry_pause,
            cache: Mutex::new(HashMap::new()),
            last_request: Mutex::new(None),
        }
    }

    pub fn search(&self, query: &str, limits: &Limits) -> Result<Vec<SearchResult>, SearchError> {
        let key = query.trim().to_lowercase();
        if let Some((at, hit)) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            // A repeated query costs nothing and, more usefully, does not
            // spend one of the few requests the engine will accept.
            if at.elapsed() < CACHE_TTL {
                return Ok(hit.clone());
            }
        }
        // One retry after a pause: the limit is short-lived, and a model that
        // has to rephrase a perfectly good query wastes a whole round on it.
        for attempt in 0..2 {
            let wait = {
                let last = self.last_request.lock().unwrap_or_else(|e| e.into_inner());
                last.map(|at| self.gap.saturating_sub(at.elapsed())).unwrap_or_default()
            };
            thread::sleep(wait);
            if attempt > 0 {
                thread::sleep(self.retry_pause);
            }
            *self.last_request.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
            if let Some(results) = self.search_once(query, limits)? {
                self.cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (Instant::now(), results.clone()));
                return Ok(results);
            }
        }
        // Being rate limited is not the same as finding nothing, and saying so
        // lets the model stop rather than rephrase a query that was never the
        // problem.
        Err(SearchError::RateLimited)
    }

    /// None when the engine refused, as opposed to an empty result set.
    fn search_once(&self, query: &str, limits: &Limits) -> Result<Option<Vec<SearchResult>>, String> {
        let client = reqwest::blocking::Client::builder()
            .timeout(limits.timeout)
            .user_agent(UA)
            .build()
            .map_err(|e| e.to_string())?;
        let response = client
            .post(&self.endpoint)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("q={}", url_encode(query)))
            .send()
            .map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Ok(None);
        }
        let html = response.text().map_err(|e| e.to_string())?;
        // The refusal page is a short document mentioning an anomaly, with no results.
        let lowered = html.to_ascii_lowercase();
        let refused = ["anomaly", "unusual traffic", "captcha"].iter().any(|word| lowered.contains(word));
        if refused && !html.contains("result__a") {
            return Ok(None);
        }
        Ok(Some(parse_results(&html, limits)))
    }
}

fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| Engine::new(SEARCH_URL, MIN_GAP, RETRY_PAUSE))
}

fn parse_results(html: &str, limits: &Limits) -> Vec<SearchResult> {
    let mut results = Vec::new();
    for block in html.split("class=\"result results_links").skip(1) {
        let Some(at) = block.find("class=\"result__a\"") else { continue };
        let after = &block[at..];
        let Some(href_at) = after.find("href=\"") else { continue };
        let href_rest = &after[href_at + 6..];
        let Some(href_end) = href_rest.find('"') else { continue };
        let href = &href_rest[..href_end];
        let Some(open_end) = href_rest[href_end..].find('>') else { continue };
        let title_rest = &href_rest[href_end + open_end + 1..];
        let Some(title_end) = title_rest.find("</a>") else { continue };
        let title = strip_tags(&title_rest[..title_end]);
        let snippet = block
            .find("class=\"result__snippet\"")
            .and_then(|s| {
                let rest = &block[s..];
                let open = rest.find('>')?;
                let end = rest[open + 1..].find("</a>")?;
                Some(strip_tags(&rest[open + 1..open + 1 + end]))
            })
            .unwrap_or_default();
        let url = unwrap_redirect(&decode_entities(href));
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            continue;
        }
        results.push(SearchResult {
            title: title.chars().take(160).collect(),
            url,
            snippet: snippet.chars().take(limits.snippet_chars).collect(),
        });
        if results.len() >= limits.max_results {
            break;
        }
    }
    results
}

/// DuckDuckGo wraps results in a redirect; the real address is in `uddg`.
fn unwrap_redirect(href: &str) -> String {
    let marker = ["?uddg=", "&uddg="].iter().filter_map(|m| href.find(m).map(|at| at + m.len())).min();
    if let Some(start) = marker {
        let value = href[start..].split('&').next().unwrap_or("");
        return percent_decode(value);
    }
    if let Some(rest) = href.strip_prefix("//") {
        return format!("https://{rest}");
    }
    href.to_string()
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(byte) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(*byte as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Search through a SearXNG instance instead of the default engine.
///
/// SearXNG aggregates other engines and, on an instance you run yourself,
/// imposes no rate limit, which is the default's real weakness. It is the
/// person's own configured address, so it is allowed to be on this machine.
pub fn search_searxng(instance: &str, query: &str, limits: &Limits) -> Result<Vec<SearchResult>, String> {
    let url = format!("{}/search?q={}&format=json", instance.trim_end_matches('/'), url_encode(query));
    let response = reqwest::blocking::Client::builder()
        .timeout(limits.timeout)
        .user_agent(UA)
        .build()
        .map_err(|e| e.to_string())?
        .get(url)
        .header("accept", "application/json")
        .send()
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("The SearXNG instance returned HTTP {}.", response.status().as_u16()));
    }
    let json_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.contains("json"));
    if !json_type {
        // An instance with the JSON API switched off answers with its search
        // page, which is a configuration problem worth naming.
        return Err("That instance did not return JSON. Enable the json format in its settings.".into());
    }
    let body: Value = response.json().map_err(|e| e.to_string())?;
    Ok(body
        .get("results")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let url = row.get("url").and_then(Value::as_str)?;
                    if !(url.starts_with("http://") || url.starts_with("https://")) {
                        return None;
                    }
                    let text = |key: &str, cap: usize| -> String {
                        row.get(key).and_then(Value::as_str).unwrap_or("").chars().take(cap).collect()
                    };
                    Some(SearchResult { title: text("title", 160), url: url.into(), snippet: text("content", limits.snippet_chars) })
                })
                .take(limits.max_results)
                .collect()
        })
        .unwrap_or_default())
}

// -------------------------------------------------------------- the tools

pub fn tool_fail(name: &str, message: &str) -> Value {
    json!({ "ok": false, "summary": format!("{name} failed"), "content": format!("The tool failed: {message}") })
}

const SEARCH_RATE_LIMITED: &str = "The search engine is rate limiting requests";

/// `web_search`. A failed search is a result the model can read, not an error
/// that ends the reply and tells the person nothing.
pub fn run_search(query: &str, searxng: &str) -> Value {
    run_search_with(query, searxng, engine())
}

fn run_search_with(query: &str, searxng: &str, engine: &Engine) -> Value {
    if query.trim().is_empty() {
        return json!({ "ok": false, "summary": "Empty search", "content": "No query was given." });
    }
    let found = if searxng.trim().is_empty() {
        engine.search(query, &DEFAULT_LIMITS)
    } else {
        search_searxng(searxng.trim(), query, &DEFAULT_LIMITS).map_err(SearchError::Failed)
    };
    let results = match found {
        Ok(results) => results,
        Err(SearchError::RateLimited) => {
            // Told plainly, so the model waits or answers from what it has
            // instead of rephrasing a query that was never the problem.
            return json!({
                "ok": false,
                "summary": SEARCH_RATE_LIMITED,
                "content": "The search engine is temporarily refusing requests. Do not rephrase and retry — \
                            either answer from what you already have, or say that the search was unavailable."
            });
        }
        Err(SearchError::Failed(message)) => return tool_fail("web_search", &message),
    };
    if results.is_empty() {
        return json!({
            "ok": true,
            "summary": format!("Searched “{query}” — nothing found"),
            "content": format!("No results for \"{query}\".")
        });
    }
    // Numbered so the model can refer to a result, and compact so five of them
    // stay within a few hundred tokens.
    let content = results
        .iter()
        .enumerate()
        .map(|(i, r)| format!("[{}] {}\n{}\n{}", i + 1, r.title, r.url, r.snippet))
        .collect::<Vec<_>>()
        .join("\n\n");
    json!({
        "ok": true,
        "summary": format!("Searched “{query}” — {} results", results.len()),
        "content": content,
        "sources": results.iter().map(|r| json!({ "title": r.title, "url": r.url })).collect::<Vec<_>>()
    })
}

/// `fetch_page`.
pub fn run_fetch(url: &str) -> Value {
    match fetch_page(url, &DEFAULT_LIMITS) {
        Ok(page) => json!({
            "ok": true,
            "summary": format!(
                "Read {}{}",
                if page.title.is_empty() { &page.url } else { &page.title },
                if page.truncated { " (shortened)" } else { "" }
            ),
            "content": format!("{}\n{}\n\n{}", page.title, page.url, page.text),
            "sources": [{ "title": page.title, "url": page.url }]
        }),
        Err(message) => tool_fail("fetch_page", &message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn loopback_private_link_local_cgnat_unspecified_and_multicast_are_refused_in_both_families() {
        for address in [
            "127.0.0.1", "127.8.9.10", "10.1.2.3", "172.16.0.1", "172.31.255.255", "192.168.1.1", "169.254.169.254",
            "100.64.0.1", "100.127.255.255", "0.0.0.0", "224.0.0.1", "239.255.255.255", "255.255.255.255", "198.18.0.1",
            "192.0.0.8", "::1", "::", "fd00::1", "fe80::1", "ff02::1", "2001:db8::1", "::ffff:127.0.0.1", "::ffff:7f00:1",
            "::ffff:192.168.0.1",
        ] {
            assert!(blocked_address(ip(address)).is_some(), "{address}");
        }
    }

    #[test]
    fn public_addresses_beside_those_ranges_are_not() {
        for address in ["1.1.1.1", "172.32.0.1", "172.15.255.255", "100.128.0.1", "100.63.255.255", "8.8.8.8", "198.20.0.1", "2606:4700::1111"] {
            assert_eq!(blocked_address(ip(address)), None, "{address}");
        }
    }

    #[test]
    fn public_addresses_on_a_network_of_this_computer_are_local() {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let networks = [(ip("2a01:4f8:1:2::10"), 64), (ip("198.41.0.4"), 24), (ip("203.0.114.9"), 0)];
        for local in ["2a01:4f8:1:2::10", "2a01:4f8:1:2:ffff::1", "198.41.0.200", "::ffff:198.41.0.200", "64:ff9b::198.41.0.200", "203.0.114.9"] {
            assert!(on_one_of(ip(local), &networks), "{local}");
        }
        for public in ["2a01:4f8:1:3::10", "198.41.1.4", "1.1.1.1", "2606:4700::1111"] {
            assert!(!on_one_of(ip(public), &networks), "{public}");
        }
    }

    /// Whatever this computer's own addresses are, public ones among them.
    #[test]
    fn this_computers_own_addresses_are_refused() {
        let own = crate::platform::network::own_networks();
        assert!(own.iter().any(|(ip, _)| ip.is_loopback()), "{own:?}");
        for (ip, _) in own {
            assert!(refused_address(ip).is_some(), "{ip}");
            let host = if ip.is_ipv6() { format!("[{ip}]") } else { ip.to_string() };
            assert!(fetch_page(&format!("http://{host}:9/"), &DEFAULT_LIMITS).unwrap_err().contains("was not fetched"), "{ip}");
            assert!(private_host_reason(&format!("http://{host}/")).is_some(), "{ip}");
        }
    }

    #[test]
    fn the_cloud_metadata_address_is_named_for_what_it_is() {
        assert_eq!(blocked_address(ip("169.254.169.254")), Some("a link-local address"));
        assert_eq!(blocked_address(ip("100.64.0.1")), Some("a carrier-grade NAT address"));
    }

    #[test]
    fn the_ipv4_address_inside_nat64_and_6to4_is_read_out_and_checked() {
        let v6 = |text: &str| -> Ipv6Addr { text.parse().unwrap() };
        assert_eq!(embedded_ipv4(v6("64:ff9b::7f00:1")), Some(Ipv4Addr::new(127, 0, 0, 1)));
        assert_eq!(embedded_ipv4(v6("64:ff9b::192.168.1.1")), Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(embedded_ipv4(v6("2002:7f00:1::")), Some(Ipv4Addr::new(127, 0, 0, 1)));
        assert_eq!(embedded_ipv4(v6("2002:c0a8:101:5::1")), Some(Ipv4Addr::new(192, 168, 1, 1)));
        assert_eq!(embedded_ipv4(v6("2606:4700::1111")), None);
        assert_eq!(embedded_ipv4(v6("64:ff9b:1::7f00:1")), None);
        for address in ["64:ff9b::7f00:1", "64:ff9b::127.0.0.1", "64:ff9b::a9fe:a9fe", "2002:7f00:1::", "2002:c0a8:101::1", "2002:a00:1::"] {
            assert!(blocked_address(ip(address)).is_some(), "{address}");
        }
        assert_eq!(blocked_address(ip("64:ff9b::7f00:1")), Some("on this computer"));
        // A public address behind them is not, so an IPv6-only network can still read pages.
        for address in ["64:ff9b::808:808", "64:ff9b::8.8.8.8", "2002:808:808::1"] {
            assert_eq!(blocked_address(ip(address)), None, "{address}");
        }
    }

    #[test]
    fn a_link_is_held_by_what_its_host_is() {
        let none = |_: &str| Vec::new();
        let reason = |url: &str, resolve: &dyn Fn(&str) -> Vec<IpAddr>| private_host_reason_with(url, resolve);
        assert_eq!(reason("http://192.168.1.1/admin", &none).as_deref(), Some("on the local network"));
        assert_eq!(reason("http://127.0.0.1:8080/slots", &none).as_deref(), Some("on this computer"));
        assert_eq!(reason("http://[::1]:8080/", &none).as_deref(), Some("on this computer"));
        assert_eq!(reason("http://localhost:3000/", &none).as_deref(), Some("on this computer"));
        assert_eq!(reason("http://app.localhost/", &none).as_deref(), Some("on this computer"));
        // The URL parser reads 127.0.0.1 written as one number, or in hex, as the address it is.
        assert_eq!(reason("http://2130706433/", &none).as_deref(), Some("on this computer"));
        assert_eq!(reason("http://0x7f.1/", &none).as_deref(), Some("on this computer"));
        let lan = |_: &str| vec![ip("192.168.0.1")];
        assert_eq!(reason("http://router.lan/", &lan).as_deref(), Some("on the local network"));
        let split = |_: &str| vec![ip("93.184.216.34"), ip("10.0.0.5")];
        assert_eq!(reason("https://split.example/", &split).as_deref(), Some("on the local network"));
        let public = |_: &str| vec![ip("93.184.216.34")];
        assert_eq!(reason("https://example.com/", &public), None);
        assert_eq!(reason("https://nowhere.invalid/", &none), None);
        assert_eq!(reason("not a url", &none), None);
    }

    // ---- a small HTTP server on a real socket

    struct Reply {
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
    }

    fn page(body: &str) -> Reply {
        Reply { status: 200, headers: vec![("content-type", "text/html".into())], body: body.as_bytes().to_vec() }
    }

    fn redirect(status: u16, to: &str) -> Reply {
        Reply { status, headers: vec![("location", to.into())], body: Vec::new() }
    }

    /// Serves `handler`'s answer for each request path on `host`, until the test process ends.
    fn serve(host: &str, handler: impl Fn(&str) -> Reply + Send + 'static) -> u16 {
        let listener = TcpListener::bind((host, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = Vec::new();
                let mut chunk = [0u8; 1024];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let request = String::from_utf8_lossy(&buf).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let reply = handler(&path);
                let mut head = format!("HTTP/1.1 {} X\r\ncontent-length: {}\r\nconnection: close\r\n", reply.status, reply.body.len());
                for (name, value) in &reply.headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&reply.body);
            }
        });
        port
    }

    /// 127.0.0.1 stands in for a public site; everything else is judged as usual.
    fn only_first(ip: IpAddr) -> Option<&'static str> {
        if ip == IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)) {
            None
        } else {
            blocked_address(ip)
        }
    }

    #[test]
    fn a_local_server_is_refused_by_address_and_by_name_without_a_request() {
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = hits.clone();
        let port = serve("127.0.0.1", move |_| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            page("<title>slots</title><p>secret slot state</p>")
        });
        for url in [
            format!("http://127.0.0.1:{port}/slots"),
            format!("http://localhost:{port}/slots"),
            format!("http://[::1]:{port}/"),
            format!("http://2130706433:{port}/"),
            "http://169.254.169.254/latest/meta-data/".to_string(),
        ] {
            let err = fetch_page(&url, &DEFAULT_LIMITS).unwrap_err();
            assert!(err.contains("so it was not fetched"), "{url}: {err}");
            assert!(err.contains("Only pages on the public internet can be read"), "{url}: {err}");
        }
        assert!(fetch_page("http://169.254.169.254/", &DEFAULT_LIMITS).unwrap_err().contains("a link-local address"));
        assert!(fetch_page(&format!("http://localhost:{port}/"), &DEFAULT_LIMITS).unwrap_err().contains("localhost ("));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0, "no connection was made");
    }

    #[test]
    fn every_redirect_is_checked_again() {
        let inner = serve("127.0.0.2", |_| page("<p>inner</p>"));
        let outer = serve("127.0.0.1", move |path| match path {
            "/away" => redirect(302, &format!("http://127.0.0.2:{inner}/")),
            "/hop" => redirect(301, "/plain"),
            "/loop" => redirect(302, "/loop"),
            "/ftp" => redirect(302, "ftp://example.com/x"),
            _ => page("<title>Plain</title><p>plain page</p>"),
        });
        let base = format!("http://127.0.0.1:{outer}");
        let get = |path: &str| fetch_page_with(&format!("{base}{path}"), &DEFAULT_LIMITS, &only_first);

        let plain = get("/").unwrap();
        assert_eq!(plain.title, "Plain");
        assert!(plain.text.contains("plain page"));
        let hopped = get("/hop").unwrap();
        assert_eq!(hopped.url, format!("{base}/plain"), "the final address is reported");
        assert!(hopped.text.contains("plain page"));
        let away = get("/away").unwrap_err();
        assert!(away.contains("127.0.0.2 is on this computer"), "{away}");
        assert!(get("/loop").unwrap_err().contains("redirected more than 5 times"));
        assert!(get("/ftp").unwrap_err().contains("not http or https"));
    }

    #[test]
    fn a_name_is_looked_up_once_and_the_connection_goes_to_what_was_checked() {
        // `localhost` resolves to loopback. With loopback allowed as the stand-in
        // for public, the fetch must still succeed, and only through the
        // addresses that were checked.
        let port = serve("127.0.0.1", |_| page("<p>pinned</p>"));
        let page = fetch_page_with(&format!("http://localhost:{port}/"), &DEFAULT_LIMITS, &|ip| {
            if ip.is_loopback() {
                None
            } else {
                Some("elsewhere")
            }
        })
        .unwrap();
        assert!(page.text.contains("pinned"));
    }

    #[test]
    fn a_compressed_page_an_error_and_an_unreadable_type_are_each_reported() {
        let port = serve("127.0.0.1", |path| match path {
            "/gz" => {
                use flate2::{write::GzEncoder, Compression};
                let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
                encoder.write_all(b"<title>Z</title><p>zipped page</p>").unwrap();
                Reply {
                    status: 200,
                    headers: vec![("content-type", "text/html".into()), ("content-encoding", "gzip".into())],
                    body: encoder.finish().unwrap(),
                }
            }
            "/missing" => Reply { status: 404, headers: vec![], body: b"no".to_vec() },
            "/image" => Reply { status: 200, headers: vec![("content-type", "image/png".into())], body: vec![0; 8] },
            "/text" => Reply { status: 200, headers: vec![("content-type", "text/plain; charset=utf-8".into())], body: b"just <text>".to_vec() },
            _ => page(""),
        });
        let get = |path: &str| fetch_page_with(&format!("http://127.0.0.1:{port}{path}"), &DEFAULT_LIMITS, &only_first);
        assert!(get("/gz").unwrap().text.contains("zipped page"));
        assert_eq!(get("/missing").unwrap_err(), "The page returned HTTP 404.");
        assert_eq!(get("/image").unwrap_err(), "That address is image/png, which cannot be read as a page.");
        assert_eq!(get("/text").unwrap().text, "just <text>", "plain text is not treated as markup");
        assert_eq!(fetch_page("ftp://example.com/", &DEFAULT_LIMITS).unwrap_err(), "Only http and https addresses can be fetched.");
    }

    #[test]
    fn a_long_page_is_cut_and_says_so_and_a_huge_one_is_not_read_to_the_end() {
        let long = format!("<p>{}</p>", "word ".repeat(5000));
        let port = serve("127.0.0.1", move |_| page(&long));
        let url = format!("http://127.0.0.1:{port}/");
        let cut = fetch_page_with(&url, &DEFAULT_LIMITS, &only_first).unwrap();
        assert!(cut.truncated);
        assert!(cut.text.ends_with("[cut here — the page continues]"));
        let small = Limits { max_download_bytes: 1000, ..DEFAULT_LIMITS };
        let capped = fetch_page_with(&url, &small, &only_first).unwrap();
        assert!(capped.bytes <= 1000, "{}", capped.bytes);
    }

    // ---- extraction

    #[test]
    fn a_page_is_reduced_to_its_prose() {
        let html = r#"<html><head><title>T &amp; U</title><style>p{color:red}</style><script>var x = "<p>no</p>"</script></head>
            <body><!-- hidden --><nav><a>Home</a><a>About</a></nav><header>Site header</header>
            <h1>Heading</h1><p>First   paragraph &amp; more&nbsp;text.</p><p>First paragraph &amp; more text.</p>
            <ul><li>one</li><li>two</li></ul><br>after<footer>Site footer</footer><form><input></form></body></html>"#;
        let text = extract_readable_text(html);
        assert!(text.contains("Heading"), "{text}");
        assert!(text.contains("First paragraph & more text."), "{text}");
        assert!(text.contains("• one") && text.contains("• two"), "{text}");
        for gone in ["Home", "Site header", "Site footer", "color:red", "var x", "hidden", "no<"] {
            assert!(!text.contains(gone), "{gone} in {text}");
        }
        // The same line twice in a row is kept once.
        assert_eq!(text.matches("First paragraph").count(), 1, "{text}");
        assert_eq!(tag_contents(html, "title").as_deref(), Some("T &amp; U"));
    }

    #[test]
    fn a_page_that_marks_its_content_is_read_from_there() {
        let article = "Real sentence of the article. ".repeat(30);
        let html = format!("<body><div>Sidebar clutter</div><article><p>{article}</p></article><div>Related links</div></body>");
        let text = extract_readable_text(&html);
        assert!(text.contains("Real sentence of the article."));
        assert!(!text.contains("Sidebar clutter") && !text.contains("Related links"), "{text}");
        // A marked element with almost nothing in it is not trusted.
        let thin = "<body><div>Everything that matters here</div><main>menu</main></body>";
        assert!(extract_readable_text(thin).contains("Everything that matters here"));
    }

    #[test]
    fn entities_decode_and_stray_ampersands_survive() {
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &#39;d&#39; &#x27;e&#x27; &quot;f&quot; &nbsp;g"), "a & b <c> 'd' 'e' \"f\"  g");
        assert_eq!(decode_entities("AT&T and &unknown; and R&D"), "AT&T and &unknown; and R&D");
        assert_eq!(decode_entities("&#128512; and &#xZZ;"), "😀 and &#xZZ;");
        assert_eq!(strip_tags("<b>bold</b> <i>and</i>&nbsp;more"), "bold and more");
    }

    // ---- search

    const RESULTS: &str = r#"<html><body>
        <div class="result results_links results_links_deep web-result"><h2 class="result__title">
          <a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa%3Fx%3D1&amp;rut=abc">Example <b>A</b></a></h2>
          <a class="result__snippet" href="//duckduckgo.com/l/?uddg=x">First &amp; snippet</a></div>
        <div class="result results_links results_links_deep web-result"><h2 class="result__title">
          <a rel="nofollow" class="result__a" href="https://direct.example/b">Direct B</a></h2></div>
        <div class="result results_links"><a class="result__a" href="javascript:alert(1)">Bad</a></div>
        </body></html>"#;

    #[test]
    fn results_are_parsed_unwrapped_and_limited() {
        let results = parse_results(RESULTS, &DEFAULT_LIMITS);
        assert_eq!(
            results,
            vec![
                SearchResult { title: "Example A".into(), url: "https://example.com/a?x=1".into(), snippet: "First & snippet".into() },
                SearchResult { title: "Direct B".into(), url: "https://direct.example/b".into(), snippet: String::new() },
            ]
        );
        let one = Limits { max_results: 1, ..DEFAULT_LIMITS };
        assert_eq!(parse_results(RESULTS, &one).len(), 1);
        assert_eq!(percent_decode("a%20b+c%2"), "a b c%2");
        assert_eq!(url_encode("rust & go?"), "rust+%26+go%3F");
    }

    fn engine_at(port: u16) -> Engine {
        Engine::new(&format!("http://127.0.0.1:{port}/html/"), Duration::ZERO, Duration::ZERO)
    }

    #[test]
    fn a_search_is_numbered_cached_and_empty_results_are_not_an_error() {
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = hits.clone();
        let port = serve("127.0.0.1", move |_| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            page(RESULTS)
        });
        let engine = engine_at(port);
        let result = run_search_with("Rust Lang", "", &engine);
        assert_eq!(result["ok"], true);
        assert_eq!(result["summary"], "Searched “Rust Lang” — 2 results");
        let content = result["content"].as_str().unwrap();
        assert!(content.starts_with("[1] Example A\nhttps://example.com/a?x=1\nFirst & snippet\n\n[2] Direct B"), "{content}");
        assert_eq!(result["sources"][1]["url"], "https://direct.example/b");
        // The same query, in any case, does not go to the engine again.
        run_search_with("  rust lang ", "", &engine);
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);

        let empty_port = serve("127.0.0.1", |_| page("<html><body>nothing</body></html>"));
        let none = run_search_with("zzz", "", &engine_at(empty_port));
        assert_eq!(none["ok"], true);
        assert_eq!(none["content"], "No results for \"zzz\".");
        assert_eq!(run_search_with("   ", "", &engine)["summary"], "Empty search");
    }

    #[test]
    fn being_refused_is_not_finding_nothing() {
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = hits.clone();
        let port = serve("127.0.0.1", move |_| {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            page("<html>Unfortunately, bots use DuckDuckGo too. There was an anomaly. Please complete the captcha.</html>")
        });
        let refused = run_search_with("anything", "", &engine_at(port));
        assert_eq!(refused["ok"], false);
        assert_eq!(refused["summary"], SEARCH_RATE_LIMITED);
        assert!(refused["content"].as_str().unwrap().contains("Do not rephrase and retry"));
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2, "one retry, then it says so");

        let down = serve("127.0.0.1", |_| Reply { status: 503, headers: vec![], body: vec![] });
        assert_eq!(run_search_with("x", "", &engine_at(down))["summary"], SEARCH_RATE_LIMITED);
    }

    #[test]
    fn searxng_is_the_persons_own_instance_and_may_be_on_this_machine() {
        let port = serve("127.0.0.1", |path| {
            assert!(path.starts_with("/search?q=hello+world&format=json"), "{path}");
            Reply {
                status: 200,
                headers: vec![("content-type", "application/json".into())],
                body: br#"{"results":[{"title":"T","url":"https://a.example/","content":"C"},{"title":"bad","url":"file:///etc/passwd"}]}"#.to_vec(),
            }
        });
        let result = run_search("hello world", &format!("http://127.0.0.1:{port}/"));
        assert_eq!(result["summary"], "Searched “hello world” — 1 results");
        assert_eq!(result["content"], "[1] T\nhttps://a.example/\nC");
        let html = serve("127.0.0.1", |_| page("<html>search page</html>"));
        let off = run_search("x", &format!("http://127.0.0.1:{html}"));
        assert_eq!(off["ok"], false);
        assert!(off["content"].as_str().unwrap().contains("Enable the json format"), "{off}");
    }

    #[test]
    fn the_fetch_tool_reports_the_page_or_the_reason() {
        let refused = run_fetch("http://127.0.0.1:1/");
        assert_eq!(refused["ok"], false);
        assert_eq!(refused["summary"], "fetch_page failed");
        assert!(refused["content"].as_str().unwrap().starts_with("The tool failed: 127.0.0.1 is on this computer"));
    }
}
