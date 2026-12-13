//! Source list, seeding and the polling schedule.

use std::collections::HashSet;

use chrono::{NaiveTime, Timelike, Weekday};
use rusqlite::{Connection, params};
use serde::Deserialize;

use super::NewsError;
use super::config::{Cadence, DeskConfig, NewsConfig};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceSpec {
    pub id: String,
    pub name: String,
    pub url: String,
    /// This show's role for the source. `lens` is the #163 spelling.
    #[serde(alias = "lens")]
    pub role: String,
    pub language: String,
    pub capture_pages: bool,
    pub poll_active_minutes: i64,
    pub poll_idle_minutes: i64,
    #[serde(default)]
    pub kind: SourceKind,
    /// A watched page lists links; only those under this prefix (on the
    /// page's own host) are followed.
    #[serde(default)]
    pub link_prefix: Option<String>,
    /// Words that put a watched page's link text in this show's scope.
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// False for a feed whose items back up a story but never make one alone.
    #[serde(default = "default_true")]
    pub standalone: bool,
    /// True for a feed that reports leaks. A story it starts stays
    /// unconfirmed until a primary source appears.
    #[serde(default)]
    pub unconfirmed: bool,
    /// Explains an unusual entry. Not stored in SQLite.
    #[serde(default)]
    pub note: Option<String>,
}

/// How a source is read. JSON `feed` | `pageWatch`; SQL spelling is the
/// storage layer's concern.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    #[default]
    Feed,
    PageWatch,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceOverrides {
    #[serde(default)]
    pub disable: Vec<String>,
    #[serde(default)]
    pub add: Vec<SourceSpec>,
}

const MAX_BACKOFF_SECONDS: i64 = 12 * 3600;
const JST_OFFSET_SECONDS: i64 = 9 * 3600;

#[derive(Debug, Clone, PartialEq)]
pub struct DueSource {
    pub id: String,
    pub name: String,
    pub url: String,
    pub kind: SourceKind,
    pub link_prefix: Option<String>,
    pub language: String,
    pub capture_pages: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// The shows that read this source and have it enabled.
    pub show_ids: Vec<String>,
    /// How old an entry may be at first sight and still count: the longest
    /// wait of the shows in `show_ids`.
    pub backlog_seconds: i64,
}

impl SourceKind {
    fn sql(self) -> &'static str {
        match self {
            SourceKind::Feed => "feed",
            SourceKind::PageWatch => "page_watch",
        }
    }

    fn from_sql(text: &str) -> Self {
        if text == "page_watch" {
            SourceKind::PageWatch
        } else {
            SourceKind::Feed
        }
    }
}

/// One show's effective source: the show file's entry with `sources.add`
/// merged in by id, and whether this show has it switched on.
struct ShowSource<'a> {
    spec: &'a SourceSpec,
    enabled: bool,
}

fn effective_sources(show: &NewsConfig) -> Vec<ShowSource<'_>> {
    // Later entries win, so `sources.add` can replace a default by id.
    let mut merged: Vec<&SourceSpec> = Vec::new();
    for spec in show.def.sources.iter().chain(&show.sources.add) {
        match merged.iter().position(|existing| existing.id == spec.id) {
            Some(index) => merged[index] = spec,
            None => merged.push(spec),
        }
    }
    let disabled: HashSet<&str> = show.sources.disable.iter().map(String::as_str).collect();
    merged
        .into_iter()
        .map(|spec| ShowSource {
            spec,
            enabled: show.enabled && spec.enabled && !disabled.contains(spec.id.as_str()),
        })
        .collect()
}

/// Stores every show, every source once, and each show's role for a source.
/// A source several shows read is one row; it is polled at the shortest
/// interval of the shows that have it enabled.
pub fn seed(conn: &mut Connection, desk: &DeskConfig) -> Result<(), NewsError> {
    let per_show: Vec<(&NewsConfig, Vec<ShowSource<'_>>)> = desk
        .shows
        .iter()
        .map(|show| (show, effective_sources(show)))
        .collect();

    // One entry per source id: the first show's spec supplies the fetch
    // fields (they agree across shows) and the polling is the shortest of
    // the shows that read it.
    struct Merged<'a> {
        spec: &'a SourceSpec,
        enabled: bool,
        active: i64,
        idle: i64,
    }
    let mut merged: Vec<Merged<'_>> = Vec::new();
    for (_, sources) in &per_show {
        for source in sources {
            let spec = source.spec;
            match merged.iter_mut().find(|m| m.spec.id == spec.id) {
                Some(entry) => {
                    if source.enabled {
                        if entry.enabled {
                            entry.active = entry.active.min(spec.poll_active_minutes);
                            entry.idle = entry.idle.min(spec.poll_idle_minutes);
                        } else {
                            entry.active = spec.poll_active_minutes;
                            entry.idle = spec.poll_idle_minutes;
                            entry.enabled = true;
                        }
                    }
                }
                None => merged.push(Merged {
                    spec,
                    enabled: source.enabled,
                    active: spec.poll_active_minutes,
                    idle: spec.poll_idle_minutes,
                }),
            }
        }
    }

    let tx = conn.transaction()?;
    {
        let mut show_upsert = tx.prepare(
            "INSERT INTO news_shows(id, name, cadence) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, cadence = excluded.cadence",
        )?;
        for show in &desk.shows {
            let cadence = match show.cadence {
                Cadence::Daily => "daily",
                Cadence::Weekly(_) => "weekly",
            };
            show_upsert.execute(params![show.id, show.def.name, cadence])?;
        }
        let mut upsert = tx.prepare(
            "INSERT INTO news_sources
                (id, name, url, kind, link_prefix, language, capture_pages, enabled,
                 poll_active_minutes, poll_idle_minutes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, url = excluded.url, kind = excluded.kind,
                link_prefix = excluded.link_prefix, language = excluded.language,
                capture_pages = excluded.capture_pages, enabled = excluded.enabled,
                poll_active_minutes = excluded.poll_active_minutes,
                poll_idle_minutes = excluded.poll_idle_minutes",
        )?;
        for entry in &merged {
            let spec = entry.spec;
            upsert.execute(params![
                spec.id,
                spec.name,
                spec.url,
                spec.kind.sql(),
                spec.link_prefix,
                spec.language,
                spec.capture_pages,
                entry.enabled,
                entry.active,
                entry.idle,
            ])?;
        }
        // Every join row not rewritten below is off: a source a show no
        // longer lists keeps its history but is not read for it.
        tx.execute("UPDATE news_show_sources SET enabled = 0", [])?;
        let mut join = tx.prepare(
            "INSERT INTO news_show_sources
                (show_id, source_id, role, standalone, unconfirmed, enabled, keywords_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(show_id, source_id) DO UPDATE SET
                role = excluded.role, standalone = excluded.standalone,
                unconfirmed = excluded.unconfirmed, enabled = excluded.enabled,
                keywords_json = excluded.keywords_json",
        )?;
        for (show, sources) in &per_show {
            for source in sources {
                let spec = source.spec;
                join.execute(params![
                    show.id,
                    spec.id,
                    spec.role,
                    spec.standalone,
                    spec.unconfirmed,
                    source.enabled,
                    serde_json::to_string(&spec.keywords).unwrap_or_else(|_| "[]".to_string()),
                ])?;
            }
        }
        // A source in no show's list is off, as are rows that predate a
        // show dropping it.
        tx.execute(
            "UPDATE news_sources SET enabled = 0
             WHERE enabled = 1
               AND NOT EXISTS (SELECT 1 FROM news_show_sources j
                               WHERE j.source_id = news_sources.id AND j.enabled = 1)",
            [],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Sources due at `now`: those with an official role in any show first, then
/// the longest waiting.
pub fn due(conn: &Connection, now: i64, limit: usize) -> Result<Vec<DueSource>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT s.id, s.name, s.url, s.kind, s.link_prefix, s.language, s.capture_pages,
                s.etag, s.last_modified
         FROM news_sources s
         WHERE s.enabled = 1 AND s.next_poll_at <= ?1
         ORDER BY EXISTS (SELECT 1 FROM news_show_sources j
                          WHERE j.source_id = s.id AND j.enabled = 1 AND j.role = 'official') DESC,
                  s.next_poll_at, s.id
         LIMIT ?2",
    )?;
    let rows = statement.query_map(
        params![now, i64::try_from(limit).unwrap_or(i64::MAX)],
        |row| {
            Ok(DueSource {
                id: row.get(0)?,
                name: row.get(1)?,
                url: row.get(2)?,
                kind: SourceKind::from_sql(&row.get::<_, String>(3)?),
                link_prefix: row.get(4)?,
                language: row.get(5)?,
                capture_pages: row.get(6)?,
                etag: row.get(7)?,
                last_modified: row.get(8)?,
                show_ids: Vec::new(),
                backlog_seconds: 0,
            })
        },
    )?;
    let mut due: Vec<DueSource> = rows.collect::<Result<_, _>>()?;
    let mut shows = conn.prepare(
        "SELECT j.show_id, sh.cadence FROM news_show_sources j
         JOIN news_shows sh ON sh.id = j.show_id
         WHERE j.source_id = ?1 AND j.enabled = 1
         ORDER BY j.show_id",
    )?;
    for source in &mut due {
        let joined = shows
            .query_map([&source.id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        source.backlog_seconds = joined
            .iter()
            .map(|(_, cadence)| {
                if cadence == "weekly" {
                    Cadence::Weekly(Weekday::Fri)
                } else {
                    Cadence::Daily
                }
                .backlog_seconds()
            })
            .max()
            .unwrap_or_else(|| Cadence::Daily.backlog_seconds());
        source.show_ids = joined.into_iter().map(|(id, _)| id).collect();
    }
    Ok(due)
}

/// Whether the source is inside the active polling window of any show that
/// reads it.
pub fn is_active(src: &DueSource, desk: &DeskConfig, now: i64) -> bool {
    src.show_ids.iter().any(|id| {
        desk.show(id)
            .and_then(|show| show.active_window_jst)
            .is_some_and(|window| in_active_window(now, window))
    })
}

/// A test seed for the AI show alone with `specs` as its sources.
#[cfg(test)]
pub(crate) fn seed_ai(
    conn: &mut Connection,
    specs: &[SourceSpec],
    overrides: &SourceOverrides,
) -> Result<(), NewsError> {
    seed(conn, &ai_desk(specs, overrides))
}

#[cfg(test)]
pub(crate) fn ai_desk(specs: &[SourceSpec], overrides: &SourceOverrides) -> DeskConfig {
    let mut def = (*super::shows::builtin_show(super::shows::AI_SHOW)
        .unwrap()
        .clone())
    .clone();
    def.sources = specs.to_vec();
    let mut ai = NewsConfig::from_def(&std::sync::Arc::new(def), chrono_tz::America::Chicago);
    ai.enabled = true;
    ai.sources = overrides.clone();
    DeskConfig {
        creator_time_zone: ai.creator_time_zone,
        shows: vec![ai],
    }
}

pub fn record_ok(
    conn: &Connection,
    id: &str,
    now: i64,
    etag: Option<&str>,
    last_modified: Option<&str>,
    active: bool,
) -> Result<(), NewsError> {
    // A 304 passes no validators; keep the stored ones.
    let changed = conn.execute(
        "UPDATE news_sources SET
            etag = COALESCE(?2, etag),
            last_modified = COALESCE(?3, last_modified),
            next_poll_at = ?4 + 60 * CASE WHEN ?5 THEN poll_active_minutes ELSE poll_idle_minutes END,
            consecutive_failures = 0,
            last_error_kind = NULL,
            last_ok_at = ?4,
            last_checked_at = ?4
         WHERE id = ?1",
        params![id, etag, last_modified, now, active],
    )?;
    unknown_source(changed, id)
}

pub fn record_failure(
    conn: &Connection,
    id: &str,
    now: i64,
    kind: &str,
    active: bool,
) -> Result<(), NewsError> {
    // The first failure retries at the current window's normal interval, so
    // one network blip does not silence a feed for the night. From the second
    // failure in a row the wait doubles: interval x 2^(failures - 1), at most
    // 12 h. The right-hand side reads the count before this failure.
    let changed = conn.execute(
        "UPDATE news_sources SET
            consecutive_failures = consecutive_failures + 1,
            last_error_kind = ?3,
            last_checked_at = ?2,
            next_poll_at = ?2 + min(?4,
                60 * CASE WHEN ?5 THEN poll_active_minutes ELSE poll_idle_minutes END
                   * (1 << min(consecutive_failures, 20)))
         WHERE id = ?1",
        params![id, now, kind, MAX_BACKOFF_SECONDS, active],
    )?;
    unknown_source(changed, id)
}

/// Sources the show reads that failed `min_failures` times in a row.
pub fn failing(
    conn: &Connection,
    show_id: &str,
    min_failures: i64,
) -> Result<Vec<(String, i64)>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT s.name, COALESCE(s.last_ok_at, s.last_checked_at, 0)
         FROM news_sources s
         JOIN news_show_sources j ON j.source_id = s.id AND j.show_id = ?1
         WHERE s.enabled = 1 AND j.enabled = 1 AND s.consecutive_failures >= ?2
         ORDER BY s.name, s.id",
    )?;
    let rows = statement.query_map(params![show_id, min_failures], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Watched pages the show reads that re-baselined in `[from, to)`: name
/// and time, oldest first. A relisting is not a failure.
pub fn relisted(
    conn: &Connection,
    show_id: &str,
    from: i64,
    to: i64,
) -> Result<Vec<(String, i64)>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT s.name, s.page_relisted_at
         FROM news_sources s
         JOIN news_show_sources j ON j.source_id = s.id AND j.show_id = ?1
         WHERE s.enabled = 1 AND j.enabled = 1
           AND s.page_relisted_at >= ?2 AND s.page_relisted_at < ?3
         ORDER BY s.page_relisted_at, s.name, s.id",
    )?;
    let rows = statement.query_map(params![show_id, from, to], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn in_active_window(now: i64, window: (NaiveTime, NaiveTime)) -> bool {
    let jst_seconds = (now + JST_OFFSET_SECONDS).rem_euclid(86_400);
    let (start, end) = (
        i64::from(window.0.num_seconds_from_midnight()),
        i64::from(window.1.num_seconds_from_midnight()),
    );
    if start <= end {
        (start..end).contains(&jst_seconds)
    } else {
        // A window that crosses midnight, such as 22:00 to 02:00.
        jst_seconds >= start || jst_seconds < end
    }
}

fn unknown_source(changed: usize, id: &str) -> Result<(), NewsError> {
    if changed == 0 {
        return Err(NewsError::Invalid(format!("unknown news source {id:?}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn ai() -> &'static crate::news::shows::ShowDef {
        crate::news::shows::builtin_show(crate::news::shows::AI_SHOW).unwrap()
    }

    fn conn() -> Connection {
        let mut conn = db::open_in_memory().unwrap();
        db::migrate(&mut conn).unwrap();
        conn
    }

    fn spec(id: &str) -> SourceSpec {
        SourceSpec {
            id: id.into(),
            name: format!("Source {id}"),
            url: format!("https://{id}.example/feed"),
            role: "official".into(),
            language: "en".into(),
            capture_pages: true,
            poll_active_minutes: 10,
            poll_idle_minutes: 60,
            kind: SourceKind::Feed,
            link_prefix: None,
            keywords: Vec::new(),
            enabled: true,
            standalone: true,
            unconfirmed: false,
            note: None,
        }
    }

    #[test]
    fn default_sources_parse_and_ids_are_unique() {
        let d = ai();
        let mut ids: Vec<_> = d.sources.iter().map(|s| s.id.as_str()).collect();
        let total = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), total);
        assert!(total >= 45);
        for s in &d.sources {
            let (active, idle) = if s.role == "official" || s.unconfirmed {
                (10, 60)
            } else {
                (30, 120)
            };
            assert_eq!(
                (s.poll_active_minutes, s.poll_idle_minutes),
                (active, idle),
                "{}",
                s.id
            );
            assert!(
                !s.id.is_empty()
                    && s.id
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            );
        }
        assert!(d.primary_domains.contains(&"openai.com".to_string()));
        assert!(d.cluster.stop_terms.contains(&"ceo".to_string()));
        // Every default row satisfies the table CHECKs.
        let mut c = conn();
        seed_ai(&mut c, &d.sources, &SourceOverrides::default()).unwrap();
        let n: i64 = c
            .query_row("SELECT count(*) FROM news_sources", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n as usize, total);
    }

    #[test]
    fn default_sources_mark_roles() {
        let find = |id: &str| ai().sources.iter().find(|s| s.id == id).unwrap();
        assert!(!find("claude-code-releases").standalone);
        assert!(find("testingcatalog").unconfirmed);
        assert!(find("testingcatalog").standalone);
        assert!(find("openai-news").standalone && !find("openai-news").unconfirmed);
    }

    #[test]
    fn source_roles_parse_with_defaults_and_sync() {
        let json = r#"{"id":"a","name":"A","url":"https://a.example/f","lens":"other",
            "language":"en","capturePages":false,"pollActiveMinutes":10,"pollIdleMinutes":60}"#;
        let plain: SourceSpec = serde_json::from_str(json).unwrap();
        assert!(plain.standalone && !plain.unconfirmed);
        let roles = json.replace(
            "\"capturePages\"",
            "\"standalone\":false,\"unconfirmed\":true,\"capturePages\"",
        );
        let roles: SourceSpec = serde_json::from_str(&roles).unwrap();
        assert!(!roles.standalone && roles.unconfirmed);

        let mut c = conn();
        seed_ai(
            &mut c,
            std::slice::from_ref(&plain),
            &SourceOverrides::default(),
        )
        .unwrap();
        let read = |c: &Connection| -> (i64, i64) {
            c.query_row(
                "SELECT standalone, unconfirmed FROM news_show_sources WHERE source_id='a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(read(&c), (1, 0));
        seed_ai(&mut c, &[roles], &SourceOverrides::default()).unwrap();
        assert_eq!(read(&c), (0, 1), "a changed feed entry updates the roles");
    }

    #[test]
    fn every_default_url_is_https_unless_disabled() {
        for s in &ai().sources {
            assert!(!s.enabled || s.url.starts_with("https://"), "{}", s.id);
        }
        let disabled: Vec<_> = ai().sources.iter().filter(|s| !s.enabled).collect();
        assert_eq!(disabled.len(), 1);
        assert!(disabled[0].note.is_some());
    }

    #[test]
    fn seed_keeps_runtime_state() {
        let mut c = conn();
        let mut s = spec("a");
        seed_ai(&mut c, &[s.clone(), spec("b")], &SourceOverrides::default()).unwrap();
        record_ok(&c, "a", 1_000, Some("\"e1\""), Some("Mon"), true).unwrap();
        s.name = "Renamed".into();
        s.poll_idle_minutes = 90;
        seed_ai(&mut c, &[s], &SourceOverrides::default()).unwrap();
        let (etag, name, idle, next, b_enabled): (String, String, i64, i64, i64) = c
            .query_row(
                "SELECT a.etag, a.name, a.poll_idle_minutes, a.next_poll_at, \
                 (SELECT enabled FROM news_sources WHERE id='b') FROM news_sources a WHERE a.id='a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            (etag.as_str(), name.as_str(), idle),
            ("\"e1\"", "Renamed", 90)
        );
        assert_eq!(next, 1_000 + 600);
        assert_eq!(
            b_enabled, 0,
            "a source missing from the merged list is disabled"
        );
    }

    #[test]
    fn seed_applies_disable_and_add() {
        let mut c = conn();
        let overrides = SourceOverrides {
            disable: vec!["a".into()],
            add: vec![spec("c")],
        };
        seed_ai(&mut c, &[spec("a"), spec("b")], &overrides).unwrap();
        let ids: Vec<String> = due(&c, 0, 10).unwrap().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, vec!["b", "c"]);
    }

    #[test]
    fn due_orders_by_next_poll_and_limits() {
        let mut c = conn();
        seed_ai(
            &mut c,
            &[spec("a"), spec("b"), spec("c")],
            &SourceOverrides::default(),
        )
        .unwrap();
        record_ok(&c, "a", 5_000, None, None, true).unwrap(); // next = 5600
        record_ok(&c, "b", 1_000, None, None, true).unwrap(); // next = 1600
        let ids = |now, limit| -> Vec<String> {
            due(&c, now, limit)
                .unwrap()
                .into_iter()
                .map(|d| d.id)
                .collect()
        };
        assert_eq!(ids(2_000, 10), vec!["c", "b"]);
        assert_eq!(ids(2_000, 1), vec!["c"]);
        assert_eq!(ids(6_000, 10), vec!["c", "b", "a"]);
    }

    #[test]
    fn due_puts_official_sources_first() {
        let mut c = conn();
        let press = |id: &str| SourceSpec {
            role: "us_press".into(),
            ..spec(id)
        };
        seed_ai(
            &mut c,
            &[press("a"), spec("b"), press("c"), spec("d")],
            &SourceOverrides::default(),
        )
        .unwrap();
        // The press feeds have waited longer, yet the official ones go first.
        record_ok(&c, "b", 1_000, None, None, true).unwrap(); // next = 1600
        record_ok(&c, "d", 1_100, None, None, true).unwrap(); // next = 1700
        let ids: Vec<String> = due(&c, 2_000, 3)
            .unwrap()
            .into_iter()
            .map(|d| d.id)
            .collect();
        assert_eq!(ids, ["b", "d", "a"]);
    }

    #[test]
    fn failure_backoff_caps_at_12h() {
        let mut c = conn();
        seed_ai(&mut c, &[spec("a")], &SourceOverrides::default()).unwrap();
        let next = |c: &Connection| -> i64 {
            c.query_row(
                "SELECT next_poll_at FROM news_sources WHERE id='a'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        record_failure(&c, "a", 0, "timeout", false).unwrap();
        assert_eq!(
            next(&c),
            60 * 60,
            "the first failure waits one idle interval"
        );
        for _ in 0..30 {
            record_failure(&c, "a", 0, "timeout", false).unwrap();
        }
        assert_eq!(next(&c), 12 * 3600);
        assert_eq!(
            failing(&c, crate::news::shows::AI_SHOW, 3).unwrap(),
            vec![("Source a".to_string(), 0)]
        );
        assert!(
            failing(&c, crate::news::shows::AI_SHOW, 99)
                .unwrap()
                .is_empty()
        );
        record_ok(&c, "a", 100, None, None, false).unwrap();
        assert!(
            failing(&c, crate::news::shows::AI_SHOW, 1)
                .unwrap()
                .is_empty()
        );
        assert_eq!(next(&c), 100 + 3600);
    }

    #[test]
    fn first_failure_retries_at_the_window_interval_then_doubles() {
        let mut c = conn();
        seed_ai(&mut c, &[spec("a")], &SourceOverrides::default()).unwrap();
        let next = |c: &Connection| -> i64 {
            c.query_row(
                "SELECT next_poll_at FROM news_sources WHERE id='a'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        // Active window: 10 minutes, then 20, then 40.
        let waits: Vec<i64> = (0..3)
            .map(|_| {
                record_failure(&c, "a", 1_000, "network", true).unwrap();
                next(&c) - 1_000
            })
            .collect();
        assert_eq!(waits, [600, 1_200, 2_400]);
        // A success starts again; outside the window the idle interval is the base.
        record_ok(&c, "a", 2_000, None, None, false).unwrap();
        record_failure(&c, "a", 3_000, "network", false).unwrap();
        assert_eq!(next(&c) - 3_000, 3_600);
        record_failure(&c, "a", 3_000, "network", false).unwrap();
        assert_eq!(next(&c) - 3_000, 7_200);
    }

    /// A desk of enabled shows, each a copy of the AI show with its own id,
    /// cadence and sources.
    fn desk_of(shows: &[(&str, crate::news::shows::CadenceSpec, Vec<SourceSpec>)]) -> DeskConfig {
        let creator_time_zone = chrono_tz::America::Chicago;
        DeskConfig {
            creator_time_zone,
            shows: shows
                .iter()
                .map(|(id, cadence, specs)| {
                    let mut def = ai().clone();
                    def.id = (*id).into();
                    def.name = format!("Show {id}");
                    def.cadence = *cadence;
                    def.sources = specs.clone();
                    let mut show =
                        NewsConfig::from_def(&std::sync::Arc::new(def), creator_time_zone);
                    show.enabled = true;
                    show
                })
                .collect(),
        }
    }

    fn at(minutes: (i64, i64), spec: SourceSpec, role: &str) -> SourceSpec {
        SourceSpec {
            role: role.into(),
            poll_active_minutes: minutes.0,
            poll_idle_minutes: minutes.1,
            ..spec
        }
    }

    fn count(c: &Connection, sql: &str) -> i64 {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn shared_source_is_one_row_with_two_roles() {
        use crate::news::shows::CadenceSpec::{Daily, Weekly};
        let mut c = conn();
        let desk = desk_of(&[
            ("A", Daily, vec![at((60, 120), spec("shared"), "official")]),
            (
                "B",
                Weekly,
                vec![at((180, 360), spec("shared"), "trade_press")],
            ),
        ]);
        seed(&mut c, &desk).unwrap();
        assert_eq!(count(&c, "SELECT count(*) FROM news_sources"), 1);
        assert_eq!(
            count(&c, "SELECT poll_idle_minutes FROM news_sources"),
            120,
            "the shortest idle interval of the shows"
        );
        assert_eq!(
            count(&c, "SELECT poll_active_minutes FROM news_sources"),
            60
        );
        let roles: Vec<(String, String)> = c
            .prepare("SELECT show_id, role FROM news_show_sources ORDER BY show_id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            roles,
            [
                ("A".into(), "official".into()),
                ("B".into(), "trade_press".into())
            ]
        );
        assert_eq!(
            count(&c, "SELECT count(*) FROM news_shows"),
            3,
            "AI row from 0027 plus A and B"
        );
    }

    #[test]
    fn source_of_a_disabled_show_is_not_polled() {
        use crate::news::shows::CadenceSpec::Daily;
        let mut c = conn();
        let mut desk = desk_of(&[("A", Daily, vec![spec("s")])]);
        desk.shows[0].enabled = false;
        seed(&mut c, &desk).unwrap();
        assert!(due(&c, i64::MAX, 10).unwrap().is_empty());
        assert_eq!(count(&c, "SELECT enabled FROM news_sources"), 0);
        assert_eq!(count(&c, "SELECT enabled FROM news_show_sources"), 0);
    }

    #[test]
    fn disabled_for_one_show_still_polled_for_the_other() {
        use crate::news::shows::CadenceSpec::Daily;
        let mut c = conn();
        let mut desk = desk_of(&[("A", Daily, vec![spec("s")]), ("B", Daily, vec![spec("s")])]);
        desk.shows[0].sources.disable = vec!["s".into()];
        seed(&mut c, &desk).unwrap();
        assert_eq!(
            count(&c, "SELECT enabled FROM news_sources WHERE id='s'"),
            1
        );
        assert_eq!(
            count(
                &c,
                "SELECT enabled FROM news_show_sources WHERE show_id='A'"
            ),
            0
        );
        let due = due(&c, 0, 10).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].show_ids, ["B"]);
    }

    #[test]
    fn official_role_in_any_show_polls_first() {
        use crate::news::shows::CadenceSpec::Daily;
        let mut c = conn();
        let desk = desk_of(&[
            (
                "A",
                Daily,
                vec![
                    at((10, 60), spec("a"), "us_press"),
                    at((10, 60), spec("z"), "us_press"),
                ],
            ),
            ("B", Daily, vec![at((10, 60), spec("z"), "official")]),
        ]);
        seed(&mut c, &desk).unwrap();
        let ids: Vec<String> = due(&c, 0, 10).unwrap().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, ["z", "a"], "z is official for show B");
    }

    #[test]
    fn backlog_is_the_longest_cadence_of_its_shows() {
        use crate::news::shows::CadenceSpec::{Daily, Weekly};
        let mut c = conn();
        seed(&mut c, &desk_of(&[("A", Daily, vec![spec("s")])])).unwrap();
        assert_eq!(due(&c, 0, 1).unwrap()[0].backlog_seconds, 172_800);
        let both = desk_of(&[
            ("A", Daily, vec![spec("s")]),
            ("B", Weekly, vec![spec("s")]),
        ]);
        seed(&mut c, &both).unwrap();
        assert_eq!(due(&c, 0, 1).unwrap()[0].backlog_seconds, 604_800);
    }

    #[test]
    fn active_window_is_any_reading_shows_window() {
        use crate::news::shows::CadenceSpec::Daily;
        let mut c = conn();
        let mut desk = desk_of(&[("A", Daily, vec![spec("s")])]);
        desk.shows[0].active_window_jst = Some((
            NaiveTime::from_hms_opt(0, 0, 0).unwrap(),
            NaiveTime::from_hms_opt(4, 0, 0).unwrap(),
        ));
        seed(&mut c, &desk).unwrap();
        let src = due(&c, 0, 1).unwrap().remove(0);
        let jst = |h| {
            chrono::NaiveDate::from_ymd_opt(2026, 12, 9)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp()
                - 9 * 3600
        };
        assert!(is_active(&src, &desk, jst(1)));
        assert!(!is_active(&src, &desk, jst(5)));
    }

    #[test]
    fn active_window_uses_jst() {
        let window = (
            NaiveTime::from_hms_opt(0, 0, 0).unwrap(),
            NaiveTime::from_hms_opt(4, 0, 0).unwrap(),
        );
        let at = |h, m| {
            chrono::NaiveDate::from_ymd_opt(2026, 12, 9)
                .unwrap()
                .and_hms_opt(h, m, 0)
                .unwrap()
                .and_utc()
                .timestamp()
        };
        assert!(!in_active_window(at(19, 30), window)); // 04:30 JST
        assert!(in_active_window(at(16, 0), window)); // 01:00 JST
        assert!(!in_active_window(at(19, 0), window)); // 04:00 JST, end exclusive
        assert!(in_active_window(at(15, 0), window)); // 00:00 JST, start inclusive
    }
}
