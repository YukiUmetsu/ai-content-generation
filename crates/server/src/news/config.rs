//! News desk configuration file (`news-desk-config/v1`).

use std::path::{Path, PathBuf};

use chrono::NaiveTime;
use chrono_tz::Tz;
use serde::Deserialize;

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

#[derive(Debug, Clone, PartialEq)]
pub struct NewsConfig {
    pub enabled: bool,
    pub show_name: String,
    pub creator_time_zone: Tz,
    pub cutoff_jst: NaiveTime,
    pub pick_deadline_jst: NaiveTime,
    pub top_n: u8,
    pub active_window_jst: (NaiveTime, NaiveTime),
    pub sources: SourceOverrides,
}

impl NewsConfig {
    /// What a missing file means: the desk is off and nothing external is called.
    pub fn disabled_default() -> Self {
        Self {
            enabled: false,
            show_name: "AI news".to_string(),
            creator_time_zone: chrono_tz::America::Chicago,
            cutoff_jst: time(4, 0),
            pick_deadline_jst: time(6, 0),
            top_n: 3,
            active_window_jst: (time(0, 0), time(4, 0)),
            sources: SourceOverrides::default(),
        }
    }
}

fn time(hour: u32, minute: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(hour, minute, 0).expect("valid constant time")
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
struct RawConfig {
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
#[serde(deny_unknown_fields)]
struct RawWindow {
    start: String,
    end: String,
}

fn parse_time(field: &str, text: &str) -> Result<NaiveTime, ConfigError> {
    NaiveTime::parse_from_str(text, "%H:%M")
        .map_err(|_| ConfigError::Invalid(format!("{field} must be HH:MM, got {text:?}")))
}

/// Read the config. A missing file is the disabled default; an unreadable or
/// invalid one is an error so a typo never silently turns the desk on or off.
pub fn load(path: &Path) -> Result<NewsConfig, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(NewsConfig::disabled_default());
        }
        Err(error) => return Err(error.into()),
    };
    let raw: RawConfig = serde_json::from_str(&text)?;
    if raw.schema != "news-desk-config/v1" {
        return Err(ConfigError::Invalid(format!(
            "unsupported schema {:?}",
            raw.schema
        )));
    }
    if !(1..=5).contains(&raw.top_n) {
        return Err(ConfigError::Invalid("topN must be 1 to 5".into()));
    }
    let creator_time_zone: Tz = raw.creator_time_zone.parse().map_err(|_| {
        ConfigError::Invalid(format!("unknown time zone {:?}", raw.creator_time_zone))
    })?;
    let cutoff_jst = parse_time("cutoffJst", &raw.cutoff_jst)?;
    let pick_deadline_jst = parse_time("pickDeadlineJst", &raw.pick_deadline_jst)?;
    if pick_deadline_jst <= cutoff_jst {
        return Err(ConfigError::Invalid(
            "pickDeadlineJst must be later than cutoffJst".into(),
        ));
    }
    let active_window_jst = (
        parse_time("activeWindowJst.start", &raw.active_window_jst.start)?,
        parse_time("activeWindowJst.end", &raw.active_window_jst.end)?,
    );
    Ok(NewsConfig {
        enabled: raw.enabled,
        show_name: raw.show_name,
        creator_time_zone,
        cutoff_jst,
        pick_deadline_jst,
        top_n: raw.top_n,
        active_window_jst,
        sources: raw.sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = include_str!("../../../../fixtures/news/config.example.json");

    fn write(dir: &tempfile::TempDir, text: &str) -> PathBuf {
        let path = dir.path().join("config.json");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn missing_config_is_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let config = load(&dir.path().join("absent.json")).unwrap();
        assert!(!config.enabled);
        assert_eq!(config, NewsConfig::disabled_default());
        assert_eq!(config.top_n, 3);
    }

    #[test]
    fn example_fixture_loads() {
        let dir = tempfile::tempdir().unwrap();
        let config = load(&write(&dir, GOOD)).unwrap();
        assert!(!config.enabled);
        assert_eq!(config.creator_time_zone, chrono_tz::America::Chicago);
        assert_eq!(config.pick_deadline_jst.to_string(), "06:00:00");
    }

    #[test]
    fn config_rejects_unknown_fields_and_bad_zone() {
        let dir = tempfile::tempdir().unwrap();
        let extra = GOOD.replace(
            "\"enabled\": false,",
            "\"enabled\": false, \"surprise\": 1,",
        );
        assert!(load(&write(&dir, &extra)).is_err());
        let zone = GOOD.replace("America/Chicago", "Mars/Olympus");
        assert!(matches!(
            load(&write(&dir, &zone)),
            Err(ConfigError::Invalid(_))
        ));
        let top = GOOD.replace("\"topN\": 3", "\"topN\": 6");
        assert!(matches!(
            load(&write(&dir, &top)),
            Err(ConfigError::Invalid(_))
        ));
        let schema = GOOD.replace("news-desk-config/v1", "news-desk-config/v2");
        assert!(matches!(
            load(&write(&dir, &schema)),
            Err(ConfigError::Invalid(_))
        ));
        let source = GOOD.replace(
            "\"add\": []",
            "\"add\": [{\"id\":\"x\",\"name\":\"x\",\"url\":\"https://x.example/\",\"lens\":\"other\",\"language\":\"en\",\"capturePages\":true,\"pollActiveMinutes\":30,\"pollIdleMinutes\":120,\"bogus\":1}]",
        );
        assert!(load(&write(&dir, &source)).is_err());
    }

    #[test]
    fn deadline_must_follow_cutoff() {
        let dir = tempfile::tempdir().unwrap();
        let same = GOOD.replace(
            "\"pickDeadlineJst\": \"06:00\"",
            "\"pickDeadlineJst\": \"04:00\"",
        );
        assert!(matches!(
            load(&write(&dir, &same)),
            Err(ConfigError::Invalid(_))
        ));
        let before = GOOD.replace(
            "\"pickDeadlineJst\": \"06:00\"",
            "\"pickDeadlineJst\": \"03:00\"",
        );
        assert!(matches!(
            load(&write(&dir, &before)),
            Err(ConfigError::Invalid(_))
        ));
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
