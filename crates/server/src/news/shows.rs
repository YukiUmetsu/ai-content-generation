//! Show definitions (`news-show/v1`): the roles, sources, ranking rules and
//! categories of one news show. Built-in shows are compiled in from
//! `shows/*.json` next to this file; editing one needs a rebuild. Creator
//! settings live in the desk config file instead.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};

use chrono::{NaiveTime, Weekday};
use serde::{Deserialize, Deserializer};

use super::sources::{SourceKind, SourceSpec};

pub const AI_SHOW: &str = "jp-ai-news";
pub const JPLAUNCH_SHOW: &str = "jplaunch-news";

const SCHEMA: &str = "news-show/v1";
/// The smallest `topN` the config accepts for a weekly show. The default
/// keep count must fit in a list that short.
pub const WEEKLY_TOP_N_MIN: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CadenceSpec {
    Daily,
    Weekly,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShowDef {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub cadence: CadenceSpec,
    /// Only "ja" is accepted.
    pub message_language: String,
    pub roles: Vec<String>,
    /// Outside signals the show reads; only "hn" exists.
    #[serde(default)]
    pub signals: Vec<String>,
    pub cluster: ClusterSpec,
    #[serde(default)]
    pub primary_domains: Vec<String>,
    pub ranking: RankingSpec,
    #[serde(default)]
    pub categories: Vec<CategorySpec>,
    #[serde(default)]
    pub spread: Option<SpreadSpec>,
    #[serde(default)]
    pub selection: Option<SelectionSpec>,
    pub defaults: ShowDefaults,
    pub sources: Vec<SourceSpec>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClusterSpec {
    pub japanese_terms: bool,
    #[serde(default)]
    pub stop_terms: Vec<String>,
    /// With Japanese terms on: items joined by shared terms back each other
    /// (count as one story's publishers) only when first seen within this
    /// many hours of each other. Unset, every join backs, as before.
    #[serde(default)]
    pub term_corroboration_hours: Option<u32>,
}

/// The longest `termCorroborationHours`: a week.
const MAX_TERM_CORROBORATION_HOURS: u32 = 168;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RankingSpec {
    pub official_roles: Vec<String>,
    pub publisher_roles: Vec<String>,
    pub coverage_roles: Vec<String>,
    pub tier_a_publishers: u32,
    pub tier_c_min_publishers: u32,
    pub signal_tier_a_per_hour: Option<f64>,
    pub recency_any_item: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CategorySpec {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Words that hide a keyword inside them (`免税店` for `免税`): they are
    /// taken out of a title, as exact text, before its keywords are matched.
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub requires_primary: bool,
    #[serde(default)]
    pub without_primary: Option<PublisherRule>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublisherRule {
    pub roles: Vec<String>,
    pub at_least: u32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SpreadSpec {
    pub top: u8,
    pub max_per_category: u8,
    pub must_include: Vec<String>,
    pub within: u8,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectionSpec {
    pub keep_default: u8,
    pub keep_min: u8,
    pub keep_max: u8,
    pub shorts_default: u8,
    pub shorts_min: u8,
    pub shorts_max: u8,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShowDefaults {
    #[serde(default, deserialize_with = "de_weekday")]
    pub cutoff_weekday: Option<Weekday>,
    #[serde(deserialize_with = "de_time")]
    pub cutoff_jst: NaiveTime,
    #[serde(deserialize_with = "de_time")]
    pub pick_deadline_jst: NaiveTime,
    pub top_n: u8,
    #[serde(default, deserialize_with = "de_window")]
    pub active_window_jst: Option<(NaiveTime, NaiveTime)>,
}

/// Why a show definition was refused. `UndeclaredRole` names its field
/// `source`, which `thiserror` would read as an error source, so `Display`
/// is written by hand.
#[derive(Debug, Clone, PartialEq)]
pub enum ShowError {
    Json(String),
    UndeclaredRole { source: String, role: String },
    RuleRoleUndeclared(String),
    DuplicateSource(String),
    PageWatchPrefix(String),
    SharedSourceMismatch { id: String },
    Categories(String),
    Invalid(String),
}

impl std::fmt::Display for ShowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShowError::Json(e) => write!(f, "show definition is not valid JSON: {e}"),
            ShowError::UndeclaredRole { source, role } => {
                write!(f, "source {source:?} has the undeclared role {role:?}")
            }
            ShowError::RuleRoleUndeclared(role) => {
                write!(f, "a rule names the undeclared role {role:?}")
            }
            ShowError::DuplicateSource(id) => write!(f, "duplicate source id {id:?}"),
            ShowError::PageWatchPrefix(id) => {
                write!(
                    f,
                    "page-watch source {id:?} needs a linkPrefix on its own host"
                )
            }
            ShowError::SharedSourceMismatch { id } => {
                write!(f, "source {id:?} differs between shows")
            }
            ShowError::Categories(e) => write!(f, "categories: {e}"),
            ShowError::Invalid(e) => f.write_str(e),
        }
    }
}

impl std::error::Error for ShowError {}

/// `HH:MM`, as the show and config files spell times.
pub(crate) fn parse_hhmm(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text, "%H:%M").ok()
}

pub(crate) fn parse_weekday(text: &str) -> Option<Weekday> {
    text.parse::<Weekday>().ok()
}

fn de_time<'de, D: Deserializer<'de>>(d: D) -> Result<NaiveTime, D::Error> {
    let text = String::deserialize(d)?;
    parse_hhmm(&text).ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not HH:MM")))
}

fn de_weekday<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Weekday>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(|text| {
            parse_weekday(&text)
                .ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not a weekday")))
        })
        .transpose()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWindow {
    start: String,
    end: String,
}

fn de_window<'de, D: Deserializer<'de>>(d: D) -> Result<Option<(NaiveTime, NaiveTime)>, D::Error> {
    Option::<RawWindow>::deserialize(d)?
        .map(|w| {
            let time = |text: &str| {
                parse_hhmm(text)
                    .ok_or_else(|| serde::de::Error::custom(format!("{text:?} is not HH:MM")))
            };
            Ok((time(&w.start)?, time(&w.end)?))
        })
        .transpose()
}

fn host_of(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
}

/// Parse and check one definition.
pub fn parse(json: &str) -> Result<ShowDef, ShowError> {
    let def: ShowDef = serde_json::from_str(json).map_err(|e| ShowError::Json(e.to_string()))?;
    validate(&def)?;
    Ok(def)
}

/// Each source's own checks: a unique id, a declared role and, for a
/// watched page, a `linkPrefix` on the page's own host. Run on the built-in
/// files and on a show merged with the creator's added sources.
pub(crate) fn check_sources(def: &ShowDef) -> Result<(), ShowError> {
    let declared: HashSet<&str> = def.roles.iter().map(String::as_str).collect();
    let mut ids = HashSet::new();
    for source in &def.sources {
        if !ids.insert(source.id.as_str()) {
            return Err(ShowError::DuplicateSource(source.id.clone()));
        }
        if !declared.contains(source.role.as_str()) {
            return Err(ShowError::UndeclaredRole {
                source: source.id.clone(),
                role: source.role.clone(),
            });
        }
        if source.kind == SourceKind::PageWatch {
            let own_host = host_of(&source.url);
            let prefix_host = source.link_prefix.as_deref().and_then(host_of);
            if own_host.is_none() || own_host != prefix_host {
                return Err(ShowError::PageWatchPrefix(source.id.clone()));
            }
        }
    }
    Ok(())
}

fn validate(def: &ShowDef) -> Result<(), ShowError> {
    if def.schema != SCHEMA {
        return Err(ShowError::Invalid(format!(
            "unsupported show schema {:?}",
            def.schema
        )));
    }
    if def.id.is_empty() || def.name.is_empty() {
        return Err(ShowError::Invalid("a show needs an id and a name".into()));
    }
    if def.message_language != "ja" {
        return Err(ShowError::Invalid(
            "messageLanguage must be \"ja\"".to_string(),
        ));
    }
    if let Some(signal) = def.signals.iter().find(|s| s.as_str() != "hn") {
        return Err(ShowError::Invalid(format!("unknown signal {signal:?}")));
    }
    let declared: HashSet<&str> = def.roles.iter().map(String::as_str).collect();
    let rule_role = |role: &String| {
        if declared.contains(role.as_str()) {
            Ok(())
        } else {
            Err(ShowError::RuleRoleUndeclared(role.clone()))
        }
    };

    check_sources(def)?;
    if let Some(hours) = def.cluster.term_corroboration_hours {
        if !def.cluster.japanese_terms {
            return Err(ShowError::Invalid(
                "cluster.termCorroborationHours needs japaneseTerms".into(),
            ));
        }
        if !(1..=MAX_TERM_CORROBORATION_HOURS).contains(&hours) {
            return Err(ShowError::Invalid(format!(
                "cluster.termCorroborationHours must be 1 to {MAX_TERM_CORROBORATION_HOURS}"
            )));
        }
    }

    let ranking = &def.ranking;
    for role in ranking
        .official_roles
        .iter()
        .chain(&ranking.publisher_roles)
        .chain(&ranking.coverage_roles)
    {
        rule_role(role)?;
    }
    for category in &def.categories {
        for role in category
            .roles
            .iter()
            .chain(category.without_primary.iter().flat_map(|r| &r.roles))
        {
            rule_role(role)?;
        }
    }

    if def.cadence == CadenceSpec::Weekly {
        if def.categories.last().map(|c| c.id.as_str()) != Some("other") {
            return Err(ShowError::Categories(
                "a weekly show needs categories that end with \"other\"".into(),
            ));
        }
        if def.spread.is_none() || def.selection.is_none() {
            return Err(ShowError::Invalid(
                "a weekly show needs spread and selection".into(),
            ));
        }
    }
    let mut category_ids = HashSet::new();
    for category in &def.categories {
        if !category_ids.insert(category.id.as_str()) {
            return Err(ShowError::Categories(format!(
                "duplicate category {:?}",
                category.id
            )));
        }
    }
    if let Some(spread) = &def.spread {
        if spread.within > spread.top {
            return Err(ShowError::Invalid(
                "spread.within must not exceed spread.top".into(),
            ));
        }
        if let Some(id) = spread
            .must_include
            .iter()
            .find(|id| !category_ids.contains(id.as_str()))
        {
            return Err(ShowError::Categories(format!(
                "spread names the unknown category {id:?}"
            )));
        }
    }
    if let Some(s) = &def.selection
        && !(s.keep_min <= s.keep_default
            && s.keep_default <= s.keep_max
            && s.shorts_min <= s.shorts_default
            && s.shorts_default <= s.shorts_max)
    {
        return Err(ShowError::Invalid(
            "selection needs min <= default <= max".into(),
        ));
    }
    // A short is always in the long video, so the shorts never outnumber
    // the keeps, and the default keeps fit in the shortest weekly list.
    if let Some(s) = &def.selection {
        if s.shorts_default > s.keep_default {
            return Err(ShowError::Invalid(
                "selection.shortsDefault must not exceed keepDefault".into(),
            ));
        }
        if s.shorts_max > s.keep_max {
            return Err(ShowError::Invalid(
                "selection.shortsMax must not exceed keepMax".into(),
            ));
        }
        if s.keep_default > WEEKLY_TOP_N_MIN {
            return Err(ShowError::Invalid(format!(
                "selection.keepDefault must not exceed {WEEKLY_TOP_N_MIN}, the smallest weekly topN"
            )));
        }
    }
    if def.cadence == CadenceSpec::Daily && def.defaults.cutoff_weekday.is_some() {
        return Err(ShowError::Invalid(
            "a daily show has no cutoffWeekday".into(),
        ));
    }
    Ok(())
}

/// The built-in shows, parsed and checked once: the AI show, then Jplaunch.
pub fn builtin() -> &'static [Arc<ShowDef>] {
    static SHOWS: OnceLock<Vec<Arc<ShowDef>>> = OnceLock::new();
    SHOWS.get_or_init(|| {
        let files = [
            include_str!("shows/jp-ai-news.json"),
            include_str!("shows/jplaunch-news.json"),
        ];
        let shows: Vec<Arc<ShowDef>> = files
            .iter()
            .map(|text| Arc::new(parse(text).expect("built-in show file is valid")))
            .collect();
        let refs: Vec<&ShowDef> = shows.iter().map(Arc::as_ref).collect();
        check_shared(&refs).expect("built-in shows agree on shared sources");
        shows
    })
}

/// A built-in show by id.
pub fn builtin_show(id: &str) -> Option<&'static Arc<ShowDef>> {
    builtin().iter().find(|def| def.id == id)
}

/// A source id used by several shows is one polled source: what is fetched
/// must be identical. Roles and rule flags stay per show.
pub fn check_shared(defs: &[&ShowDef]) -> Result<(), ShowError> {
    let mut seen: BTreeMap<&str, &SourceSpec> = BTreeMap::new();
    for def in defs {
        for source in &def.sources {
            match seen.get(source.id.as_str()) {
                Some(first) => {
                    let same = first.url == source.url
                        && first.kind == source.kind
                        && first.link_prefix == source.link_prefix
                        && first.language == source.language
                        && first.capture_pages == source.capture_pages
                        && first.poll_active_minutes == source.poll_active_minutes
                        && first.poll_idle_minutes == source.poll_idle_minutes;
                    if !same {
                        return Err(ShowError::SharedSourceMismatch {
                            id: source.id.clone(),
                        });
                    }
                }
                None => {
                    seen.insert(source.id.as_str(), source);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = include_str!("../../../../fixtures/news/default_sources.v1.json");

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct V1File {
        sources: Vec<serde_json::Value>,
        primary_domains: Vec<String>,
        cluster_stop_terms: Vec<String>,
    }

    fn ai_json() -> String {
        include_str!("shows/jp-ai-news.json").to_string()
    }

    fn jp_json() -> String {
        include_str!("shows/jplaunch-news.json").to_string()
    }

    #[test]
    fn ai_show_lists_the_pr163_sources() {
        let old: V1File = serde_json::from_str(V1).unwrap();
        let ai = builtin_show(AI_SHOW).unwrap();
        assert_eq!(old.sources.len(), ai.sources.len());
        for (old, new) in old.sources.iter().zip(&ai.sources) {
            let text = |key: &str| old[key].as_str().unwrap().to_string();
            let flag = |key: &str, default: bool| old[key].as_bool().unwrap_or(default);
            assert_eq!(new.id, text("id"));
            assert_eq!(new.name, text("name"));
            assert_eq!(new.url, text("url"));
            assert_eq!(new.language, text("language"));
            assert_eq!(new.role, text("lens"), "{}", new.id);
            assert_eq!(new.capture_pages, flag("capturePages", false));
            assert_eq!(
                new.poll_active_minutes,
                old["pollActiveMinutes"].as_i64().unwrap()
            );
            assert_eq!(
                new.poll_idle_minutes,
                old["pollIdleMinutes"].as_i64().unwrap()
            );
            assert_eq!(new.enabled, flag("enabled", true));
            assert_eq!(new.standalone, flag("standalone", true));
            assert_eq!(new.unconfirmed, flag("unconfirmed", false));
            assert_eq!(new.kind, SourceKind::Feed);
        }
        assert_eq!(ai.primary_domains, old.primary_domains);
        assert_eq!(ai.cluster.stop_terms, old.cluster_stop_terms);
    }

    #[test]
    fn builtin_shows_load() {
        let shows = builtin();
        assert_eq!(shows.len(), 2);
        assert_eq!(shows[0].id, AI_SHOW);
        assert_eq!(shows[0].name, "AI news");
        assert_eq!(shows[0].cadence, CadenceSpec::Daily);
        assert_eq!(shows[1].id, JPLAUNCH_SHOW);
        assert_eq!(shows[1].name, "Jplaunch News");
        assert_eq!(shows[1].cadence, CadenceSpec::Weekly);
        assert_eq!(shows[1].defaults.cutoff_weekday, Some(Weekday::Fri));
        assert_eq!(shows[1].categories.last().unwrap().id, "other");
        assert!(!shows[1].sources.is_empty());
    }

    #[test]
    fn rejects_undeclared_role() {
        let json = ai_json().replacen("\"role\": \"official\"", "\"role\": \"blog\"", 1);
        assert!(matches!(
            parse(&json),
            Err(ShowError::UndeclaredRole { role, .. }) if role == "blog"
        ));
    }

    #[test]
    fn rejects_rule_role_not_declared() {
        let json = ai_json().replace(
            "\"publisherRoles\": [\n      \"us_press\"\n    ]",
            "\"publisherRoles\": [\n      \"ghost\"\n    ]",
        );
        assert_ne!(json, ai_json(), "the replacement must apply");
        assert!(matches!(
            parse(&json),
            Err(ShowError::RuleRoleUndeclared(role)) if role == "ghost"
        ));
    }

    #[test]
    fn rejects_duplicate_source_id() {
        let mut value: serde_json::Value = serde_json::from_str(&ai_json()).unwrap();
        let first = value["sources"][0].clone();
        value["sources"].as_array_mut().unwrap().push(first);
        assert!(matches!(
            parse(&value.to_string()),
            Err(ShowError::DuplicateSource(_))
        ));
    }

    fn with_page_watch(prefix: Option<&str>) -> String {
        let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        let mut source = serde_json::json!({
            "id": "watch", "name": "Watch", "url": "https://www.example.go.jp/news/",
            "kind": "pageWatch", "role": "official", "language": "ja",
            "capturePages": false, "pollActiveMinutes": 360, "pollIdleMinutes": 360
        });
        if let Some(prefix) = prefix {
            source["linkPrefix"] = prefix.into();
        }
        value["sources"] = serde_json::json!([source]);
        value.to_string()
    }

    #[test]
    fn rejects_page_watch_without_link_prefix() {
        assert!(matches!(
            parse(&with_page_watch(None)),
            Err(ShowError::PageWatchPrefix(id)) if id == "watch"
        ));
        assert!(parse(&with_page_watch(Some("https://www.example.go.jp/news/"))).is_ok());
    }

    #[test]
    fn rejects_link_prefix_on_another_host() {
        assert!(matches!(
            parse(&with_page_watch(Some("https://evil.example/news/"))),
            Err(ShowError::PageWatchPrefix(_))
        ));
    }

    #[test]
    fn shared_source_must_match() {
        let a = parse(&ai_json()).unwrap();
        let mut b = a.clone();
        assert!(check_shared(&[&a, &b]).is_ok());
        b.sources[0].url = "https://elsewhere.example/feed".into();
        let id = a.sources[0].id.clone();
        assert_eq!(
            check_shared(&[&a, &b]),
            Err(ShowError::SharedSourceMismatch { id })
        );
    }

    #[test]
    fn weekly_show_needs_other_last() {
        let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        value["categories"].as_array_mut().unwrap().pop();
        assert!(matches!(
            parse(&value.to_string()),
            Err(ShowError::Categories(_))
        ));
        let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        value["spread"] = serde_json::Value::Null;
        assert!(matches!(
            parse(&value.to_string()),
            Err(ShowError::Invalid(_))
        ));
    }

    #[test]
    fn rejects_bad_limits() {
        let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        value["spread"]["within"] = 9.into();
        assert!(matches!(
            parse(&value.to_string()),
            Err(ShowError::Invalid(_))
        ));
        let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        value["selection"]["keepDefault"] = 9.into();
        assert!(matches!(
            parse(&value.to_string()),
            Err(ShowError::Invalid(_))
        ));
    }

    #[test]
    fn term_corroboration_hours_are_checked() {
        for bad in [0, 169] {
            let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
            value["cluster"]["termCorroborationHours"] = bad.into();
            assert!(
                matches!(parse(&value.to_string()), Err(ShowError::Invalid(_))),
                "{bad}"
            );
        }
        // Only a show that reads Japanese terms may set it.
        let mut value: serde_json::Value = serde_json::from_str(&ai_json()).unwrap();
        value["cluster"]["termCorroborationHours"] = 72.into();
        assert!(matches!(
            parse(&value.to_string()),
            Err(ShowError::Invalid(_))
        ));
        let mut value: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        value["cluster"]["termCorroborationHours"] = 168.into();
        assert!(parse(&value.to_string()).is_ok());
        assert_eq!(
            builtin_show(AI_SHOW)
                .unwrap()
                .cluster
                .term_corroboration_hours,
            None
        );
    }

    fn with_selection(field: &str, value: u8, also: Option<(&str, u8)>) -> String {
        let mut value_json: serde_json::Value = serde_json::from_str(&jp_json()).unwrap();
        value_json["selection"][field] = value.into();
        if let Some((other, v)) = also {
            value_json["selection"][other] = v.into();
        }
        value_json.to_string()
    }

    #[test]
    fn rejects_more_default_shorts_than_default_keeps() {
        // keepDefault 4 (its minimum) and shortsDefault 5 (its maximum):
        // each within its own range, but a short is always kept.
        let json = with_selection("keepDefault", 4, Some(("shortsDefault", 5)));
        assert!(
            matches!(parse(&json), Err(ShowError::Invalid(ref e)) if e.contains("shortsDefault")),
            "{:?}",
            parse(&json)
        );
    }

    #[test]
    fn rejects_more_shorts_than_keeps_at_most() {
        let json = with_selection("shortsMax", 7, None);
        assert!(
            matches!(parse(&json), Err(ShowError::Invalid(ref e)) if e.contains("shortsMax")),
            "{:?}",
            parse(&json)
        );
    }

    #[test]
    fn rejects_a_keep_default_above_the_smallest_weekly_list() {
        // keepMax is 6, so 6 is in range, but a weekly topN may be 5.
        let json = with_selection("keepDefault", 6, None);
        assert!(
            matches!(parse(&json), Err(ShowError::Invalid(ref e)) if e.contains("keepDefault")),
            "{:?}",
            parse(&json)
        );
        assert!(parse(&with_selection("keepDefault", 5, None)).is_ok());
    }

    fn jp_sources() -> &'static [SourceSpec] {
        &builtin_show(JPLAUNCH_SHOW).unwrap().sources
    }

    fn jp_source(id: &str) -> &'static SourceSpec {
        jp_sources()
            .iter()
            .find(|s| s.id == id)
            .unwrap_or_else(|| panic!("no source {id}"))
    }

    fn category_keywords(id: &str) -> Vec<String> {
        let def = builtin_show(JPLAUNCH_SHOW).unwrap();
        def.categories
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .keywords
            .clone()
    }

    #[test]
    fn jplaunch_has_no_excluded_providers() {
        assert!(!jp_sources().is_empty());
        for source in jp_sources() {
            let host = host_of(&source.url).unwrap();
            for banned in ["yahoo.co.jp", "nhk.or.jp", "nhk.jp", "jiji.com"] {
                assert!(
                    host != banned && !host.ends_with(&format!(".{banned}")),
                    "{} uses {host}",
                    source.id
                );
            }
        }
    }

    #[test]
    fn jnto_japanese_feed_is_a_lead_only() {
        let source = jp_sources()
            .iter()
            .find(|s| s.id == "jnto-news-ja")
            .expect("jnto-news-ja");
        assert!(!source.standalone);
        assert!(!source.capture_pages);
    }

    #[test]
    fn jnto_english_feed_is_a_lead_only() {
        // Its "Japan Tourism Topics" newsletters and evergreen features
        // ranked as official stories in the first real run (2026-12-12).
        let source = jp_sources()
            .iter()
            .find(|s| s.id == "jnto-news-en")
            .expect("jnto-news-en");
        assert!(!source.standalone);
    }

    #[test]
    fn transport_keywords_cover_named_trains() {
        let words = category_keywords("transport");
        for want in ["寝台特急", "特急", "臨時列車"] {
            assert!(words.iter().any(|w| w == want), "{want}");
        }
    }

    #[test]
    fn headline_only_sources_never_capture() {
        let mut checked = 0;
        for source in jp_sources() {
            if source.id.starts_with("prtimes-")
                || source.id.starts_with("mynavi-")
                || source.id == "mantanweb"
            {
                checked += 1;
                assert!(!source.standalone, "{}", source.id);
                assert!(!source.capture_pages, "{}", source.id);
            }
        }
        assert!(checked >= 5, "only {checked} headline-only sources");
    }

    #[test]
    fn travel_rules_keywords_cover_the_spec() {
        let words = category_keywords("travel_rules");
        for want in ["免税", "JESTA", "ビザ", "入国"] {
            assert!(words.iter().any(|w| w == want), "{want}");
        }
    }

    #[test]
    fn seasonal_keywords_cover_the_spec() {
        let words = category_keywords("seasonal");
        for want in ["桜", "紅葉", "開花"] {
            assert!(words.iter().any(|w| w == want), "{want}");
        }
    }

    #[test]
    fn official_sources_poll_every_two_hours() {
        let mut checked = 0;
        for source in jp_sources() {
            if source.role == "official" && source.kind == SourceKind::Feed {
                checked += 1;
                assert_eq!(source.poll_active_minutes, 120, "{}", source.id);
                assert_eq!(source.poll_idle_minutes, 120, "{}", source.id);
            }
        }
        assert!(checked >= 10, "only {checked} official feeds");
    }

    #[test]
    fn others_poll_every_three_to_six_hours() {
        let mut checked = 0;
        for source in jp_sources() {
            if matches!(
                source.role.as_str(),
                "trade_press" | "english_press" | "anime_press" | "release_wire"
            ) {
                checked += 1;
                for minutes in [source.poll_active_minutes, source.poll_idle_minutes] {
                    assert!((180..=360).contains(&minutes), "{}", source.id);
                }
            }
        }
        assert!(checked >= 15, "only {checked} press sources");
    }

    #[test]
    fn page_watch_polls_every_six_hours() {
        let watches: Vec<_> = jp_sources()
            .iter()
            .filter(|s| s.kind == SourceKind::PageWatch)
            .collect();
        assert_eq!(watches.len(), 4);
        for source in watches {
            assert_eq!(source.poll_active_minutes, 360, "{}", source.id);
            assert_eq!(source.poll_idle_minutes, 360, "{}", source.id);
            assert_eq!(source.role, "official", "{}", source.id);
        }
    }

    #[test]
    fn safety_sources_are_off_by_default() {
        let safety: Vec<_> = jp_sources().iter().filter(|s| s.role == "safety").collect();
        assert!(!safety.is_empty());
        assert!(safety.iter().all(|s| !s.enabled));
    }

    #[test]
    fn every_disabled_source_says_why() {
        for source in jp_sources().iter().filter(|s| !s.enabled) {
            let note = source.note.as_deref().unwrap_or("");
            assert!(note.chars().count() >= 10, "{} has no note", source.id);
        }
    }

    #[test]
    fn stop_terms_include_the_generic_news_words() {
        let def = builtin_show(JPLAUNCH_SHOW).unwrap();
        assert!(def.cluster.japanese_terms);
        for want in ["発表", "開始", "開催", "決定", "お知らせ", "ニュース"] {
            assert!(def.cluster.stop_terms.iter().any(|t| t == want), "{want}");
        }
    }

    #[test]
    fn mixed_official_feeds_are_keyword_filtered() {
        for id in [
            "digital-agency",
            "egov-pubcomment",
            "kantei",
            "mlit-whatsnew",
            "tokyo-gov-press",
            "kyoto-city",
            "osaka-city-press",
        ] {
            let source = jp_source(id);
            for want in ["訪日", "インバウンド", "観光", "外国人", "免税"] {
                assert!(source.keywords.iter().any(|k| k == want), "{id}: {want}");
            }
        }
        assert!(jp_source("jnto-news-ja").keywords.is_empty());
    }

    #[test]
    fn page_watches_are_the_authorities() {
        for id in ["kankocho-news", "isa-news", "nta-news"] {
            let source = jp_source(id);
            assert_eq!(source.kind, SourceKind::PageWatch);
            assert!(source.enabled, "{id}");
            assert!(source.standalone && source.capture_pages, "{id}");
        }
        let mofa = jp_source("mofa-visa-news");
        assert!(!mofa.enabled);
    }

    #[test]
    fn shared_ids_do_not_collide_with_the_ai_show() {
        let ai: HashSet<&str> = builtin_show(AI_SHOW)
            .unwrap()
            .sources
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        for source in jp_sources() {
            assert!(!ai.contains(source.id.as_str()), "{}", source.id);
        }
    }
}
