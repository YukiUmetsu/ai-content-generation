//! When the daily JST cutoff run happens. Pure functions of the clock.
//!
//! The schedule anchors to Asia/Tokyo (fixed +09:00). The creator's own zone
//! is used only to show times.

use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::{Asia::Tokyo, Tz};

use super::config::NewsConfig;

/// A start later than this after the cutoff records a missed run instead.
const LATE_START_SECONDS: i64 = 8 * 3600;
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
    Run { jst_date: NaiveDate, cutoff_at: i64 },
    Missed { jst_date: NaiveDate },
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

/// `existing` is the state of today's run, if there is one.
pub fn cutoff_action(now: i64, cfg: &NewsConfig, existing: Option<&str>) -> CutoffAction {
    if existing.is_some() {
        return CutoffAction::Wait;
    }
    let today = jst_date(now);
    let cutoff = cutoff_at(today, cfg.cutoff_jst);
    if now < cutoff {
        CutoffAction::Wait
    } else if now < cutoff.saturating_add(LATE_START_SECONDS) {
        // A late run ranks up to the moment it runs: the worker first polls
        // the due feeds (see `late_wait_over`), and what the night brought
        // counts today. The window is half-open, so it ends one second after
        // `now`.
        let on_time = now <= cutoff.saturating_add(LATE_GRACE_SECONDS);
        CutoffAction::Run {
            jst_date: today,
            cutoff_at: if on_time {
                cutoff
            } else {
                now.saturating_add(1)
            },
        }
    } else {
        CutoffAction::Missed { jst_date: today }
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

/// The pick deadline of a run for `run_date` created at `created_at`: the
/// later of the configured deadline and `MIN_PICK_SECONDS` after the run, or
/// for a run made at or after the configured deadline (a late start),
/// `LATE_PICK_SECONDS` after the run, so the buttons work and the message
/// tells the truth.
pub fn pick_deadline(created_at: i64, cfg: &NewsConfig, run_date: NaiveDate) -> i64 {
    let configured = cutoff_at(run_date, cfg.pick_deadline_jst);
    if created_at < configured {
        configured.max(created_at.saturating_add(MIN_PICK_SECONDS))
    } else {
        created_at.saturating_add(LATE_PICK_SECONDS)
    }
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
    use crate::news::config::NewsConfig;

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
            cutoff_action(now, &cfg, None),
            CutoffAction::Run {
                jst_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                cutoff_at: now + 1,
            }
        );
        assert_eq!(cutoff_action(now, &cfg, Some("ranked")), CutoffAction::Wait);
    }

    #[test]
    fn a_run_within_the_grace_keeps_the_scheduled_cutoff() {
        let cfg = NewsConfig::disabled_default();
        let four = jst("2026-12-11", "04:00");
        for now in [four, four + 60, four + LATE_GRACE_SECONDS] {
            assert_eq!(
                cutoff_action(now, &cfg, None),
                CutoffAction::Run {
                    jst_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                    cutoff_at: four,
                }
            );
        }
        let late = four + LATE_GRACE_SECONDS + 1;
        assert_eq!(
            cutoff_action(late, &cfg, None),
            CutoffAction::Run {
                jst_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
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
            cutoff_action(jst("2026-12-11", "03:59"), &cfg, None),
            CutoffAction::Wait
        );
    }

    #[test]
    fn start_after_window_is_missed() {
        let cfg = NewsConfig::disabled_default();
        assert_eq!(
            cutoff_action(jst("2026-12-11", "13:00"), &cfg, None),
            CutoffAction::Missed {
                jst_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
            }
        );
        // Exactly 8 h after the cutoff is already too late; one second before is not.
        let edge = jst("2026-12-11", "12:00");
        assert!(matches!(
            cutoff_action(edge, &cfg, None),
            CutoffAction::Missed { .. }
        ));
        assert!(matches!(
            cutoff_action(edge - 1, &cfg, None),
            CutoffAction::Run { .. }
        ));
        assert_eq!(
            cutoff_action(jst("2026-12-11", "13:00"), &cfg, Some("missed")),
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
