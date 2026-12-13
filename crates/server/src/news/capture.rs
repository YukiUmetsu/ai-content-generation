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
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use rusqlite::{Connection, params};
use url::Url;

use super::NewsError;
use super::html_text::{children, parse_document, parse_document_guarded};
use super::robots::{Robots, RobotsCache};
use super::safe_http::{FetchError, FetchRequest, Fetched, SafeHttp, is_blocked_host};
use super::urls::canonical_url;
use crate::research::evidence_store::insert_bundle;

pub(super) const PAGE_MAX_BYTES: usize = 1_000_000;
pub(super) const PAGE_ACCEPT: &str = "text/html";
const MAX_DEPTH: u32 = 1_000;
const PARSE_BUDGET: Duration = Duration::from_secs(2);
const HOST_SPACING: Duration = Duration::from_secs(2);
const MAX_ATTEMPTS: i64 = 3;
/// Pending items read per pass, as a multiple of the limit: items that wait
/// on a cached robots.txt server error do not count toward the limit.
const PENDING_SCAN_FACTOR: usize = 5;
const PASSAGE_MAX_CHARS: usize = 600;
const MAX_LINKS: usize = 200;
const TITLE_MAX_CHARS: usize = 300;
const PARSER_VERSION: &str = "news-capture/1";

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

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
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
    extract_dom(&parse_document(html), base)
}

/// `extract` over an already parsed document.
pub fn extract_dom(dom: &RcDom, base: &Url) -> Extracted {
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
         ORDER BY is_primary DESC, first_seen_at DESC,
                  COALESCE(published_at, first_seen_at) DESC, id ASC LIMIT ?1",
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
pub(super) fn decode_page(bytes: &[u8], content_type: Option<&str>) -> String {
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
    let items = load_pending(&conn_factory()?, limit.saturating_mul(PENDING_SCAN_FACTOR))?;
    let mut last_fetch: HashMap<String, Instant> = HashMap::new();
    let mut outcomes = Vec::with_capacity(limit);
    let mut waiting = 0;
    // No connection is held across an await: each step opens its own.
    for item in items {
        if outcomes.len().saturating_sub(waiting) >= limit {
            break;
        }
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
        match robots.check(http, &url, now).await {
            Robots::Allowed => {}
            Robots::Disallowed => {
                outcomes.push(finish(&conn_factory()?, &item, "blocked", "robots", false)?);
                continue;
            }
            // An attempt is used only when robots.txt was asked in this
            // check. While the 5xx answer is cached the item stays pending as
            // it is, and does not count toward the limit.
            Robots::Unavailable { requested: true } => {
                outcomes.push(retry_or_fail(
                    &conn_factory()?,
                    &item,
                    "robots-unavailable",
                )?);
                continue;
            }
            Robots::Unavailable { requested: false } => {
                waiting += 1;
                outcomes.push(outcome(&item, "pending", Some("robots-unavailable")));
                continue;
            }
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
        let dom = parse_document_guarded(&html, MAX_DEPTH, PARSE_BUDGET).map_err(|e| e.reason())?;
        let page = extract_dom(&dom, &final_url);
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
    use crate::news::html_text::GuardStop;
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
                "INSERT INTO news_sources(id,name,url,language,capture_pages,poll_active_minutes,poll_idle_minutes)
                 VALUES('s1','S','https://example.com/feed','en',1,10,60)",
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

    /// Serves `body` for one item and returns (state, reason). The reason
    /// `too-deep` proves the depth guard stopped the parse; no wall-clock
    /// limit is asserted, because a busy machine makes one flaky.
    async fn hostile(body: String) -> (String, Option<String>) {
        assert!(body.len() < 1_000_000, "page must fit the size cap");
        let (origin, _) = stub(move |path| match path {
            "/h" => html(&body),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("h", &format!("{origin}/h"), 1, false);
        let mut robots = RobotsCache::new();
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        (fx.state("h").0, outcomes[0].reason.clone())
    }

    async fn assert_refused_quickly(body: String) {
        let (state, reason) = hostile(body).await;
        assert_eq!(
            (state.as_str(), reason.as_deref()),
            ("failed", Some("too-deep"))
        );
    }

    #[tokio::test]
    async fn unmatched_end_tags_do_not_hide_nesting() {
        assert_refused_quickly("<div></i>".repeat(100_000)).await;
    }

    #[tokio::test]
    async fn quote_in_attribute_name_position_does_not_hide_nesting() {
        assert_refused_quickly(format!("<b \"{}\">", "<div>".repeat(190_000))).await;
    }

    #[tokio::test]
    async fn empty_comment_does_not_hide_nesting() {
        assert_refused_quickly(format!("<!-->{}<!-- x -->", "<div>".repeat(190_000))).await;
    }

    #[tokio::test]
    async fn svg_title_is_not_raw_text() {
        assert_refused_quickly(format!("<svg><title>{}", "<div>".repeat(190_000))).await;
    }

    #[tokio::test]
    async fn a_normal_page_passes_the_guard_unchanged() {
        // The pass cases get a budget no machine load can reach, so they test
        // the depth guard only; `TooSlow` is tested with a zero budget below.
        let roomy = Duration::from_secs(600);
        let dom = parse_document_guarded(OPENAI_PAGE, 1_000, roomy).unwrap();
        assert_eq!(extract_dom(&dom, &base()), extract(OPENAI_PAGE, &base()));
        let wide = format!(
            "<body><article>{}</article></body>",
            "<p>x</p>".repeat(50_000)
        );
        assert!(parse_document_guarded(&wide, 1_000, roomy).is_ok());
        let deep = "<div>".repeat(1_001);
        assert_eq!(
            parse_document_guarded(&deep, 1_000, roomy).err(),
            Some(GuardStop::TooDeep)
        );
        assert_eq!(
            parse_document_guarded(OPENAI_PAGE, 1_000, Duration::ZERO).err(),
            Some(GuardStop::TooSlow)
        );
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
    async fn a_robots_server_error_means_disallow_until_it_answers() {
        let (origin, hits) = stub(|path| match path {
            "/robots.txt" => reply("503 Service Unavailable", "text/plain", "", "busy"),
            "/a" => html(OPENAI_PAGE),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("a", &format!("{origin}/a"), 1, false);
        let mut robots = RobotsCache::new();
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(outcomes[0].reason.as_deref(), Some("robots-unavailable"));
        // RFC 9309: a 5xx means disallow. It is not a lasting "no", so the
        // item is tried again like any failed fetch, not blocked for good.
        assert_eq!(fx.state("a").0, "pending");
        assert_eq!(fx.state("a").1, 1);
        let paths: Vec<String> = hits.lock().unwrap().iter().map(|h| h.0.clone()).collect();
        assert_eq!(
            paths,
            vec!["/robots.txt".to_string()],
            "the page is not fetched"
        );
    }

    #[tokio::test]
    async fn a_cached_robots_server_error_uses_no_attempt() {
        let (origin, hits) = stub(|path| match path {
            "/robots.txt" => reply("503 Service Unavailable", "text/plain", "", "busy"),
            "/a" | "/b" => html(OPENAI_PAGE),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        fx.add("a", &format!("{origin}/a"), 2, false);
        fx.add("b", &format!("{origin}/b"), 1, false);
        let robots_hits = || {
            hits.lock()
                .unwrap()
                .iter()
                .filter(|h| h.0 == "/robots.txt")
                .count()
        };
        let mut robots = RobotsCache::new();
        // Only the item whose check asked robots.txt uses an attempt.
        fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!((fx.state("a").1, fx.state("b").1), (1, 0));
        // While the 5xx answer is cached, no item uses an attempt.
        for now in [1_001, 1_500, 1_899] {
            fx.tick(&mut robots, now, NO_WAIT).await;
        }
        assert_eq!(robots_hits(), 1);
        assert_eq!(fx.state("a"), ("pending".to_string(), 1, None));
        assert_eq!(fx.state("b"), ("pending".to_string(), 0, None));
        // After 15 minutes robots.txt is asked again: one more attempt.
        fx.tick(&mut robots, 1_900, NO_WAIT).await;
        assert_eq!(robots_hits(), 2);
        assert_eq!((fx.state("a").1, fx.state("b").1), (2, 0));
        assert_eq!(hits.lock().unwrap().len(), 2, "no page is fetched");
    }

    #[tokio::test]
    async fn items_waiting_on_a_cached_robots_error_do_not_fill_the_limit() {
        let (down, _) = stub(|path| match path {
            "/robots.txt" => reply("503 Service Unavailable", "text/plain", "", "busy"),
            _ => not_found(),
        })
        .await;
        let (up, _) = stub(|path| match path {
            "/robots.txt" => reply("200 OK", "text/plain", "", "User-agent: *\nAllow: /\n"),
            "/ok" => html(OPENAI_PAGE),
            _ => not_found(),
        })
        .await;
        let fx = Fixture::new();
        // Ten newer items from the failing site come first in the order.
        for n in 0..10 {
            fx.add(&format!("down{n}"), &format!("{down}/p{n}"), 100 + n, false);
        }
        fx.add("ok", &format!("{up}/ok"), 1, false);
        let mut robots = RobotsCache::new();
        fx.tick(&mut robots, 1_000, NO_WAIT).await;
        assert_eq!(fx.state("ok").0, "captured");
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
        let outcomes = fx.tick(&mut robots, 1_000, NO_WAIT).await;
        // `too-deep` (not `too-slow`) shows the depth guard stopped the parse;
        // no wall-clock limit is asserted.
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
    async fn primary_items_go_first_then_newest_and_limit_applies() {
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
        assert_eq!(order, vec!["new_primary", "mid"]);
        assert_eq!(fx.state("old").0, "pending");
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
        assert_eq!(robots.check(&http, &url, 0).await, Robots::Allowed);
        assert_eq!(robots.check(&http, &url, 86_399).await, Robots::Allowed);
        assert_eq!(hits.lock().unwrap().len(), 1);
        assert_eq!(robots.check(&http, &url, 86_400).await, Robots::Allowed);
        assert_eq!(hits.lock().unwrap().len(), 2);
        let private = Url::parse(&format!("{origin}/private/a?x=1")).unwrap();
        assert_eq!(
            robots.check(&http, &private, 86_400).await,
            Robots::Disallowed
        );
    }
}
