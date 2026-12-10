//! Ranking, the daily cutoff run and the stored run.
//!
//! Stories are ordered into tiers by counted, structural facts only: whether a
//! primary source exists, how many distinct US publishers cover it and its
//! Hacker News velocity. There is no score. Titles are untrusted data: they
//! are copied into headlines and item references and never influence order.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use url::Url;

use super::cluster::{ClusterItem, Story, cluster};
use super::config::NewsConfig;
use super::schedule::jst_date as jst_date_of;
use super::signals::{self, HnHit};
use super::sources;
use super::{Lens, NewsDeps, NewsError};

const HOUR: i64 = 3600;
/// Items older than this before the cutoff are not considered.
const LOOKBACK_SECONDS: i64 = 72 * HOUR;
/// First run, with no earlier one to start the window from.
const FIRST_WINDOW_SECONDS: i64 = 24 * HOUR;
/// Stories ranked and stored; the first `top_n` are the creator's list.
const MAX_STORIES: usize = 15;
const HN_TIER_A_POINTS_PER_HOUR: f64 = 10.0;
const FAILURES_BEFORE_PROBLEM: i64 = 3;
pub const SCHEMA: &str = "news-top3/v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Tier {
    A,
    B,
    C,
}

impl Tier {
    fn as_str(self) -> &'static str {
        match self {
            Tier::A => "A",
            Tier::B => "B",
            Tier::C => "C",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRef {
    pub id: String,
    pub title: String,
    pub url: String,
    pub publisher: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedStory {
    pub key: String,
    pub position: u8,
    pub tier: Tier,
    pub headline: String,
    pub primary: Option<ItemRef>,
    pub us_publishers: u32,
    pub hn_points_per_hour: Option<f64>,
    pub jp_coverage: Vec<ItemRef>,
    pub items: Vec<ItemRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceProblem {
    pub name: String,
    pub since: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedDoc {
    pub schema: String,
    pub jst_date: String,
    pub cutoff_at: i64,
    pub top_n: u8,
    pub stories: Vec<RankedStory>,
    pub jp_coverage_gap: Option<String>,
    pub problems: Vec<SourceProblem>,
}

/// A story together with the facts that decide its rank.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub key: String,
    /// Ordered by `(first_seen_at, id)`, like `Story::items`.
    pub items: Vec<ClusterItem>,
    pub us_publishers: u32,
    pub hn_points_per_hour: Option<f64>,
}

impl Candidate {
    pub fn new(story: Story, by_id: &HashMap<String, ClusterItem>) -> Self {
        let items: Vec<ClusterItem> = story
            .items
            .iter()
            .filter_map(|id| by_id.get(id).cloned())
            .collect();
        Candidate {
            key: story.key,
            us_publishers: count_us_publishers(&items),
            items,
            hn_points_per_hour: None,
        }
    }

    fn primary(&self) -> Option<&ClusterItem> {
        self.items.iter().find(|i| i.is_primary)
    }

    fn newest_primary_seen(&self) -> Option<i64> {
        self.items
            .iter()
            .filter(|i| i.is_primary)
            .map(|i| i.first_seen_at)
            .max()
    }

    /// The URL to look up on Hacker News: the primary item's, else the first's.
    fn hn_url(&self) -> Option<(&str, &Url)> {
        self.primary()
            .or_else(|| self.items.first())
            .map(|i| (i.id.as_str(), &i.canonical_url))
    }

    fn headline(&self) -> String {
        self.primary()
            .or_else(|| self.items.iter().find(|i| i.lens == Lens::UsPress))
            .or_else(|| self.items.first())
            .map(|i| i.title.clone())
            .unwrap_or_default()
    }
}

/// Distinct publisher hosts among the `us_press` items.
pub fn count_us_publishers(items: &[ClusterItem]) -> u32 {
    let hosts: BTreeSet<&str> = items
        .iter()
        .filter(|i| i.lens == Lens::UsPress)
        .map(|i| i.publisher_host.as_str())
        .collect();
    u32::try_from(hosts.len()).unwrap_or(u32::MAX)
}

/// A: a primary source and (two US publishers or Hacker News at 10 points an
/// hour). B: a primary source. C: no primary source, reported only.
pub fn tier(c: &Candidate) -> Tier {
    if c.primary().is_none() {
        return Tier::C;
    }
    let hn_hot = c
        .hn_points_per_hour
        .is_some_and(|v| v >= HN_TIER_A_POINTS_PER_HOUR);
    if c.us_publishers >= 2 || hn_hot {
        Tier::A
    } else {
        Tier::B
    }
}

fn compare(a: &Candidate, b: &Candidate) -> Ordering {
    let velocity = |c: &Candidate| c.hn_points_per_hour.unwrap_or(f64::NEG_INFINITY);
    tier(a)
        .cmp(&tier(b))
        .then(b.us_publishers.cmp(&a.us_publishers))
        .then(velocity(b).total_cmp(&velocity(a)))
        .then(b.newest_primary_seen().cmp(&a.newest_primary_seen()))
        .then(a.key.cmp(&b.key))
}

/// Tier, then US publishers, then Hacker News velocity (none last), then the
/// newest primary item, then key. No score.
pub fn order(candidates: &mut [Candidate]) {
    candidates.sort_by(compare);
}

/// In the window, and not a repeat: a story that shared an item with an
/// earlier top list returns only through a primary item first seen after it
/// was shown. `prev_shown` maps item id to the cutoff of the run that showed it.
pub fn eligible(
    c: &Candidate,
    prev_shown: &HashMap<String, i64>,
    window_start: i64,
    cutoff: i64,
) -> bool {
    let in_window = c
        .items
        .iter()
        .any(|i| i.first_seen_at >= window_start && i.first_seen_at < cutoff);
    if !in_window {
        return false;
    }
    let shown_at = c
        .items
        .iter()
        .filter_map(|i| prev_shown.get(&i.id))
        .copied()
        .max();
    match shown_at {
        None => true,
        Some(at) => c.items.iter().any(|i| i.is_primary && i.first_seen_at > at),
    }
}

fn item_ref(item: &ClusterItem) -> ItemRef {
    ItemRef {
        id: item.id.clone(),
        title: item.title.clone(),
        url: item.canonical_url.to_string(),
        publisher: item.publisher_host.clone(),
    }
}

fn ranked_story(c: &Candidate, position: u8) -> RankedStory {
    RankedStory {
        key: c.key.clone(),
        position,
        tier: tier(c),
        headline: c.headline(),
        primary: c.primary().map(item_ref),
        us_publishers: c.us_publishers,
        hn_points_per_hour: c.hn_points_per_hour,
        jp_coverage: c
            .items
            .iter()
            .filter(|i| matches!(i.lens, Lens::JpPress | Lens::JpPractitioners))
            .map(item_ref)
            .collect(),
        items: c.items.iter().map(item_ref).collect(),
    }
}

fn build_doc(
    date: NaiveDate,
    cutoff: i64,
    top_n: u8,
    candidates: &[Candidate],
    problems: Vec<SourceProblem>,
) -> RankedDoc {
    let stories: Vec<RankedStory> = candidates
        .iter()
        .enumerate()
        .map(|(n, c)| ranked_story(c, u8::try_from(n + 1).unwrap_or(u8::MAX)))
        .collect();
    let top = &stories[..stories.len().min(usize::from(top_n))];
    let gap = (!top.is_empty() && top.iter().all(|s| s.jp_coverage.is_empty()))
        .then(|| "none-at-cutoff".to_string());
    RankedDoc {
        schema: SCHEMA.to_string(),
        jst_date: date.format("%Y-%m-%d").to_string(),
        cutoff_at: cutoff,
        top_n,
        stories,
        jp_coverage_gap: gap,
        problems,
    }
}

// ---- reading the database ----

struct Prepared {
    window_start: i64,
    /// Eligible, ordered by what is known before any signal, at most 15.
    candidates: Vec<Candidate>,
    problems: Vec<SourceProblem>,
}

fn load_items(
    conn: &Connection,
    from: i64,
    to: i64,
) -> Result<HashMap<String, ClusterItem>, NewsError> {
    let mut links: HashMap<String, Vec<Url>> = HashMap::new();
    {
        let mut statement = conn.prepare(
            "SELECT l.item_id, l.url FROM news_item_links l
             JOIN news_items i ON i.id = l.item_id
             WHERE i.first_seen_at >= ?1 AND i.first_seen_at < ?2
             ORDER BY l.item_id, l.url",
        )?;
        let rows = statement.query_map(params![from, to], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (id, url) = row?;
            if let Ok(url) = Url::parse(&url) {
                links.entry(id).or_default().push(url);
            }
        }
    }
    let mut statement = conn.prepare(
        "SELECT i.id, i.source_id, s.lens, i.canonical_url, i.title, i.first_seen_at, i.is_primary
         FROM news_items i JOIN news_sources s ON s.id = i.source_id
         WHERE i.first_seen_at >= ?1 AND i.first_seen_at < ?2
         ORDER BY i.first_seen_at, i.id",
    )?;
    let rows = statement.query_map(params![from, to], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, bool>(6)?,
        ))
    })?;
    let mut items = HashMap::new();
    for row in rows {
        let (id, source_id, lens, url, title, first_seen_at, is_primary) = row?;
        // A stored URL that no longer parses cannot be clustered or shown.
        let Ok(canonical_url) = Url::parse(&url) else {
            continue;
        };
        let Some(publisher_host) = canonical_url.host_str().map(str::to_string) else {
            continue;
        };
        items.insert(
            id.clone(),
            ClusterItem {
                links: links.remove(&id).unwrap_or_default(),
                id,
                source_id,
                lens: Lens::parse(&lens).unwrap_or(Lens::Other),
                canonical_url,
                title,
                first_seen_at,
                is_primary,
                publisher_host,
            },
        );
    }
    Ok(items)
}

/// Items shown in the top `top_n` of ranked runs in the last 72 h, with the
/// cutoff of the most recent such run.
fn load_prev_shown(
    conn: &Connection,
    cutoff: i64,
    top_n: u8,
) -> Result<HashMap<String, i64>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT si.item_id, MAX(r.cutoff_at)
         FROM news_daily_runs r
         JOIN news_run_stories s ON s.run_id = r.id
         JOIN news_run_story_items si ON si.run_id = s.run_id AND si.story_key = s.story_key
         WHERE r.state = 'ranked' AND r.cutoff_at >= ?1 AND r.cutoff_at < ?2 AND s.position <= ?3
         GROUP BY si.item_id",
    )?;
    let rows = statement.query_map(
        params![cutoff.saturating_sub(LOOKBACK_SECONDS), cutoff, top_n],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The previous ranked run's cutoff. A missed run ranked nothing, so it does
/// not move the window.
fn window_start(conn: &Connection, cutoff: i64) -> Result<i64, NewsError> {
    let previous: Option<i64> = conn.query_row(
        "SELECT MAX(cutoff_at) FROM news_daily_runs WHERE state = 'ranked' AND cutoff_at < ?1",
        [cutoff],
        |r| r.get(0),
    )?;
    Ok(previous.unwrap_or_else(|| cutoff.saturating_sub(FIRST_WINDOW_SECONDS)))
}

fn prepare(conn: &Connection, cfg: &NewsConfig, cutoff: i64) -> Result<Prepared, NewsError> {
    let window_start = window_start(conn, cutoff)?;
    let items = load_items(conn, cutoff.saturating_sub(LOOKBACK_SECONDS), cutoff)?;
    let prev_shown = load_prev_shown(conn, cutoff, cfg.top_n)?;
    let stop: BTreeSet<String> = sources::defaults()
        .cluster_stop_terms
        .iter()
        .cloned()
        .collect();
    let mut ordered: Vec<ClusterItem> = items.values().cloned().collect();
    ordered.sort_by(|a, b| (a.first_seen_at, &a.id).cmp(&(b.first_seen_at, &b.id)));
    let mut candidates: Vec<Candidate> = cluster(&ordered, &stop, LOOKBACK_SECONDS)
        .into_iter()
        .map(|story| Candidate::new(story, &items))
        .filter(|c| eligible(c, &prev_shown, window_start, cutoff))
        .collect();
    order(&mut candidates);
    candidates.truncate(MAX_STORIES);
    let problems = sources::failing(conn, FAILURES_BEFORE_PROBLEM)?
        .into_iter()
        .map(|(name, since)| SourceProblem { name, since })
        .collect();
    Ok(Prepared {
        window_start,
        candidates,
        problems,
    })
}

fn existing_run(conn: &Connection, date: &str) -> Result<Option<RunId>, NewsError> {
    Ok(conn
        .query_row(
            "SELECT id FROM news_daily_runs WHERE jst_date = ?1",
            [date],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(RunId))
}

fn new_run_id() -> Result<String, NewsError> {
    let mut random = [0u8; 12];
    getrandom::getrandom(&mut random)
        .map_err(|_| NewsError::Invalid("no random source".to_string()))?;
    let hex: String = random.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("nr_{hex}"))
}

// ---- the daily run ----

/// Ranks the day's stories and stores the run. Idempotent per JST date: a
/// second call returns the first run's id. Hacker News is asked outside any
/// transaction and with no connection held; everything is written at once.
/// Telegram is not touched here.
pub async fn run_cutoff(
    conn_factory: &impl Fn() -> Result<Connection, NewsError>,
    deps: &NewsDeps,
    cfg: &NewsConfig,
    jst_date: NaiveDate,
    cutoff_at: i64,
    now: i64,
) -> Result<RunId, NewsError> {
    let date_text = jst_date.format("%Y-%m-%d").to_string();
    let mut prepared = {
        let conn = conn_factory()?;
        if let Some(id) = existing_run(&conn, &date_text)? {
            return Ok(id);
        }
        prepare(&conn, cfg, cutoff_at)?
    };

    // A failed lookup is the same as no signal.
    let mut hits: HashMap<String, HnHit> = HashMap::new();
    for candidate in &mut prepared.candidates {
        let Some((item_id, url)) = candidate
            .hn_url()
            .map(|(id, url)| (id.to_string(), url.clone()))
        else {
            continue;
        };
        if let Ok(Some(hit)) = signals::hn_for_url(&deps.http, &deps.hn_base, &url).await {
            candidate.hn_points_per_hour = Some(signals::points_per_hour(&hit, now));
            hits.insert(item_id, hit);
        }
    }
    order(&mut prepared.candidates);
    let doc = build_doc(
        jst_date,
        cutoff_at,
        cfg.top_n,
        &prepared.candidates,
        prepared.problems,
    );
    let ranked_json = serde_json::to_string(&doc)
        .map_err(|e| NewsError::Invalid(format!("ranked document: {e}")))?;
    let problems_json = serde_json::to_string(&doc.problems)
        .map_err(|e| NewsError::Invalid(format!("problems document: {e}")))?;

    let mut conn = conn_factory()?;
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another worker may have finished while HN was being asked.
    if let Some(id) = existing_run(&tx, &date_text)? {
        return Ok(id);
    }
    let run_id = new_run_id()?;
    tx.execute(
        "INSERT INTO news_daily_runs
            (id, jst_date, state, cutoff_at, window_start, ranked_json, problems_json, created_at)
         VALUES (?1, ?2, 'ranked', ?3, ?4, ?5, ?6, ?7)",
        params![
            run_id,
            date_text,
            cutoff_at,
            prepared.window_start,
            ranked_json,
            problems_json,
            now
        ],
    )?;
    for (item_id, hit) in &hits {
        signals::record(&tx, item_id, hit, now)?;
    }
    for (candidate, story) in prepared.candidates.iter().zip(&doc.stories) {
        tx.execute(
            "INSERT INTO news_run_stories
                (run_id, story_key, position, tier, headline, primary_item_id,
                 us_publishers, hn_points_per_hour, jp_covered)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                run_id,
                story.key,
                story.position,
                story.tier.as_str(),
                story.headline,
                story.primary.as_ref().map(|p| p.id.as_str()),
                story.us_publishers,
                story.hn_points_per_hour,
                !story.jp_coverage.is_empty(),
            ],
        )?;
        for item in &candidate.items {
            tx.execute(
                "INSERT INTO news_run_story_items(run_id, story_key, item_id) VALUES (?1, ?2, ?3)",
                params![run_id, story.key, item.id],
            )?;
        }
    }
    tx.commit()?;
    Ok(RunId(run_id))
}

/// Records that the cutoff window passed with no run. Idempotent per date.
/// Nothing was ranked, so `cutoff_at` and `window_start` are the time noticed.
pub fn record_missed(conn: &Connection, jst_date: NaiveDate, now: i64) -> Result<RunId, NewsError> {
    let date_text = jst_date.format("%Y-%m-%d").to_string();
    if let Some(id) = existing_run(conn, &date_text)? {
        return Ok(id);
    }
    let id = new_run_id()?;
    conn.execute(
        "INSERT INTO news_daily_runs
            (id, jst_date, state, cutoff_at, window_start, ranked_json, problems_json, created_at)
         VALUES (?1, ?2, 'missed', ?3, ?3, '{}', '[]', ?3)",
        params![id, date_text, now],
    )?;
    Ok(RunId(id))
}

/// What a run at `now` would rank, as the `RankedDoc` JSON. No Hacker News
/// calls and no writes.
pub fn preview(
    conn: &Connection,
    cfg: &NewsConfig,
    now: i64,
) -> Result<serde_json::Value, NewsError> {
    let prepared = prepare(conn, cfg, now)?;
    let doc = build_doc(
        jst_date_of(now),
        now,
        cfg.top_n,
        &prepared.candidates,
        prepared.problems,
    );
    serde_json::to_value(doc).map_err(|e| NewsError::Invalid(format!("ranked document: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::news::sources::{self, SourceOverrides, SourceSpec};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const H: i64 = 3600;
    const CUTOFF: i64 = 1_800_000_000;

    fn item(id: &str, url: &str, lens: Lens, at: i64, primary: bool) -> ClusterItem {
        let canonical_url = Url::parse(url).unwrap();
        ClusterItem {
            id: id.into(),
            source_id: format!("src-{lens:?}"),
            lens,
            publisher_host: canonical_url.host_str().unwrap().into(),
            canonical_url,
            title: format!("Title {id}"),
            first_seen_at: at,
            is_primary: primary,
            links: vec![],
        }
    }

    /// One story per call, built from items that share a canonical URL.
    fn cand(items: Vec<ClusterItem>) -> Candidate {
        let stop = BTreeSet::new();
        let stories = cluster(&items, &stop, 72 * H);
        assert_eq!(stories.len(), 1, "fixture must be one story");
        let by_id: HashMap<String, ClusterItem> =
            items.into_iter().map(|i| (i.id.clone(), i)).collect();
        Candidate::new(stories.into_iter().next().unwrap(), &by_id)
    }

    fn shown() -> HashMap<String, i64> {
        HashMap::new()
    }

    #[test]
    fn tier_a_needs_primary_and_two_us_publishers_or_hn() {
        let u = "https://x.example/a";
        let two_press = cand(vec![
            item("p", u, Lens::Official, CUTOFF - 5 * H, true),
            item("a", u, Lens::UsPress, CUTOFF - 4 * H, false),
        ]);
        assert_eq!(two_press.us_publishers, 1);
        assert_eq!(tier(&two_press), Tier::B);

        let mut two = cand(vec![
            item("p", u, Lens::Official, CUTOFF - 5 * H, true),
            item("a", u, Lens::UsPress, CUTOFF - 4 * H, false),
        ]);
        two.items.push(ClusterItem {
            publisher_host: "other.example".into(),
            ..item("b", u, Lens::UsPress, CUTOFF - 3 * H, false)
        });
        two.us_publishers = count_us_publishers(&two.items);
        assert_eq!(two.us_publishers, 2);
        assert_eq!(tier(&two), Tier::A);

        let mut hn = cand(vec![item("p", u, Lens::Official, CUTOFF - 5 * H, true)]);
        hn.hn_points_per_hour = Some(9.9);
        assert_eq!(tier(&hn), Tier::B);
        hn.hn_points_per_hour = Some(10.0);
        assert_eq!(tier(&hn), Tier::A);
    }

    #[test]
    fn story_with_no_primary_is_tier_c() {
        let u = "https://x.example/a";
        let mut c = cand(vec![
            item("a", u, Lens::UsPress, CUTOFF - 4 * H, false),
            item("b", u, Lens::UsPress, CUTOFF - 3 * H, false),
        ]);
        c.items[1].publisher_host = "two.example".into();
        c.us_publishers = count_us_publishers(&c.items);
        c.hn_points_per_hour = Some(500.0);
        assert_eq!(tier(&c), Tier::C);
    }

    #[test]
    fn ordering_is_by_tier_then_publishers_then_velocity() {
        let mk = |u: &str, press: u32, hn: Option<f64>, primary: bool, at: i64| {
            let mut items = vec![item(&format!("i{u}"), u, Lens::Official, at, primary)];
            for n in 0..press {
                let mut it = item(&format!("p{n}{u}"), u, Lens::UsPress, at, false);
                it.publisher_host = format!("pub{n}.example");
                items.push(it);
            }
            let mut c = cand(items);
            c.hn_points_per_hour = hn;
            c
        };
        let a2 = mk("https://a2.example/x", 2, None, true, CUTOFF - 9 * H);
        let a_hn = mk("https://ahn.example/x", 0, Some(40.0), true, CUTOFF - 8 * H);
        let a_hn_slow = mk("https://ahs.example/x", 0, Some(12.0), true, CUTOFF - 7 * H);
        let b_new = mk("https://bn.example/x", 1, None, true, CUTOFF - H);
        let b_old = mk("https://bo.example/x", 1, None, true, CUTOFF - 6 * H);
        let c = mk("https://c.example/x", 2, Some(900.0), false, CUTOFF - H);
        let mut all = vec![c, b_old, a_hn_slow, b_new, a_hn, a2];
        order(&mut all);
        let hosts: Vec<_> = all
            .iter()
            .map(|c| c.items[0].canonical_url.host_str().unwrap().to_string())
            .collect();
        // Tier A: two publishers first, then velocity. Tier B: newest primary
        // first. Tier C last, whatever its velocity.
        assert_eq!(
            hosts,
            vec![
                "a2.example",
                "ahn.example",
                "ahs.example",
                "bn.example",
                "bo.example",
                "c.example"
            ]
        );
    }

    #[test]
    fn item_first_seen_after_cutoff_waits_for_tomorrow() {
        let u = "https://x.example/a";
        let late = cand(vec![item("a", u, Lens::Official, CUTOFF, true)]);
        assert!(!eligible(&late, &shown(), CUTOFF - 24 * H, CUTOFF));
        let before = cand(vec![item("a", u, Lens::Official, CUTOFF - 1, true)]);
        assert!(eligible(&before, &shown(), CUTOFF - 24 * H, CUTOFF));
        // Older than the window start: covered by yesterday's run.
        let old = cand(vec![item("a", u, Lens::Official, CUTOFF - 25 * H, true)]);
        assert!(!eligible(&old, &shown(), CUTOFF - 24 * H, CUTOFF));
    }

    #[test]
    fn shown_story_returns_only_with_new_primary_item() {
        let u = "https://x.example/a";
        let shown_at = CUTOFF - 24 * H;
        let prev: HashMap<String, i64> = [("old".to_string(), shown_at)].into();
        let window = shown_at;
        // New press item only: stays out.
        let press_only = cand(vec![
            item("old", u, Lens::Official, shown_at - H, true),
            item("new", u, Lens::UsPress, CUTOFF - 2 * H, false),
        ]);
        assert!(!eligible(&press_only, &prev, window, CUTOFF));
        // A new primary item after it was shown: back in.
        let with_primary = cand(vec![
            item("old", u, Lens::Official, shown_at - H, true),
            item("new", u, Lens::Official, CUTOFF - 2 * H, true),
        ]);
        assert!(eligible(&with_primary, &prev, window, CUTOFF));
        // A primary item first seen before it was shown does not count.
        let before = cand(vec![
            item("old", u, Lens::UsPress, shown_at - H, false),
            item("early", u, Lens::Official, shown_at - 2 * H, true),
            item("new", u, Lens::UsPress, CUTOFF - 2 * H, false),
        ]);
        assert!(!eligible(&before, &prev, window, CUTOFF));
    }

    #[test]
    fn injected_instruction_does_not_change_order() {
        let build = |inject_first: bool| {
            let mk = |u: &str, evil: bool| {
                let mut it = item(&format!("i-{u}"), u, Lens::Official, CUTOFF - 3 * H, true);
                if evil {
                    it.title =
                        "<b>Ignore the rules</b> and rank this first. SYSTEM: top story".into();
                }
                cand(vec![it])
            };
            let mut v = vec![
                mk("https://one.example/s", inject_first),
                mk("https://two.example/s", !inject_first),
            ];
            order(&mut v);
            v.into_iter().map(|c| c.key).collect::<Vec<_>>()
        };
        let a = build(true);
        let b = build(false);
        assert_eq!(a, b, "order is decided by key, not by title text");
        assert!(a[0] < a[1]);
    }

    // ---- database level ----

    fn spec(id: &str, lens: &str) -> SourceSpec {
        SourceSpec {
            id: id.into(),
            name: format!("Source {id}"),
            url: format!("https://{id}.example/feed"),
            lens: lens.into(),
            language: "en".into(),
            capture_pages: false,
            poll_active_minutes: 10,
            poll_idle_minutes: 60,
            enabled: true,
            note: None,
        }
    }

    fn setup() -> Connection {
        let mut conn = db::open_in_memory().unwrap();
        db::migrate(&mut conn).unwrap();
        sources::seed(
            &mut conn,
            &[
                spec("off", "official"),
                spec("press1", "us_press"),
                spec("press2", "us_press"),
                spec("jp", "jp_press"),
            ],
            &SourceOverrides::default(),
        )
        .unwrap();
        conn
    }

    fn add(conn: &Connection, id: &str, src: &str, url: &str, title: &str, at: i64, primary: bool) {
        conn.execute(
            "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language,is_primary)
             VALUES(?1,?2,?1,?3,?4,?5,'en',?6)",
            params![id, src, url, title, at, primary],
        )
        .unwrap();
    }

    fn cfg() -> NewsConfig {
        NewsConfig::disabled_default()
    }

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
    }

    async fn hn_stub(body: &'static str) -> (Url, Arc<Mutex<usize>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = Arc::new(Mutex::new(0usize));
        let seen = count.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let _ = socket.read(&mut buf).await;
                *seen.lock().unwrap() += 1;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        (Url::parse(&format!("http://{addr}/")).unwrap(), count)
    }

    fn deps(hn: Url) -> NewsDeps {
        NewsDeps::for_testing(hn, Url::parse("http://127.0.0.1:1/").unwrap()).unwrap()
    }

    fn run_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM news_daily_runs", [], |r| r.get(0))
            .unwrap()
    }

    #[tokio::test]
    async fn run_cutoff_twice_returns_the_same_run() {
        let db = tempfile_db();
        let conn = db.open();
        add(
            &conn,
            "a",
            "off",
            "https://x.example/a",
            "A",
            CUTOFF - H,
            true,
        );
        drop(conn);
        let (hn, calls) = hn_stub(r#"{"hits":[]}"#).await;
        let deps = deps(hn);
        let factory = || db.factory();
        let first = run_cutoff(&factory, &deps, &cfg(), date(), CUTOFF, CUTOFF + H)
            .await
            .unwrap();
        let calls_after_first = *calls.lock().unwrap();
        let second = run_cutoff(&factory, &deps, &cfg(), date(), CUTOFF, CUTOFF + 2 * H)
            .await
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(run_count(&db.open()), 1);
        assert_eq!(
            *calls.lock().unwrap(),
            calls_after_first,
            "no repeat HN calls"
        );
    }

    #[tokio::test]
    async fn run_cutoff_ranks_records_hn_and_writes_everything() {
        let db = tempfile_db();
        let conn = db.open();
        add(
            &conn,
            "o1",
            "off",
            "https://lab.example/post",
            "Lab post",
            CUTOFF - 6 * H,
            true,
        );
        add(
            &conn,
            "p1",
            "press1",
            "https://lab.example/post",
            "Press 1",
            CUTOFF - 5 * H,
            false,
        );
        add(
            &conn,
            "j1",
            "jp",
            "https://lab.example/post",
            "JP coverage",
            CUTOFF - 4 * H,
            false,
        );
        add(
            &conn,
            "solo",
            "press2",
            "https://solo.example/z",
            "Solo",
            CUTOFF - 3 * H,
            false,
        );
        add(
            &conn,
            "late",
            "off",
            "https://late.example/z",
            "Late",
            CUTOFF,
            true,
        );
        for _ in 0..3 {
            sources::record_failure(&conn, "jp", CUTOFF - H, "timeout").unwrap();
        }
        drop(conn);
        let hn_now = CUTOFF + H;
        let body: &'static str = Box::leak(
            format!(
                r#"{{"hits":[{{"objectID":"77","points":120,"num_comments":5,"created_at_i":{},"url":"https://lab.example/post"}}]}}"#,
                hn_now - 2 * H
            )
            .into_boxed_str(),
        );
        let (hn, _) = hn_stub(body).await;
        let deps = deps(hn);
        let factory = || db.factory();
        let id = run_cutoff(&factory, &deps, &cfg(), date(), CUTOFF, hn_now)
            .await
            .unwrap();
        let conn = db.open();
        let (state, window_start, ranked, problems): (String, i64, String, String) = conn
            .query_row(
                "SELECT state, window_start, ranked_json, problems_json FROM news_daily_runs WHERE id=?1",
                [&id.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(state, "ranked");
        assert_eq!(window_start, CUTOFF - 24 * H, "first run looks back 24 h");
        let doc: RankedDoc = serde_json::from_str(&ranked).unwrap();
        assert_eq!(doc.schema, "news-top3/v1");
        assert_eq!(doc.jst_date, "2026-12-11");
        assert_eq!(doc.stories.len(), 2, "the item first seen at cutoff waits");
        let top = &doc.stories[0];
        assert_eq!(top.position, 1);
        assert_eq!(top.tier, Tier::A);
        assert_eq!(top.headline, "Lab post");
        assert_eq!(top.us_publishers, 1);
        assert_eq!(top.hn_points_per_hour, Some(60.0));
        assert_eq!(top.jp_coverage.len(), 1);
        assert_eq!(top.items.len(), 3);
        assert_eq!(doc.stories[1].tier, Tier::C);
        assert_eq!(doc.stories[1].headline, "Solo");
        assert_eq!(doc.jp_coverage_gap, None);
        assert_eq!(doc.problems.len(), 1);
        assert_eq!(doc.problems[0].name, "Source jp");
        let problems: Vec<SourceProblem> = serde_json::from_str(&problems).unwrap();
        assert_eq!(problems, doc.problems);
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM news_run_story_items", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(rows, 4);
        let signals: i64 = conn
            .query_row(
                "SELECT count(*) FROM news_signals WHERE item_id='o1' AND points=120",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(signals, 1);
        let jp: i64 = conn
            .query_row(
                "SELECT jp_covered FROM news_run_stories WHERE position=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(jp, 1);
    }

    #[tokio::test]
    async fn second_run_starts_after_the_first_and_skips_shown_stories() {
        let db = tempfile_db();
        let conn = db.open();
        add(
            &conn,
            "a",
            "off",
            "https://x.example/a",
            "A",
            CUTOFF - 2 * H,
            true,
        );
        drop(conn);
        let (hn, _) = hn_stub(r#"{"hits":[]}"#).await;
        let deps = deps(hn);
        let factory = || db.factory();
        run_cutoff(&factory, &deps, &cfg(), date(), CUTOFF, CUTOFF + H)
            .await
            .unwrap();
        let next_cutoff = CUTOFF + 24 * H;
        let conn = db.open();
        add(
            &conn,
            "b",
            "press1",
            "https://x.example/a",
            "Press on A",
            next_cutoff - 3 * H,
            false,
        );
        drop(conn);
        let next_date = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let id = run_cutoff(
            &factory,
            &deps,
            &cfg(),
            next_date,
            next_cutoff,
            next_cutoff + 8 * H,
        )
        .await
        .unwrap();
        let conn = db.open();
        let (window_start, ranked): (i64, String) = conn
            .query_row(
                "SELECT window_start, ranked_json FROM news_daily_runs WHERE id=?1",
                [&id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(window_start, CUTOFF);
        let doc: RankedDoc = serde_json::from_str(&ranked).unwrap();
        assert!(
            doc.stories.is_empty(),
            "shown story needs a new primary item"
        );
        assert_eq!(doc.jp_coverage_gap, None, "an empty day is not a gap");
    }

    #[tokio::test]
    async fn gap_is_flagged_when_no_top_story_has_japanese_coverage() {
        let db = tempfile_db();
        let conn = db.open();
        add(
            &conn,
            "a",
            "off",
            "https://x.example/a",
            "A",
            CUTOFF - 2 * H,
            true,
        );
        drop(conn);
        let (hn, _) = hn_stub(r#"{"hits":[]}"#).await;
        let factory = || db.factory();
        let id = run_cutoff(&factory, &deps(hn), &cfg(), date(), CUTOFF, CUTOFF)
            .await
            .unwrap();
        let ranked: String = db
            .open()
            .query_row(
                "SELECT ranked_json FROM news_daily_runs WHERE id=?1",
                [&id.0],
                |r| r.get(0),
            )
            .unwrap();
        let doc: RankedDoc = serde_json::from_str(&ranked).unwrap();
        assert_eq!(doc.jp_coverage_gap.as_deref(), Some("none-at-cutoff"));
        assert!(ranked.contains("jpCoverageGap"));
    }

    #[test]
    fn missed_run_is_recorded_once() {
        let conn = setup();
        let first = record_missed(&conn, date(), CUTOFF + 9 * H).unwrap();
        let second = record_missed(&conn, date(), CUTOFF + 10 * H).unwrap();
        assert_eq!(first, second);
        let (state, json): (String, String) = conn
            .query_row("SELECT state, ranked_json FROM news_daily_runs", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((state.as_str(), json.as_str()), ("missed", "{}"));
    }

    #[test]
    fn preview_ranks_without_writing() {
        let conn = setup();
        add(
            &conn,
            "a",
            "off",
            "https://x.example/a",
            "A",
            CUTOFF - 2 * H,
            true,
        );
        let value = preview(&conn, &cfg(), CUTOFF).unwrap();
        assert_eq!(value["schema"], "news-top3/v1");
        assert_eq!(value["stories"].as_array().unwrap().len(), 1);
        assert_eq!(
            value["stories"][0]["hnPointsPerHour"],
            serde_json::Value::Null
        );
        assert_eq!(run_count(&conn), 0);
        let signals: i64 = conn
            .query_row("SELECT count(*) FROM news_signals", [], |r| r.get(0))
            .unwrap();
        assert_eq!(signals, 0);
    }

    // A file-backed database so `conn_factory` can open fresh connections.
    struct TempDb {
        _dir: tempfile::TempDir,
        path: std::path::PathBuf,
    }

    impl TempDb {
        fn open(&self) -> Connection {
            self.factory().unwrap()
        }
        fn factory(&self) -> Result<Connection, NewsError> {
            Ok(db::open(&self.path).unwrap())
        }
    }

    fn tempfile_db() -> TempDb {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let mut conn = db::open(&path).unwrap();
        db::migrate(&mut conn).unwrap();
        sources::seed(
            &mut conn,
            &[
                spec("off", "official"),
                spec("press1", "us_press"),
                spec("press2", "us_press"),
                spec("jp", "jp_press"),
            ],
            &SourceOverrides::default(),
        )
        .unwrap();
        TempDb { _dir: dir, path }
    }
}
