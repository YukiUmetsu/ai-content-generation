//! Page capture: robots check, page fetch, text extraction, evidence write.
//!
//! Page text is untrusted data. It is parsed into a tree and read as text; it
//! never selects a code path. Every tree walk here is iterative with an explicit
//! stack, because hostile pages nest elements thousands of levels deep.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use contentgen_core::{
    EVIDENCE_SCHEMA_VERSION, EvidenceBundle, PassageLocator, RightsStatus, SourceKind,
    SourcePassage, SourceRecord, SourceVersion, sha256_hex,
};
use markup5ever_rcdom::{Handle, NodeData};
use rusqlite::{Connection, params};
use url::Url;

use super::NewsError;
use super::html_text::{children, parse_document};
use super::safe_http::{FetchError, FetchRequest, Fetched, SafeHttp, is_blocked_host};
use super::urls::canonical_url;
use crate::research::evidence_store::insert_bundle;

const PAGE_MAX_BYTES: usize = 1_000_000;
const PAGE_ACCEPT: &str = "text/html";
const ROBOTS_MAX_BYTES: usize = 500_000;
const ROBOTS_ACCEPT: &str = "text/plain";
const ROBOTS_TTL_SECS: i64 = 86_400;
const ROBOTS_RETRY_SECS: i64 = 900;
const ROBOTS_MAX_RULES: usize = 1_000;
const AGENT_TOKEN: &str = "contentgennews";
const HOST_SPACING: Duration = Duration::from_secs(2);
const MAX_ATTEMPTS: i64 = 3;
const MAX_NESTING: usize = 1_000;
const PASSAGE_MAX_CHARS: usize = 600;
const MAX_LINKS: usize = 200;
const TITLE_MAX_CHARS: usize = 300;
const PARSER_VERSION: &str = "news-capture/1";

const VOID_TAGS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];
/// Elements whose end tag may be omitted: they close themselves instead of
/// nesting, so they never deepen the tree.
const OPTIONAL_END_TAGS: [&str; 17] = [
    "p", "li", "dt", "dd", "tr", "td", "th", "thead", "tbody", "tfoot", "option", "optgroup",
    "colgroup", "caption", "rb", "rt", "rp",
];
const RAW_TEXT_TAGS: [&str; 4] = ["script", "style", "textarea", "title"];
const DROPPED_TAGS: [&str; 10] = [
    "script", "style", "noscript", "nav", "header", "footer", "aside", "form", "svg", "iframe",
];
const PARAGRAPH_TAGS: [&str; 9] = ["p", "li", "h1", "h2", "h3", "h4", "blockquote", "pre", "td"];
const BLOCK_TAGS: [&str; 16] = [
    "br",
    "div",
    "p",
    "ul",
    "ol",
    "li",
    "tr",
    "td",
    "th",
    "table",
    "section",
    "h1",
    "h2",
    "h3",
    "h4",
    "blockquote",
];

/// What one page yielded. `paragraphs` are whitespace-collapsed and non-empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extracted {
    pub title: Option<String>,
    pub lang: Option<String>,
    pub paragraphs: Vec<String>,
    pub links: Vec<Url>,
}

/// A passage planned over the joined text, as character offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedPassage {
    pub start: u64,
    pub end: u64,
    pub body: String,
}

/// One item's result in a tick. `reason` is a short fixed name, never page text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOutcome {
    pub item_id: String,
    pub state: &'static str,
    pub reason: Option<String>,
}

/// Linear scan of start and end tags: true when real element nesting passes
/// `MAX_NESTING`. html5ever's tree builder is roughly quadratic in depth, so this
/// runs before any tree is built. End tags that may be omitted (`p`, `li`, ...) and
/// void elements do not deepen the tree. A self-closing slash is only honoured
/// inside `svg` or `math`, because HTML ignores it on HTML elements.
pub fn nesting_too_deep(html: &str) -> bool {
    let b = html.as_bytes();
    let mut depth = 0usize;
    // Depth at which the outermost svg/math opened, while inside one.
    let mut foreign: Option<usize> = None;
    let mut i = 0;
    while i < b.len() {
        let Some(offset) = b[i..].iter().position(|&c| c == b'<') else {
            break;
        };
        i += offset;
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            match find(&b[i + 4..], b"-->") {
                Some(p) => i += 4 + p + 3,
                None => break,
            }
            continue;
        }
        match rest.get(1).copied() {
            Some(b'!' | b'?') => match b[i..].iter().position(|&c| c == b'>') {
                Some(p) => i += p + 1,
                None => break,
            },
            Some(b'/') => {
                let (name, end) = tag_name(b, i + 2);
                let Some(close) = tag_end(b, end) else { break };
                i = close + 1;
                if !name.is_empty()
                    && !VOID_TAGS.contains(&name.as_str())
                    && !OPTIONAL_END_TAGS.contains(&name.as_str())
                {
                    depth = depth.saturating_sub(1);
                    if foreign.is_some_and(|d| depth <= d)
                        && matches!(name.as_str(), "svg" | "math")
                    {
                        foreign = None;
                    }
                }
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let (name, end) = tag_name(b, i + 1);
                let Some(close) = tag_end(b, end) else { break };
                let self_closing = close > end && b[close - 1] == b'/';
                i = close + 1;
                if RAW_TEXT_TAGS.contains(&name.as_str()) {
                    i = skip_raw_text(b, i, &name);
                }
                let counts = !VOID_TAGS.contains(&name.as_str())
                    && !OPTIONAL_END_TAGS.contains(&name.as_str())
                    && !(self_closing && foreign.is_some());
                if counts {
                    if matches!(name.as_str(), "svg" | "math") && foreign.is_none() {
                        foreign = Some(depth);
                    }
                    depth += 1;
                    if depth > MAX_NESTING {
                        return true;
                    }
                }
            }
            _ => i += 1,
        }
    }
    false
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn tag_name(b: &[u8], from: usize) -> (String, usize) {
    let mut end = from;
    while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'-' || b[end] == b':') {
        end += 1;
    }
    (
        String::from_utf8_lossy(&b[from.min(b.len())..end]).to_ascii_lowercase(),
        end,
    )
}

/// Index of the `>` closing the tag whose attributes start at `from`, skipping
/// quoted attribute values.
fn tag_end(b: &[u8], from: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (offset, &c) in b.get(from..)?.iter().enumerate() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'>') => return Some(from + offset),
            _ => {}
        }
    }
    None
}

/// Index just past the end tag of a raw-text element (`script`, `style`, ...).
fn skip_raw_text(b: &[u8], from: usize, name: &str) -> usize {
    let needle = format!("</{name}");
    let needle = needle.as_bytes();
    let mut i = from;
    while i + needle.len() <= b.len() {
        if b[i] == b'<' && b[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            return i;
        }
        i += 1;
    }
    b.len()
}

fn attr(node: &Handle, wanted: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == wanted)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn tag(node: &Handle) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(&name.local),
        _ => None,
    }
}

enum Step {
    Visit(Handle),
    Space,
}

/// Text of an element without dropped descendants, whitespace collapsed.
fn element_text(root: &Handle) -> String {
    let mut out = String::new();
    let mut stack = vec![Step::Visit(root.clone())];
    while let Some(step) = stack.pop() {
        let node = match step {
            Step::Space => {
                out.push(' ');
                continue;
            }
            Step::Visit(node) => node,
        };
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, .. } => {
                let local: &str = &name.local;
                if DROPPED_TAGS.contains(&local) {
                    continue;
                }
                let block = BLOCK_TAGS.contains(&local);
                if block {
                    out.push(' ');
                    stack.push(Step::Space);
                }
                stack.extend(children(&node).into_iter().rev().map(Step::Visit));
            }
            _ => stack.extend(children(&node).into_iter().rev().map(Step::Visit)),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Walk the parsed page by tag name. There is no selector engine: the content
/// root is the first `article`, else `main`, else any `role=main`, else `body`.
pub fn extract(html: &str, base: &Url) -> Extracted {
    let dom = parse_document(html);
    let mut page = Extracted::default();
    let (mut article, mut main, mut role_main, mut body) = (None, None, None, None);
    let mut stack = vec![dom.document.clone()];
    while let Some(node) = stack.pop() {
        if let Some(local) = tag(&node) {
            if DROPPED_TAGS.contains(&local) {
                continue;
            }
            match local {
                "html" if page.lang.is_none() => {
                    page.lang = attr(&node, "lang")
                        .map(|l| l.trim().chars().take(35).collect::<String>())
                        .filter(|l| !l.is_empty());
                }
                "title" if page.title.is_none() => {
                    let text = element_text(&node);
                    if !text.is_empty() {
                        page.title = Some(text.chars().take(TITLE_MAX_CHARS).collect());
                    }
                    continue;
                }
                "article" if article.is_none() => article = Some(node.clone()),
                "main" if main.is_none() => main = Some(node.clone()),
                "body" if body.is_none() => body = Some(node.clone()),
                _ => {}
            }
            if role_main.is_none()
                && attr(&node, "role").is_some_and(|r| r.trim().eq_ignore_ascii_case("main"))
            {
                role_main = Some(node.clone());
            }
        }
        if article.is_some() {
            break;
        }
        stack.extend(children(&node).into_iter().rev());
    }
    let Some(root) = article.or(main).or(role_main).or(body) else {
        return page;
    };

    let mut seen = HashSet::new();
    // The flag marks nodes inside a paragraph element, whose text was already
    // taken whole: only their links still count.
    let mut stack = vec![(root, false)];
    while let Some((node, in_paragraph)) = stack.pop() {
        let mut inside = in_paragraph;
        if let Some(local) = tag(&node) {
            if DROPPED_TAGS.contains(&local) {
                continue;
            }
            if local == "a"
                && page.links.len() < MAX_LINKS
                && let Some(href) = attr(&node, "href")
                && let Ok(joined) = base.join(href.trim())
                && let Some(link) = canonical_url(joined.as_str())
                && seen.insert(link.to_string())
            {
                page.links.push(link);
            }
            if !inside && PARAGRAPH_TAGS.contains(&local) {
                inside = true;
                let text = element_text(&node);
                if !text.is_empty() {
                    page.paragraphs.push(text);
                }
            }
        }
        stack.extend(children(&node).into_iter().rev().map(|c| (c, inside)));
    }
    page
}

/// Cut points for a paragraph over the passage limit: after the last `。` or
/// `. ` that fits, else a hard cut. Ranges are char indices into `chars`, trimmed.
fn split_long(chars: &[char]) -> Vec<(usize, usize)> {
    let len = chars.len();
    let mut ranges = Vec::new();
    let mut pos = 0;
    while pos < len {
        while pos < len && chars[pos].is_whitespace() {
            pos += 1;
        }
        if pos >= len {
            break;
        }
        let limit = (pos + PASSAGE_MAX_CHARS).min(len);
        let end = if len - pos <= PASSAGE_MAX_CHARS {
            len
        } else {
            (pos + 1..limit)
                .rev()
                .find(|&i| chars[i] == '。' || (chars[i] == '.' && chars[i + 1] == ' '))
                .map_or(limit, |i| i + 1)
        };
        let mut trimmed = end;
        while trimmed > pos && chars[trimmed - 1].is_whitespace() {
            trimmed -= 1;
        }
        ranges.push((pos, trimmed));
        pos = end;
    }
    ranges
}

/// Merge paragraphs into passages of at most 600 characters. A paragraph is never
/// split unless it alone is over the limit. Offsets index the paragraphs joined by
/// `\n\n`, counted in characters.
pub fn split_passages(paragraphs: &[String]) -> Vec<PlannedPassage> {
    let joined: Vec<char> = paragraphs.join("\n\n").chars().collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut group: Option<(usize, usize)> = None;
    let mut offset = 0;
    for paragraph in paragraphs {
        let chars: Vec<char> = paragraph.chars().collect();
        let len = chars.len();
        if len > PASSAGE_MAX_CHARS {
            spans.extend(group.take());
            spans.extend(
                split_long(&chars)
                    .into_iter()
                    .map(|(s, e)| (offset + s, offset + e)),
            );
        } else if let Some((start, _)) = group
            && offset + len - start <= PASSAGE_MAX_CHARS
        {
            group = Some((start, offset + len));
        } else {
            spans.extend(group.take());
            group = Some((offset, offset + len));
        }
        offset += len + 2;
    }
    spans.extend(group);
    spans
        .into_iter()
        .filter(|(s, e)| e > s)
        .map(|(start, end)| PlannedPassage {
            start: start as u64,
            end: end as u64,
            body: joined[start..end].iter().collect(),
        })
        .collect()
}

/// Disallow prefixes that apply to `User-agent: *` or `ContentGenNews`. Lines
/// without a colon, comments and unknown directives are ignored.
pub fn parse_robots(text: &str) -> Vec<String> {
    let mut rules = Vec::new();
    let (mut applies, mut after_agent) = (false, false);
    for raw in text.trim_start_matches('\u{feff}').lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "user-agent" => {
                if !after_agent {
                    applies = false;
                }
                let token = value.split('/').next().unwrap_or("").trim();
                applies |= token == "*" || token.eq_ignore_ascii_case(AGENT_TOKEN);
                after_agent = true;
            }
            "disallow" => {
                after_agent = false;
                if applies && !value.is_empty() && rules.len() < ROBOTS_MAX_RULES {
                    rules.push(value.to_string());
                }
            }
            _ => after_agent = false,
        }
    }
    rules
}

/// Per-origin robots.txt answers, kept for 24 hours. A missing or unreadable
/// robots.txt means allowed; a failure other than "not found" is remembered only
/// briefly so a dead host is not asked again for every item.
#[derive(Debug, Default)]
pub struct RobotsCache {
    entries: HashMap<String, (i64, Vec<String>)>,
}

impl RobotsCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn allowed(&mut self, http: &SafeHttp, url: &Url, now: i64) -> bool {
        let origin = url.origin().ascii_serialization();
        let fresh = self
            .entries
            .get(&origin)
            .is_some_and(|(expires, _)| now < *expires);
        if !fresh {
            let entry = match url.join("/robots.txt") {
                Ok(robots_url) => fetch_robots(http, &robots_url, now).await,
                Err(_) => (now + ROBOTS_RETRY_SECS, Vec::new()),
            };
            self.entries.insert(origin.clone(), entry);
        }
        let Some((_, rules)) = self.entries.get(&origin) else {
            return true;
        };
        let target = match url.query() {
            Some(query) => format!("{}?{query}", url.path()),
            None => url.path().to_string(),
        };
        !rules.iter().any(|rule| target.starts_with(rule.as_str()))
    }
}

async fn fetch_robots(http: &SafeHttp, url: &Url, now: i64) -> (i64, Vec<String>) {
    let result = http
        .get(FetchRequest {
            url,
            max_bytes: ROBOTS_MAX_BYTES,
            etag: None,
            last_modified: None,
            accept: ROBOTS_ACCEPT,
        })
        .await;
    match result {
        Ok(Fetched::Body { bytes, .. }) => (
            now + ROBOTS_TTL_SECS,
            parse_robots(&String::from_utf8_lossy(&bytes)),
        ),
        Err(FetchError::Status(code)) if (400..500).contains(&code) => {
            (now + ROBOTS_TTL_SECS, Vec::new())
        }
        _ => (now + ROBOTS_RETRY_SECS, Vec::new()),
    }
}

struct PendingItem {
    id: String,
    url: String,
    title: String,
    language: String,
    attempts: i64,
}

fn load_pending(conn: &Connection, limit: usize) -> Result<Vec<PendingItem>, NewsError> {
    let mut stmt = conn.prepare(
        "SELECT id, canonical_url, title, language, capture_attempts FROM news_items
         WHERE capture_state = 'pending'
         ORDER BY is_primary DESC, first_seen_at ASC, id ASC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit as i64], |row| {
        Ok(PendingItem {
            id: row.get(0)?,
            url: row.get(1)?,
            title: row.get(2)?,
            language: row.get(3)?,
            attempts: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn random_hex(prefix: &str) -> Result<String, NewsError> {
    let mut bytes = [0u8; 12];
    getrandom::getrandom(&mut bytes)
        .map_err(|_| NewsError::Invalid("unable to generate an identifier".to_string()))?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{prefix}_{hex}"))
}

fn rfc3339(epoch: i64) -> String {
    chrono::DateTime::from_timestamp(epoch, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn outcome(item: &PendingItem, state: &'static str, reason: Option<&str>) -> CaptureOutcome {
    CaptureOutcome {
        item_id: item.id.clone(),
        state,
        reason: reason.map(str::to_string),
    }
}

/// Record a terminal state; `attempted` counts a page request that was made.
fn finish(
    conn: &Connection,
    item: &PendingItem,
    state: &'static str,
    reason: &str,
    attempted: bool,
) -> Result<CaptureOutcome, NewsError> {
    conn.execute(
        "UPDATE news_items SET capture_state = ?2, capture_attempts = capture_attempts + ?3
         WHERE id = ?1",
        params![item.id, state, i64::from(attempted)],
    )?;
    Ok(outcome(item, state, Some(reason)))
}

/// A failed attempt: pending again until the third, then failed.
fn retry_or_fail(
    conn: &Connection,
    item: &PendingItem,
    reason: &str,
) -> Result<CaptureOutcome, NewsError> {
    let state = if item.attempts + 1 >= MAX_ATTEMPTS {
        "failed"
    } else {
        "pending"
    };
    finish(conn, item, state, reason, true)
}

fn build_bundle(
    item: &PendingItem,
    url: &Url,
    page: &Extracted,
    content_type: &str,
    bytes: &[u8],
    now: i64,
) -> Result<EvidenceBundle, NewsError> {
    let stamp = rfc3339(now);
    let source_id = random_hex("src")?;
    let version_id = random_hex("ver")?;
    let title = page
        .title
        .clone()
        .or_else(|| Some(item.title.trim().to_string()).filter(|t| !t.is_empty()))
        .unwrap_or_else(|| item.url.clone());
    let language = page.lang.clone().unwrap_or_else(|| item.language.clone());
    let metadata: BTreeMap<String, serde_json::Value> = BTreeMap::from([
        ("capturedFor".to_string(), "news-item".into()),
        ("itemId".to_string(), item.id.clone().into()),
    ]);
    let passages = split_passages(&page.paragraphs)
        .into_iter()
        .enumerate()
        .map(|(order, planned)| SourcePassage {
            schema_version: EVIDENCE_SCHEMA_VERSION,
            id: format!("{version_id}_p{order}"),
            source_version_id: version_id.clone(),
            passage_order: order as u32,
            locator: PassageLocator::CharOffset {
                start: planned.start,
                end: planned.end,
            },
            language: language.clone(),
            body_sha256: sha256_hex(planned.body.as_bytes()),
            body: planned.body,
            created_at: stamp.clone(),
        })
        .collect();
    Ok(EvidenceBundle {
        schema_version: EVIDENCE_SCHEMA_VERSION,
        source: SourceRecord {
            schema_version: EVIDENCE_SCHEMA_VERSION,
            id: source_id.clone(),
            source_kind: SourceKind::Web,
            canonical_uri: item.url.clone(),
            title,
            publisher: url.host_str().map(str::to_string),
            rights_status: RightsStatus::Unknown,
            created_at: stamp.clone(),
            metadata: metadata.clone(),
        },
        version: SourceVersion {
            schema_version: EVIDENCE_SCHEMA_VERSION,
            id: version_id,
            source_id,
            content_sha256: sha256_hex(bytes),
            retrieved_at: stamp.clone(),
            media_type: content_type.to_string(),
            byte_size: bytes.len() as u64,
            parser_version: PARSER_VERSION.to_string(),
            raw_artifact_id: None,
            created_at: stamp,
            metadata,
        },
        passages,
    })
}

/// Store the bundle, link the item to its version and keep its page links, in one
/// transaction.
fn store_capture(
    conn: &mut Connection,
    item: &PendingItem,
    bundle: &EvidenceBundle,
    links: &[Url],
) -> Result<(), NewsError> {
    let tx = conn.transaction()?;
    let inserted =
        insert_bundle(&tx, bundle).map_err(|e| NewsError::Invalid(format!("evidence: {e}")))?;
    tx.execute(
        "UPDATE news_items SET capture_state = 'captured', source_version_id = ?2,
            capture_attempts = capture_attempts + 1 WHERE id = ?1",
        params![item.id, inserted.version_id],
    )?;
    {
        let mut insert =
            tx.prepare("INSERT OR IGNORE INTO news_item_links(item_id, url) VALUES (?1, ?2)")?;
        for link in links {
            insert.execute(params![item.id, link.as_str()])?;
        }
    }
    tx.commit()?;
    Ok(())
}

const META_SCAN_BYTES: usize = 1_024;

/// Value of a `charset=` parameter or attribute in `text`, ASCII case-insensitive.
fn charset_label(text: &[u8]) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let at = find(&lower, b"charset")? + b"charset".len();
    let rest = lower[at..]
        .iter()
        .copied()
        .skip_while(|c| c.is_ascii_whitespace());
    let mut rest = rest.peekable();
    if rest.next()? != b'=' {
        return None;
    }
    let value: Vec<u8> = rest
        .skip_while(|c| c.is_ascii_whitespace() || matches!(c, b'"' | b'\''))
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b':' | b'.'))
        .collect();
    String::from_utf8(value).ok().filter(|v| !v.is_empty())
}

/// Page text as UTF-8, by declared charset: HTTP `Content-Type`, then a BOM,
/// then a `<meta>` in the first 1,024 bytes, then UTF-8. An unknown label means
/// UTF-8, and bad bytes become U+FFFD, so decoding never fails.
fn decode_page(bytes: &[u8], content_type: Option<&str>) -> String {
    let from_header = content_type
        .and_then(|c| charset_label(c.as_bytes()))
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()));
    if let Some(encoding) = from_header {
        return encoding.decode_without_bom_handling(bytes).0.into_owned();
    }
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        return encoding.decode(bytes).0.into_owned();
    }
    let head = &bytes[..bytes.len().min(META_SCAN_BYTES)];
    let encoding = find(&head.to_ascii_lowercase(), b"<meta")
        .and_then(|_| charset_label(head))
        .and_then(|label| encoding_rs::Encoding::for_label(label.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    encoding.decode_without_bom_handling(bytes).0.into_owned()
}

fn is_html(content_type: Option<&str>) -> bool {
    let Some(content_type) = content_type else {
        return true;
    };
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    essence.is_empty() || essence == "text/html" || essence == "application/xhtml+xml"
}

/// Capture up to `limit` pending items: primary items first, then oldest.
/// Returns how many were captured.
pub async fn capture_pending(
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    http: &SafeHttp,
    robots: &mut RobotsCache,
    now: i64,
    limit: usize,
) -> Result<usize, NewsError> {
    let outcomes =
        capture_pending_spaced(conn_factory, http, robots, now, limit, HOST_SPACING).await?;
    Ok(outcomes.iter().filter(|o| o.state == "captured").count())
}

/// `capture_pending` with the per-host spacing injected, reporting each item.
pub async fn capture_pending_spaced(
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    http: &SafeHttp,
    robots: &mut RobotsCache,
    now: i64,
    limit: usize,
    spacing: Duration,
) -> Result<Vec<CaptureOutcome>, NewsError> {
    let items = load_pending(&conn_factory()?, limit)?;
    let mut last_fetch: HashMap<String, Instant> = HashMap::new();
    let mut outcomes = Vec::with_capacity(items.len());
    // No connection is held across an await: each step opens its own.
    for item in items {
        let Ok(url) = Url::parse(&item.url) else {
            outcomes.push(finish(
                &conn_factory()?,
                &item,
                "failed",
                "invalid-url",
                false,
            )?);
            continue;
        };
        if is_blocked_host(&url) {
            outcomes.push(finish(
                &conn_factory()?,
                &item,
                "blocked",
                "blocked-host",
                false,
            )?);
            continue;
        }
        if !robots.allowed(http, &url, now).await {
            outcomes.push(finish(&conn_factory()?, &item, "blocked", "robots", false)?);
            continue;
        }
        let host = url.host_str().unwrap_or_default().to_string();
        if let Some(last) = last_fetch.get(&host) {
            let wait = spacing.saturating_sub(last.elapsed());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        let fetched = http
            .get(FetchRequest {
                url: &url,
                max_bytes: PAGE_MAX_BYTES,
                etag: None,
                last_modified: None,
                accept: PAGE_ACCEPT,
            })
            .await;
        last_fetch.insert(host, Instant::now());
        outcomes.push(match fetched {
            Err(
                err @ (FetchError::BlockedAddress
                | FetchError::BlockedScheme
                | FetchError::BlockedHost),
            ) => finish(&conn_factory()?, &item, "blocked", err.kind(), true)?,
            Err(FetchError::TooLarge) => {
                finish(&conn_factory()?, &item, "failed", "too-large", true)?
            }
            Err(err) => retry_or_fail(&conn_factory()?, &item, err.kind())?,
            Ok(Fetched::NotModified) => retry_or_fail(&conn_factory()?, &item, "not-modified")?,
            Ok(Fetched::Body {
                final_url,
                content_type,
                bytes,
                ..
            }) => {
                if !is_html(content_type.as_deref()) {
                    finish(&conn_factory()?, &item, "skipped", "not-html", true)?
                } else {
                    capture_body(conn_factory, &item, final_url, content_type, bytes, now).await?
                }
            }
        });
    }
    Ok(outcomes)
}

async fn capture_body(
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    item: &PendingItem,
    final_url: Url,
    content_type: Option<String>,
    bytes: Vec<u8>,
    now: i64,
) -> Result<CaptureOutcome, NewsError> {
    let charset_source = content_type.clone();
    // Parsing can be slow on hostile markup, so it never runs on the async workers.
    let parsed = tokio::task::spawn_blocking(move || {
        let html = decode_page(&bytes, charset_source.as_deref());
        if nesting_too_deep(&html) {
            return Err("too-deep");
        }
        let page = extract(&html, &final_url);
        if page.paragraphs.is_empty() {
            return Err("no-text");
        }
        Ok((page, bytes, final_url))
    })
    .await;
    let (page, bytes, final_url) = match parsed {
        Ok(Ok(done)) => done,
        Ok(Err(reason)) => return finish(&conn_factory()?, item, "failed", reason, true),
        Err(_) => return finish(&conn_factory()?, item, "failed", "extract-error", true),
    };
    let media_type = content_type
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| "text/html".to_string());
    let bundle = build_bundle(item, &final_url, &page, &media_type, &bytes, now)?;
    let mut conn = conn_factory()?;
    match store_capture(&mut conn, item, &bundle, &page.links) {
        Ok(()) => Ok(outcome(item, "captured", None)),
        Err(NewsError::Db(err)) => Err(NewsError::Db(err)),
        Err(_) => retry_or_fail(&conn, item, "store-rejected"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::news::safe_http::SafeHttp;
    use rusqlite::Connection;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const OPENAI_PAGE: &str = include_str!("../../tests/fixtures/news/page-openai.html");
    const PRESS_PAGE: &str = include_str!("../../tests/fixtures/news/page-press.html");
    const ROBOTS_DISALLOW: &str = include_str!("../../tests/fixtures/news/robots-disallow.txt");

    fn base() -> Url {
        Url::parse("https://example.com/news/post").unwrap()
    }

    fn joined(paragraphs: &[String]) -> Vec<char> {
        paragraphs.join("\n\n").chars().collect()
    }

    #[test]
    fn extract_keeps_article_text_and_drops_nav() {
        let page = extract(OPENAI_PAGE, &base());
        assert_eq!(
            page.title.as_deref(),
            Some("Introducing GPT-Example for developers | OpenAI")
        );
        assert_eq!(page.lang.as_deref(), Some("en"));
        assert_eq!(page.paragraphs[0], "Introducing GPT-Example for developers");
        assert!(page.paragraphs[1].starts_with(
            "OpenAI today released GPT-Example, a model that follows long instructions"
        ));
        let all = page.paragraphs.join("\n");
        for dropped in [
            "Navigation Item",
            "Header",
            "Footer",
            "Aside Text",
            "Form Text",
            "SCRIPT-TEXT",
            "color: red",
        ] {
            assert!(!all.contains(dropped), "{dropped} leaked into {all}");
        }
        assert!(all.contains("128,000-token context window"));
        assert!(all.contains("Better tool calling in multi-step tasks."));
        assert!(all.contains("Early testers reported fewer retries"));
    }

    #[test]
    fn extract_finds_role_main_and_collapses_whitespace() {
        let page = extract(PRESS_PAGE, &base());
        assert_eq!(page.lang, None);
        assert_eq!(page.paragraphs[0], "新モデル発表");
        assert!(page.paragraphs.iter().any(|p| p == "提供開始"));
        assert!(!page.paragraphs.join("").contains("メニュー"));
        let spaced = extract(
            "<body><p>a \n\t  b&nbsp;&nbsp;c</p><p>   </p></body>",
            &base(),
        );
        assert_eq!(spaced.paragraphs, vec!["a b c"]);
    }

    #[test]
    fn links_are_canonical_and_capped() {
        let page = extract(OPENAI_PAGE, &base());
        let links: Vec<&str> = page.links.iter().map(|u| u.as_str()).collect();
        assert_eq!(
            links,
            vec![
                "https://example.com/docs/gpt-example",
                "https://example.com/blog/safety"
            ]
        );
        let many: String = (0..300)
            .map(|i| format!("<a href=\"/p/{i}\">x</a>"))
            .collect();
        let capped = extract(
            &format!("<body><article><p>t</p>{many}</article></body>"),
            &base(),
        );
        assert_eq!(capped.links.len(), 200);
    }

    #[test]
    fn long_japanese_paragraph_splits_at_kuten() {
        let sentence = format!("{}。", "あ".repeat(49)); // 50 chars
        let paragraph = sentence.repeat(30); // 1,500 chars
        assert_eq!(paragraph.chars().count(), 1_500);
        let passages = split_passages(&[paragraph]);
        assert!(passages.len() >= 3);
        for passage in &passages {
            assert!(passage.body.chars().count() <= 600, "too long");
            assert!(passage.body.ends_with('。'), "mid-sentence cut");
        }
    }

    #[test]
    fn short_paragraphs_merge_and_oversized_ones_hard_split() {
        let short: Vec<String> = (0..4).map(|i| format!("{i}{}", "x".repeat(298))).collect();
        let merged = split_passages(&short);
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().all(|p| p.body.chars().count() <= 600));
        assert!(merged[0].body.contains("\n\n"));
        let blob = split_passages(&["y".repeat(1_300)]);
        let sizes: Vec<usize> = blob.iter().map(|p| p.body.chars().count()).collect();
        assert_eq!(sizes, vec![600, 600, 100]);
        assert!(split_passages(&[]).is_empty());
    }

    #[test]
    fn char_offsets_slice_back_to_passage_body() {
        let page = extract(OPENAI_PAGE, &base());
        let mut paragraphs = page.paragraphs.clone();
        paragraphs.push(format!("{}。", "い".repeat(1_000)));
        paragraphs.push(
            format!("{} {}", "word.".repeat(150), "tail. ".repeat(100))
                .trim()
                .to_string(),
        );
        let text = joined(&paragraphs);
        let passages = split_passages(&paragraphs);
        assert!(passages.len() > 2);
        for passage in passages {
            let slice: String = text[passage.start as usize..passage.end as usize]
                .iter()
                .collect();
            assert_eq!(slice, passage.body);
        }
    }

    #[test]
    fn nesting_check_counts_real_depth_only() {
        let flat = "<ul>".to_string() + &"<li>a<p>b".repeat(5_000) + "</ul>";
        assert!(!nesting_too_deep(&flat), "unclosed p/li are not nesting");
        assert!(!nesting_too_deep(&"<br><img src=x>".repeat(5_000)));
        assert!(!nesting_too_deep(&format!(
            "<svg>{}</svg>",
            "<path d=\"M0/>\"/>".repeat(5_000)
        )));
        assert!(
            nesting_too_deep(&"<div/>".repeat(1_001)),
            "HTML ignores the slash"
        );
        assert!(!nesting_too_deep(
            "<script>\"<div>\".repeat</script>".repeat(2_000).as_str()
        ));
        assert!(nesting_too_deep(&"<div>".repeat(1_001)));
        assert!(!nesting_too_deep(&"<div>".repeat(999)));
        assert!(!nesting_too_deep(&"<div></div>".repeat(5_000)));
    }

    #[test]
    fn robots_rules_match_our_agent_and_ignore_junk() {
        let rules = parse_robots(ROBOTS_DISALLOW);
        assert_eq!(rules, vec!["/private/".to_string(), "/secret".to_string()]);
        assert!(
            parse_robots("\u{feff}User-agent: ContentGenNews\nDisallow: /x")
                .contains(&"/x".to_string())
        );
        assert!(parse_robots("User-agent: other\nDisallow: /").is_empty());
        assert!(parse_robots("Disallow: /orphan").is_empty());
        assert!(parse_robots("\0\0not robots at all <html>").is_empty());
    }

    // ---- flow tests against a loopback stub ----

    type Hits = Arc<Mutex<Vec<(String, Instant)>>>;

    /// Serves `respond(path)` on loopback and records each request path with its time.
    async fn stub(respond: impl Fn(&str) -> Vec<u8> + Send + Sync + 'static) -> (String, Hits) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits: Hits = Arc::default();
        let log = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                log.lock().unwrap().push((path.clone(), Instant::now()));
                let reply = respond(&path);
                let _ = socket.write_all(&reply).await;
                let _ = socket.shutdown().await;
            }
        });
        (format!("http://{addr}"), hits)
    }

    fn reply(status: &str, content_type: &str, extra: &str, body: impl AsRef<[u8]>) -> Vec<u8> {
        let body = body.as_ref();
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    fn html(body: &str) -> Vec<u8> {
        reply("200 OK", "text/html; charset=utf-8", "", body)
    }

    fn not_found() -> Vec<u8> {
        reply("404 Not Found", "text/plain", "", "no")
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("news.db");
            let mut conn = db::open(&path).unwrap();
            db::migrate(&mut conn).unwrap();
            conn.execute(
                "INSERT INTO news_sources(id,name,url,lens,language,capture_pages,poll_active_minutes,poll_idle_minutes)
                 VALUES('s1','S','https://example.com/feed','official','en',1,10,60)",
                [],
            )
            .unwrap();
            Self { _dir: dir, path }
        }

        fn conn(&self) -> Connection {
            db::open(&self.path).unwrap()
        }

        fn add(&self, id: &str, url: &str, first_seen: i64, primary: bool) {
            self.conn()
                .execute(
                    "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language,is_primary,capture_state)
                     VALUES(?1,'s1',?1,?2,'Feed title',?3,'en',?4,'pending')",
                    rusqlite::params![id, url, first_seen, primary],
                )
                .unwrap();
        }

        fn state(&self, id: &str) -> (String, i64, Option<String>) {
            self.conn()
                .query_row(
                    "SELECT capture_state,capture_attempts,source_version_id FROM news_items WHERE id=?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap()
        }

        async fn tick(
            &self,
            robots: &mut RobotsCache,
            now: i64,
            spacing: Duration,
        ) -> Vec<CaptureOutcome> {
            let path = self.path.clone();
            let factory = move || db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
            let http = SafeHttp::for_testing().unwrap();
            capture_pending_spaced(&factory, &http, robots, now, 10, spacing)
                .await
                .unwrap()
        }
    }

    const NO_WAIT: Duration = Duration::ZERO;

    fn page_server_routes(path: &str) -> Vec<u8> {
        match path {
            "/robots.txt" => reply("200 OK", "text/plain", "", ROBOTS_DISALLOW),
            "/a" | "/b" => html(OPENAI_PAGE),
            "/private/x" => html(OPENAI_PAGE),
            _ => not_found(),
        }
    }

    fn japanese_page(meta: &str) -> String {
        format!(
            "<!doctype html><html><head>{meta}<title>日本語</title></head><body><article><p>国内企業が新しい生成AIモデルを発表しました。</p></article></body></html>"
        )
    }

    async fn captured_first_paragraph(content_type: &'static str, bytes: Vec<u8>) -> String {
        let (origin, _) = stub(move |path| match path {
            "/jp" => reply("200 OK", content_type, "", &bytes),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("jp", &format!("{origin}/jp"), 1, false);
        let mut robots = RobotsCache::new();
        fx.tick(&mut robots, 1_000, NO_WAIT).await;
        let version = fx.state("jp").2.expect("captured");
        fx.conn()
            .query_row(
                "SELECT body FROM source_passages WHERE source_version_id=?1 AND passage_order=0",
                [version],
                |r| r.get(0),
            )
            .unwrap()
    }

    #[tokio::test]
    async fn shift_jis_page_is_decoded_by_http_charset() {
        let page = japanese_page("");
        let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode(&page);
        let body =
            captured_first_paragraph("text/html; charset=Shift_JIS", bytes.into_owned()).await;
        assert_eq!(body, "国内企業が新しい生成AIモデルを発表しました。");
    }

    #[tokio::test]
    async fn euc_jp_page_is_decoded_by_meta_charset() {
        let page = japanese_page("<meta charset=\"EUC-JP\">");
        let (bytes, _, _) = encoding_rs::EUC_JP.encode(&page);
        let body = captured_first_paragraph("text/html", bytes.into_owned()).await;
        assert_eq!(body, "国内企業が新しい生成AIモデルを発表しました。");
    }

    #[test]
    fn charset_order_is_header_then_bom_then_meta_then_utf8() {
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode("日本語");
        assert_eq!(
            decode_page(&sjis, Some("text/html; charset=\"shift_jis\"")),
            "日本語"
        );
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice("日本語".as_bytes());
        assert_eq!(decode_page(&bom, None), "日本語");
        let (eucjp, _, _) = encoding_rs::EUC_JP.encode("日本語");
        let mut page =
            b"<meta http-equiv=\"Content-Type\" content=\"text/html; CHARSET=euc-jp\">".to_vec();
        page.extend_from_slice(&eucjp);
        assert!(decode_page(&page, None).ends_with("日本語"));
        assert_eq!(
            decode_page("日本語".as_bytes(), Some("text/html; charset=bogus-label")),
            "日本語"
        );
        assert!(!decode_page(&[0xff, 0xfe, b'a'], Some("text/html; charset=utf-8")).is_empty());
    }

    #[tokio::test]
    async fn robots_disallow_blocks_capture() {
        let (origin, hits) = stub(page_server_routes).await;
        let fx = Fixture::new();
        fx.add("blocked", &format!("{origin}/private/x"), 1, true);
        fx.add("open", &format!("{origin}/a"), 2, false);
        let mut robots = RobotsCache::new();
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(fx.state("blocked").0, "blocked");
        assert_eq!(fx.state("open").0, "captured");
        let blocked = outcomes.iter().find(|o| o.item_id == "blocked").unwrap();
        assert_eq!(blocked.reason.as_deref(), Some("robots"));
        let paths: Vec<String> = hits.lock().unwrap().iter().map(|h| h.0.clone()).collect();
        assert!(!paths.contains(&"/private/x".to_string()), "{paths:?}");
        assert_eq!(paths.iter().filter(|p| *p == "/robots.txt").count(), 1);
    }

    #[tokio::test]
    async fn blocked_host_is_marked_without_fetching() {
        let fx = Fixture::new();
        fx.add("yt", "https://www.youtube.com/watch?v=abc", 1, false);
        fx.add("yt2", "https://youtu.be/abc", 1, false);
        let mut robots = RobotsCache::new();
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(outcomes.len(), 2);
        assert_eq!(fx.state("yt").0, "blocked");
        assert_eq!(fx.state("yt2"), ("blocked".to_string(), 0, None));
    }

    #[tokio::test]
    async fn third_failure_marks_failed() {
        let (origin, hits) = stub(|path| match path {
            "/a" => reply("500 Internal Server Error", "text/plain", "", "boom"),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("flaky", &format!("{origin}/a"), 1, false);
        let mut robots = RobotsCache::new();
        fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(fx.state("flaky"), ("pending".to_string(), 1, None));
        fx.tick(&mut robots, 1_001, NO_WAIT).await;
        assert_eq!(fx.state("flaky"), ("pending".to_string(), 2, None));
        let third = fx.tick(&mut robots, 1_002, NO_WAIT).await;
        assert_eq!(fx.state("flaky"), ("failed".to_string(), 3, None));
        assert_eq!(third[0].reason.as_deref(), Some("status"));
        // A failed item is never fetched again.
        let before = hits.lock().unwrap().len();
        assert!(fx.tick(&mut robots, 1_003, NO_WAIT).await.is_empty());
        assert_eq!(hits.lock().unwrap().len(), before);
    }

    #[tokio::test]
    async fn captured_passage_is_found_by_trigram_search() {
        let (origin, _) = stub(page_server_routes).await;
        let fx = Fixture::new();
        fx.add("one", &format!("{origin}/a"), 1, true);
        let mut robots = RobotsCache::new();
        let outcomes = fx.tick(&mut robots, 1_796_900_000, NO_WAIT).await;
        assert_eq!(outcomes[0].state, "captured");
        let conn = fx.conn();
        let (state, attempts, version) = fx.state("one");
        assert_eq!((state.as_str(), attempts), ("captured", 1));
        let version = version.unwrap();
        let hit: (String, String) = conn
            .query_row(
                "SELECT p.source_version_id, p.locator_json FROM evidence_passages_trigram_fts f
                 JOIN source_passages p ON p.rowid = f.rowid
                 WHERE evidence_passages_trigram_fts MATCH '\"reliably\"'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(hit.0, version);
        assert!(hit.1.contains("char_offset"), "{}", hit.1);
        let (kind, rights, publisher, meta, lang, retrieved, media): (String, String, Option<String>, String, String, String, String) = conn
            .query_row(
                "SELECT r.source_kind, r.rights_status, r.publisher, v.metadata_json, p.language, v.retrieved_at, v.media_type
                 FROM source_versions v JOIN source_records r ON r.id=v.source_id
                 JOIN source_passages p ON p.source_version_id=v.id WHERE v.id=?1 LIMIT 1",
                [&version],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )
            .unwrap();
        assert_eq!((kind.as_str(), rights.as_str()), ("web", "unknown"));
        assert_eq!(publisher.as_deref(), Some("127.0.0.1"));
        assert_eq!(lang, "en");
        assert!(retrieved.starts_with("2026-"), "{retrieved}");
        assert!(media.starts_with("text/html"));
        let meta: serde_json::Value = serde_json::from_str(&meta).unwrap();
        assert_eq!(meta["capturedFor"], "news-item");
        assert_eq!(meta["itemId"], "one");
        let links: i64 = conn
            .query_row(
                "SELECT count(*) FROM news_item_links WHERE item_id='one'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(links, 2);
    }

    #[tokio::test]
    async fn recapturing_the_same_bytes_makes_no_new_version() {
        let (origin, _) = stub(page_server_routes).await;
        let fx = Fixture::new();
        fx.add("one", &format!("{origin}/a"), 1, false);
        fx.add("two", &format!("{origin}/a"), 2, false);
        let mut robots = RobotsCache::new();
        fx.tick(&mut robots, 1_000, NO_WAIT).await;
        let (a, b) = (fx.state("one"), fx.state("two"));
        assert_eq!((a.0.as_str(), b.0.as_str()), ("captured", "captured"));
        assert_eq!(a.2, b.2);
        let versions: i64 = fx
            .conn()
            .query_row("SELECT count(*) FROM source_versions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(versions, 1);
    }

    #[tokio::test]
    async fn pathologically_nested_page_is_refused_quickly() {
        let nested = "<div>".repeat(200_000);
        assert!(nested.len() >= 1_000_000 - 1);
        let nested = nested[..999_000].to_string();
        let (origin, _) = stub(move |path| match path {
            "/deep" => html(&nested),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("deep", &format!("{origin}/deep"), 1, false);
        let mut robots = RobotsCache::new();
        let started = Instant::now();
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(fx.state("deep").0, "failed");
        assert_eq!(outcomes[0].reason.as_deref(), Some("too-deep"));
    }

    #[tokio::test]
    async fn non_html_is_skipped_and_empty_page_fails() {
        let (origin, _) = stub(|path| match path {
            "/pdf" => reply("200 OK", "application/pdf", "", "%PDF-1.4"),
            "/empty" => html("<html><body><nav>only menu</nav></body></html>"),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("pdf", &format!("{origin}/pdf"), 1, false);
        fx.add("empty", &format!("{origin}/empty"), 2, false);
        let mut robots = RobotsCache::new();
        fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(fx.state("pdf").0, "skipped");
        assert_eq!(fx.state("empty").0, "failed");
    }

    #[tokio::test]
    async fn redirect_to_a_private_address_is_blocked() {
        let (origin, _) = stub(|path| match path {
            "/go" => reply(
                "302 Found",
                "text/plain",
                "Location: http://169.254.169.254/latest\r\n",
                "",
            ),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("go", &format!("{origin}/go"), 1, false);
        let mut robots = RobotsCache::new();
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(fx.state("go").0, "blocked");
        assert_eq!(outcomes[0].reason.as_deref(), Some("blocked-address"));
    }

    #[tokio::test]
    async fn primary_items_go_first_then_oldest_and_limit_applies() {
        let (origin, hits) = stub(page_server_routes).await;
        let fx = Fixture::new();
        fx.add("old", &format!("{origin}/a?i=old"), 1, false);
        fx.add("new_primary", &format!("{origin}/a?i=np"), 9, true);
        fx.add("mid", &format!("{origin}/a?i=mid"), 5, false);
        let path = fx.path.clone();
        let factory = move || db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let http = SafeHttp::for_testing().unwrap();
        let mut robots = RobotsCache::new();
        let done = capture_pending_spaced(&factory, &http, &mut robots, 1_000, 2, NO_WAIT)
            .await
            .unwrap();
        let order: Vec<String> = done.iter().map(|o| o.item_id.clone()).collect();
        assert_eq!(order, vec!["new_primary", "old"]);
        assert_eq!(fx.state("mid").0, "pending");
        let fetched: Vec<String> = hits.lock().unwrap().iter().map(|h| h.0.clone()).collect();
        assert_eq!(fetched.len(), 3, "{fetched:?}"); // robots + two pages
    }

    #[tokio::test]
    async fn same_host_fetches_are_spaced() {
        let (origin, hits) = stub(page_server_routes).await;
        let fx = Fixture::new();
        fx.add("one", &format!("{origin}/a"), 1, false);
        fx.add("two", &format!("{origin}/b"), 2, false);
        let mut robots = RobotsCache::new();
        fx.tick(&mut robots, 1_000, Duration::from_millis(300))
            .await;
        let pages: Vec<Instant> = hits
            .lock()
            .unwrap()
            .iter()
            .filter(|h| h.0 == "/a" || h.0 == "/b")
            .map(|h| h.1)
            .collect();
        assert_eq!(pages.len(), 2);
        assert!(pages[1].duration_since(pages[0]) >= Duration::from_millis(290));
    }

    #[tokio::test]
    async fn robots_answers_are_cached_for_a_day() {
        let (origin, hits) = stub(page_server_routes).await;
        let mut robots = RobotsCache::new();
        let http = SafeHttp::for_testing().unwrap();
        let url = Url::parse(&format!("{origin}/ok")).unwrap();
        assert!(robots.allowed(&http, &url, 0).await);
        assert!(robots.allowed(&http, &url, 86_399).await);
        assert_eq!(hits.lock().unwrap().len(), 1);
        assert!(robots.allowed(&http, &url, 86_400).await);
        assert_eq!(hits.lock().unwrap().len(), 2);
        let private = Url::parse(&format!("{origin}/private/a?x=1")).unwrap();
        assert!(!robots.allowed(&http, &private, 86_400).await);
    }
}
