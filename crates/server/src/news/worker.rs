//! The news desk worker. A tick each minute polls due feeds, captures pages,
//! runs each enabled show's JST cutoff (daily or weekly), applies each show's
//! pick or selection deadline and sends queued Telegram messages. A second
//! loop long-polls Telegram for pairing, picks and weekly presses while any
//! show is on.
//!
//! Off means off: both loops read the config first and make no request while
//! it is missing or every show is off. Logs name a step and an error kind
//! only, never retrieved text, a URL or the bot token.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use super::config::{self, Cadence, DeskConfig, NewsConfig};
use super::robots::RobotsCache;
use super::schedule::{self, CutoffAction};
use super::shows::AI_SHOW;
use super::sources::SourceKind;
use super::{NewsDeps, NewsError, capture, feeds, page_watch, rank, sources, telegram, week};
use crate::credentials::{CredentialError, ProviderCredentials, ProviderId};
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
/// The bot token is read from the credential store at most this often.
const TOKEN_REREAD_SECONDS: i64 = 10 * 60;
/// After a refused or failed read, the store is not asked again for this long.
const TOKEN_REFUSED_WAIT_SECONDS: i64 = 30 * 60;

/// Worker state shared through `AppState`.
pub struct NewsRuntime {
    config_path: PathBuf,
    /// One tick at a time.
    tick_gate: Semaphore,
    robots: tokio::sync::Mutex<RobotsCache>,
    last_tick: Mutex<Option<TickReport>>,
    telegram_poll: Mutex<Option<TelegramPoll>>,
    token: tokio::sync::Mutex<Option<CachedToken>>,
    token_forgotten: AtomicBool,
    /// Telegram refused the token (401) and has not accepted it since.
    unauthorized_run: AtomicBool,
    /// By show id: the run date of a late run that is waiting for due
    /// feeds, and when it began waiting. Kept in memory: a restart starts
    /// the wait again.
    late_start: Mutex<HashMap<String, (NaiveDate, i64)>>,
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
            telegram_poll: Mutex::new(None),
            token: tokio::sync::Mutex::new(None),
            token_forgotten: AtomicBool::new(false),
            unauthorized_run: AtomicBool::new(false),
            late_start: Mutex::new(HashMap::new()),
        }
    }

    /// The late starts, even after a panic poisoned the lock: each value is
    /// a plain pair, so it is never half-written, and losing it would let a
    /// wait run past its 15 minutes.
    fn late_start(&self) -> std::sync::MutexGuard<'_, HashMap<String, (NaiveDate, i64)>> {
        self.late_start
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// When `show`'s late run for `date` began waiting, recording `now` if it
    /// begins now.
    fn begin_late_run(&self, show: &str, date: NaiveDate, now: i64) -> i64 {
        let mut late = self.late_start();
        match late.get(show) {
            Some(&(d, started)) if d == date => started,
            _ => {
                late.insert(show.to_string(), (date, now));
                now
            }
        }
    }

    /// Whether `show`'s late run for `date` is still within its wait at `now`.
    fn late_run_waiting(&self, show: &str, date: NaiveDate, now: i64) -> bool {
        self.late_start()
            .get(show)
            .is_some_and(|&(d, started)| d == date && schedule::late_wait_open(started, now))
    }

    fn end_late_run(&self, show: &str) {
        self.late_start().remove(show);
    }

    /// Forgets the late runs of shows not in `enabled`: a show turned off
    /// mid-wait does not resume it when turned on again.
    fn keep_late_runs_of(&self, enabled: &[NewsConfig]) {
        self.late_start()
            .retain(|show, _| enabled.iter().any(|cfg| &cfg.id == show));
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    /// The config as the worker reads it. A missing file is the disabled
    /// default.
    pub fn config(&self) -> Result<DeskConfig, NewsError> {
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

    /// The bot token for a request at `now`. The credential store (the
    /// Keychain, which may prompt) is read at most every 10 minutes, and at
    /// most every 30 after a refused read. `forget_token` makes the next call
    /// read it at once.
    pub async fn telegram_token(
        &self,
        credentials: &ProviderCredentials,
        now: i64,
    ) -> Result<String, CredentialError> {
        let mut cached = self.token.lock().await;
        let forgotten = self.token_forgotten.swap(false, AtomicOrdering::SeqCst);
        if let Some(token) = cached.as_ref().filter(|t| !forgotten && t.fresh_at(now)) {
            return token.value.clone();
        }
        let value = read_token(credentials).await;
        *cached = Some(CachedToken {
            read_at: now,
            value: value.clone(),
        });
        value
    }

    /// The last Telegram long-poll step, for the status API.
    pub fn telegram_poll(&self) -> Option<TelegramPoll> {
        self.telegram_poll.lock().ok().and_then(|p| *p)
    }

    fn record_poll(&self, poll: TelegramPoll) {
        if let Ok(mut last) = self.telegram_poll.lock() {
            *last = Some(poll);
        }
    }

    /// Makes the next `telegram_token` read the credential store again: the
    /// token was saved or deleted in Settings, or Telegram refused it.
    pub fn forget_token(&self) {
        self.token_forgotten.store(true, AtomicOrdering::SeqCst);
    }

    /// Telegram refused the token (401). It may have been replaced outside
    /// Settings, so the first 401 of a run makes the next request read the
    /// store again; the rest of the run waits for the usual re-read, so a
    /// revoked token does not bring a Keychain read with every retry.
    fn token_refused(&self) {
        if !self.unauthorized_run.swap(true, AtomicOrdering::SeqCst) {
            self.forget_token();
        }
    }

    /// Telegram accepted the token, which ends a run of 401s.
    fn token_accepted(&self) {
        self.unauthorized_run.store(false, AtomicOrdering::SeqCst);
    }
}

/// The last read of the bot token. Never logged or shown.
struct CachedToken {
    read_at: i64,
    value: Result<String, CredentialError>,
}

impl CachedToken {
    fn fresh_at(&self, now: i64) -> bool {
        let keep = match self.value {
            Ok(_) | Err(CredentialError::Missing) => TOKEN_REREAD_SECONDS,
            // Denied, unavailable or failed: asking again soon would only
            // bring back the Keychain prompt.
            Err(_) => TOKEN_REFUSED_WAIT_SECONDS,
        };
        now.saturating_sub(self.read_at) < keep
    }
}

/// The last Telegram long-poll step. Shown by `GET /api/news/status` as
/// `telegramPoll`, so a setup problem shows before any message is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelegramPoll {
    pub at: i64,
    /// `ok`, `off`, `no-token`, `bad-token`, `token-unreadable`,
    /// `unauthorized`, `conflict` or another failure kind such as `network`.
    pub outcome: &'static str,
}

/// What one tick did. `GET /api/news/status` shows it as `lastTick`, seen
/// from one show (see `for_show`).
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
    /// The AI show's outcome: `ranked` or `missed` when this tick ran
    /// today's cutoff, `draining` while a late run waits for due feeds. In a
    /// `for_show` view, that show's outcome.
    pub cutoff: Option<&'static str>,
    /// Every show's outcome, by show id, in the same words. Not in the
    /// status JSON, which keeps #163's fields: each show's status shows its
    /// own as `cutoff`.
    #[serde(skip)]
    pub cutoffs: BTreeMap<String, &'static str>,
    /// The ids of the shows that were on for this tick.
    #[serde(skip)]
    pub shows: Vec<String>,
    /// Runs closed by their deadline this tick: daily picks and weekly closes.
    pub deadline_picks: usize,
    /// The show id of each run counted in `deadline_picks`.
    #[serde(skip)]
    pub closed: Vec<String>,
    pub sent: usize,
    /// Why queued messages were not sent: `unpaired`, `no-token`,
    /// `bad-token` or `token-unreadable`.
    pub telegram: Option<&'static str>,
    /// `step:kind` for each step that failed; a step of one show is named
    /// `show/step:kind`. Later steps still ran.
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
            cutoffs: BTreeMap::new(),
            shows: Vec::new(),
            deadline_picks: 0,
            closed: Vec::new(),
            sent: 0,
            telegram: None,
            failed_steps: Vec::new(),
        }
    }

    fn failed(&mut self, step: &str, err: &NewsError) {
        self.failed_steps.push(format!("{step}:{}", err.kind()));
    }

    /// A failed step that belongs to one show.
    fn failed_for(&mut self, show: &str, step: &str, err: &NewsError) {
        self.failed_steps
            .push(format!("{show}/{step}:{}", err.kind()));
    }

    fn closed_run(&mut self, show: &str) {
        self.deadline_picks += 1;
        self.closed.push(show.to_string());
    }

    /// This tick as one show sees it: on only when that show was on, its own
    /// cutoff outcome and deadline closes, and the desk-wide failed steps
    /// with its own (named `step:kind`, as #163 named them). Another show's
    /// failure is not this show's. Polls, captures and sends are shared.
    pub fn for_show(&self, show: &str) -> TickReport {
        let own = format!("{show}/");
        TickReport {
            enabled: self.shows.iter().any(|id| id == show),
            cutoff: self.cutoffs.get(show).copied(),
            deadline_picks: self.closed.iter().filter(|id| *id == show).count(),
            failed_steps: self
                .failed_steps
                .iter()
                .filter_map(|step| {
                    if step.contains('/') {
                        step.strip_prefix(&own).map(str::to_string)
                    } else {
                        Some(step.clone())
                    }
                })
                .collect(),
            ..self.clone()
        }
    }

    fn note_cutoff(&mut self, show: &str, outcome: &'static str) {
        if show == AI_SHOW {
            self.cutoff = Some(outcome);
        }
        self.cutoffs.insert(show.to_string(), outcome);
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
    let desk = runtime.config()?;
    let shows: Vec<NewsConfig> = desk.enabled().cloned().collect();
    let mut report = TickReport::off(now);
    // A late run waiting when its show was turned off does not resume when
    // it is turned on again: that start begins its own wait.
    runtime.keep_late_runs_of(&shows);
    close_weeks_of_shows_off(&desk, now, &mut report, || open(state));
    if shows.is_empty() {
        runtime.record(&report);
        return Ok(report);
    }
    report.enabled = true;
    report.shows = shows.iter().map(|cfg| cfg.id.clone()).collect();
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

    if let Err(err) = factory().and_then(|mut conn| sources::seed(&mut conn, &desk)) {
        report.failed("seed", &err);
    }
    poll_feeds(runtime, &factory, deps, &desk, now, &mut report).await;
    {
        let mut robots = runtime.robots.lock().await;
        match capture::capture_pending(&factory, &deps.http, &mut robots, now, MAX_CAPTURES).await {
            Ok(captured) => report.captured = captured,
            Err(err) => report.failed("capture", &err),
        }
    }
    for cfg in &shows {
        if let Err(err) = cutoff_step(runtime, &factory, deps, cfg, now, &mut report).await {
            report.failed_for(&cfg.id, "cutoff", &err);
        }
    }
    for cfg in &shows {
        let closed = factory().and_then(|mut conn| match cfg.cadence {
            Cadence::Daily => telegram::apply_deadline(&mut conn, cfg, now),
            Cadence::Weekly(_) => telegram::apply_week_deadline(&mut conn, cfg, now),
        });
        match closed {
            Ok(Some(_)) => report.closed_run(&cfg.id),
            Ok(None) => {}
            Err(err) => report.failed_for(&cfg.id, "deadline", &err),
        }
    }
    if let Err(err) = send(state, deps, &factory, &clock, &mut report).await {
        report.failed("send", &err);
    }
    runtime.record(&report);
    Ok(report)
}

/// A weekly show that is off closes its runs at their deadlines with no
/// message, so turning it on later confirms no old list. Local only: no
/// network, even with the whole desk off.
fn close_weeks_of_shows_off(
    desk: &DeskConfig,
    now: i64,
    report: &mut TickReport,
    factory: impl Fn() -> Result<Connection, NewsError>,
) {
    for cfg in desk.shows.iter().filter(|cfg| !cfg.enabled) {
        if !matches!(cfg.cadence, Cadence::Weekly(_)) {
            continue;
        }
        if let Err(err) =
            factory().and_then(|mut conn| telegram::close_weeks_silently(&mut conn, cfg, now))
        {
            report.failed_for(&cfg.id, "deadline", &err);
        }
    }
}

async fn poll_feeds(
    runtime: &NewsRuntime,
    factory: &impl Fn() -> Result<Connection, NewsError>,
    deps: &NewsDeps,
    desk: &DeskConfig,
    now: i64,
    report: &mut TickReport,
) {
    let due = match factory().and_then(|conn| sources::due(&conn, now, MAX_POLLS)) {
        Ok(due) => due,
        Err(err) => return report.failed("poll", &err),
    };
    let mut network_streak = 0;
    for source in due {
        // The machine is likely offline (a Wi-Fi drop, a wake from sleep):
        // leave the remaining feeds due for the next tick instead of
        // recording a failure against each of them.
        if network_streak >= NETWORK_FAILURES_TO_STOP {
            break;
        }
        report.polled += 1;
        let active = sources::is_active(&source, desk, now);
        let primary = desk.primary_domains_for(&source.show_ids);
        let polled = match source.kind {
            SourceKind::Feed => {
                feeds::poll_source(factory, &deps.http, &source, &primary, now, active).await
            }
            SourceKind::PageWatch => {
                // The cache is held only for this one page poll.
                let mut robots = runtime.robots.lock().await;
                page_watch::poll_page(
                    factory,
                    &deps.http,
                    &mut robots,
                    &source,
                    &primary,
                    now,
                    active,
                )
                .await
            }
        };
        match polled {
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

/// Runs or records a show's cutoff when it is due, and makes sure its
/// message is queued (`top3`, `week` or `problem`): a crash between the run
/// and the queue heals on the next tick.
async fn cutoff_step(
    runtime: &NewsRuntime,
    factory: &impl Fn() -> Result<Connection, NewsError>,
    deps: &NewsDeps,
    cfg: &NewsConfig,
    now: i64,
    report: &mut TickReport,
) -> Result<(), NewsError> {
    let run_date = schedule::run_date_for(now, cfg);
    let existing: Option<(String, String)> = factory()?
        .query_row(
            "SELECT id, state FROM news_runs WHERE show_id = ?1 AND run_date = ?2",
            params![cfg.id, run_date.format("%Y-%m-%d").to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let polled = match cfg.cadence {
        Cadence::Daily => true,
        Cadence::Weekly(_) if existing.is_some() => true,
        Cadence::Weekly(_) => week::polled_before_cutoff(
            &factory()?,
            cfg,
            schedule::cutoff_at(run_date, cfg.cutoff_jst),
        )?,
    };
    let mut action =
        schedule::cutoff_action(now, cfg, existing.as_ref().map(|(_, s)| s.as_str()), polled);
    // A late run that began waiting before the missed line still runs, but
    // only within its wait (see `schedule::late_wait_open`).
    if existing.is_none()
        && !matches!(action, CutoffAction::Run { .. })
        && runtime.late_run_waiting(&cfg.id, run_date, now)
    {
        action = CutoffAction::Run {
            run_date,
            cutoff_at: now.saturating_add(1),
        };
    }
    let run = match action {
        CutoffAction::Run {
            run_date,
            cutoff_at,
        } => {
            // A late run first drains the feeds that are due, over as many
            // ticks as that takes (a tick polls at most `MAX_POLLS`), for at
            // most `LATE_DRAIN_SECONDS`. A network stop ends only a tick's
            // polls, not the wait.
            if schedule::ran_late(cutoff_at, cfg, run_date) {
                let started = runtime.begin_late_run(&cfg.id, run_date, now);
                let feeds_due = !sources::due(&factory()?, now, 1)?.is_empty();
                if !schedule::late_wait_over(started, now, feeds_due) {
                    report.note_cutoff(&cfg.id, "draining");
                    return Ok(());
                }
            }
            let id = match cfg.cadence {
                Cadence::Daily => {
                    rank::run_cutoff(factory, deps, cfg, run_date, cutoff_at, now).await?
                }
                Cadence::Weekly(_) => {
                    week::run_week_cutoff(&mut factory()?, cfg, run_date, cutoff_at, now)?
                }
            };
            runtime.end_late_run(&cfg.id);
            report.note_cutoff(&cfg.id, "ranked");
            Some((id.0, "ranked".to_string()))
        }
        CutoffAction::Missed { run_date } => {
            let id = rank::record_missed(&factory()?, cfg, run_date, now)?;
            report.note_cutoff(&cfg.id, "missed");
            Some((id.0, "missed".to_string()))
        }
        CutoffAction::Wait => existing,
    };
    let Some((run_id, run_state)) = run else {
        return Ok(());
    };
    let kind = match (run_state.as_str(), cfg.cadence) {
        ("ranked", Cadence::Daily) => "top3",
        ("ranked", Cadence::Weekly(_)) => "week",
        ("missed", _) => "problem",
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
    match kind {
        "top3" => telegram::queue_top3(&conn, &run_id, cfg),
        "week" => telegram::queue_week(&conn, &run_id, cfg),
        _ => telegram::queue_problem(
            &conn,
            &run_id,
            cfg,
            &telegram::missed_run_text(run_date, cfg),
        ),
    }
}

async fn read_token(credentials: &ProviderCredentials) -> Result<String, CredentialError> {
    let credentials = credentials.clone();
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
    let token = state
        .news()
        .telegram_token(state.credentials(), clock())
        .await;
    if let Some(problem) = token_problem(&token) {
        report.telegram = Some(problem);
        return Ok(());
    }
    let token = token.unwrap_or_default();
    report.sent = telegram::send_pending(deps, &token, factory, clock)
        .await
        .inspect_err(|err| note_refused_token(state, err))?;
    if report.sent > 0 {
        state.news().token_accepted();
    }
    Ok(())
}

fn note_refused_token(state: &AppState, err: &NewsError) {
    if matches!(err, NewsError::TelegramUnauthorized) {
        state.news().token_refused();
    }
}

/// What one long-poll step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollStep {
    /// The desk is off: no request was made.
    Disabled,
    NoToken,
    BadToken,
    /// The credential store refused or failed the read.
    TokenUnreadable,
    /// Polled; this many updates were applied.
    Polled(usize),
}

/// One Telegram long poll, unless the desk is off or has no usable token.
/// Updates are applied at `clock()`.
/// The outcome is kept for `GET /api/news/status` as `telegramPoll`.
pub async fn poll_telegram_once(
    state: &AppState,
    deps: &NewsDeps,
    timeout_secs: u64,
    clock: &impl Fn() -> i64,
) -> Result<PollStep, NewsError> {
    let result = poll_step(state, deps, timeout_secs, clock).await;
    let outcome = match &result {
        Ok(PollStep::Polled(_)) => "ok",
        Ok(PollStep::Disabled) => "off",
        Ok(PollStep::NoToken) => "no-token",
        Ok(PollStep::BadToken) => "bad-token",
        Ok(PollStep::TokenUnreadable) => "token-unreadable",
        Err(err) => err.kind(),
    };
    state.news().record_poll(TelegramPoll {
        at: clock(),
        outcome,
    });
    result
}

async fn poll_step(
    state: &AppState,
    deps: &NewsDeps,
    timeout_secs: u64,
    clock: &impl Fn() -> i64,
) -> Result<PollStep, NewsError> {
    let desk = state.news().config()?;
    // One bot and one chat serve every show: poll while any show is on.
    if desk.enabled().next().is_none() {
        return Ok(PollStep::Disabled);
    }
    let token = state
        .news()
        .telegram_token(state.credentials(), clock())
        .await;
    match token_problem(&token) {
        Some("bad-token") => return Ok(PollStep::BadToken),
        Some("no-token") => return Ok(PollStep::NoToken),
        Some(_) => return Ok(PollStep::TokenUnreadable),
        None => {}
    }
    let token = token.unwrap_or_default();
    let factory = || open(state);
    let applied = telegram::poll_updates(deps, &token, &factory, &desk, timeout_secs, clock)
        .await
        .inspect_err(|err| note_refused_token(state, err))?;
    state.news().token_accepted();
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
                    PollStep::TokenUnreadable => {
                        Some("news_telegram_idle reason=token-unreadable".to_string())
                    }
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
    use crate::credentials::CredentialStore;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn backoff_doubles_from_five_seconds_to_five_minutes() {
        let waits: Vec<u64> = (1..=9).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(waits, [5, 10, 20, 40, 80, 160, 300, 300, 300]);
        assert_eq!(backoff(0), BACKOFF_FIRST);
        assert_eq!(backoff(u32::MAX), BACKOFF_MAX);
    }

    #[test]
    fn a_show_sees_only_its_own_steps() {
        use crate::news::shows::JPLAUNCH_SHOW;
        let mut report = TickReport::off(1_000);
        report.enabled = true;
        report.shows = vec![JPLAUNCH_SHOW.into()];
        report.failed("poll", &NewsError::ParseFailed);
        report.failed_for(JPLAUNCH_SHOW, "cutoff", &NewsError::Invalid("x".into()));
        report.note_cutoff(JPLAUNCH_SHOW, "draining");
        report.closed_run(JPLAUNCH_SHOW);
        assert_eq!(
            report.failed_steps,
            ["poll:parse-failed", "jplaunch-news/cutoff:invalid"]
        );
        let ai = report.for_show(AI_SHOW);
        assert!(!ai.enabled);
        assert_eq!(ai.failed_steps, ["poll:parse-failed"]);
        assert_eq!((ai.cutoff, ai.deadline_picks), (None, 0));
        let jp = report.for_show(JPLAUNCH_SHOW);
        assert!(jp.enabled);
        assert_eq!(jp.failed_steps, ["poll:parse-failed", "cutoff:invalid"]);
        assert_eq!((jp.cutoff, jp.deadline_picks), (Some("draining"), 1));
        assert_eq!(jp.polled, report.polled, "shared counts stay");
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
            role: "official".into(),
            language: "en".into(),
            capture_pages: false,
            poll_active_minutes: 10,
            poll_idle_minutes: 60,
            enabled: true,
            standalone: true,
            unconfirmed: false,
            note: None,
            kind: crate::news::sources::SourceKind::Feed,
            link_prefix: None,
            keywords: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_page_watch_source_is_polled_and_rescheduled() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("news.db");
        let mut conn = crate::db::open(&path).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let mut page = dead_source("page");
        page.kind = sources::SourceKind::PageWatch;
        page.link_prefix = Some("http://127.0.0.1:1/page".into());
        sources::seed_ai(&mut conn, &[page], &sources::SourceOverrides::default()).unwrap();
        drop(conn);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let dead = url::Url::parse("http://127.0.0.1:1/").unwrap();
        let deps = NewsDeps::for_testing(dead.clone(), dead).unwrap();
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let mut report = TickReport::off(1_000);
        poll_feeds(
            &runtime,
            &factory,
            &deps,
            &DeskConfig::disabled_default(),
            1_000,
            &mut report,
        )
        .await;
        // It was asked, it failed, and it is no longer due: a skipped page
        // source would stay due and crowd feeds out of the poll limit.
        assert_eq!((report.polled, report.poll_failures), (1, 1));
        assert!(
            sources::due(&factory().unwrap(), 1_000, 10)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn page_sources_count_toward_the_offline_stop() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("news.db");
        let mut conn = crate::db::open(&path).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        // Feeds and pages interleaved, all on a dead port.
        let specs: Vec<_> = ["a", "b", "c", "d", "e", "f"]
            .into_iter()
            .map(|id| {
                let mut spec = dead_source(id);
                if matches!(id, "b" | "d" | "f") {
                    spec.kind = sources::SourceKind::PageWatch;
                    spec.link_prefix = Some(spec.url.clone());
                }
                spec
            })
            .collect();
        sources::seed_ai(&mut conn, &specs, &sources::SourceOverrides::default()).unwrap();
        drop(conn);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let dead = url::Url::parse("http://127.0.0.1:1/").unwrap();
        let deps = NewsDeps::for_testing(dead.clone(), dead).unwrap();
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let mut report = TickReport::off(1_000);
        poll_feeds(
            &runtime,
            &factory,
            &deps,
            &DeskConfig::disabled_default(),
            1_000,
            &mut report,
        )
        .await;
        assert_eq!((report.polled, report.poll_failures), (3, 3));
        let kinds: Vec<(String, Option<String>)> = factory()
            .unwrap()
            .prepare("SELECT id, last_error_kind FROM news_sources ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        for (id, kind) in &kinds {
            let asked = matches!(id.as_str(), "a" | "b" | "c");
            assert_eq!(kind.as_deref(), asked.then_some("network"), "{id}");
        }
    }

    #[tokio::test]
    async fn three_network_failures_in_a_row_end_the_ticks_polls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("news.db");
        let mut conn = crate::db::open(&path).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let specs: Vec<_> = ["a", "b", "c", "d", "e"].map(dead_source).to_vec();
        sources::seed_ai(&mut conn, &specs, &sources::SourceOverrides::default()).unwrap();
        drop(conn);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let deps = NewsDeps::for_testing(
            url::Url::parse("http://127.0.0.1:1/").unwrap(),
            url::Url::parse("http://127.0.0.1:1/").unwrap(),
        )
        .unwrap();
        let mut report = TickReport::off(1_000);
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        poll_feeds(
            &runtime,
            &factory,
            &deps,
            &DeskConfig::disabled_default(),
            1_000,
            &mut report,
        )
        .await;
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

    /// A database whose `ids` sources are all due and never answer, with no
    /// items, and the deps that reach nothing.
    fn due_desk(dir: &Path, ids: &[&str]) -> (PathBuf, NewsDeps) {
        let path = dir.join("news.db");
        let mut conn = crate::db::open(&path).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let specs: Vec<_> = ids.iter().map(|id| dead_source(id)).collect();
        sources::seed_ai(&mut conn, &specs, &sources::SourceOverrides::default()).unwrap();
        let dead = url::Url::parse("http://127.0.0.1:1/").unwrap();
        (path, NewsDeps::for_testing(dead.clone(), dead).unwrap())
    }

    fn jst(h: u32, m: u32) -> i64 {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        schedule::cutoff_at(date, chrono::NaiveTime::from_hms_opt(h, m, 0).unwrap())
    }

    fn run_row(path: &Path) -> Option<(i64, i64)> {
        crate::db::open(path)
            .unwrap()
            .query_row(
                "SELECT cutoff_at, created_at FROM news_runs WHERE state = 'ranked'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .unwrap()
    }

    #[tokio::test]
    async fn a_late_run_ranks_after_fifteen_minutes_even_with_feeds_still_due() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &["a", "b"]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let cfg = NewsConfig::disabled_default();
        let step = |now: i64| {
            let (runtime, factory, deps, cfg) = (&runtime, &factory, &deps, &cfg);
            async move {
                let mut report = TickReport::off(now);
                cutoff_step(runtime, factory, deps, cfg, now, &mut report)
                    .await
                    .unwrap();
                report.cutoff
            }
        };
        // The server starts at 05:10 JST with feeds due: the run waits for
        // them.
        assert_eq!(step(jst(5, 10)).await, Some("draining"));
        assert_eq!(step(jst(5, 24)).await, Some("draining"));
        assert_eq!(run_row(&path), None);
        // 15 minutes after the late start it ranks, though both feeds are
        // still due, with the window ending at that moment.
        assert_eq!(
            sources::due(&factory().unwrap(), jst(5, 25), 10)
                .unwrap()
                .len(),
            2
        );
        assert_eq!(step(jst(5, 25)).await, Some("ranked"));
        assert_eq!(run_row(&path), Some((jst(5, 25) + 1, jst(5, 25))));
        assert_eq!(step(jst(5, 26)).await, None, "made once");
    }

    #[tokio::test]
    async fn a_late_run_with_nothing_due_ranks_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &[]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let mut report = TickReport::off(jst(5, 10));
        let cfg = NewsConfig::disabled_default();
        cutoff_step(&runtime, &factory, &deps, &cfg, jst(5, 10), &mut report)
            .await
            .unwrap();
        assert_eq!(report.cutoff, Some("ranked"));
        assert_eq!(run_row(&path), Some((jst(5, 10) + 1, jst(5, 10))));
    }

    #[tokio::test]
    async fn a_network_stop_ends_the_ticks_polls_but_not_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &["a", "b", "c", "d", "e"]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let cfg = NewsConfig::disabled_default();
        let mut cutoffs = Vec::new();
        for now in [jst(5, 10), jst(5, 11)] {
            let mut report = TickReport::off(now);
            poll_feeds(
                &runtime,
                &factory,
                &deps,
                &DeskConfig::disabled_default(),
                now,
                &mut report,
            )
            .await;
            cutoff_step(&runtime, &factory, &deps, &cfg, now, &mut report)
                .await
                .unwrap();
            cutoffs.push((report.polled, report.cutoff));
        }
        // Three unreachable feeds stop the first tick's polls; two are still
        // due, so the run waits. The next tick polls them and ranks.
        assert_eq!(cutoffs, [(3, Some("draining")), (2, Some("ranked"))]);
        assert_eq!(run_row(&path), Some((jst(5, 11) + 1, jst(5, 11))));
    }

    #[tokio::test]
    async fn a_wait_that_crosses_the_missed_line_still_ranks() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &["a"]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let cfg = NewsConfig::disabled_default();
        for (now, expected) in [
            (jst(11, 55), Some("draining")),
            // 12:00 JST is 8 h after the cutoff, but the run already began.
            (jst(12, 0), Some("draining")),
            (jst(12, 10), Some("ranked")),
        ] {
            let mut report = TickReport::off(now);
            cutoff_step(&runtime, &factory, &deps, &cfg, now, &mut report)
                .await
                .unwrap();
            assert_eq!(report.cutoff, expected, "at {now}");
        }
        assert_eq!(run_row(&path), Some((jst(12, 10) + 1, jst(12, 10))));
    }

    #[tokio::test]
    async fn a_late_start_does_not_outlive_its_wait() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &["a"]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let cfg = NewsConfig::disabled_default();
        // The wait begins at 11:55; the next tick comes at 12:30 (the machine
        // slept). The wait is long over, so 12:30 is past the missed line.
        for (now, expected) in [
            (jst(11, 55), Some("draining")),
            (jst(12, 30), Some("missed")),
        ] {
            let mut report = TickReport::off(now);
            cutoff_step(&runtime, &factory, &deps, &cfg, now, &mut report)
                .await
                .unwrap();
            assert_eq!(report.cutoff, expected, "at {now}");
        }
        assert_eq!(run_row(&path), None, "nothing ranked");
    }

    /// The weekly show (Fri 21:00 JST cutoff), with its row in the database.
    fn weekly_show(path: &Path) -> NewsConfig {
        crate::db::open(path)
            .unwrap()
            .execute_batch(
                "INSERT INTO news_shows(id,name,cadence) VALUES('jplaunch-news','Jplaunch News','weekly');",
            )
            .unwrap();
        let def = crate::news::shows::builtin_show(crate::news::shows::JPLAUNCH_SHOW).unwrap();
        NewsConfig::from_def(def, chrono_tz::America::Chicago)
    }

    fn jst_on(date: &str, h: u32, m: u32) -> i64 {
        let date = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
        schedule::cutoff_at(date, chrono::NaiveTime::from_hms_opt(h, m, 0).unwrap())
    }

    fn messages(path: &Path) -> Vec<(String, String)> {
        crate::db::open(path)
            .unwrap()
            .prepare("SELECT kind, body FROM news_telegram_messages ORDER BY kind")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[tokio::test]
    async fn weekly_show_ranks_at_its_cutoff_and_queues_the_week_once() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &[]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let cfg = weekly_show(&path);
        let step = |now: i64| {
            let (runtime, factory, deps, cfg) = (&runtime, &factory, &deps, &cfg);
            async move {
                let mut report = TickReport::off(now);
                cutoff_step(runtime, factory, deps, cfg, now, &mut report)
                    .await
                    .unwrap();
                report
            }
        };
        let before = step(jst_on("2026-12-11", 20, 59)).await;
        assert!(before.cutoffs.is_empty(), "{before:?}");
        let report = step(jst_on("2026-12-11", 21, 5)).await;
        assert_eq!(report.cutoff, None, "the AI show's field is the AI show's");
        assert_eq!(report.cutoffs.get("jplaunch-news").copied(), Some("ranked"));
        let row: (String, String, i64) = factory()
            .unwrap()
            .query_row(
                "SELECT show_id, run_date, cutoff_at FROM news_runs",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            row,
            (
                "jplaunch-news".into(),
                "2026-12-11".into(),
                jst_on("2026-12-11", 21, 0)
            )
        );
        let queued = messages(&path);
        assert_eq!(queued.len(), 1, "{queued:?}");
        assert_eq!(queued[0].0, "week");
        assert!(
            queued[0]
                .1
                .contains("<b>Jplaunch News</b> 今週のニュース（12月11日）"),
            "{}",
            queued[0].1
        );
        // A crash between the run and the queue heals on the next tick.
        factory()
            .unwrap()
            .execute_batch("DELETE FROM news_telegram_messages")
            .unwrap();
        assert!(step(jst_on("2026-12-11", 21, 6)).await.cutoffs.is_empty());
        assert_eq!(messages(&path).len(), 1);
        // The days after the cutoff belong to the same run: nothing repeats.
        assert!(step(jst_on("2026-12-14", 9, 0)).await.cutoffs.is_empty());
        assert_eq!(messages(&path).len(), 1);
    }

    #[tokio::test]
    async fn weekly_missed_is_recorded_only_after_a_week_of_polling() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &["a"]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let cfg = weekly_show(&path);
        let step = |now: i64| {
            let (runtime, factory, deps, cfg) = (&runtime, &factory, &deps, &cfg);
            async move {
                let mut report = TickReport::off(now);
                cutoff_step(runtime, factory, deps, cfg, now, &mut report)
                    .await
                    .unwrap();
                report.cutoffs.get("jplaunch-news").copied()
            }
        };
        // Turned on Saturday morning after the line, having read nothing.
        assert_eq!(step(jst_on("2026-12-12", 9, 30)).await, None);
        assert_eq!(
            factory()
                .unwrap()
                .query_row("SELECT count(*) FROM news_runs", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            0
        );
        // Had it polled that week (source `a` joined to it), the week is missed.
        factory()
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO news_show_sources(show_id,source_id,role,standalone,unconfirmed,enabled)
                    VALUES('jplaunch-news','a','official',1,0,1);
                 INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language)
                    VALUES('ni','a','ni','https://a.example/1','plain story',{},'en');",
                jst_on("2026-12-10", 12, 0)
            ))
            .unwrap();
        assert_eq!(step(jst_on("2026-12-12", 9, 31)).await, Some("missed"));
        assert_eq!(step(jst_on("2026-12-12", 9, 32)).await, None, "once");
        let queued = messages(&path);
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].0, "problem");
        assert!(queued[0].1.contains("12/11(金)"), "{}", queued[0].1);
        assert!(
            queued[0].1.contains("今週のランキングはありません"),
            "{}",
            queued[0].1
        );
    }

    #[tokio::test]
    async fn late_starts_are_kept_per_show() {
        let dir = tempfile::tempdir().unwrap();
        let (path, deps) = due_desk(dir.path(), &["a"]);
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let runtime = NewsRuntime::new(dir.path().join("unused.json"));
        let daily = NewsConfig::disabled_default();
        let weekly = weekly_show(&path);
        // Saturday 05:00 JST: the AI show's 04:00 cutoff and the weekly
        // show's Friday 21:00 cutoff are both late, and a feed is due.
        let mut outcomes = Vec::new();
        for now in [jst_on("2026-12-12", 5, 0), jst_on("2026-12-12", 5, 15)] {
            let mut report = TickReport::off(now);
            for cfg in [&daily, &weekly] {
                cutoff_step(&runtime, &factory, &deps, cfg, now, &mut report)
                    .await
                    .unwrap();
            }
            outcomes.push(report.cutoffs);
        }
        let both = |outcome: &'static str| {
            BTreeMap::from([
                ("jp-ai-news".to_string(), outcome),
                ("jplaunch-news".to_string(), outcome),
            ])
        };
        // Each show's wait began at 05:00 and ends 15 minutes later.
        assert_eq!(outcomes, [both("draining"), both("ranked")]);
        assert!(runtime.late_start().is_empty());
    }

    #[test]
    fn turning_a_show_off_forgets_only_its_late_start() {
        let runtime = NewsRuntime::new(PathBuf::from("unused.json"));
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        runtime.begin_late_run("jp-ai-news", date, 1);
        runtime.begin_late_run("jplaunch-news", date, 2);
        runtime.keep_late_runs_of(&[NewsConfig::disabled_default()]);
        let left: Vec<String> = runtime.late_start().keys().cloned().collect();
        assert_eq!(left, ["jp-ai-news"]);
        runtime.keep_late_runs_of(&[]);
        assert!(runtime.late_start().is_empty());
    }

    #[tokio::test]
    async fn a_desk_turned_off_mid_wait_and_on_after_noon_records_a_missed_day() {
        let dir = tempfile::tempdir().unwrap();
        let (_, credentials) = counting(None);
        let state = enabled_state(dir.path(), credentials);
        let path = dir.path().join("contentgen.sqlite3");
        sources::seed_ai(
            &mut crate::db::open(&path).unwrap(),
            &[dead_source("a")],
            &sources::SourceOverrides::default(),
        )
        .unwrap();
        let dead = url::Url::parse("http://127.0.0.1:1/").unwrap();
        let deps = NewsDeps::for_testing(dead.clone(), dead).unwrap();
        let factory = || crate::db::open(&path).map_err(|e| NewsError::Invalid(e.to_string()));
        let cfg = NewsConfig::disabled_default();
        let step = |now: i64| {
            let (state, factory, deps, cfg) = (&state, &factory, &deps, &cfg);
            async move {
                let mut report = TickReport::off(now);
                cutoff_step(state.news(), factory, deps, cfg, now, &mut report)
                    .await
                    .unwrap();
                report.cutoff
            }
        };
        assert_eq!(step(jst(11, 55)).await, Some("draining"));
        // The creator turns the desk off at 11:57: that tick does nothing.
        let config_path = dir.path().join("news-desk/config.json");
        let on = std::fs::read_to_string(&config_path).unwrap();
        std::fs::write(
            &config_path,
            on.replace("\"enabled\":true", "\"enabled\":false"),
        )
        .unwrap();
        assert!(!tick(&state, &deps, jst(11, 57)).await.unwrap().enabled);
        // Back on at 12:05, after the missed line: the day is missed.
        std::fs::write(&config_path, &on).unwrap();
        assert_eq!(step(jst(12, 5)).await, Some("missed"));
        assert_eq!(run_row(&path), None, "nothing ranked");
    }

    /// An in-memory store that counts reads and can refuse them.
    #[derive(Default)]
    struct CountingStore {
        reads: AtomicUsize,
        token: Mutex<Option<String>>,
        denied: AtomicBool,
    }

    impl CredentialStore for CountingStore {
        fn read(&self, _: ProviderId) -> Result<Option<String>, CredentialError> {
            self.reads.fetch_add(1, AtomicOrdering::SeqCst);
            if self.denied.load(AtomicOrdering::SeqCst) {
                return Err(CredentialError::Denied);
            }
            Ok(self.token.lock().unwrap().clone())
        }
        fn put(&self, _: ProviderId, key: &str) -> Result<(), CredentialError> {
            *self.token.lock().unwrap() = Some(key.to_string());
            Ok(())
        }
        fn delete(&self, _: ProviderId) -> Result<(), CredentialError> {
            *self.token.lock().unwrap() = None;
            Ok(())
        }
    }

    const GOOD_TOKEN: &str = "123456:ABCDEFGHIJKLMNOPQRSTUVWXYZabcd_-";

    fn counting(token: Option<&str>) -> (Arc<CountingStore>, ProviderCredentials) {
        let store = Arc::new(CountingStore::default());
        *store.token.lock().unwrap() = token.map(str::to_string);
        let credentials = ProviderCredentials::new(store.clone(), None);
        (store, credentials)
    }

    fn reads(store: &CountingStore) -> usize {
        store.reads.load(AtomicOrdering::SeqCst)
    }

    #[tokio::test]
    async fn the_token_is_read_at_most_every_ten_minutes() {
        let (store, credentials) = counting(Some(GOOD_TOKEN));
        let runtime = NewsRuntime::new(PathBuf::from("unused.json"));
        for now in [1_000, 1_060, 1_599] {
            assert_eq!(
                runtime.telegram_token(&credentials, now).await.unwrap(),
                GOOD_TOKEN
            );
        }
        assert_eq!(reads(&store), 1);
        runtime.telegram_token(&credentials, 1_600).await.unwrap();
        assert_eq!(reads(&store), 2, "re-read after 10 minutes");
        // A missing token is cached the same way.
        let (store, credentials) = counting(None);
        let runtime = NewsRuntime::new(PathBuf::from("unused.json"));
        for now in [0, 300, 599] {
            let token = runtime.telegram_token(&credentials, now).await;
            assert_eq!(token, Err(CredentialError::Missing));
        }
        assert_eq!(reads(&store), 1);
    }

    #[tokio::test]
    async fn a_forgotten_token_is_read_again_at_once() {
        let (store, credentials) = counting(Some(GOOD_TOKEN));
        let runtime = NewsRuntime::new(PathBuf::from("unused.json"));
        runtime.telegram_token(&credentials, 0).await.unwrap();
        credentials.delete_key(ProviderId::Telegram).unwrap();
        runtime.forget_token();
        assert_eq!(
            runtime.telegram_token(&credentials, 1).await,
            Err(CredentialError::Missing)
        );
        assert_eq!(reads(&store), 2);
    }

    #[tokio::test]
    async fn a_denied_read_waits_thirty_minutes() {
        let (store, credentials) = counting(Some(GOOD_TOKEN));
        store.denied.store(true, AtomicOrdering::SeqCst);
        let runtime = NewsRuntime::new(PathBuf::from("unused.json"));
        for now in [0, 600, 1_200, 1_799] {
            let token = runtime.telegram_token(&credentials, now).await;
            assert_eq!(token, Err(CredentialError::Denied));
        }
        assert_eq!(reads(&store), 1, "no prompt every minute after a denial");
        store.denied.store(false, AtomicOrdering::SeqCst);
        assert_eq!(
            runtime.telegram_token(&credentials, 1_800).await.unwrap(),
            GOOD_TOKEN
        );
        assert_eq!(reads(&store), 2);
    }

    /// A Bot API stub on loopback that answers every call with `status`.
    async fn bot_stub(status: u16, body: &'static str) -> url::Url {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let _ = socket.read(&mut buf).await;
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        url::Url::parse(&format!("http://{addr}/")).unwrap()
    }

    fn enabled_state(dir: &Path, credentials: ProviderCredentials) -> AppState {
        let db_path = dir.join("contentgen.sqlite3");
        let mut conn = crate::db::open(&db_path).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let config = serde_json::json!({
            "schema": "news-desk-config/v1", "enabled": true, "showName": "T",
            "creatorTimeZone": "America/Chicago", "cutoffJst": "04:00",
            "pickDeadlineJst": "06:00", "topN": 3,
            "activeWindowJst": {"start": "00:00", "end": "04:00"},
            "sources": {"disable": [], "add": []},
        });
        std::fs::create_dir_all(dir.join("news-desk")).unwrap();
        std::fs::write(dir.join("news-desk/config.json"), config.to_string()).unwrap();
        AppState::with_credentials(db_path, credentials)
    }

    #[tokio::test]
    async fn an_unauthorized_reply_makes_the_next_poll_read_the_token_again() {
        let dir = tempfile::tempdir().unwrap();
        let (store, credentials) = counting(Some(GOOD_TOKEN));
        let state = enabled_state(dir.path(), credentials);
        let base = bot_stub(
            401,
            r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
        )
        .await;
        let deps = NewsDeps::for_testing(base.clone(), base).unwrap();
        let clock = || 1_000;
        let err = poll_telegram_once(&state, &deps, 0, &clock)
            .await
            .unwrap_err();
        assert_eq!(err.kind(), "unauthorized");
        assert_eq!(reads(&store), 1);
        let _ = poll_telegram_once(&state, &deps, 0, &clock).await;
        assert_eq!(reads(&store), 2, "a 401 forgets the cached token");
    }

    #[tokio::test]
    async fn a_burst_of_unauthorized_replies_reads_the_store_at_most_twice_in_ten_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let (store, credentials) = counting(Some(GOOD_TOKEN));
        let state = enabled_state(dir.path(), credentials);
        let base = bot_stub(
            401,
            r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
        )
        .await;
        let deps = NewsDeps::for_testing(base.clone(), base).unwrap();
        // The poll loop's schedule: each failed poll waits `backoff(n)`.
        let mut now = 1_000;
        let mut failures = 0;
        while now < 1_600 {
            let err = poll_telegram_once(&state, &deps, 0, &|| now)
                .await
                .unwrap_err();
            assert_eq!(err.kind(), "unauthorized");
            failures += 1;
            now += i64::try_from(backoff(failures).as_secs()).unwrap();
        }
        assert_eq!(failures, 7, "1000, 1005, 1015, 1035, 1075, 1155, 1315");
        assert_eq!(
            reads(&store),
            2,
            "the first read and one more after the first 401"
        );
        // The ten-minute cache still applies: the token is read again then.
        let _ = poll_telegram_once(&state, &deps, 0, &|| now).await;
        assert_eq!(reads(&store), 3);
    }

    #[tokio::test]
    async fn an_accepted_poll_ends_a_run_of_unauthorized_replies() {
        let dir = tempfile::tempdir().unwrap();
        let (store, credentials) = counting(Some(GOOD_TOKEN));
        let state = enabled_state(dir.path(), credentials);
        let refused = bot_stub(
            401,
            r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
        )
        .await;
        let refused = NewsDeps::for_testing(refused.clone(), refused).unwrap();
        let accepted = bot_stub(200, r#"{"ok":true,"result":[]}"#).await;
        let accepted = NewsDeps::for_testing(accepted.clone(), accepted).unwrap();
        for (now, deps) in [
            (0, &refused),
            (5, &refused),
            (15, &accepted),
            (20, &refused),
        ] {
            let _ = poll_telegram_once(&state, deps, 0, &|| now).await;
        }
        assert_eq!(reads(&store), 2, "the 401 at 5 s is the same run");
        let _ = poll_telegram_once(&state, &refused, 0, &|| 25).await;
        assert_eq!(reads(&store), 3, "the 401 at 20 s began a new run");
    }

    #[tokio::test]
    async fn each_poll_outcome_is_recorded_for_the_status() {
        let clock = || 1_000;
        let outcome = |state: &AppState| state.news().telegram_poll().map(|p| (p.at, p.outcome));
        // Unpaired with no token, then with a malformed one: no request, but
        // the reason is kept.
        let dir = tempfile::tempdir().unwrap();
        let (_, credentials) = counting(None);
        let state = enabled_state(dir.path(), credentials.clone());
        let dead = url::Url::parse("http://127.0.0.1:1/").unwrap();
        let deps = NewsDeps::for_testing(dead.clone(), dead).unwrap();
        assert_eq!(outcome(&state), None);
        poll_telegram_once(&state, &deps, 0, &clock).await.unwrap();
        assert_eq!(outcome(&state), Some((1_000, "no-token")));
        credentials
            .put_key(ProviderId::Telegram, "123456:short")
            .unwrap();
        state.news().forget_token();
        poll_telegram_once(&state, &deps, 0, &clock).await.unwrap();
        assert_eq!(outcome(&state), Some((1_000, "bad-token")));
        credentials
            .put_key(ProviderId::Telegram, GOOD_TOKEN)
            .unwrap();
        state.news().forget_token();
        assert!(poll_telegram_once(&state, &deps, 0, &clock).await.is_err());
        assert_eq!(outcome(&state), Some((1_000, "network")));

        for (status, body, expected) in [
            (
                401,
                r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#,
                "unauthorized",
            ),
            (
                409,
                r#"{"ok":false,"error_code":409,"description":"Conflict"}"#,
                "conflict",
            ),
            (200, r#"{"ok":true,"result":[]}"#, "ok"),
        ] {
            let base = bot_stub(status, body).await;
            let deps = NewsDeps::for_testing(base.clone(), base).unwrap();
            let _ = poll_telegram_once(&state, &deps, 0, &|| 2_000).await;
            assert_eq!(outcome(&state), Some((2_000, expected)));
        }
    }

    #[tokio::test]
    async fn a_desk_with_only_the_weekly_show_on_polls_telegram() {
        let dir = tempfile::tempdir().unwrap();
        let (_, credentials) = counting(Some(GOOD_TOKEN));
        let state = enabled_state(dir.path(), credentials);
        let config = serde_json::json!({
            "schema": "news-desk-config/v2", "creatorTimeZone": "America/Chicago",
            "shows": {
                "jp-ai-news": {"enabled": false},
                "jplaunch-news": {"enabled": true},
            },
        });
        std::fs::write(dir.path().join("news-desk/config.json"), config.to_string()).unwrap();
        let base = bot_stub(200, r#"{"ok":true,"result":[]}"#).await;
        let deps = NewsDeps::for_testing(base.clone(), base).unwrap();
        let step = poll_telegram_once(&state, &deps, 0, &|| 1_000)
            .await
            .unwrap();
        assert_eq!(step, PollStep::Polled(0));
    }

    #[test]
    fn a_missing_config_reads_as_off() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = NewsRuntime::new(dir.path().join("news-desk").join("config.json"));
        assert!(!runtime.config().unwrap().show(AI_SHOW).unwrap().enabled);
        std::fs::create_dir_all(dir.path().join("news-desk")).unwrap();
        std::fs::write(runtime.config_path(), "{not json").unwrap();
        let err = runtime.config().unwrap_err();
        assert_eq!(err.kind(), "config");
    }
}
