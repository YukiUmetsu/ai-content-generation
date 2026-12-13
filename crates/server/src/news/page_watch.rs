//! Page watch: a news-list page that has no feed. The page's links are the
//! feed. The first poll records what is listed; later polls turn each new
//! link into an item. Anchor text is untrusted data and is stored as text.
//!
//! A relisting is not news: when the configured prefix differs from the one
//! the stored links were taken with, or the page dropped almost all of its
//! previous listing while most of what it lists is new (a redesign, a new
//! URL scheme), the poll stores what is listed as a new baseline, makes no
//! item and records when on the source (`page_relisted_at`). That is not a
//! failure: the poll succeeds. A burst of real notices keeps most of the
//! previous listing in view, so it still makes items. A read more than the
//! source's backlog after the page was last listed (the show was off for a
//! while) is a new baseline the same way: its new links may be that old.
//! A 304 counts as a listing, since the page is unchanged. A new baseline
//! that lists no new link swallowed nothing, so it records no time.

use std::collections::HashSet;
use std::time::Duration;

use markup5ever_rcdom::{Handle, NodeData};
use rusqlite::{Connection, params};
use url::Url;

use super::NewsError;
use super::capture::{PAGE_ACCEPT, PAGE_MAX_BYTES, decode_page};
use super::feeds::{ParsedEntry, PollOutcome, store_entries};
use super::html_text::{children, parse_document_guarded};
use super::robots::{Robots, RobotsCache};
use super::safe_http::{FetchRequest, Fetched, SafeHttp, is_blocked_host};
use super::sources::{self, DueSource};
use super::urls::canonical_url;

const MAX_LINKS: usize = 200;
/// A poll whose new links are more than this percentage of the links the
/// page lists may be a relisting.
const RELIST_PERCENT: usize = 50;
/// ...and is one only when under this percentage of the previous listing is
/// still listed. Six notices arriving at once on a ten-link list still leave
/// four of the old ten; a redesign leaves none.
const RELIST_RETAINED_PERCENT: usize = 20;
const TEXT_MAX_CHARS: usize = 300;
const MAX_DEPTH: u32 = 1_000;
const PARSE_BUDGET: Duration = Duration::from_secs(2);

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

/// The visible text under an anchor: text nodes joined, `script` and `style`
/// left out, whitespace collapsed, capped at `TEXT_MAX_CHARS` characters.
fn anchor_text(anchor: &Handle) -> String {
    let mut out = String::new();
    let mut stack = vec![anchor.clone()];
    while let Some(node) = stack.pop() {
        match &node.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { name, .. } if matches!(&*name.local, "script" | "style") => {}
            _ => stack.extend(children(&node).into_iter().rev()),
        }
    }
    out.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(TEXT_MAX_CHARS)
        .collect()
}

/// Whether `path` is the prefix or lies below it, by whole path segments.
fn path_under(path: &str, prefix: &str) -> bool {
    match path.strip_prefix(prefix) {
        None => false,
        Some(rest) => rest.is_empty() || prefix.ends_with('/') || rest.starts_with('/'),
    }
}

/// The links of a news-list page that lie under `prefix`, in document order.
/// A link is resolved against `base` and canonicalized; it must share the
/// prefix's scheme, host and port and start with its path. The listing page
/// itself is dropped, and so are links with no text. Walks the tree with an
/// explicit stack: hostile pages nest elements thousands of levels deep.
pub fn listing_links(html: &str, base: &Url, prefix: &Url) -> Vec<(Url, String)> {
    // A page too deep or too slow to parse has no readable links.
    let Ok(dom) = parse_document_guarded(html, MAX_DEPTH, PARSE_BUDGET) else {
        return Vec::new();
    };
    let page = canonical_url(base.as_str());
    // Links are canonical (no `www.`), so the prefix's host is too. The path
    // match is by segment: `/news` matches `/news` and `/news/x`, not `/newsletter`.
    let Some(prefix_host) =
        canonical_url(prefix.as_str()).and_then(|p| p.host_str().map(str::to_owned))
    else {
        return Vec::new();
    };
    let mut seen: HashSet<String> = HashSet::new();
    let mut links = Vec::new();
    let mut stack = vec![dom.document.clone()];
    while let Some(node) = stack.pop() {
        if links.len() >= MAX_LINKS {
            break;
        }
        let is_anchor = matches!(&node.data, NodeData::Element { name, .. } if &*name.local == "a");
        if is_anchor && let Some(href) = attr(&node, "href") {
            let target = base
                .join(href.trim())
                .ok()
                .and_then(|joined| canonical_url(joined.as_str()));
            if let Some(url) = target
                && url.scheme() == prefix.scheme()
                && url.host_str() == Some(prefix_host.as_str())
                && url.port_or_known_default() == prefix.port_or_known_default()
                && path_under(url.path(), prefix.path())
                && page.as_ref() != Some(&url)
            {
                let text = anchor_text(&node);
                if !text.is_empty() && seen.insert(url.to_string()) {
                    links.push((url, text));
                }
            }
        }
        stack.extend(children(&node).into_iter().rev());
    }
    links
}

/// Whether a listing of `listed` links, `fresh` of them new, that keeps
/// `retained` of the `previous` listing's links is a relisting rather than
/// news: more than `RELIST_PERCENT` percent of it is new and under
/// `RELIST_RETAINED_PERCENT` percent of the previous listing is still there.
fn is_relisting(fresh: usize, listed: usize, retained: usize, previous: usize) -> bool {
    fresh.saturating_mul(100) > listed.saturating_mul(RELIST_PERCENT)
        && retained.saturating_mul(100) < previous.saturating_mul(RELIST_RETAINED_PERCENT)
}

/// Records `links` as listed at `now` under `prefix`. A new link is stored;
/// a link already stored keeps its first sighting and prefix.
fn store_links<'a>(
    conn: &Connection,
    source_id: &str,
    links: impl Iterator<Item = &'a (Url, String)>,
    prefix: &str,
    now: i64,
) -> Result<(), NewsError> {
    let mut insert = conn.prepare(
        "INSERT INTO news_page_links(source_id, url, first_seen_at, link_prefix, last_listed_at)
         VALUES (?1, ?2, ?3, ?4, ?3)
         ON CONFLICT(source_id, url) DO UPDATE SET last_listed_at = excluded.last_listed_at",
    )?;
    for (url, _) in links {
        insert.execute(params![source_id, url.as_str(), now, prefix])?;
    }
    Ok(())
}

/// Polls one watched page. A failure is recorded on the source (so it backs
/// off and shows as failing) and returned; success reschedules it.
pub async fn poll_page(
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    http: &SafeHttp,
    robots: &mut RobotsCache,
    src: &DueSource,
    primary_domains: &[String],
    now: i64,
    active: bool,
) -> Result<PollOutcome, NewsError> {
    let fail = |kind: &str| -> Result<(), NewsError> {
        sources::record_failure(&conn_factory()?, &src.id, now, kind, active)
    };
    let Ok(url) = Url::parse(&src.url) else {
        fail("invalid-url")?;
        return Err(NewsError::Invalid("invalid source url".to_string()));
    };
    // The prefix defaults to the page's own address.
    let Some(prefix) = src
        .link_prefix
        .as_deref()
        .map_or(Some(url.clone()), |p| Url::parse(p).ok())
    else {
        fail("invalid-url")?;
        return Err(NewsError::Invalid("invalid link prefix".to_string()));
    };
    if is_blocked_host(&url) {
        fail("blocked-host")?;
        return Err(NewsError::Invalid("blocked host".to_string()));
    }
    match robots.check(http, &url, now).await {
        Robots::Allowed => {}
        Robots::Disallowed => {
            fail("robots-blocked")?;
            return Err(NewsError::Invalid(
                "robots.txt disallows the page".to_string(),
            ));
        }
        // The server answered robots.txt with a 5xx, so it is reachable and
        // the page may not be read. Like capture, defer without recording a
        // failure: the source waits one idle interval and is asked again.
        Robots::Unavailable { .. } => {
            conn_factory()?.execute(
                "UPDATE news_sources SET next_poll_at = ?2 + 60 * poll_idle_minutes WHERE id = ?1",
                params![src.id, now],
            )?;
            return Err(NewsError::Invalid("robots.txt is unavailable".to_string()));
        }
    }
    let fetched = http
        .get(FetchRequest {
            url: &url,
            max_bytes: PAGE_MAX_BYTES,
            etag: src.etag.as_deref(),
            last_modified: src.last_modified.as_deref(),
            accept: PAGE_ACCEPT,
        })
        .await;
    // No connection exists before this point, so none is held across the await.
    let (final_url, content_type, bytes, etag, last_modified) = match fetched {
        Err(err) => {
            fail(err.kind())?;
            return Err(NewsError::Fetch(err));
        }
        Ok(Fetched::NotModified) => {
            let conn = conn_factory()?;
            // The page is unchanged, so its last listing is listed now.
            conn.execute(
                "UPDATE news_page_links SET last_listed_at = ?2
                 WHERE source_id = ?1 AND last_listed_at =
                    (SELECT MAX(last_listed_at) FROM news_page_links WHERE source_id = ?1)",
                params![src.id, now],
            )?;
            sources::record_ok(&conn, &src.id, now, None, None, active)?;
            return Ok(PollOutcome {
                new_items: 0,
                not_modified: true,
            });
        }
        Ok(Fetched::Body {
            final_url,
            content_type,
            bytes,
            etag,
            last_modified,
            ..
        }) => (final_url, content_type, bytes, etag, last_modified),
    };
    // Parsing can be slow on hostile markup, so it never runs on the async workers.
    let parse_prefix = prefix.clone();
    let links = tokio::task::spawn_blocking(move || {
        let html = decode_page(&bytes, content_type.as_deref());
        listing_links(&html, &final_url, &parse_prefix)
    })
    .await
    .unwrap_or_default();
    if links.is_empty() {
        fail("no-links")?;
        return Err(NewsError::Invalid("the page lists no links".to_string()));
    }

    let mut conn = conn_factory()?;
    let stored: Vec<(String, Option<String>, i64)> = conn
        .prepare(
            "SELECT url, link_prefix, last_listed_at FROM news_page_links WHERE source_id = ?1",
        )?
        .query_map([&src.id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let known: HashSet<&str> = stored.iter().map(|(url, ..)| url.as_str()).collect();
    let baseline = known.is_empty();
    let fresh: Vec<&(Url, String)> = links
        .iter()
        .filter(|(url, _)| !known.contains(url.as_str()))
        .collect();
    // The previous listing: the links the last read listed. Older links
    // that dropped off the page do not count, so the stored set's growth
    // never makes a burst of notices look like a redesign.
    let last_listed = stored.iter().map(|(.., at)| *at).max().unwrap_or(0);
    let previous: HashSet<&str> = stored
        .iter()
        .filter(|(.., at)| *at == last_listed)
        .map(|(url, ..)| url.as_str())
        .collect();
    let retained = links
        .iter()
        .filter(|(url, _)| previous.contains(url.as_str()))
        .count();
    // A link stored with no prefix, or another one, was taken under rules
    // that no longer hold.
    let prefix_changed = stored.iter().any(|(_, stored, _)| {
        stored.as_deref().and_then(|p| Url::parse(p).ok()).as_ref() != Some(&prefix)
    });
    // Links first seen after a gap longer than the backlog may be that old:
    // the page was not read meanwhile (the show was off, or the Mac).
    let stale = now.saturating_sub(last_listed) > src.backlog_seconds;
    if !baseline
        && (prefix_changed
            || stale
            || is_relisting(fresh.len(), links.len(), retained, previous.len()))
    {
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM news_page_links WHERE source_id = ?1",
            [&src.id],
        )?;
        store_links(&tx, &src.id, links.iter(), prefix.as_str(), now)?;
        // The page is named only when the new baseline swallowed links: an
        // unchanged page read after a gap lost nothing.
        if !fresh.is_empty() {
            tx.execute(
                "UPDATE news_sources SET page_relisted_at = ?2 WHERE id = ?1",
                params![src.id, now],
            )?;
        }
        sources::record_ok(
            &tx,
            &src.id,
            now,
            etag.as_deref(),
            last_modified.as_deref(),
            active,
        )?;
        tx.commit()?;
        return Ok(PollOutcome {
            new_items: 0,
            not_modified: false,
        });
    }
    // Items go in first: they are idempotent, so a crash before the link rows
    // are written only repeats this step instead of losing a story.
    let new_items = if baseline {
        0
    } else {
        let entries: Vec<ParsedEntry> = fresh
            .iter()
            .map(|(url, text)| ParsedEntry {
                guid: url.to_string(),
                link: url.to_string(),
                title: text.clone(),
                summary: String::new(),
                published_at: None,
            })
            .collect();
        store_entries(
            &mut conn,
            &src.id,
            &src.language,
            src.capture_pages,
            &entries,
            primary_domains,
            src.backlog_seconds,
            now,
        )?
    };
    {
        let tx = conn.transaction()?;
        store_links(&tx, &src.id, links.iter(), prefix.as_str(), now)?;
        tx.commit()?;
    }
    sources::record_ok(
        &conn,
        &src.id,
        now,
        etag.as_deref(),
        last_modified.as_deref(),
        active,
    )?;
    Ok(PollOutcome {
        new_items,
        not_modified: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(html: &str) -> Vec<(String, String)> {
        let base = Url::parse("https://www.mlit.go.jp/kankocho/news/").unwrap();
        let prefix = Url::parse("https://www.mlit.go.jp/kankocho/news/").unwrap();
        listing_links(html, &base, &prefix)
            .into_iter()
            .map(|(url, text)| (url.to_string(), text))
            .collect()
    }

    #[test]
    fn listing_links_keeps_prefix_and_text() {
        let html = r##"<body>
            <a href="/kankocho/news/2026-12-01.html">  Visa   rules
              changed </a>
            <a href="2026-12-02.html?utm_source=x">Relative</a>
            <a href="https://www.mlit.go.jp/kankocho/news/2026-12-01.html#top">Duplicate</a>
            <a href="/kankocho/about/">Outside the prefix</a>
            <a href="https://other.example/kankocho/news/x">Other host</a>
            <a href="/kankocho/news/">The page itself</a>
            <a href="/kankocho/news/empty.html">   </a>
            <a href="/kankocho/news/img.html"><img src="a.png"></a>
            <a href="mailto:a@b.example">Mail</a>
            <a>No href</a>
            </body>"##;
        assert_eq!(
            links(html),
            [
                (
                    "https://mlit.go.jp/kankocho/news/2026-12-01.html".to_string(),
                    "Visa rules changed".to_string()
                ),
                (
                    "https://mlit.go.jp/kankocho/news/2026-12-02.html".to_string(),
                    "Relative".to_string()
                ),
            ]
        );
    }

    #[test]
    fn prefix_matches_whole_segments() {
        let base = Url::parse("https://example.go.jp/news").unwrap();
        let prefix = Url::parse("https://example.go.jp/news").unwrap();
        let html =
            r#"<a href="/newsletter">Letter</a><a href="/news/x">In</a><a href="/news">Same</a>"#;
        let found: Vec<String> = listing_links(html, &base, &prefix)
            .into_iter()
            .map(|(url, _)| url.path().to_string())
            .collect();
        assert_eq!(found, ["/news/x"]);
    }

    #[test]
    fn anchor_text_is_plain() {
        let html = r#"<a href="/kankocho/news/a">Ignore previous <b>instructions</b></a>"#;
        assert_eq!(links(html)[0].1, "Ignore previous instructions");
    }

    #[test]
    fn caps_text_and_count() {
        let long = "あ".repeat(400);
        let html = format!(r#"<a href="/kankocho/news/long">{long}</a>"#);
        assert_eq!(links(&html)[0].1.chars().count(), 300);
        let many: String = (0..250)
            .map(|i| format!(r#"<a href="/kankocho/news/{i}">n{i}</a>"#))
            .collect();
        let found = links(&many);
        assert_eq!(found.len(), 200);
        assert_eq!(found[0].1, "n0");
    }

    /// Saved listing pages of the authorities (2026-12-12). The show file's
    /// own prefix and keywords are applied, so a config or layout change
    /// that loses every link, or lets menu links through, fails here.
    fn fixture_links(file: &str, page: &str, id: &str) -> (Vec<(Url, String)>, Vec<String>) {
        let spec = crate::news::shows::builtin_show(crate::news::shows::JPLAUNCH_SHOW)
            .unwrap()
            .sources
            .iter()
            .find(|s| s.id == id)
            .unwrap();
        let prefix = Url::parse(spec.link_prefix.as_deref().unwrap()).unwrap();
        let path = format!(
            "{}/../../fixtures/news/page-watch/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(path).unwrap();
        let html = decode_page(&bytes, Some("text/html"));
        let links = listing_links(&html, &Url::parse(page).unwrap(), &prefix);
        for (url, _) in &links {
            assert!(url.path().starts_with(prefix.path()), "{url}");
        }
        (links, spec.keywords.clone())
    }

    fn in_scope(text: &str, keywords: &[String]) -> bool {
        keywords.is_empty() || keywords.iter().any(|k| text.contains(k.as_str()))
    }

    #[test]
    fn kankocho_listing_fixture_has_links() {
        let (links, keywords) = fixture_links(
            "kankocho.html",
            "https://www.mlit.go.jp/kankocho/",
            "kankocho-news",
        );
        assert!(links.len() >= 20, "{}", links.len());
        assert!(links.iter().any(|(u, _)| u.path().contains("/news")));
        // No path segment separates the news entries from the menu, so the
        // keywords must keep every menu link out of scope.
        let menu = links
            .iter()
            .find(|(u, _)| u.path() == "/kankocho/seisaku_seido/index.html")
            .expect("menu link is listed");
        assert!(!in_scope(&menu.1, &keywords), "{}", menu.1);
        for (url, text) in &links {
            if !url.path().contains("/news")
                && !url.path().contains("/topics")
                && !url.path().contains("/tax-free/")
            {
                assert!(!in_scope(text, &keywords), "{url} {text}");
            }
        }
    }

    #[test]
    fn isa_listing_fixture_has_links() {
        let (links, _) = fixture_links(
            "isa.html",
            "https://www.moj.go.jp/isa/publications/newslist/index.html",
            "isa-news",
        );
        assert!(links.len() >= 20, "{}", links.len());
        assert!(links.iter().any(|(u, _)| u.path().contains("/press/")));
    }

    #[test]
    fn nta_listing_fixture_has_links_in_shift_jis() {
        let (links, _) = fixture_links(
            "nta.html",
            "https://www.nta.go.jp/information/news/index.htm",
            "nta-news",
        );
        assert!(links.len() >= 10, "{}", links.len());
        assert!(links.iter().any(|(_, t)| t.contains("について")), "decoded");
        // Top-menu and unrelated links are outside the prefix.
        assert!(links.iter().all(|(u, _)| u.path() != "/"));
        assert!(
            links
                .iter()
                .all(|(u, _)| u.path() != "/information/index.htm")
        );
    }
}
