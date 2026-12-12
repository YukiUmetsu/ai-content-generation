//! Source list, seeding and the polling schedule.

use std::collections::HashSet;

use chrono::{NaiveTime, Timelike};
use rusqlite::{Connection, params};
use serde::Deserialize;

use super::NewsError;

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
    pub lens: String,
    pub language: String,
    pub capture_pages: bool,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

pub fn seed(
    conn: &mut Connection,
    defaults: &[SourceSpec],
    overrides: &SourceOverrides,
) -> Result<(), NewsError> {
    // Later entries win, so `sources.add` can replace a default by id.
    let mut merged: Vec<&SourceSpec> = Vec::new();
    for spec in defaults.iter().chain(&overrides.add) {
        match merged.iter().position(|existing| existing.id == spec.id) {
            Some(index) => merged[index] = spec,
            None => merged.push(spec),
        }
    }
    let disabled: HashSet<&str> = overrides.disable.iter().map(String::as_str).collect();
    let keep: HashSet<&str> = merged.iter().map(|spec| spec.id.as_str()).collect();

    let tx = conn.transaction()?;
    {
        let mut upsert = tx.prepare(
            "INSERT INTO news_sources
                (id, name, url, lens, language, capture_pages, enabled,
                 poll_active_minutes, poll_idle_minutes, standalone, unconfirmed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, url = excluded.url, lens = excluded.lens,
                language = excluded.language, capture_pages = excluded.capture_pages,
                enabled = excluded.enabled,
                poll_active_minutes = excluded.poll_active_minutes,
                poll_idle_minutes = excluded.poll_idle_minutes,
                standalone = excluded.standalone,
                unconfirmed = excluded.unconfirmed",
        )?;
        for spec in &merged {
            upsert.execute(params![
                spec.id,
                spec.name,
                spec.url,
                spec.role,
                spec.language,
                spec.capture_pages,
                spec.enabled && !disabled.contains(spec.id.as_str()),
                spec.poll_active_minutes,
                spec.poll_idle_minutes,
                spec.standalone,
                spec.unconfirmed,
            ])?;
        }
        let stored: Vec<String> = tx
            .prepare("SELECT id FROM news_sources WHERE enabled = 1")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in stored.iter().filter(|id| !keep.contains(id.as_str())) {
            tx.execute("UPDATE news_sources SET enabled = 0 WHERE id = ?1", [id])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Sources due at `now`: official ones first, then the longest waiting.
pub fn due(conn: &Connection, now: i64, limit: usize) -> Result<Vec<DueSource>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT id, name, url, lens, language, capture_pages, etag, last_modified
         FROM news_sources
         WHERE enabled = 1 AND next_poll_at <= ?1
         ORDER BY lens = 'official' DESC, next_poll_at, id
         LIMIT ?2",
    )?;
    let rows = statement.query_map(
        params![now, i64::try_from(limit).unwrap_or(i64::MAX)],
        |row| {
            Ok(DueSource {
                id: row.get(0)?,
                name: row.get(1)?,
                url: row.get(2)?,
                lens: row.get(3)?,
                language: row.get(4)?,
                capture_pages: row.get(5)?,
                etag: row.get(6)?,
                last_modified: row.get(7)?,
            })
        },
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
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

pub fn failing(conn: &Connection, min_failures: i64) -> Result<Vec<(String, i64)>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT name, COALESCE(last_ok_at, last_checked_at, 0)
         FROM news_sources
         WHERE enabled = 1 AND consecutive_failures >= ?1
         ORDER BY name, id",
    )?;
    let rows = statement.query_map([min_failures], |row| Ok((row.get(0)?, row.get(1)?)))?;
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
        seed(&mut c, &d.sources, &SourceOverrides::default()).unwrap();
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
        seed(
            &mut c,
            std::slice::from_ref(&plain),
            &SourceOverrides::default(),
        )
        .unwrap();
        let read = |c: &Connection| -> (i64, i64) {
            c.query_row(
                "SELECT standalone, unconfirmed FROM news_sources WHERE id='a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(read(&c), (1, 0));
        seed(&mut c, &[roles], &SourceOverrides::default()).unwrap();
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
        seed(&mut c, &[s.clone(), spec("b")], &SourceOverrides::default()).unwrap();
        record_ok(&c, "a", 1_000, Some("\"e1\""), Some("Mon"), true).unwrap();
        s.name = "Renamed".into();
        s.poll_idle_minutes = 90;
        seed(&mut c, &[s], &SourceOverrides::default()).unwrap();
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
        seed(&mut c, &[spec("a"), spec("b")], &overrides).unwrap();
        let ids: Vec<String> = due(&c, 0, 10).unwrap().into_iter().map(|d| d.id).collect();
        assert_eq!(ids, vec!["b", "c"]);
    }

    #[test]
    fn due_orders_by_next_poll_and_limits() {
        let mut c = conn();
        seed(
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
        seed(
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
        seed(&mut c, &[spec("a")], &SourceOverrides::default()).unwrap();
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
        assert_eq!(failing(&c, 3).unwrap(), vec![("Source a".to_string(), 0)]);
        assert!(failing(&c, 99).unwrap().is_empty());
        record_ok(&c, "a", 100, None, None, false).unwrap();
        assert!(failing(&c, 1).unwrap().is_empty());
        assert_eq!(next(&c), 100 + 3600);
    }

    #[test]
    fn first_failure_retries_at_the_window_interval_then_doubles() {
        let mut c = conn();
        seed(&mut c, &[spec("a")], &SourceOverrides::default()).unwrap();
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
