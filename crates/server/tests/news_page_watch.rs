//! Page watch against the loopback stub: baseline, new links, removed links,
//! layout changes and robots.txt.

use std::sync::Arc;

use contentgen_server::db;
use contentgen_server::news::feeds::PollOutcome;
use contentgen_server::news::page_watch::poll_page;
use contentgen_server::news::robots::RobotsCache;
use contentgen_server::news::safe_http::SafeHttp;
use contentgen_server::news::{NewsError, sources};
use rusqlite::Connection;

mod support;
use support::news_stub::{Shared, spawn};

const PATH: &str = "/kankocho/news/";

struct Watch {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    stub: Shared,
    robots: RobotsCache,
    http: SafeHttp,
}

fn listing(anchors: &[(&str, &str)]) -> String {
    let links: String = anchors
        .iter()
        .map(|(href, text)| format!(r#"<li><a href="{href}">{text}</a></li>"#))
        .collect();
    format!(
        "<!doctype html><html><body><h1>News</h1><ul>{links}</ul><a href=\"/other/\">Elsewhere</a></body></html>"
    )
}

impl Watch {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("contentgen.sqlite3");
        let mut conn = db::open(&path).unwrap();
        db::migrate(&mut conn).unwrap();
        let stub: Shared = Arc::default();
        let base = spawn(stub.clone()).await;
        let page_url = base.join(PATH).unwrap();
        conn.execute(
            "INSERT INTO news_sources(id,name,url,kind,link_prefix,language,capture_pages,
                                      poll_active_minutes,poll_idle_minutes)
             VALUES('kanko','Tourism agency',?1,'page_watch',?1,'ja',1,360,360)",
            [page_url.as_str()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO news_show_sources(show_id,source_id,role,standalone,unconfirmed,enabled)
             VALUES('jp-ai-news','kanko','official',1,0,1)",
            [],
        )
        .unwrap();
        Self {
            _dir: dir,
            path,
            stub,
            robots: RobotsCache::new(),
            http: SafeHttp::for_testing().unwrap(),
        }
    }

    fn set_page(&self, html: String) {
        self.stub.lock().unwrap().pages.insert(PATH.into(), html);
    }

    fn conn(&self) -> Connection {
        db::open(&self.path).unwrap()
    }

    async fn poll(&mut self, now: i64) -> Result<PollOutcome, NewsError> {
        let src = sources::due(&self.conn(), now, 10)
            .unwrap()
            .into_iter()
            .next()
            .expect("the source is due");
        let path = self.path.clone();
        let factory = move || db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        poll_page(
            &factory,
            &self.http,
            &mut self.robots,
            &src,
            &["127.0.0.1".to_string()],
            now,
            true,
        )
        .await
    }

    fn count(&self, table: &str) -> i64 {
        self.conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn requests(&self, path: &str) -> usize {
        self.stub
            .lock()
            .unwrap()
            .by_path
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    fn source_error(&self) -> (i64, Option<String>) {
        self.conn()
            .query_row(
                "SELECT consecutive_failures, last_error_kind FROM news_sources",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    }
}

#[tokio::test]
async fn first_poll_is_a_baseline() {
    let mut w = Watch::new().await;
    w.set_page(listing(&[
        ("/kankocho/news/a.html", "First"),
        ("/kankocho/news/b.html", "Second"),
    ]));
    let out = w.poll(1_000).await.unwrap();
    assert_eq!(out.new_items, 0);
    assert_eq!(w.count("news_items"), 0);
    assert_eq!(w.count("news_page_links"), 2);
    assert_eq!(w.source_error(), (0, None));
    let next: i64 = w
        .conn()
        .query_row("SELECT next_poll_at FROM news_sources", [], |r| r.get(0))
        .unwrap();
    assert_eq!(next, 1_000 + 360 * 60, "the source is rescheduled");
}

#[tokio::test]
async fn a_new_link_becomes_one_item() {
    let mut w = Watch::new().await;
    let old = ("/kankocho/news/a.html", "First");
    w.set_page(listing(&[old]));
    w.poll(1_000).await.unwrap();
    w.set_page(listing(&[
        ("/kankocho/news/c.html", "New <b>rules</b> for visitors"),
        old,
    ]));
    let out = w.poll(100_000).await.unwrap();
    assert_eq!(out.new_items, 1);
    assert_eq!(w.count("news_page_links"), 2);
    let row: (String, String, i64, Option<i64>, String) = w
        .conn()
        .query_row(
            "SELECT title, guid, is_primary, published_at, capture_state FROM news_items",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(row.0, "New rules for visitors");
    assert!(row.1.ends_with("/kankocho/news/c.html"));
    // The stub's host stands in for go.jp as the show's primary domain.
    assert_eq!((row.2, row.3, row.4.as_str()), (1, None, "pending"));
    // A third poll with the same page adds nothing.
    assert_eq!(w.poll(200_000).await.unwrap().new_items, 0);
}

#[tokio::test]
async fn a_removed_link_changes_nothing() {
    let mut w = Watch::new().await;
    w.set_page(listing(&[
        ("/kankocho/news/a.html", "First"),
        ("/kankocho/news/b.html", "Second"),
    ]));
    w.poll(1_000).await.unwrap();
    w.set_page(listing(&[("/kankocho/news/a.html", "First")]));
    assert_eq!(w.poll(100_000).await.unwrap().new_items, 0);
    assert_eq!((w.count("news_page_links"), w.count("news_items")), (2, 0));
    assert_eq!(w.source_error(), (0, None));
}

#[tokio::test]
async fn a_page_with_no_matching_links_fails() {
    let mut w = Watch::new().await;
    w.set_page(listing(&[]));
    let mut now = 1_000;
    for failures in 1..=3 {
        let err = w.poll(now).await.unwrap_err();
        assert!(matches!(
            err,
            NewsError::ParseFailed | NewsError::Invalid(_)
        ));
        assert_eq!(w.source_error(), (failures, Some("no-links".to_string())));
        now = w
            .conn()
            .query_row("SELECT next_poll_at FROM news_sources", [], |r| r.get(0))
            .unwrap();
    }
    assert_eq!(w.count("news_page_links"), 0, "nothing stored");
    let failing = sources::failing(&w.conn(), "jp-ai-news", 3).unwrap();
    assert_eq!(failing.len(), 1);
}

#[tokio::test]
async fn robots_disallow_fails_without_fetching_the_page() {
    let mut w = Watch::new().await;
    w.set_page(listing(&[("/kankocho/news/a.html", "First")]));
    w.stub.lock().unwrap().robots = Some("User-agent: *\nDisallow: /kankocho/\n".into());
    assert!(w.poll(1_000).await.is_err());
    assert_eq!(w.requests(PATH), 0);
    assert_eq!(w.requests("/robots.txt"), 1);
    assert_eq!(w.source_error(), (1, Some("robots-blocked".to_string())));
    assert_eq!(w.count("news_page_links"), 0);
}

#[tokio::test]
async fn a_304_keeps_the_validators_and_the_next_request_sends_them() {
    let mut w = Watch::new().await;
    w.set_page(listing(&[("/kankocho/news/a.html", "First")]));
    w.stub
        .lock()
        .unwrap()
        .etags
        .insert(PATH.into(), "\"v1\"".into());
    w.poll(1_000).await.unwrap();
    let etag = |w: &Watch| -> Option<String> {
        w.conn()
            .query_row("SELECT etag FROM news_sources", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(etag(&w).as_deref(), Some("\"v1\""));
    let out = w.poll(100_000).await.unwrap();
    assert!(out.not_modified);
    assert_eq!(etag(&w).as_deref(), Some("\"v1\""), "a 304 keeps the etag");
    assert_eq!(w.source_error(), (0, None));
    let out = w.poll(200_000).await.unwrap();
    assert!(out.not_modified);
    let sent = w.stub.lock().unwrap().sent_validators.clone();
    assert_eq!(sent[0], None);
    assert_eq!(sent[1].as_deref(), Some("\"v1\""));
    assert_eq!(sent[2].as_deref(), Some("\"v1\""));
}

#[tokio::test]
async fn a_robots_server_error_defers_without_a_failure() {
    let mut w = Watch::new().await;
    w.set_page(listing(&[("/kankocho/news/a.html", "First")]));
    // 5xx on robots.txt: down the path through the stub's down set.
    w.stub.lock().unwrap().down.insert("/robots.txt".into());
    assert!(w.poll(1_000).await.is_err());
    assert_eq!(w.requests(PATH), 0);
    assert_eq!(w.source_error(), (0, None), "no failure is recorded");
    let next: i64 = w
        .conn()
        .query_row("SELECT next_poll_at FROM news_sources", [], |r| r.get(0))
        .unwrap();
    assert_eq!(next, 1_000 + 360 * 60, "deferred, not stuck due");
}

fn numbered(range: std::ops::Range<usize>, dir: &str) -> Vec<(String, String)> {
    range
        .map(|n| {
            (
                format!("/kankocho/{dir}/{n}.html"),
                format!("Notice {dir} {n}"),
            )
        })
        .collect()
}

fn listing_of(links: &[(String, String)]) -> String {
    let refs: Vec<(&str, &str)> = links
        .iter()
        .map(|(h, t)| (h.as_str(), t.as_str()))
        .collect();
    listing(&refs)
}

impl Watch {
    fn links(&self) -> Vec<(String, Option<String>)> {
        self.conn()
            .prepare("SELECT url, link_prefix FROM news_page_links ORDER BY url")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn next_poll(&self) -> i64 {
        self.conn()
            .query_row("SELECT next_poll_at FROM news_sources", [], |r| r.get(0))
            .unwrap()
    }

    /// When the page last re-baselined, if ever.
    fn relisted_at(&self) -> Option<i64> {
        self.conn()
            .query_row("SELECT page_relisted_at FROM news_sources", [], |r| {
                r.get(0)
            })
            .unwrap()
    }
}

#[tokio::test]
async fn a_relisted_page_is_a_new_baseline_without_items() {
    let mut w = Watch::new().await;
    w.set_page(listing_of(&numbered(0..6, "news")));
    w.poll(1_000).await.unwrap();
    // A redesign: every notice moves to a new address at once.
    let moved = numbered(0..6, "news/2026");
    w.set_page(listing_of(&moved));
    let outcome = w.poll(100_000).await.unwrap();
    assert_eq!(outcome.new_items, 0);
    assert_eq!(w.count("news_items"), 0, "old notices are not news");
    // A relisting is not a failure: it is recorded apart and stays.
    assert_eq!(w.source_error(), (0, None));
    assert_eq!(w.relisted_at(), Some(100_000));
    let stored: Vec<String> = w.links().into_iter().map(|(url, _)| url).collect();
    assert_eq!(stored.len(), 6, "{stored:?}");
    assert!(
        stored.iter().all(|u| u.contains("/news/2026/")),
        "{stored:?}"
    );
    // From the new baseline, a new notice is news again.
    let mut next = moved.clone();
    next.insert(
        0,
        ("/kankocho/news/2026/new.html".into(), "New notice".into()),
    );
    w.set_page(listing_of(&next));
    assert_eq!(w.poll(w.next_poll()).await.unwrap().new_items, 1);
    assert_eq!(w.source_error(), (0, None));
    assert_eq!(w.relisted_at(), Some(100_000), "a normal poll keeps it");
}

#[tokio::test]
async fn a_burst_of_notices_on_a_short_list_makes_items() {
    // NTA lists about ten notices; six arrive while the Mac is off, so the
    // page shows six new and the four newest old ones.
    let mut w = Watch::new().await;
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    let mut page = numbered(10..16, "news");
    page.extend(numbered(6..10, "news"));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(100_000).await.unwrap().new_items, 6);
    assert_eq!(w.count("news_items"), 6);
    assert_eq!(w.source_error(), (0, None));
    assert_eq!(w.relisted_at(), None);
}

#[tokio::test]
async fn six_new_notices_beside_ten_old_make_six_items() {
    let mut w = Watch::new().await;
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    let mut page = numbered(10..16, "news");
    page.extend(numbered(0..10, "news"));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(100_000).await.unwrap().new_items, 6);
    assert_eq!(w.count("news_items"), 6);
    assert_eq!(w.relisted_at(), None);
}

#[tokio::test]
async fn a_burst_after_months_of_polls_still_makes_items() {
    // The stored set grows past the ten links the page lists; the rule
    // compares with the last listing, so old links never erode it.
    let mut w = Watch::new().await;
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    for start in (2..=40).step_by(2) {
        w.set_page(listing_of(&numbered(start..start + 10, "news")));
        assert_eq!(w.poll(w.next_poll()).await.unwrap().new_items, 2);
    }
    assert_eq!(w.links().len(), 50);
    // Six new notices and the four newest of the last listing.
    let mut page = numbered(50..56, "news");
    page.extend(numbered(46..50, "news"));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(w.next_poll()).await.unwrap().new_items, 6);
    assert_eq!(w.relisted_at(), None);
}

#[tokio::test]
async fn a_redesign_that_drops_every_old_link_is_a_new_baseline() {
    let mut w = Watch::new().await;
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    w.set_page(listing_of(&numbered(0..30, "news/2026")));
    assert_eq!(w.poll(100_000).await.unwrap().new_items, 0);
    assert_eq!(w.count("news_items"), 0);
    assert_eq!(w.source_error(), (0, None));
    assert_eq!(w.relisted_at(), Some(100_000));
    let stored = w.links();
    assert_eq!(stored.len(), 30, "{stored:?}");
    assert!(stored.iter().all(|(u, _)| u.contains("/news/2026/")));
}

#[tokio::test]
async fn a_change_of_one_or_two_links_still_makes_items() {
    let mut w = Watch::new().await;
    let mut page = numbered(0..4, "news");
    w.set_page(listing_of(&page));
    w.poll(1_000).await.unwrap();
    page.insert(0, ("/kankocho/news/a.html".into(), "Visa rules".into()));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(100_000).await.unwrap().new_items, 1);
    page.insert(0, ("/kankocho/news/b.html".into(), "Tax-free".into()));
    page.insert(0, ("/kankocho/news/c.html".into(), "JR Pass".into()));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(200_000).await.unwrap().new_items, 2);
    assert_eq!(w.count("news_items"), 3);
    assert_eq!(w.source_error(), (0, None));
}

#[tokio::test]
async fn a_changed_link_prefix_is_a_new_baseline() {
    let mut w = Watch::new().await;
    let page = numbered(0..4, "news");
    w.set_page(listing_of(&page));
    w.poll(1_000).await.unwrap();
    let old_prefix = w.links()[0].1.clone().expect("the prefix is stored");
    assert!(old_prefix.ends_with("/kankocho/news/"), "{old_prefix}");
    // The creator widens the prefix; the page also shows one new notice.
    let wider = old_prefix.trim_end_matches("news/").to_string();
    w.conn()
        .execute("UPDATE news_sources SET link_prefix = ?1", [&wider])
        .unwrap();
    let mut next = page.clone();
    next.insert(0, ("/kankocho/news/new.html".into(), "New notice".into()));
    w.set_page(listing_of(&next));
    assert_eq!(w.poll(100_000).await.unwrap().new_items, 0);
    assert_eq!(w.count("news_items"), 0);
    assert_eq!(w.source_error(), (0, None));
    assert_eq!(w.relisted_at(), Some(100_000));
    let links = w.links();
    assert_eq!(links.len(), 5, "{links:?}");
    assert!(
        links
            .iter()
            .all(|(_, p)| p.as_deref() == Some(wider.as_str()))
    );
    // With the prefix unchanged, the next new notice is an item.
    next.insert(
        0,
        ("/kankocho/news/later.html".into(), "Later notice".into()),
    );
    w.set_page(listing_of(&next));
    assert_eq!(w.poll(w.next_poll()).await.unwrap().new_items, 1);
}

const DAY: i64 = 24 * 3600;

impl Watch {
    /// Reads the page for the weekly show only (a 7-day backlog).
    fn weekly(&self) {
        let conn = self.conn();
        conn.execute(
            "INSERT OR IGNORE INTO news_shows(id, name, cadence)
             VALUES ('jplaunch-news', 'Jplaunch News', 'weekly')",
            [],
        )
        .unwrap();
        conn.execute("UPDATE news_show_sources SET show_id = 'jplaunch-news'", [])
            .unwrap();
    }
}

#[tokio::test]
async fn a_burst_after_a_gap_longer_than_the_backlog_is_a_new_baseline() {
    // The show was off for eight days: the page was not read, and six
    // notices arrived. They are older than a week's news may be.
    let mut w = Watch::new().await;
    w.weekly();
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    let mut page = numbered(10..16, "news");
    page.extend(numbered(0..10, "news"));
    w.set_page(listing_of(&page));
    let late = 1_000 + 8 * DAY;
    assert_eq!(w.poll(late).await.unwrap().new_items, 0);
    assert_eq!(w.count("news_items"), 0, "old notices are not news");
    assert_eq!(w.source_error(), (0, None));
    assert_eq!(w.relisted_at(), Some(late), "status names the page");
    assert_eq!(w.links().len(), 16);
    // From the new baseline, a new notice is news again.
    page.insert(0, ("/kankocho/news/new.html".into(), "New notice".into()));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(w.next_poll()).await.unwrap().new_items, 1);
    assert_eq!(w.relisted_at(), Some(late));
}

#[tokio::test]
async fn a_burst_within_the_backlog_still_makes_items() {
    let mut w = Watch::new().await;
    w.weekly();
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    let mut page = numbered(10..16, "news");
    page.extend(numbered(0..10, "news"));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(1_000 + 6 * DAY).await.unwrap().new_items, 6);
    assert_eq!(w.relisted_at(), None);
}

#[tokio::test]
async fn an_unchanged_page_answering_304_stays_listed() {
    // A page that answers 304 for days was still read: its listing is
    // current, so a notice after that is news.
    let mut w = Watch::new().await;
    w.weekly();
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.stub
        .lock()
        .unwrap()
        .etags
        .insert(PATH.into(), "\"v1\"".into());
    w.poll(1_000).await.unwrap();
    assert!(w.poll(1_000 + 5 * DAY).await.unwrap().not_modified);
    w.stub.lock().unwrap().etags.clear();
    let mut page = numbered(10..11, "news");
    page.extend(numbered(0..10, "news"));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(1_000 + 9 * DAY).await.unwrap().new_items, 1);
    assert_eq!(w.relisted_at(), None);
}

#[tokio::test]
async fn a_page_unchanged_after_a_long_gap_is_not_named_as_relisted() {
    // The show was off for ten days and the page (no ETag) lists the same
    // links: nothing was swallowed, so the page is not named.
    let mut w = Watch::new().await;
    w.weekly();
    w.set_page(listing_of(&numbered(0..10, "news")));
    w.poll(1_000).await.unwrap();
    let late = 1_000 + 10 * DAY;
    assert_eq!(w.poll(late).await.unwrap().new_items, 0);
    assert_eq!(w.relisted_at(), None);
    assert_eq!(w.source_error(), (0, None));
    // The read still counts as a listing: a notice after it is news.
    let mut page = numbered(10..11, "news");
    page.extend(numbered(0..10, "news"));
    w.set_page(listing_of(&page));
    assert_eq!(w.poll(w.next_poll()).await.unwrap().new_items, 1);
}
