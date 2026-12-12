//! `/api/news`: status, Telegram pairing, the latest run and a preview.
//! Loopback Host only; the one mutation also needs
//! `x-contentgen-news: local-only`. No response carries the bot token, a
//! request URL or Telegram's own error text.

use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveTime};
use chrono_tz::Asia::Tokyo;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::{DeskConfig, NewsConfig};
use super::schedule::{creator_local, cutoff_at, jst_date};
use super::shows::AI_SHOW;
use super::worker::{TelegramPoll, TickReport};
use super::{NewsError, rank, sources, telegram};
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    enabled: bool,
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

/// The AI show's settings; the status API still reports only that show.
fn ai_show(desk: DeskConfig) -> NewsConfig {
    desk.show(AI_SHOW)
        .cloned()
        .unwrap_or_else(NewsConfig::disabled_default)
}

/// The next cutoff at or after `now`, in JST and the creator's zone.
fn next_cutoff(cfg: &NewsConfig, now: i64) -> NextCutoff {
    let today = jst_date(now);
    let mut at = cutoff_at(today, cfg.cutoff_jst);
    if at <= now {
        at = cutoff_at(today + Duration::days(1), cfg.cutoff_jst);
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

/// The parts of the status read from the database.
struct Stored {
    paired: bool,
    sources_total: i64,
    sources_failing: Vec<FailingSource>,
    items_today: i64,
    last_run: Option<LastRun>,
    telegram_failing: Vec<FailingMessage>,
}

fn read_status(conn: &Connection, now: i64) -> Result<Stored, NewsError> {
    let paired: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM news_telegram WHERE id = 1 AND chat_id IS NOT NULL)",
        [],
        |r| r.get(0),
    )?;
    let sources_total: i64 = conn.query_row(
        "SELECT count(*) FROM news_sources WHERE enabled = 1",
        [],
        |r| r.get(0),
    )?;
    let sources_failing = sources::failing(conn, AI_SHOW, FAILURES_BEFORE_PROBLEM)?
        .into_iter()
        .map(|(name, since)| FailingSource { name, since })
        .collect();
    let midnight = cutoff_at(jst_date(now), NaiveTime::MIN);
    let items_today: i64 = conn.query_row(
        "SELECT count(*) FROM news_items WHERE first_seen_at >= ?1",
        [midnight],
        |r| r.get(0),
    )?;
    let last_run = conn
        .query_row(
            "SELECT run_date, state FROM news_runs WHERE show_id = ?1
             ORDER BY run_date DESC LIMIT 1",
            [AI_SHOW],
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
        .query_map(
            rusqlite::params![since, FAILING_LIMIT as i64, AI_SHOW],
            |r| {
                Ok(FailingMessage {
                    kind: r.get(0)?,
                    jst_date: r.get(1)?,
                    last_error: failure_text(r.get::<_, Option<String>>(2)?.as_deref()),
                })
            },
        )?
        .collect::<Result<_, _>>()?;
    Ok(Stored {
        paired,
        sources_total,
        sources_failing,
        items_today,
        last_run,
        telegram_failing,
    })
}

async fn status(State(state): State<AppState>) -> Result<Json<Status>, ApiError> {
    let at = now();
    let (cfg, config_error) = match state.news().config() {
        Ok(desk) => (ai_show(desk), None),
        Err(err) => (NewsConfig::disabled_default(), Some(err.to_string())),
    };
    let last_tick = state.news().last_tick();
    let telegram_poll = state.news().telegram_poll();
    let stored = with_db(state, move |conn| {
        read_status(conn, at).map_err(|_| unavailable())
    })
    .await?;
    Ok(Json(Status {
        enabled: cfg.enabled,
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
    }))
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
    let enabled = state
        .news()
        .config()
        .is_ok_and(|desk| ai_show(desk).enabled);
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

async fn latest_run(State(state): State<AppState>) -> Result<Json<LatestRun>, ApiError> {
    let run = with_db(state, |conn| {
        let row: Option<(String, String, String, String)> = conn
            .query_row(
                "SELECT id, run_date, state, ranked_json FROM news_runs
                 WHERE show_id = ?1 ORDER BY run_date DESC LIMIT 1",
                [AI_SHOW],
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
    Ok(Json(run))
}

/// What a cutoff now would rank. Reads the database only: no Hacker News,
/// no feed, no write.
async fn preview(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let cfg = state
        .news()
        .config()
        .map(ai_show)
        .map_err(|err| ApiError::Unavailable {
            message: err.to_string(),
        })?;
    let at = now();
    let doc = with_db(state, move |conn| {
        rank::preview(conn, &cfg, at).map_err(|_| unavailable())
    })
    .await?;
    Ok(Json(doc))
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
