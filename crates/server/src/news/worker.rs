//! The news desk worker. A tick each minute polls due feeds, captures pages,
//! runs the daily JST cutoff, applies the pick deadline and sends queued
//! Telegram messages. A second loop long-polls Telegram for pairing and
//! picks.
//!
//! Off means off: both loops read the config first and make no request while
//! it is missing or says `enabled: false`. Logs name a step and an error kind
//! only, never retrieved text, a URL or the bot token.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use super::config::{self, NewsConfig};
use super::robots::RobotsCache;
use super::schedule::{self, CutoffAction};
use super::{NewsDeps, NewsError, capture, feeds, rank, sources, telegram};
use crate::credentials::{CredentialError, ProviderId};
use crate::db::DbError;
use crate::state::AppState;

const TICK_EVERY: Duration = Duration::from_secs(60);
/// Feeds polled per tick at most.
const MAX_POLLS: usize = 8;
/// `network` failures in a row that end a tick's feed polls.
const NETWORK_FAILURES_TO_STOP: usize = 3;
/// Pages captured per tick at most.
const MAX_CAPTURES: usize = 10;
/// Telegram's long-poll wait. The HTTP request allows 10 s more.
const LONG_POLL_SECONDS: u64 = 50;
/// Wait while the desk is off or has no usable token.
const IDLE_SLEEP: Duration = Duration::from_secs(60);
const BACKOFF_FIRST: Duration = Duration::from_secs(5);
const BACKOFF_MAX: Duration = Duration::from_secs(300);
/// A long poll that returns empty sooner than this is followed by a pause,
/// so a server that ignores the timeout is not asked in a tight loop.
const MIN_EMPTY_POLL: Duration = Duration::from_secs(1);

/// Worker state shared through `AppState`.
pub struct NewsRuntime {
    config_path: PathBuf,
    /// One tick at a time.
    tick_gate: Semaphore,
    robots: tokio::sync::Mutex<RobotsCache>,
    last_tick: Mutex<Option<TickReport>>,
}

impl std::fmt::Debug for NewsRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewsRuntime")
            .field("config_path", &self.config_path)
            .finish_non_exhaustive()
    }
}

impl NewsRuntime {
    pub fn new(config_path: PathBuf) -> Self {
        Self {
            config_path,
            tick_gate: Semaphore::new(1),
            robots: tokio::sync::Mutex::new(RobotsCache::new()),
            last_tick: Mutex::new(None),
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// The config as the worker reads it. A missing file is the disabled
    /// default.
    pub fn config(&self) -> Result<NewsConfig, NewsError> {
        config::load(&self.config_path).map_err(|e| NewsError::Config(e.to_string()))
    }

    pub fn last_tick(&self) -> Option<TickReport> {
        self.last_tick.lock().ok().and_then(|t| t.clone())
    }

    fn record(&self, report: &TickReport) {
        if let Ok(mut last) = self.last_tick.lock() {
            *last = Some(report.clone());
        }
    }
}

/// What one tick did. Shown by `GET /api/news/status` as `lastTick`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickReport {
    pub at: i64,
    pub enabled: bool,
    /// Another tick was still running, so this one did nothing.
    pub busy: bool,
    pub polled: usize,
    pub poll_failures: usize,
    pub new_items: usize,
    pub captured: usize,
    /// `ranked` or `missed` when this tick ran today's cutoff.
    pub cutoff: Option<&'static str>,
    pub deadline_picks: usize,
    pub sent: usize,
    /// Why queued messages were not sent: `unpaired`, `no-token`,
    /// `bad-token` or `token-unreadable`.
    pub telegram: Option<&'static str>,
    /// `step:kind` for each step that failed. Later steps still ran.
    pub failed_steps: Vec<String>,
}

impl TickReport {
    /// A tick that found the desk off: nothing read, nothing requested.
    pub fn off(at: i64) -> Self {
        Self {
            at,
            enabled: false,
            busy: false,
            polled: 0,
            poll_failures: 0,
            new_items: 0,
            captured: 0,
            cutoff: None,
            deadline_picks: 0,
            sent: 0,
            telegram: None,
            failed_steps: Vec::new(),
        }
    }

    fn failed(&mut self, step: &str, err: &NewsError) {
        self.failed_steps.push(format!("{step}:{}", err.kind()));
    }
}

fn open(state: &AppState) -> Result<Connection, NewsError> {
    state.connect().map_err(|err| match err {
        DbError::Sqlite(err) => NewsError::Db(err),
        _ => NewsError::Invalid("database is not usable".to_string()),
    })
}

/// One pass of the desk at `now`. Returns an error only when the config
/// cannot be read; a failed step is recorded and the later steps still run,
/// so a dead feed never blocks the cutoff.
pub async fn tick(state: &AppState, deps: &NewsDeps, now: i64) -> Result<TickReport, NewsError> {
    let runtime = state.news();
    let cfg = runtime.config()?;
    let mut report = TickReport::off(now);
    if !cfg.enabled {
        runtime.record(&report);
        return Ok(report);
    }
    report.enabled = true;
    let Ok(_gate) = runtime.tick_gate.try_acquire() else {
        report.busy = true;
        return Ok(report);
    };
    // `now` advanced by the time this tick has run: slow feeds and pages
    // must not make a failed send look older than it is.
    let started = Instant::now();
    let clock = || {
        let elapsed = i64::try_from(started.elapsed().as_secs()).unwrap_or(i64::MAX);
        now.saturating_add(elapsed)
    };
    let factory = || open(state);

    if let Err(err) = factory()
        .and_then(|mut conn| sources::seed(&mut conn, &sources::defaults().sources, &cfg.sources))
    {
        report.failed("seed", &err);
    }
    poll_feeds(&factory, deps, &cfg, now, &mut report).await;
    {
        let mut robots = runtime.robots.lock().await;
        match capture::capture_pending(&factory, &deps.http, &mut robots, now, MAX_CAPTURES).await {
            Ok(captured) => report.captured = captured,
            Err(err) => report.failed("capture", &err),
        }
    }
    if let Err(err) = cutoff_step(&factory, deps, &cfg, now, &mut report).await {
        report.failed("cutoff", &err);
    }
    match factory().and_then(|mut conn| telegram::apply_deadline(&mut conn, &cfg, now)) {
        Ok(picked) => report.deadline_picks = usize::from(picked.is_some()),
        Err(err) => report.failed("deadline", &err),
    }
    if let Err(err) = send(state, deps, &factory, &clock, &mut report).await {
        report.failed("send", &err);
    }
    runtime.record(&report);
    Ok(report)
}

async fn poll_feeds(
    factory: &impl Fn() -> Result<Connection, NewsError>,
    deps: &NewsDeps,
    cfg: &NewsConfig,
    now: i64,
    report: &mut TickReport,
) {
    let due = match factory().and_then(|conn| sources::due(&conn, now, MAX_POLLS)) {
        Ok(due) => due,
        Err(err) => return report.failed("poll", &err),
    };
    let active = sources::in_active_window(now, cfg.active_window_jst);
    let primary = &sources::defaults().primary_domains;
    let mut network_streak = 0;
    for source in due {
        // The machine is likely offline (a Wi-Fi drop, a wake from sleep):
        // leave the remaining feeds due for the next tick instead of
        // recording a failure against each of them.
        if network_streak >= NETWORK_FAILURES_TO_STOP {
            break;
        }
        report.polled += 1;
        match feeds::poll_source(factory, &deps.http, &source, primary, now, active).await {
            Ok(outcome) => {
                network_streak = 0;
                report.new_items += outcome.new_items;
            }
            // The source's own row records the failure and its backoff.
            Err(err @ NewsError::Db(_)) => report.failed("poll", &err),
            Err(err) => {
                report.poll_failures += 1;
                if matches!(&err, NewsError::Fetch(fetch) if fetch.kind() == "network") {
                    network_streak += 1;
                } else {
                    network_streak = 0;
                }
            }
        }
    }
}

/// Runs or records today's cutoff when it is due, and makes sure today's
/// message is queued: a crash between the run and the queue heals on the
/// next tick.
async fn cutoff_step(
    factory: &impl Fn() -> Result<Connection, NewsError>,
    deps: &NewsDeps,
    cfg: &NewsConfig,
    now: i64,
    report: &mut TickReport,
) -> Result<(), NewsError> {
    let today = schedule::jst_date(now);
    let existing: Option<(String, String)> = factory()?
        .query_row(
            "SELECT id, state FROM news_daily_runs WHERE jst_date = ?1",
            [today.format("%Y-%m-%d").to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let run = match schedule::cutoff_action(now, cfg, existing.as_ref().map(|(_, s)| s.as_str())) {
        CutoffAction::Run {
            jst_date,
            cutoff_at,
        } => {
            let id = rank::run_cutoff(factory, deps, cfg, jst_date, cutoff_at, now).await?;
            report.cutoff = Some("ranked");
            Some((id.0, "ranked".to_string()))
        }
        CutoffAction::Missed { jst_date } => {
            let id = rank::record_missed(&factory()?, jst_date, now)?;
            report.cutoff = Some("missed");
            Some((id.0, "missed".to_string()))
        }
        CutoffAction::Wait => existing,
    };
    let Some((run_id, run_state)) = run else {
        return Ok(());
    };
    let kind = match run_state.as_str() {
        "ranked" => "top3",
        "missed" => "problem",
        _ => return Ok(()),
    };
    let conn = factory()?;
    let queued: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM news_telegram_messages WHERE run_id = ?1 AND kind = ?2)",
        [&run_id, kind],
        |r| r.get(0),
    )?;
    if queued {
        return Ok(());
    }
    if kind == "top3" {
        telegram::queue_top3(&conn, &run_id, cfg)
    } else {
        telegram::queue_problem(&conn, &run_id, &telegram::missed_run_text(today, cfg))
    }
}

async fn read_token(state: &AppState) -> Result<String, CredentialError> {
    let credentials = state.credentials().clone();
    // The Keychain may block, so it is never read on an async worker.
    tokio::task::spawn_blocking(move || credentials.key(ProviderId::Telegram))
        .await
        .unwrap_or(Err(CredentialError::Other))
}

/// Why a token cannot be used, as `TickReport::telegram` names it.
fn token_problem(token: &Result<String, CredentialError>) -> Option<&'static str> {
    match token {
        Ok(token) if telegram::token_is_valid(token) => None,
        Ok(_) => Some("bad-token"),
        Err(CredentialError::Missing) => Some("no-token"),
        Err(_) => Some("token-unreadable"),
    }
}

/// Sends due messages when a chat is paired. The token is read only when
/// something is due.
async fn send(
    state: &AppState,
    deps: &NewsDeps,
    factory: &impl Fn() -> Result<Connection, NewsError>,
    clock: &impl Fn() -> i64,
    report: &mut TickReport,
) -> Result<(), NewsError> {
    let (paired, due): (bool, bool) = factory()?.query_row(
        "SELECT
            EXISTS(SELECT 1 FROM news_telegram WHERE id = 1 AND chat_id IS NOT NULL),
            EXISTS(SELECT 1 FROM news_telegram_messages WHERE state = 'pending'
                AND (next_attempt_at IS NULL OR next_attempt_at <= ?1))",
        [clock()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if !paired {
        report.telegram = Some("unpaired");
        return Ok(());
    }
    if !due {
        return Ok(());
    }
    let token = read_token(state).await;
    if let Some(problem) = token_problem(&token) {
        report.telegram = Some(problem);
        return Ok(());
    }
    let token = token.unwrap_or_default();
    report.sent = telegram::send_pending(deps, &token, factory, clock).await?;
    Ok(())
}

/// What one long-poll step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollStep {
    /// The desk is off: no request was made.
    Disabled,
    NoToken,
    BadToken,
    /// Polled; this many updates were applied.
    Polled(usize),
}

/// One Telegram long poll, unless the desk is off or has no usable token.
/// Updates are applied at `clock()`.
pub async fn poll_telegram_once(
    state: &AppState,
    deps: &NewsDeps,
    timeout_secs: u64,
    clock: &impl Fn() -> i64,
) -> Result<PollStep, NewsError> {
    let cfg = state.news().config()?;
    if !cfg.enabled {
        return Ok(PollStep::Disabled);
    }
    let token = read_token(state).await;
    match token_problem(&token) {
        Some("bad-token") => return Ok(PollStep::BadToken),
        Some(_) => return Ok(PollStep::NoToken),
        None => {}
    }
    let token = token.unwrap_or_default();
    let factory = || open(state);
    let applied = telegram::poll_updates(deps, &token, &factory, &cfg, timeout_secs, clock).await?;
    Ok(PollStep::Polled(applied))
}

/// The wait after `failures` failed polls in a row: 5 s, doubling, at most
/// 5 minutes.
pub fn backoff(failures: u32) -> Duration {
    let doublings = failures.saturating_sub(1).min(16);
    BACKOFF_FIRST
        .saturating_mul(1u32 << doublings)
        .min(BACKOFF_MAX)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Starts both loops. Aborting the handle stops both.
pub fn spawn(state: AppState) -> JoinHandle<()> {
    tokio::spawn(async move {
        let deps = match NewsDeps::public() {
            Ok(deps) => deps,
            Err(err) => {
                eprintln!(
                    "contentgen-server: news_worker_unavailable kind={}",
                    err.kind()
                );
                return;
            }
        };
        tokio::join!(tick_loop(&state, &deps), poll_loop(&state, &deps));
    })
}

/// Logs a line only when it differs from the previous one, so a lasting
/// problem is reported once instead of every minute.
#[derive(Default)]
struct ChangeLog {
    last: Option<String>,
}

impl ChangeLog {
    fn note(&mut self, line: Option<String>) {
        if line != self.last {
            if let Some(line) = &line {
                eprintln!("contentgen-server: {line}");
            }
            self.last = line;
        }
    }
}

async fn tick_loop(state: &AppState, deps: &NewsDeps) {
    let mut interval = tokio::time::interval(TICK_EVERY);
    interval.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut log = ChangeLog::default();
    loop {
        interval.tick().await;
        let line = match tick(state, deps, now()).await {
            Ok(report) if report.failed_steps.is_empty() => None,
            Ok(report) => Some(format!(
                "news_tick_steps_failed steps={}",
                report.failed_steps.join(",")
            )),
            Err(err) => Some(format!("news_tick_failed kind={}", err.kind())),
        };
        log.note(line);
    }
}

async fn poll_loop(state: &AppState, deps: &NewsDeps) {
    let mut failures = 0u32;
    let mut log = ChangeLog::default();
    loop {
        let started = Instant::now();
        match poll_telegram_once(state, deps, LONG_POLL_SECONDS, &now).await {
            Ok(PollStep::Polled(applied)) => {
                failures = 0;
                log.note(None);
                if applied == 0 && started.elapsed() < MIN_EMPTY_POLL {
                    tokio::time::sleep(MIN_EMPTY_POLL).await;
                }
            }
            Ok(idle) => {
                failures = 0;
                log.note(match idle {
                    PollStep::NoToken => Some("news_telegram_idle reason=no-token".to_string()),
                    PollStep::BadToken => Some("news_telegram_idle reason=bad-token".to_string()),
                    _ => None,
                });
                tokio::time::sleep(IDLE_SLEEP).await;
            }
            Err(err) => {
                failures = failures.saturating_add(1);
                let wait = backoff(failures);
                log.note(Some(format!(
                    "news_telegram_poll_failed kind={}",
                    err.kind()
                )));
                tokio::time::sleep(wait).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_from_five_seconds_to_five_minutes() {
        let waits: Vec<u64> = (1..=9).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300, 300]);
        assert_eq!(backoff(0), BACKOFF_FIRST);
        assert_eq!(backoff(u32::MAX), BACKOFF_MAX);
    }

    #[test]
    fn token_problems_are_named_without_the_token() {
        let good = "123456:ABCDEFGHIJKLMNOPQRSTUVWXYZabcd_-".to_string();
        assert_eq!(token_problem(&Ok(good)), None);
        assert_eq!(token_problem(&Ok("123456:short".into())), Some("bad-token"));
        assert_eq!(
            token_problem(&Err(CredentialError::Missing)),
            Some("no-token")
        );
        assert_eq!(
            token_problem(&Err(CredentialError::Denied)),
            Some("token-unreadable")
        );
    }

    fn dead_source(id: &str) -> sources::SourceSpec {
        sources::SourceSpec {
            id: id.into(),
            name: format!("Source {id}"),
            // Port 1 on loopback refuses the connection: a `network` failure.
            url: format!("http://127.0.0.1:1/{id}"),
            lens: "official".into(),
            language: "en".into(),
            capture_pages: false,
            poll_active_minutes: 10,
            poll_idle_minutes: 60,
            enabled: true,
            standalone: true,
            unconfirmed: false,
            note: None,
        }
    }

    #[tokio::test]
    async fn three_network_failures_in_a_row_end_the_ticks_polls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("news.db");
        let mut conn = crate::db::open(&path).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let specs: Vec<_> = ["a", "b", "c", "d", "e"].map(dead_source).to_vec();
        sources::seed(&mut conn, &specs, &sources::SourceOverrides::default()).unwrap();
        drop(conn);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let deps = NewsDeps::for_testing(
            url::Url::parse("http://127.0.0.1:1/").unwrap(),
            url::Url::parse("http://127.0.0.1:1/").unwrap(),
        )
        .unwrap();
        let cfg = NewsConfig::disabled_default();
        let mut report = TickReport::off(1_000);
        poll_feeds(&factory, &deps, &cfg, 1_000, &mut report).await;
        assert_eq!((report.polled, report.poll_failures), (3, 3));
        let failures: Vec<i64> = factory()
            .unwrap()
            .prepare("SELECT consecutive_failures FROM news_sources ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        // The two sources not asked keep their state and stay due.
        assert_eq!(failures, [1, 1, 1, 0, 0]);
        let due = sources::due(&factory().unwrap(), 1_000, 10).unwrap();
        assert_eq!(due.len(), 2);
    }

    #[test]
    fn a_missing_config_reads_as_off() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = NewsRuntime::new(dir.path().join("news-desk").join("config.json"));
        assert!(!runtime.config().unwrap().enabled);
        std::fs::create_dir_all(dir.path().join("news-desk")).unwrap();
        std::fs::write(runtime.config_path(), "{not json").unwrap();
        let err = runtime.config().unwrap_err();
        assert_eq!(err.kind(), "config");
    }
}
