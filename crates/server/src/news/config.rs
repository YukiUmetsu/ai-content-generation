//! News desk configuration file: `news-desk-config/v2` (one entry per show)
//! and the older `news-desk-config/v1`, which loads as the AI show.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{NaiveTime, Weekday};
use chrono_tz::Tz;
use serde::Deserialize;

use super::shows::{self, AI_SHOW, CadenceSpec, ShowDef, WEEKLY_TOP_N_MIN};
use super::sources::SourceOverrides;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read news desk config: {0}")]
    Io(#[from] std::io::Error),
    #[error("news desk config is not valid: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("news desk config rejected: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    Daily,
    /// The weekday of the cutoff.
    Weekly(Weekday),
}

impl Cadence {
    /// How old an entry may be at first sight and still be news: a day's
    /// worth for a daily show, a week's for a weekly one (the Mac may have
    /// been off for days).
    pub fn backlog_seconds(self) -> i64 {
        match self {
            Cadence::Daily => 48 * 3600,
            Cadence::Weekly(_) => 7 * 24 * 3600,
        }
    }

    /// How long after the cutoff a start still runs it (late) rather than
    /// recording it missed.
    pub fn late_start_seconds(self) -> i64 {
        match self {
            Cadence::Daily => 8 * 3600,
            Cadence::Weekly(_) => 12 * 3600,
        }
    }

    /// The window of a show's first run, with no earlier run to start from.
    pub fn first_window_seconds(self) -> i64 {
        match self {
            Cadence::Daily => 24 * 3600,
            Cadence::Weekly(_) => 7 * 24 * 3600,
        }
    }

    /// Items first seen longer than this before the cutoff are not read, and
    /// stories shown that long ago no longer count as shown.
    pub fn lookback_seconds(self) -> i64 {
        match self {
            Cadence::Daily => 72 * 3600,
            Cadence::Weekly(_) => 10 * 24 * 3600,
        }
    }
}

/// One show's settings: the show file's defaults with the creator's changes.
#[derive(Debug, Clone, PartialEq)]
pub struct NewsConfig {
    pub id: String,
    pub enabled: bool,
    pub show_name: String,
    pub creator_time_zone: Tz,
    pub cadence: Cadence,
    pub cutoff_jst: NaiveTime,
    pub pick_deadline_jst: NaiveTime,
    pub top_n: u8,
    pub active_window_jst: Option<(NaiveTime, NaiveTime)>,
    pub sources: SourceOverrides,
    pub def: Arc<ShowDef>,
}

impl NewsConfig {
    /// A show off, with its file's defaults and nothing overridden.
    pub fn from_def(def: &Arc<ShowDef>, creator_time_zone: Tz) -> Self {
        let defaults = &def.defaults;
        Self {
            id: def.id.clone(),
            enabled: false,
            show_name: def.name.clone(),
            creator_time_zone,
            cadence: match def.cadence {
                CadenceSpec::Daily => Cadence::Daily,
                CadenceSpec::Weekly => {
                    Cadence::Weekly(defaults.cutoff_weekday.unwrap_or(Weekday::Fri))
                }
            },
            cutoff_jst: defaults.cutoff_jst,
            pick_deadline_jst: defaults.pick_deadline_jst,
            top_n: defaults.top_n,
            active_window_jst: defaults.active_window_jst,
            sources: SourceOverrides::default(),
            def: Arc::clone(def),
        }
    }

    /// The AI show, off. What a missing file means for it.
    pub fn disabled_default() -> Self {
        let def = shows::builtin_show(AI_SHOW).expect("the AI show is built in");
        Self::from_def(def, chrono_tz::America::Chicago)
    }
}

/// Every show's settings.
#[derive(Debug, Clone, PartialEq)]
pub struct DeskConfig {
    pub creator_time_zone: Tz,
    pub shows: Vec<NewsConfig>,
}

impl DeskConfig {
    /// What a missing file means: every show is off and nothing external is called.
    pub fn disabled_default() -> Self {
        let creator_time_zone = chrono_tz::America::Chicago;
        Self {
            creator_time_zone,
            shows: shows::builtin()
                .iter()
                .map(|def| NewsConfig::from_def(def, creator_time_zone))
                .collect(),
        }
    }

    pub fn show(&self, id: &str) -> Option<&NewsConfig> {
        self.shows.iter().find(|show| show.id == id)
    }

    pub fn enabled(&self) -> impl Iterator<Item = &NewsConfig> {
        self.shows.iter().filter(|show| show.enabled)
    }

    /// The primary domains of the named shows: the union, sorted, without repeats.
    pub fn primary_domains_for(&self, show_ids: &[String]) -> Vec<String> {
        let mut domains: Vec<String> = self
            .shows
            .iter()
            .filter(|show| show_ids.contains(&show.id))
            .flat_map(|show| show.def.primary_domains.iter().cloned())
            .collect();
        domains.sort();
        domains.dedup();
        domains
    }
}

/// `CONTENTGEN_NEWS_CONFIG` if set, otherwise `default_config_path`.
pub fn config_path(db_path: &Path) -> PathBuf {
    if let Some(path) = std::env::var_os("CONTENTGEN_NEWS_CONFIG").filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    default_config_path(db_path)
}

/// `<db dir>/news-desk/config.json`, ignoring the environment.
pub fn default_config_path(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join("news-desk")
        .join("config.json")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawV1 {
    #[allow(dead_code)]
    schema: String,
    enabled: bool,
    show_name: String,
    creator_time_zone: String,
    cutoff_jst: String,
    pick_deadline_jst: String,
    top_n: u8,
    active_window_jst: RawWindow,
    #[serde(default)]
    sources: SourceOverrides,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawV2 {
    #[allow(dead_code)]
    schema: String,
    creator_time_zone: String,
    #[serde(default)]
    shows: BTreeMap<String, RawShow>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawShow {
    #[serde(default)]
    enabled: bool,
    show_name: Option<String>,
    cutoff_weekday: Option<String>,
    cutoff_jst: Option<String>,
    pick_deadline_jst: Option<String>,
    top_n: Option<u8>,
    active_window_jst: Option<RawWindow>,
    #[serde(default)]
    sources: SourceOverrides,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWindow {
    start: String,
    end: String,
}

fn parse_time(field: &str, text: &str) -> Result<NaiveTime, ConfigError> {
    shows::parse_hhmm(text)
        .ok_or_else(|| ConfigError::Invalid(format!("{field} must be HH:MM, got {text:?}")))
}

fn parse_zone(text: &str) -> Result<Tz, ConfigError> {
    text.parse()
        .map_err(|_| ConfigError::Invalid(format!("unknown time zone {text:?}")))
}

fn parse_window(raw: &RawWindow) -> Result<(NaiveTime, NaiveTime), ConfigError> {
    Ok((
        parse_time("activeWindowJst.start", &raw.start)?,
        parse_time("activeWindowJst.end", &raw.end)?,
    ))
}

/// Read the config. A missing file is the disabled default; an unreadable or
/// invalid one is an error so a typo never silently turns a show on or off.
pub fn load(path: &Path) -> Result<DeskConfig, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(DeskConfig::disabled_default());
        }
        Err(error) => return Err(error.into()),
    };
    let value: serde_json::Value = serde_json::from_str(&text)?;
    let desk = match value.get("schema").and_then(|s| s.as_str()) {
        Some("news-desk-config/v1") => from_v1(serde_json::from_value(value)?)?,
        Some("news-desk-config/v2") => from_v2(serde_json::from_value(value)?)?,
        other => {
            return Err(ConfigError::Invalid(format!(
                "unsupported schema {other:?}"
            )));
        }
    };
    check_added_sources(&desk)?;
    Ok(desk)
}

fn from_v1(raw: RawV1) -> Result<DeskConfig, ConfigError> {
    let creator_time_zone = parse_zone(&raw.creator_time_zone)?;
    let mut desk = DeskConfig {
        creator_time_zone,
        shows: DeskConfig::disabled_default()
            .shows
            .into_iter()
            .map(|mut show| {
                show.creator_time_zone = creator_time_zone;
                show
            })
            .collect(),
    };
    let ai = desk
        .shows
        .iter_mut()
        .find(|show| show.id == AI_SHOW)
        .expect("the AI show is built in");
    ai.enabled = raw.enabled;
    ai.show_name = raw.show_name;
    ai.cutoff_jst = parse_time("cutoffJst", &raw.cutoff_jst)?;
    ai.pick_deadline_jst = parse_time("pickDeadlineJst", &raw.pick_deadline_jst)?;
    ai.top_n = raw.top_n;
    ai.active_window_jst = Some(parse_window(&raw.active_window_jst)?);
    ai.sources = raw.sources;
    check_show(ai)?;
    Ok(desk)
}

fn from_v2(raw: RawV2) -> Result<DeskConfig, ConfigError> {
    let creator_time_zone = parse_zone(&raw.creator_time_zone)?;
    if let Some(id) = raw
        .shows
        .keys()
        .find(|id| shows::builtin_show(id).is_none())
    {
        return Err(ConfigError::Invalid(format!("unknown show {id:?}")));
    }
    let mut shows_out = Vec::new();
    for def in shows::builtin() {
        let mut show = NewsConfig::from_def(def, creator_time_zone);
        if let Some(raw_show) = raw.shows.get(&def.id) {
            show.enabled = raw_show.enabled;
            if let Some(name) = &raw_show.show_name {
                show.show_name = name.clone();
            }
            if let Some(weekday) = &raw_show.cutoff_weekday {
                if def.cadence == CadenceSpec::Daily {
                    return Err(ConfigError::Invalid(format!(
                        "{}: cutoffWeekday belongs to a weekly show",
                        def.id
                    )));
                }
                let weekday = shows::parse_weekday(weekday).ok_or_else(|| {
                    ConfigError::Invalid(format!("cutoffWeekday {weekday:?} is not a weekday"))
                })?;
                show.cadence = Cadence::Weekly(weekday);
            }
            if let Some(text) = &raw_show.cutoff_jst {
                show.cutoff_jst = parse_time("cutoffJst", text)?;
            }
            if let Some(text) = &raw_show.pick_deadline_jst {
                show.pick_deadline_jst = parse_time("pickDeadlineJst", text)?;
            }
            if let Some(top_n) = raw_show.top_n {
                show.top_n = top_n;
            }
            if let Some(window) = &raw_show.active_window_jst {
                show.active_window_jst = Some(parse_window(window)?);
            }
            show.sources = raw_show.sources.clone();
        }
        check_show(&show)?;
        shows_out.push(show);
    }
    Ok(DeskConfig {
        creator_time_zone,
        shows: shows_out,
    })
}

fn check_show(show: &NewsConfig) -> Result<(), ConfigError> {
    let id = &show.id;
    match show.cadence {
        Cadence::Daily => {
            if !(1..=5).contains(&show.top_n) {
                return Err(ConfigError::Invalid(format!("{id}: topN must be 1 to 5")));
            }
            if show.pick_deadline_jst <= show.cutoff_jst {
                return Err(ConfigError::Invalid(format!(
                    "{id}: pickDeadlineJst must be later than cutoffJst"
                )));
            }
        }
        Cadence::Weekly(_) => {
            if !(WEEKLY_TOP_N_MIN..=9).contains(&show.top_n) {
                return Err(ConfigError::Invalid(format!(
                    "{id}: topN must be {WEEKLY_TOP_N_MIN} to 9"
                )));
            }
        }
    }
    for source in &show.sources.add {
        if !show.def.roles.contains(&source.role) {
            return Err(ConfigError::Invalid(format!(
                "{id}: added source {:?} has the undeclared role {:?}",
                source.id, source.role
            )));
        }
    }
    Ok(())
}

/// The sources a creator adds pass the built-in files' own checks (a watched
/// page needs a `linkPrefix` on its own host) and must agree with the
/// built-in ones wherever a source id is shared between shows.
fn check_added_sources(desk: &DeskConfig) -> Result<(), ConfigError> {
    let merged: Vec<ShowDef> = desk
        .shows
        .iter()
        .map(|show| {
            let mut def = (*show.def).clone();
            for added in &show.sources.add {
                match def.sources.iter().position(|s| s.id == added.id) {
                    Some(index) => def.sources[index] = added.clone(),
                    None => def.sources.push(added.clone()),
                }
            }
            def
        })
        .collect();
    for (show, def) in desk.shows.iter().zip(&merged) {
        shows::check_sources(def).map_err(|e| ConfigError::Invalid(format!("{}: {e}", show.id)))?;
    }
    let refs: Vec<&ShowDef> = merged.iter().collect();
    shows::check_shared(&refs).map_err(|e| ConfigError::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::news::shows::JPLAUNCH_SHOW;

    fn time(hour: u32, minute: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(hour, minute, 0).expect("valid constant time")
    }

    const V1: &str = include_str!("../../../../fixtures/news/config.example.json");
    const V2: &str = include_str!("../../../../fixtures/news/config.v2.example.json");

    fn write(dir: &tempfile::TempDir, text: &str) -> PathBuf {
        let path = dir.path().join("config.json");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn load_text(text: &str) -> Result<DeskConfig, ConfigError> {
        let dir = tempfile::tempdir().unwrap();
        load(&write(&dir, text))
    }

    #[test]
    fn missing_file_is_disabled_default() {
        let dir = tempfile::tempdir().unwrap();
        let desk = load(&dir.path().join("absent.json")).unwrap();
        assert_eq!(desk, DeskConfig::disabled_default());
        assert_eq!(desk.enabled().count(), 0);
        assert!(!desk.show(AI_SHOW).unwrap().enabled);
        assert!(!desk.show(JPLAUNCH_SHOW).unwrap().enabled);
        assert_eq!(desk.show(AI_SHOW).unwrap().top_n, 3);
    }

    #[test]
    fn v1_file_is_the_ai_show() {
        let desk = load_text(V1).unwrap();
        let ai = desk.show(AI_SHOW).unwrap();
        assert_eq!(ai.show_name, "Example AI news");
        assert_eq!(ai.creator_time_zone, chrono_tz::America::Chicago);
        assert_eq!(ai.cutoff_jst, time(4, 0));
        assert_eq!(ai.pick_deadline_jst, time(6, 0));
        assert_eq!(ai.top_n, 3);
        assert_eq!(ai.active_window_jst, Some((time(0, 0), time(4, 0))));
        assert!(!ai.enabled);
        assert_eq!(ai.cadence, Cadence::Daily);
        let jp = desk.show(JPLAUNCH_SHOW).unwrap();
        assert!(!jp.enabled);
        assert_eq!(jp.cadence, Cadence::Weekly(Weekday::Fri));
    }

    #[test]
    fn v1_add_with_lens_still_loads() {
        let text = V1.replace(
            "\"add\": []",
            "\"add\": [{\"id\":\"x\",\"name\":\"x\",\"url\":\"https://x.example/\",\"lens\":\"us_press\",\"language\":\"en\",\"capturePages\":true,\"pollActiveMinutes\":30,\"pollIdleMinutes\":120}]",
        );
        let desk = load_text(&text).unwrap();
        assert_eq!(desk.show(AI_SHOW).unwrap().sources.add[0].role, "us_press");
    }

    #[test]
    fn v2_weekly_show() {
        let desk = load_text(V2).unwrap();
        let jp = desk.show(JPLAUNCH_SHOW).unwrap();
        assert_eq!(jp.cadence, Cadence::Weekly(Weekday::Fri));
        assert_eq!(jp.cutoff_jst, time(21, 0));
        assert_eq!(jp.pick_deadline_jst, time(9, 0));
        assert_eq!(jp.top_n, 7);
        assert_eq!(jp.show_name, "Jplaunch News");
        assert_eq!(jp.active_window_jst, None);
        let ai = desk.show(AI_SHOW).unwrap();
        assert_eq!(ai.show_name, "Example AI news");
        assert_eq!(ai.cadence, Cadence::Daily);
    }

    #[test]
    fn v2_rejects() {
        let bad = |from: &str, to: &str| {
            let text = V2.replace(from, to);
            assert_ne!(text, V2, "{from} must be present");
            assert!(load_text(&text).is_err(), "{to}");
        };
        bad("\"jplaunch-news\"", "\"jp-ghost-news\"");
        bad("\"showName\"", "\"cutoffWeekday\": \"mon\", \"showName\"");
        bad("\"topN\": 7", "\"topN\": 4");
        bad("\"topN\": 3", "\"topN\": 6");
        bad(
            "\"pickDeadlineJst\": \"06:00\"",
            "\"pickDeadlineJst\": \"04:00\"",
        );
        bad(
            "\"pickDeadlineJst\": \"06:00\"",
            "\"pickDeadlineJst\": \"03:00\"",
        );
        bad(
            "\"add\": []",
            "\"add\": [{\"id\":\"x\",\"name\":\"x\",\"url\":\"https://x.example/\",\"role\":\"blog\",\"language\":\"en\",\"capturePages\":true,\"pollActiveMinutes\":30,\"pollIdleMinutes\":120}]",
        );
        bad(
            "\"enabled\": false,\n      \"showName\"",
            "\"enabled\": false, \"surprise\": 1,\n      \"showName\"",
        );
        bad("America/Chicago", "Mars/Olympus");
        bad("news-desk-config/v2", "news-desk-config/v3");
    }

    /// V2 with one source added to the Jplaunch show: an AI source's id and
    /// the given URL.
    fn v2_with_shared_add(url: &str) -> String {
        let ai = &shows::builtin_show(AI_SHOW).unwrap().sources[0];
        let mut value: serde_json::Value = serde_json::from_str(V2).unwrap();
        value["shows"][JPLAUNCH_SHOW]["sources"] = serde_json::json!({
            "add": [{
                "id": ai.id, "name": ai.name, "url": url, "role": "official",
                "language": ai.language, "capturePages": ai.capture_pages,
                "pollActiveMinutes": ai.poll_active_minutes,
                "pollIdleMinutes": ai.poll_idle_minutes
            }]
        });
        value.to_string()
    }

    #[test]
    fn added_source_must_match_a_shared_one() {
        let ai = &shows::builtin_show(AI_SHOW).unwrap().sources[0];
        // The same fetch definition in both shows is one source: accepted.
        assert!(load_text(&v2_with_shared_add(&ai.url)).is_ok());
        // The same id with another URL would be two different fetches.
        let err = load_text(&v2_with_shared_add("https://other.example/f")).unwrap_err();
        assert!(
            matches!(&err, ConfigError::Invalid(m) if m.contains(&ai.id)),
            "{err}"
        );
    }

    /// V2 with one watched page added to the Jplaunch show.
    fn v2_with_page_watch(prefix: Option<&str>) -> String {
        let mut value: serde_json::Value = serde_json::from_str(V2).unwrap();
        let mut page = serde_json::json!({
            "id": "added-page", "name": "Added page",
            "url": "https://www.example.go.jp/news/", "role": "official",
            "kind": "pageWatch", "language": "ja", "capturePages": true,
            "pollActiveMinutes": 360, "pollIdleMinutes": 360
        });
        if let Some(prefix) = prefix {
            page["linkPrefix"] = serde_json::json!(prefix);
        }
        value["shows"][JPLAUNCH_SHOW]["sources"] = serde_json::json!({ "add": [page] });
        value.to_string()
    }

    #[test]
    fn an_added_page_watch_needs_a_prefix_on_its_own_host() {
        assert!(load_text(&v2_with_page_watch(Some("https://www.example.go.jp/news/"))).is_ok());
        for prefix in [None, Some("https://other.example/news/")] {
            let err = load_text(&v2_with_page_watch(prefix)).unwrap_err();
            assert!(
                matches!(&err, ConfigError::Invalid(m) if m.contains("added-page") && m.contains("linkPrefix")),
                "{prefix:?}: {err}"
            );
        }
    }

    #[test]
    fn config_rejects_unknown_fields_in_v1() {
        let extra = V1.replace(
            "\"enabled\": false,",
            "\"enabled\": false, \"surprise\": 1,",
        );
        assert!(load_text(&extra).is_err());
        let zone = V1.replace("America/Chicago", "Mars/Olympus");
        assert!(matches!(load_text(&zone), Err(ConfigError::Invalid(_))));
        let top = V1.replace("\"topN\": 3", "\"topN\": 6");
        assert!(matches!(load_text(&top), Err(ConfigError::Invalid(_))));
        let source = V1.replace(
            "\"add\": []",
            "\"add\": [{\"id\":\"x\",\"name\":\"x\",\"url\":\"https://x.example/\",\"lens\":\"other\",\"language\":\"en\",\"capturePages\":true,\"pollActiveMinutes\":30,\"pollIdleMinutes\":120,\"bogus\":1}]",
        );
        assert!(load_text(&source).is_err());
    }

    #[test]
    fn deadline_must_follow_cutoff() {
        let same = V1.replace(
            "\"pickDeadlineJst\": \"06:00\"",
            "\"pickDeadlineJst\": \"04:00\"",
        );
        assert!(matches!(load_text(&same), Err(ConfigError::Invalid(_))));
        let before = V1.replace(
            "\"pickDeadlineJst\": \"06:00\"",
            "\"pickDeadlineJst\": \"03:00\"",
        );
        assert!(matches!(load_text(&before), Err(ConfigError::Invalid(_))));
    }

    #[test]
    fn primary_domains_are_a_sorted_union() {
        let desk = DeskConfig::disabled_default();
        let both = desk.primary_domains_for(&[AI_SHOW.to_string(), JPLAUNCH_SHOW.to_string()]);
        let mut sorted = both.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(both, sorted);
        assert!(both.contains(&"openai.com".to_string()));
        assert!(both.contains(&"go.jp".to_string()));
        let only_jp = desk.primary_domains_for(&[JPLAUNCH_SHOW.to_string()]);
        assert!(!only_jp.contains(&"openai.com".to_string()));
    }

    #[test]
    fn config_path_prefers_env_override() {
        // Only the non-env branch is asserted: tests must not mutate the environment.
        if std::env::var_os("CONTENTGEN_NEWS_CONFIG").is_none() {
            assert_eq!(
                config_path(Path::new("/data/app.db")),
                PathBuf::from("/data/news-desk/config.json")
            );
        }
    }
}
