//! When the daily JST cutoff run happens. Pure functions of the clock.
//!
//! The schedule anchors to Asia/Tokyo (fixed +09:00). The creator's own zone
//! is used only to show times.

use chrono::{DateTime, NaiveDate, NaiveTime, TimeZone};
use chrono_tz::{Asia::Tokyo, Tz};

use super::config::NewsConfig;

/// A start later than this after the cutoff records a missed run instead.
const LATE_START_SECONDS: i64 = 8 * 3600;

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
        CutoffAction::Run {
            jst_date: today,
            cutoff_at: cutoff,
        }
    } else {
        CutoffAction::Missed { jst_date: today }
    }
}

/// True from the pick deadline on the run's JST date.
pub fn deadline_due(now: i64, cfg: &NewsConfig, run_date: NaiveDate) -> bool {
    now >= cutoff_at(run_date, cfg.pick_deadline_jst)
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
    fn late_start_runs_once() {
        let cfg = NewsConfig::disabled_default();
        let now = jst("2026-12-11", "05:10");
        assert_eq!(
            cutoff_action(now, &cfg, None),
            CutoffAction::Run {
                jst_date: NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                cutoff_at: jst("2026-12-11", "04:00"),
            }
        );
        assert_eq!(cutoff_action(now, &cfg, Some("ranked")), CutoffAction::Wait);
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
    fn deadline_is_due_at_the_pick_deadline() {
        let cfg = NewsConfig::disabled_default();
        let date = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        assert!(!deadline_due(jst("2026-12-11", "05:59"), &cfg, date));
        assert!(deadline_due(jst("2026-12-11", "06:00"), &cfg, date));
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
