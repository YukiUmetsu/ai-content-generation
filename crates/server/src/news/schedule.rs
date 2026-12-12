//! When a show's JST cutoff run happens: daily, or weekly on one weekday.
//! Pure functions of the clock.
//!
//! The schedule anchors to Asia/Tokyo (fixed +09:00). The creator's own zone
//! is used only to show times.

use chrono::{DateTime, Datelike, Days, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::{Asia::Tokyo, Tz};

use super::config::{Cadence, NewsConfig};

/// A run this long after the cutoff or less is on time: a tick that ran long
/// (slow feeds and pages) is not a stopped server.
pub const LATE_GRACE_SECONDS: i64 = 15 * 60;
/// A late run waits at most this long, from the tick that first found it
/// late, for the feeds that are due to be polled.
pub const LATE_DRAIN_SECONDS: i64 = 15 * 60;
/// Time to pick for a run made after the configured pick deadline.
const LATE_PICK_SECONDS: i64 = 2 * 3600;
/// The least time to pick for a run made before the configured deadline.
const MIN_PICK_SECONDS: i64 = 30 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutoffAction {
    Wait,
    Run { run_date: NaiveDate, cutoff_at: i64 },
    Missed { run_date: NaiveDate },
}

/// The JST calendar date of `now`. An out-of-range timestamp reads as the epoch date.
pub fn jst_date(now: i64) -> NaiveDate {
    DateTime::from_timestamp(now, 0)
        .unwrap_or_default()
        .with_timezone(&Tokyo)
        .date_naive()
}

/// Epoch seconds of `t` JST on `date`.
pub fn cutoff_at(date: NaiveDate, t: NaiveTime) -> i64 {
    // Tokyo has no DST, so the local time always maps to one instant.
    Tokyo
        .from_local_datetime(&date.and_time(t))
        .earliest()
        .map_or_else(
            || {
                date.and_time(t)
                    .and_utc()
                    .timestamp()
                    .saturating_sub(9 * 3600)
            },
            |dt| dt.timestamp(),
        )
}

/// The run date `now` belongs to: today in JST for a daily show; for a
/// weekly show, the latest date on or before today (JST) that falls on the
/// cutoff weekday, so the days after a cutoff belong to its run.
pub fn run_date_for(now: i64, cfg: &NewsConfig) -> NaiveDate {
    let today = jst_date(now);
    match cfg.cadence {
        Cadence::Daily => today,
        Cadence::Weekly(day) => {
            let back =
                (7 + today.weekday().num_days_from_monday() - day.num_days_from_monday()) % 7;
            today
                .checked_sub_days(Days::new(u64::from(back)))
                .unwrap_or(today)
        }
    }
}

/// `existing` is the state of the run for `run_date_for(now)`, if there is
/// one. Past the late-start line a weekly show records a missed run only
/// when `polled_before_cutoff` (it read items in the week before the
/// cutoff); a show turned on after the cutoff has nothing to report and
/// waits for its next one. A daily show ignores the flag.
pub fn cutoff_action(
    now: i64,
    cfg: &NewsConfig,
    existing: Option<&str>,
    polled_before_cutoff: bool,
) -> CutoffAction {
    if existing.is_some() {
        return CutoffAction::Wait;
    }
    let run_date = run_date_for(now, cfg);
    let cutoff = cutoff_at(run_date, cfg.cutoff_jst);
    if now < cutoff {
        CutoffAction::Wait
    } else if now < cutoff.saturating_add(cfg.cadence.late_start_seconds()) {
        // A late run ranks up to the moment it runs: the worker first polls
        // the due feeds (see `late_wait_over`), and what the night brought
        // counts for this run. The window is half-open, so it ends one
        // second after `now`.
        let on_time = now <= cutoff.saturating_add(LATE_GRACE_SECONDS);
        CutoffAction::Run {
            run_date,
            cutoff_at: if on_time {
                cutoff
            } else {
                now.saturating_add(1)
            },
        }
    } else if cfg.cadence == Cadence::Daily || polled_before_cutoff {
        CutoffAction::Missed { run_date }
    } else {
        CutoffAction::Wait
    }
}

/// Whether a late run that began waiting at `started` ranks at `now`: once
/// no feed is due, or `LATE_DRAIN_SECONDS` after it began, whichever is
/// first.
pub fn late_wait_over(started: i64, now: i64, feeds_due: bool) -> bool {
    !feeds_due || now >= started.saturating_add(LATE_DRAIN_SECONDS)
}

/// How long after the wait ends the tick that ends it may come: ticks run
/// about a minute apart, so the first tick at or after the end can land a
/// little past it.
const LATE_RANK_SLACK_SECONDS: i64 = 2 * 60;

/// Whether a late run that began waiting at `started` may still run at `now`
/// although `now` is past the missed line: only within its wait, plus a
/// tick's slack.
pub fn late_wait_open(started: i64, now: i64) -> bool {
    now < started
        .saturating_add(LATE_DRAIN_SECONDS)
        .saturating_add(LATE_RANK_SLACK_SECONDS)
}

/// The pick deadline of a run for `run_date` created at `created_at`. The
/// configured deadline is the first `pick_deadline_jst` strictly after the
/// run's scheduled cutoff (the same day for the daily show, the next morning
/// for the weekly one). A run made before it gets the later of that and
/// `MIN_PICK_SECONDS` after the run; a weekly run that started late gets at
/// least `LATE_PICK_SECONDS`, as it has seven stories to choose from. A run
/// made at or after the configured deadline (a late start) gets
/// `LATE_PICK_SECONDS` after the run, so the buttons work and the message
/// tells the truth.
pub fn pick_deadline(created_at: i64, cfg: &NewsConfig, run_date: NaiveDate) -> i64 {
    let cutoff = cutoff_at(run_date, cfg.cutoff_jst);
    let mut configured = cutoff_at(run_date, cfg.pick_deadline_jst);
    if configured <= cutoff {
        let next = run_date.succ_opt().unwrap_or(run_date);
        configured = cutoff_at(next, cfg.pick_deadline_jst);
    }
    if created_at >= configured {
        return created_at.saturating_add(LATE_PICK_SECONDS);
    }
    let started_late = created_at > cutoff.saturating_add(LATE_GRACE_SECONDS);
    let least = match cfg.cadence {
        Cadence::Weekly(_) if started_late => LATE_PICK_SECONDS,
        _ => MIN_PICK_SECONDS,
    };
    configured.max(created_at.saturating_add(least))
}

/// Whether a run's window end is later than the configured cutoff, which
/// `cutoff_action` sets only for a late start.
pub fn ran_late(run_cutoff_at: i64, cfg: &NewsConfig, run_date: NaiveDate) -> bool {
    run_cutoff_at > cutoff_at(run_date, cfg.cutoff_jst)
}

/// `"14:10 CST"`: 24-hour time and the zone abbreviation.
pub fn creator_time(ts: i64, tz: Tz) -> String {
    DateTime::from_timestamp(ts, 0)
        .unwrap_or_default()
        .with_timezone(&tz)
        .format("%H:%M %Z")
        .to_string()
}

/// `"12/10 15:00 CST"`: month/day, 24-hour time and the zone abbreviation.
pub fn creator_local(ts: i64, tz: Tz) -> String {
    DateTime::from_timestamp(ts, 0)
        .unwrap_or_default()
        .with_timezone(&tz)
        .format("%m/%d %H:%M %Z")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::news::config::{Cadence, NewsConfig};
    use chrono::{Datelike, Weekday};

    fn jst(date: &str, hm: &str) -> i64 {
        let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
        let t = NaiveTime::parse_from_str(hm, "%H:%M").unwrap();
        cutoff_at(d, t)
    }

    #[test]
    fn late_start_runs_once_and_ranks_up_to_the_run_time() {
        let cfg = NewsConfig::disabled_default();
        let now = jst("2026-12-11", "05:10");
        assert_eq!(
            cutoff_action(now, &cfg, None, true),
            CutoffAction::Run {
                run_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                cutoff_at: now + 1,
            }
        );
        assert_eq!(
            cutoff_action(now, &cfg, Some("ranked"), true),
            CutoffAction::Wait
        );
    }

    #[test]
    fn a_run_within_the_grace_keeps_the_scheduled_cutoff() {
        let cfg = NewsConfig::disabled_default();
        let four = jst("2026-12-11", "04:00");
        for now in [four, four + 60, four + LATE_GRACE_SECONDS] {
            assert_eq!(
                cutoff_action(now, &cfg, None, true),
                CutoffAction::Run {
                    run_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                    cutoff_at: four,
                }
            );
        }
        let late = four + LATE_GRACE_SECONDS + 1;
        assert_eq!(
            cutoff_action(late, &cfg, None, true),
            CutoffAction::Run {
                run_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                cutoff_at: late + 1,
            }
        );
    }

    #[test]
    fn a_late_wait_stays_open_for_its_fifteen_minutes_and_a_tick() {
        let started = jst("2026-12-11", "11:55");
        assert!(late_wait_open(started, started + LATE_DRAIN_SECONDS));
        // The tick that ends the wait may land a minute late.
        assert!(late_wait_open(started, started + LATE_DRAIN_SECONDS + 61));
        assert!(!late_wait_open(started, started + LATE_DRAIN_SECONDS + 120));
        assert!(!late_wait_open(started, jst("2026-12-11", "12:30")));
    }

    #[test]
    fn before_cutoff_waits() {
        let cfg = NewsConfig::disabled_default();
        assert_eq!(
            cutoff_action(jst("2026-12-11", "03:59"), &cfg, None, true),
            CutoffAction::Wait
        );
    }

    #[test]
    fn start_after_window_is_missed() {
        let cfg = NewsConfig::disabled_default();
        assert_eq!(
            cutoff_action(jst("2026-12-11", "13:00"), &cfg, None, true),
            CutoffAction::Missed {
                run_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
            }
        );
        // Exactly 8 h after the cutoff is already too late; one second before is not.
        let edge = jst("2026-12-11", "12:00");
        assert!(matches!(
            cutoff_action(edge, &cfg, None, true),
            CutoffAction::Missed { .. }
        ));
        assert!(matches!(
            cutoff_action(edge - 1, &cfg, None, true),
            CutoffAction::Run { .. }
        ));
        assert_eq!(
            cutoff_action(jst("2026-12-11", "13:00"), &cfg, Some("missed"), true),
            CutoffAction::Wait
        );
    }

    #[test]
    fn jst_date_rolls_at_jst_midnight() {
        let before = jst("2026-12-10", "23:59");
        let after = jst("2026-12-11", "00:00");
        assert_eq!(jst_date(before).to_string(), "2026-12-10");
        assert_eq!(jst_date(after).to_string(), "2026-12-11");
        assert_eq!(jst_date(i64::MAX).to_string(), "1970-01-01");
    }

    #[test]
    fn a_run_after_the_pick_deadline_gets_two_hours() {
        let cfg = NewsConfig::disabled_default();
        let date = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let at = |hm| jst("2026-12-11", hm);
        assert_eq!(pick_deadline(at("04:00"), &cfg, date), at("06:00"));
        assert_eq!(pick_deadline(at("06:00"), &cfg, date), at("08:00"));
        assert_eq!(pick_deadline(at("07:00"), &cfg, date), at("09:00"));
    }

    #[test]
    fn a_run_just_before_the_pick_deadline_gets_thirty_minutes() {
        let cfg = NewsConfig::disabled_default();
        let date = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let at = |hm| jst("2026-12-11", hm);
        assert_eq!(pick_deadline(at("05:30"), &cfg, date), at("06:00"));
        assert_eq!(pick_deadline(at("05:31"), &cfg, date), at("06:01"));
        assert_eq!(pick_deadline(at("05:50"), &cfg, date), at("06:20"));
        assert_eq!(pick_deadline(at("05:59"), &cfg, date), at("06:29"));
    }

    /// The weekly show: Fri 21:00 JST cutoff, Sat 09:00 JST pick deadline.
    fn weekly() -> NewsConfig {
        let def = crate::news::shows::builtin_show(crate::news::shows::JPLAUNCH_SHOW).unwrap();
        let cfg = NewsConfig::from_def(def, chrono_tz::America::Chicago);
        assert_eq!(cfg.cadence, Cadence::Weekly(Weekday::Fri));
        assert_eq!(cfg.cutoff_jst, NaiveTime::from_hms_opt(21, 0, 0).unwrap());
        assert_eq!(
            cfg.pick_deadline_jst,
            NaiveTime::from_hms_opt(9, 0, 0).unwrap()
        );
        cfg
    }

    fn day(date: &str) -> NaiveDate {
        NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn weekly_run_date_is_the_last_cutoff_weekday() {
        let cfg = weekly();
        assert_eq!(day("2026-12-11").weekday(), Weekday::Fri);
        assert_eq!(
            run_date_for(jst("2026-12-12", "10:00"), &cfg),
            day("2026-12-11")
        );
        assert_eq!(
            run_date_for(jst("2026-12-11", "20:00"), &cfg),
            day("2026-12-11")
        );
        assert_eq!(
            run_date_for(jst("2026-12-17", "12:00"), &cfg),
            day("2026-12-11")
        );
        assert_eq!(
            run_date_for(jst("2026-12-18", "00:00"), &cfg),
            day("2026-12-18")
        );
        // A daily show's run date is today in JST.
        let daily = NewsConfig::disabled_default();
        assert_eq!(
            run_date_for(jst("2026-12-12", "10:00"), &daily),
            day("2026-12-12")
        );
    }

    #[test]
    fn weekly_cutoff_runs_on_time_late_and_missed() {
        let cfg = weekly();
        let run_date = day("2026-12-11");
        let cutoff = jst("2026-12-11", "21:00");
        assert_eq!(
            cutoff_action(jst("2026-12-11", "21:05"), &cfg, None, true),
            CutoffAction::Run {
                run_date,
                cutoff_at: cutoff
            }
        );
        let late = jst("2026-12-12", "05:00");
        assert_eq!(
            cutoff_action(late, &cfg, None, true),
            CutoffAction::Run {
                run_date,
                cutoff_at: late + 1
            }
        );
        assert_eq!(
            cutoff_action(jst("2026-12-12", "09:01"), &cfg, None, true),
            CutoffAction::Missed { run_date }
        );
        // 12 h after the cutoff is already missed; one second before is late.
        let edge = jst("2026-12-12", "09:00");
        assert_eq!(
            cutoff_action(edge, &cfg, None, true),
            CutoffAction::Missed { run_date }
        );
        assert!(matches!(
            cutoff_action(edge - 1, &cfg, None, true),
            CutoffAction::Run { .. }
        ));
        assert_eq!(
            cutoff_action(jst("2026-12-11", "20:59"), &cfg, None, true),
            CutoffAction::Wait
        );
        assert_eq!(
            cutoff_action(jst("2026-12-11", "21:05"), &cfg, Some("ranked"), true),
            CutoffAction::Wait
        );
    }

    #[test]
    fn weekly_missed_only_after_polling() {
        let cfg = weekly();
        assert_eq!(
            cutoff_action(jst("2026-12-12", "09:01"), &cfg, None, false),
            CutoffAction::Wait
        );
        assert_eq!(
            cutoff_action(jst("2026-12-16", "12:00"), &cfg, None, false),
            CutoffAction::Wait
        );
        // The flag does not hold back a run within the late window.
        assert!(matches!(
            cutoff_action(jst("2026-12-12", "05:00"), &cfg, None, false),
            CutoffAction::Run { .. }
        ));
    }

    #[test]
    fn daily_ignores_the_polled_flag() {
        let cfg = NewsConfig::disabled_default();
        assert_eq!(
            cutoff_action(jst("2026-12-11", "13:00"), &cfg, None, false),
            CutoffAction::Missed {
                run_date: day("2026-12-11")
            }
        );
    }

    #[test]
    fn weekly_pick_deadline_is_saturday_nine() {
        let cfg = weekly();
        let run_date = day("2026-12-11");
        assert_eq!(
            pick_deadline(jst("2026-12-11", "21:01"), &cfg, run_date),
            jst("2026-12-12", "09:00")
        );
        assert_eq!(
            pick_deadline(jst("2026-12-12", "08:50"), &cfg, run_date),
            jst("2026-12-12", "10:50")
        );
        // A late start long before the deadline keeps the configured one.
        assert_eq!(
            pick_deadline(jst("2026-12-12", "02:00"), &cfg, run_date),
            jst("2026-12-12", "09:00")
        );
        // A run made after the deadline (a wait that crossed it) gets 2 h.
        assert_eq!(
            pick_deadline(jst("2026-12-12", "09:05"), &cfg, run_date),
            jst("2026-12-12", "11:05")
        );
    }

    #[test]
    fn cadence_windows() {
        let weekly = Cadence::Weekly(Weekday::Fri);
        assert_eq!(Cadence::Daily.late_start_seconds(), 8 * 3600);
        assert_eq!(weekly.late_start_seconds(), 12 * 3600);
        assert_eq!(Cadence::Daily.first_window_seconds(), 24 * 3600);
        assert_eq!(weekly.first_window_seconds(), 7 * 24 * 3600);
        assert_eq!(Cadence::Daily.lookback_seconds(), 72 * 3600);
        assert_eq!(weekly.lookback_seconds(), 10 * 24 * 3600);
    }

    #[test]
    fn cutoff_and_deadline_in_creator_time() {
        let tz = chrono_tz::America::Chicago;
        let d = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let four = NaiveTime::from_hms_opt(4, 0, 0).unwrap();
        assert_eq!(creator_local(cutoff_at(d, four), tz), "12/10 13:00 CST");
        let d = NaiveDate::from_ymd_opt(2026, 7, 15).unwrap();
        assert_eq!(creator_local(cutoff_at(d, four), tz), "07/14 14:00 CDT");
        let six = NaiveTime::from_hms_opt(6, 0, 0).unwrap();
        assert_eq!(creator_local(cutoff_at(d, six), tz), "07/14 16:00 CDT");
    }
}
