//! `/api/news`: status, Telegram pairing, the latest run and a preview.
//! Loopback Host only; the one mutation also needs
//! `x-contentgen-news: local-only`. No response carries the bot token, a
//! request URL or Telegram's own error text.
//!
//! Status, the latest run and the preview are per show: `?show=<id>`, by
//! default `jp-ai-news`, whose answers keep PR #163's fields. An id that is
//! not a built-in show is 404 `{"error": "unknown-show"}`.

use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveTime};
use chrono_tz::Asia::Tokyo;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

use super::config::{Cadence, DeskConfig, NewsConfig};
use super::schedule::{
    CutoffAction, creator_local, cutoff_action, cutoff_at, jst_date, run_date_for,
};
use super::shows::{AI_SHOW, ShowDef, builtin_show};
use super::week::RelistedPage;
use super::worker::{TelegramPoll, TickReport};
use super::{NewsError, rank, sources, telegram, week};
use crate::error::ApiError;
use crate::state::AppState;

/// Failures from runs of the last week are shown.
const FAILING_DAYS: i64 = 7;
const FAILING_LIMIT: usize = 10;
const FAILURES_BEFORE_PROBLEM: i64 = 3;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/status", get(status))
        .route("/telegram/pairing", post(pairing))
        .route("/runs/latest", get(latest_run))
        .route("/preview", get(preview))
        .layer(middleware::from_fn(no_store))
        .layer(middleware::from_fn(require_local_host))
}

async fn require_local_host(request: Request, next: Next) -> Result<Response, ApiError> {
    crate::settings::require_local_host(request.headers(), "news")?;
    Ok(next.run(request).await)
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn unavailable() -> ApiError {
    ApiError::Unavailable {
        message: "News desk data is unavailable".into(),
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// `?show=<id>` on status, the latest run and the preview.
#[derive(Deserialize)]
struct ShowQuery {
    show: Option<String>,
}

impl ShowQuery {
    /// The built-in show asked for, the AI show when none is; `None` for an
    /// unknown id.
    fn def(&self) -> Option<&'static Arc<ShowDef>> {
        builtin_show(self.show.as_deref().unwrap_or(AI_SHOW))
    }
}

fn unknown_show() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(json!({"error": "unknown-show"})),
    )
        .into_response()
}

/// The show's settings in the desk config.
fn show_config(desk: &DeskConfig, def: &Arc<ShowDef>) -> NewsConfig {
    desk.show(&def.id)
        .cloned()
        .unwrap_or_else(|| NewsConfig::from_def(def, desk.creator_time_zone))
}

/// The show off with its file's defaults: what an unusable config file means.
fn show_off(def: &Arc<ShowDef>) -> NewsConfig {
    NewsConfig::from_def(def, chrono_tz::America::Chicago)
}

/// Runs `work` with a database connection off the async workers.
async fn with_db<T: Send + 'static>(
    state: AppState,
    work: impl FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(move || {
        let conn = state.connect().map_err(|_| unavailable())?;
        work(&conn)
    })
    .await
    .map_err(|_| unavailable())?
}

// ---- status ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FailingSource {
    name: String,
    since: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LastRun {
    jst_date: String,
    state: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NextCutoff {
    jst: String,
    creator_local: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FailingMessage {
    kind: String,
    jst_date: String,
    last_error: &'static str,
}

/// A weekly show's latest cutoff: the one on or before today (JST).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WeekRun {
    run_date: String,
    /// `waiting` (before the cutoff), `due` (the next tick runs it, or
    /// records it missed), `draining` (a late run waits for due feeds),
    /// `ranked`, `missed`, `skipped` (the show read nothing that week,
    /// so there is nothing to report), or `off` (the show is off and no run
    /// is stored for the cutoff).
    outcome: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    /// This show's switch.
    enabled: bool,
    /// Whether any show is on: only with every show off does the desk make
    /// no external call.
    desk_enabled: bool,
    /// Why the config file could not be used; the desk is off meanwhile.
    config_error: Option<String>,
    paired: bool,
    sources_total: i64,
    sources_failing: Vec<FailingSource>,
    items_today: i64,
    last_run: Option<LastRun>,
    next_cutoff: NextCutoff,
    /// Messages that used up their attempts, newest first.
    telegram_failing: Vec<FailingMessage>,
    last_tick: Option<TickReport>,
    /// The last Telegram long poll: `ok`, or why it could not read updates.
    telegram_poll: Option<TelegramPoll>,
    /// Only for a weekly show, so the AI show keeps #163's fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    week_run: Option<WeekRun>,
    /// Watched pages that re-baselined since the show's last cutoff, oldest
    /// first. Not failures; left out when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    relisted_pages: Vec<RelistedPage>,
}

/// Fixed text for a stored failure kind. Telegram's own description stays in
/// the database.
fn failure_text(kind: Option<&str>) -> &'static str {
    match kind {
        Some("network") => "network error",
        Some("timeout") => "timed out",
        Some("status") => "unexpected HTTP status",
        Some("too-large") => "reply too large",
        Some("too-many-redirects") => "too many redirects",
        Some("blocked-address" | "blocked-scheme" | "blocked-host") => "address blocked",
        Some("telegram-refused") => "Telegram refused the message",
        Some("unauthorized") => "Telegram does not accept the bot token",
        Some("unreadable-body") => "stored message unreadable",
        _ => "unknown error",
    }
}

/// The next cutoff after `now`, in JST and the creator's zone: today's or
/// tomorrow's for a daily show, this week's or next week's for a weekly one.
fn next_cutoff(cfg: &NewsConfig, now: i64) -> NextCutoff {
    let latest = run_date_for(now, cfg);
    let mut at = cutoff_at(latest, cfg.cutoff_jst);
    if at <= now {
        let step = match cfg.cadence {
            Cadence::Daily => 1,
            Cadence::Weekly(_) => 7,
        };
        at = cutoff_at(latest + Duration::days(step), cfg.cutoff_jst);
    }
    let jst = DateTime::from_timestamp(at, 0)
        .unwrap_or_default()
        .with_timezone(&Tokyo)
        .format("%m/%d %H:%M JST")
        .to_string();
    NextCutoff {
        jst,
        creator_local: creator_local(at, cfg.creator_time_zone),
    }
}

/// A weekly show's latest cutoff and what became of it. `tick` is the
/// last tick as the show saw it.
fn week_run(
    conn: &Connection,
    cfg: &NewsConfig,
    now: i64,
    tick: Option<&TickReport>,
) -> Result<Option<WeekRun>, NewsError> {
    if cfg.cadence == Cadence::Daily {
        return Ok(None);
    }
    let run_date = run_date_for(now, cfg);
    let date_text = run_date.format("%Y-%m-%d").to_string();
    let state: Option<String> = conn
        .query_row(
            "SELECT state FROM news_runs WHERE show_id = ?1 AND run_date = ?2",
            rusqlite::params![cfg.id, date_text],
            |r| r.get(0),
        )
        .optional()?;
    let draining =
        tick.is_some_and(|t| t.cutoff == Some("draining") && run_date_for(t.at, cfg) == run_date);
    let outcome = match state {
        Some(state) => state,
        // A show that is off runs nothing: its cutoff is not due.
        None if !cfg.enabled => "off".to_string(),
        None if draining => "draining".to_string(),
        None => {
            let cutoff = cutoff_at(run_date, cfg.cutoff_jst);
            let polled = week::polled_before_cutoff(conn, cfg, cutoff)?;
            match cutoff_action(now, cfg, None, polled) {
                CutoffAction::Wait if now < cutoff => "waiting",
                CutoffAction::Wait => "skipped",
                CutoffAction::Run { .. } | CutoffAction::Missed { .. } => "due",
            }
            .to_string()
        }
    };
    Ok(Some(WeekRun {
        run_date: date_text,
        outcome,
    }))
}

/// The parts of the status read from the database.
struct Stored {
    paired: bool,
    sources_total: i64,
    sources_failing: Vec<FailingSource>,
    items_today: i64,
    last_run: Option<LastRun>,
    telegram_failing: Vec<FailingMessage>,
    week_run: Option<WeekRun>,
    relisted_pages: Vec<RelistedPage>,
}

/// The show's latest cutoff at or before `now`.
fn last_cutoff(cfg: &NewsConfig, now: i64) -> i64 {
    let latest = run_date_for(now, cfg);
    let at = cutoff_at(latest, cfg.cutoff_jst);
    if at <= now {
        return at;
    }
    let step = match cfg.cadence {
        Cadence::Daily => 1,
        Cadence::Weekly(_) => 7,
    };
    cutoff_at(latest - Duration::days(step), cfg.cutoff_jst)
}

/// The show's status: its sources, items, runs and failed messages. Pairing
/// is the desk's: one bot and one chat serve every show.
fn read_status(
    conn: &Connection,
    cfg: &NewsConfig,
    now: i64,
    tick: Option<&TickReport>,
) -> Result<Stored, NewsError> {
    let show = cfg.id.as_str();
    let paired: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM news_telegram WHERE id = 1 AND chat_id IS NOT NULL)",
        [],
        |r| r.get(0),
    )?;
    let sources_total: i64 = conn.query_row(
        "SELECT count(*) FROM news_sources s
         JOIN news_show_sources j ON j.source_id = s.id AND j.show_id = ?1
         WHERE s.enabled = 1 AND j.enabled = 1",
        [show],
        |r| r.get(0),
    )?;
    let sources_failing = sources::failing(conn, show, FAILURES_BEFORE_PROBLEM)?
        .into_iter()
        .map(|(name, since)| FailingSource { name, since })
        .collect();
    let midnight = cutoff_at(jst_date(now), NaiveTime::MIN);
    let items_today: i64 = conn.query_row(
        "SELECT count(*) FROM news_items i
         WHERE i.first_seen_at >= ?1
           AND EXISTS (SELECT 1 FROM news_show_sources j
                       WHERE j.source_id = i.source_id AND j.show_id = ?2
                         AND j.enabled = 1)",
        rusqlite::params![midnight, show],
        |r| r.get(0),
    )?;
    let last_run = conn
        .query_row(
            "SELECT run_date, state FROM news_runs WHERE show_id = ?1
             ORDER BY run_date DESC LIMIT 1",
            [show],
            |r| {
                Ok(LastRun {
                    jst_date: r.get(0)?,
                    state: r.get(1)?,
                })
            },
        )
        .optional()?;
    let since = (jst_date(now) - Duration::days(FAILING_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    let mut statement = conn.prepare(
        "SELECT m.kind, r.run_date, m.last_error_kind
         FROM news_telegram_messages m JOIN news_runs r ON r.id = m.run_id
         WHERE r.show_id = ?3 AND m.state = 'failed' AND r.run_date >= ?1
         ORDER BY r.run_date DESC, m.rowid DESC
         LIMIT ?2",
    )?;
    let telegram_failing = statement
        .query_map(rusqlite::params![since, FAILING_LIMIT as i64, show], |r| {
            Ok(FailingMessage {
                kind: r.get(0)?,
                jst_date: r.get(1)?,
                last_error: failure_text(r.get::<_, Option<String>>(2)?.as_deref()),
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(Stored {
        paired,
        sources_total,
        sources_failing,
        items_today,
        last_run,
        telegram_failing,
        week_run: week_run(conn, cfg, now, tick)?,
        relisted_pages: week::relisted_pages(conn, show, last_cutoff(cfg, now), i64::MAX)?,
    })
}

async fn status(
    State(state): State<AppState>,
    Query(query): Query<ShowQuery>,
) -> Result<Response, ApiError> {
    let Some(def) = query.def() else {
        return Ok(unknown_show());
    };
    let at = now();
    let (cfg, desk_enabled, config_error) = match state.news().config() {
        Ok(desk) => (
            show_config(&desk, def),
            desk.enabled().next().is_some(),
            None,
        ),
        Err(err) => (show_off(def), false, Some(err.to_string())),
    };
    // The last tick as this show saw it: another show's failure is not its own.
    let last_tick = state.news().last_tick().map(|tick| tick.for_show(&def.id));
    let telegram_poll = state.news().telegram_poll();
    let (read_cfg, read_tick) = (cfg.clone(), last_tick.clone());
    let stored = with_db(state, move |conn| {
        read_status(conn, &read_cfg, at, read_tick.as_ref()).map_err(|_| unavailable())
    })
    .await?;
    Ok(Json(Status {
        enabled: cfg.enabled,
        desk_enabled,
        config_error,
        paired: stored.paired,
        sources_total: stored.sources_total,
        sources_failing: stored.sources_failing,
        items_today: stored.items_today,
        last_run: stored.last_run,
        next_cutoff: next_cutoff(&cfg, at),
        telegram_failing: stored.telegram_failing,
        last_tick,
        telegram_poll,
        week_run: stored.week_run,
        relisted_pages: stored.relisted_pages,
    })
    .into_response())
}

// ---- pairing ----

#[derive(Deserialize)]
struct PairingQuery {
    #[serde(default)]
    replace: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pairing {
    code: String,
    expires_at: i64,
    instructions: String,
    /// False when the desk is off: nothing reads the bot until it is on.
    enabled: bool,
}

async fn pairing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PairingQuery>,
) -> Result<Json<Pairing>, ApiError> {
    if headers
        .get("x-contentgen-news")
        .and_then(|v| v.to_str().ok())
        != Some("local-only")
    {
        return Err(ApiError::Forbidden {
            message: "Pairing requires X-Contentgen-News: local-only".into(),
        });
    }
    // One bot serves every show: it is read while any show is on.
    let enabled = state
        .news()
        .config()
        .is_ok_and(|desk| desk.enabled().next().is_some());
    let at = now();
    let code = with_db(state, move |conn| {
        let paired: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM news_telegram WHERE id = 1 AND chat_id IS NOT NULL)",
                [],
                |r| r.get(0),
            )
            .map_err(|_| unavailable())?;
        if paired && !query.replace {
            return Err(ApiError::Conflict {
                message: "A Telegram chat is already paired. Use replace=true to pair another."
                    .into(),
            });
        }
        telegram::start_pairing(conn, at).map_err(|_| unavailable())
    })
    .await?;
    Ok(Json(Pairing {
        instructions: format!("Telegramでボットに /start {code} を送ってください"),
        code,
        expires_at: at.saturating_add(telegram::PAIRING_SECONDS),
        enabled,
    }))
}

// ---- runs ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Pick {
    position: i64,
    source: String,
    picked_at: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestRun {
    run_id: String,
    jst_date: String,
    state: String,
    ranked: Value,
    pick: Option<Pick>,
}

async fn latest_run(
    State(state): State<AppState>,
    Query(query): Query<ShowQuery>,
) -> Result<Response, ApiError> {
    let Some(def) = query.def() else {
        return Ok(unknown_show());
    };
    let show = def.id.clone();
    let run = with_db(state, move |conn| {
        let row: Option<(String, String, String, String)> = conn
            .query_row(
                "SELECT id, run_date, state, ranked_json FROM news_runs
                 WHERE show_id = ?1 ORDER BY run_date DESC LIMIT 1",
                [&show],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|_| unavailable())?;
        let Some((run_id, jst_date, state, ranked)) = row else {
            return Err(ApiError::NotFound {
                message: "No news desk run yet".into(),
            });
        };
        let pick = conn
            .query_row(
                "SELECT position, source, picked_at FROM news_run_picks WHERE run_id = ?1",
                [&run_id],
                |r| {
                    Ok(Pick {
                        position: r.get(0)?,
                        source: r.get(1)?,
                        picked_at: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(|_| unavailable())?;
        let ranked = serde_json::from_str(&ranked).map_err(|_| unavailable())?;
        Ok(LatestRun {
            run_id,
            jst_date,
            state,
            ranked,
            pick,
        })
    })
    .await?;
    Ok(Json(run).into_response())
}

/// What a cutoff now would rank: the daily `news-top3/v1` document, or a
/// weekly show's `news-week/v1`. Reads the database only: no Hacker News,
/// no feed, no write.
async fn preview(
    State(state): State<AppState>,
    Query(query): Query<ShowQuery>,
) -> Result<Response, ApiError> {
    let Some(def) = query.def() else {
        return Ok(unknown_show());
    };
    let cfg = state
        .news()
        .config()
        .map(|desk| show_config(&desk, def))
        .map_err(|err| ApiError::Unavailable {
            message: err.to_string(),
        })?;
    let at = now();
    let doc = with_db(state, move |conn| {
        let doc = match cfg.cadence {
            Cadence::Daily => rank::preview(conn, &cfg, at),
            Cadence::Weekly(_) => week::preview(conn, &cfg, at).and_then(|doc| {
                serde_json::to_value(doc)
                    .map_err(|e| NewsError::Invalid(format!("week document: {e}")))
            }),
        };
        doc.map_err(|_| unavailable())
    })
    .await?;
    Ok(Json(doc).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn failure_kinds_read_as_fixed_text() {
        assert_eq!(failure_text(Some("network")), "network error");
        assert_eq!(
            failure_text(Some("telegram-refused")),
            "Telegram refused the message"
        );
        assert_eq!(failure_text(Some("https://x/bot123:abc")), "unknown error");
        assert_eq!(failure_text(None), "unknown error");
    }

    #[test]
    fn a_weekly_next_cutoff_is_this_or_next_friday() {
        let cfg = NewsConfig::from_def(
            builtin_show(super::super::shows::JPLAUNCH_SHOW).unwrap(),
            chrono_tz::America::Chicago,
        );
        let at = |d, h, m| {
            cutoff_at(
                NaiveDate::from_ymd_opt(2026, 12, d).unwrap(),
                NaiveTime::from_hms_opt(h, m, 0).unwrap(),
            )
        };
        let monday = next_cutoff(&cfg, at(7, 10, 0));
        assert_eq!(monday.jst, "12/11 21:00 JST");
        assert_eq!(monday.creator_local, "12/11 06:00 CST");
        assert_eq!(next_cutoff(&cfg, at(11, 20, 59)).jst, "12/11 21:00 JST");
        assert_eq!(next_cutoff(&cfg, at(11, 21, 0)).jst, "12/18 21:00 JST");
        assert_eq!(next_cutoff(&cfg, at(12, 9, 0)).jst, "12/18 21:00 JST");
    }

    #[test]
    fn a_disabled_weekly_show_is_off_not_due() {
        let mut conn = crate::db::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let mut cfg = NewsConfig::from_def(
            builtin_show(super::super::shows::JPLAUNCH_SHOW).unwrap(),
            chrono_tz::America::Chicago,
        );
        // Fri 21:30 JST: inside the weekly run's late window.
        let friday = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let now = cutoff_at(friday, NaiveTime::from_hms_opt(21, 30, 0).unwrap());
        cfg.enabled = true;
        let on = week_run(&conn, &cfg, now, None).unwrap().unwrap();
        assert_eq!(on.outcome, "due");
        cfg.enabled = false;
        let off = week_run(&conn, &cfg, now, None).unwrap().unwrap();
        assert_eq!(
            (off.run_date.as_str(), off.outcome.as_str()),
            ("2026-12-11", "off")
        );
    }

    #[test]
    fn relisted_pages_show_from_the_last_cutoff_and_are_not_failing() {
        let mut conn = crate::db::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let cfg = NewsConfig::from_def(
            builtin_show(super::super::shows::JPLAUNCH_SHOW).unwrap(),
            chrono_tz::America::Chicago,
        );
        let at = |d, h, m| {
            cutoff_at(
                NaiveDate::from_ymd_opt(2026, 12, d).unwrap(),
                NaiveTime::from_hms_opt(h, m, 0).unwrap(),
            )
        };
        // 観光庁 relisted on Wednesday 12/9; the off one too, but the show
        // does not read it.
        conn.execute_batch(&format!(
            "INSERT OR IGNORE INTO news_shows(id, name, cadence)
                 VALUES ('jplaunch-news', 'Jplaunch News', 'weekly');
             INSERT INTO news_sources(id,name,url,kind,language,poll_active_minutes,
                                      poll_idle_minutes,page_relisted_at)
                 VALUES ('kanko','観光庁 新着','https://www.mlit.go.jp/kankocho/news/',
                         'page_watch','ja',360,360,{wed}),
                        ('off','Off page','https://www.mlit.go.jp/off/',
                         'page_watch','ja',360,360,{wed});
             INSERT INTO news_show_sources(show_id,source_id,role,standalone,unconfirmed,enabled)
                 VALUES ('jplaunch-news','kanko','official',1,0,1),
                        ('jplaunch-news','off','official',1,0,0);",
            wed = at(9, 10, 0)
        ))
        .unwrap();
        let names = |now| {
            read_status(&conn, &cfg, now, None)
                .unwrap()
                .relisted_pages
                .into_iter()
                .map(|p| (p.name, p.at))
                .collect::<Vec<_>>()
        };
        let shown = vec![("観光庁 新着".to_string(), at(9, 10, 0))];
        assert_eq!(names(at(9, 10, 0)), shown);
        assert_eq!(names(at(11, 20, 59)), shown, "until the cutoff");
        assert_eq!(names(at(11, 21, 0)), vec![], "the cutoff passed");
        let stored = read_status(&conn, &cfg, at(10, 9, 0), None).unwrap();
        assert!(
            stored.sources_failing.is_empty(),
            "a relisting is no failure"
        );
        // A relisting after the cutoff shows until the next one.
        conn.execute(
            "UPDATE news_sources SET page_relisted_at = ?1 WHERE id = 'kanko'",
            [at(11, 22, 0)],
        )
        .unwrap();
        assert_eq!(
            names(at(12, 9, 0)),
            vec![("観光庁 新着".to_string(), at(11, 22, 0))]
        );
        assert_eq!(names(at(18, 20, 0)).len(), 1);
        assert_eq!(names(at(18, 21, 0)), vec![]);
    }

    #[test]
    fn next_cutoff_rolls_to_tomorrow_after_four() {
        let cfg = NewsConfig::disabled_default();
        let day = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let at = |h, m| cutoff_at(day, NaiveTime::from_hms_opt(h, m, 0).unwrap());
        let before = next_cutoff(&cfg, at(3, 59));
        assert_eq!(before.jst, "12/11 04:00 JST");
        assert_eq!(before.creator_local, "12/10 13:00 CST");
        assert_eq!(next_cutoff(&cfg, at(4, 0)).jst, "12/12 04:00 JST");
    }
}
