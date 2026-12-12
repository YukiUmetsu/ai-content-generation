//! Weekly ranking: categories, verdicts and the spread rule. Pure: no
//! database, no network. Takes the candidates `rank::prepare` built and
//! returns the ranked stories and the 【未確認】 watch list.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use super::config::NewsConfig;
use super::rank::{Candidate, ItemRef, MAX_STORIES, Prepared, SourceProblem, Tier, item_ref, tier};
use super::shows::{CategorySpec, PublisherRule, RankingSpec, ShowDef, SpreadSpec};

pub const SCHEMA: &str = "news-week/v1";
/// At most this many unconfirmed stories are listed.
pub const WATCH_MAX: usize = 3;

const OTHER: &str = "other";

#[derive(Debug, Clone)]
pub struct Classified {
    pub candidate: Candidate,
    pub category: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Rank,
    Watch,
    Drop,
}

fn keyword_in(title: &str, keyword: &str) -> bool {
    if keyword.is_ascii() {
        title
            .to_ascii_lowercase()
            .contains(&keyword.to_ascii_lowercase())
    } else {
        title.contains(keyword)
    }
}

/// The first category with a keyword in any item's title, else the first
/// whose roles hold the earliest standalone item's role, else `other`.
pub fn category<'a>(c: &Candidate, def: &'a ShowDef) -> &'a CategorySpec {
    let by_keyword = def.categories.iter().find(|cat| {
        cat.keywords
            .iter()
            .any(|k| c.items.iter().any(|i| keyword_in(&i.title, k)))
    });
    if let Some(cat) = by_keyword {
        return cat;
    }
    let earliest = c
        .items
        .iter()
        .filter(|i| i.standalone)
        .min_by(|a, b| (a.first_seen_at, &a.id).cmp(&(b.first_seen_at, &b.id)));
    if let Some(item) = earliest
        && let Some(cat) = def
            .categories
            .iter()
            .find(|cat| cat.roles.contains(&item.role))
    {
        return cat;
    }
    def.categories
        .iter()
        .find(|cat| cat.id == OTHER)
        .or_else(|| def.categories.last())
        .expect("a show with categories declares `other`")
}

fn enough_in_roles(c: &Candidate, rule: &PublisherRule) -> bool {
    let hosts: std::collections::BTreeSet<&str> = c
        .items
        .iter()
        .filter(|i| rule.roles.contains(&i.role) && !i.unconfirmed)
        .map(|i| i.publisher_host.as_str())
        .collect();
    u32::try_from(hosts.len()).unwrap_or(u32::MAX) >= rule.at_least
}

pub fn verdict(c: &Candidate, cat: &CategorySpec, rules: &RankingSpec) -> Verdict {
    if c.items.iter().any(|i| i.is_primary) {
        return Verdict::Rank;
    }
    if cat.requires_primary {
        return Verdict::Watch;
    }
    let ranks = tier(c, rules).is_some();
    match &cat.without_primary {
        Some(rule) if !(enough_in_roles(c, rule) && ranks) => Verdict::Drop,
        _ if ranks => Verdict::Rank,
        _ => Verdict::Drop,
    }
}

/// Reorders so a category holds at most `max_per_category` places of the top
/// `top` and a `must_include` category appears within the first `within`.
pub fn spread(ranked: Vec<Classified>, spec: &SpreadSpec) -> Vec<Classified> {
    let (top_len, within) = (usize::from(spec.top), usize::from(spec.within));
    let mut top: Vec<Classified> = Vec::new();
    let mut rest: Vec<Classified> = Vec::new();
    for story in ranked {
        let in_category = top.iter().filter(|s| s.category == story.category).count();
        if top.len() < top_len && in_category < usize::from(spec.max_per_category) {
            top.push(story);
        } else {
            rest.push(story);
        }
    }
    let wanted = |s: &Classified| spec.must_include.contains(&s.category);
    if !top.iter().take(within).any(wanted) {
        let found = match top.iter().skip(within).position(wanted) {
            Some(n) => Some(top.remove(within + n)),
            None => rest.iter().position(wanted).map(|n| rest.remove(n)),
        };
        if let Some(story) = found {
            let at = within.saturating_sub(1).min(top.len());
            top.insert(at, story);
        }
    }
    if top.len() > top_len
        && let Some(last) = top.pop()
    {
        rest.insert(0, last);
    }
    top.extend(rest);
    top
}

/// Ranked stories (at most 15) and the watch list (at most 3).
// Task 8 wires this into the weekly run; remove the allow then.
#[allow(dead_code)]
pub(crate) fn rank_week(
    prepared: Prepared,
    cfg: &NewsConfig,
) -> (Vec<Classified>, Vec<Classified>) {
    let def = &cfg.def;
    let mut ranked = Vec::new();
    let mut watch = Vec::new();
    for candidate in prepared.candidates {
        let cat = category(&candidate, def);
        let category = cat.id.clone();
        match verdict(&candidate, cat, &def.ranking) {
            Verdict::Rank => ranked.push(Classified {
                candidate,
                category,
            }),
            Verdict::Watch if watch.len() < WATCH_MAX => watch.push(Classified {
                candidate,
                category,
            }),
            Verdict::Watch | Verdict::Drop => {}
        }
    }
    let mut ranked = match &def.spread {
        Some(spec) => spread(ranked, spec),
        None => ranked,
    };
    ranked.truncate(MAX_STORIES);
    (ranked, watch)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekStory {
    pub key: String,
    pub position: u8,
    pub tier: Option<Tier>,
    pub category: String,
    pub category_label: String,
    pub headline: String,
    pub primary: Option<ItemRef>,
    pub publishers: u32,
    pub items: Vec<ItemRef>,
    pub unconfirmed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekDoc {
    pub schema: String,
    pub show_id: String,
    pub run_date: String,
    pub cutoff_at: i64,
    pub window_start: i64,
    pub top_n: u8,
    pub stories: Vec<WeekStory>,
    pub watch: Vec<WeekStory>,
    pub problems: Vec<SourceProblem>,
}

fn week_story(cfg: &NewsConfig, c: &Classified, position: usize, ranked: bool) -> WeekStory {
    let rules = &cfg.def.ranking;
    let cand = &c.candidate;
    let label = cfg
        .def
        .categories
        .iter()
        .find(|cat| cat.id == c.category)
        .map(|cat| cat.label.clone())
        .unwrap_or_default();
    let tier = if ranked {
        Some(tier(cand, rules).expect("a ranked story has a tier"))
    } else {
        None
    };
    WeekStory {
        key: cand.key.clone(),
        position: u8::try_from(position).unwrap_or(u8::MAX),
        tier,
        category: c.category.clone(),
        category_label: label,
        headline: cand.headline(rules),
        primary: cand.primary().map(item_ref),
        publishers: cand.publishers,
        items: cand.items.iter().map(item_ref).collect(),
        unconfirmed: !ranked,
    }
}

pub fn build_week(
    cfg: &NewsConfig,
    run_date: NaiveDate,
    cutoff: i64,
    window_start: i64,
    ranked: &[Classified],
    watch: &[Classified],
    problems: Vec<SourceProblem>,
) -> WeekDoc {
    let list = |items: &[Classified], is_ranked: bool| {
        items
            .iter()
            .enumerate()
            .map(|(n, c)| week_story(cfg, c, n + 1, is_ranked))
            .collect()
    };
    WeekDoc {
        schema: SCHEMA.to_string(),
        show_id: cfg.id.clone(),
        run_date: run_date.format("%Y-%m-%d").to_string(),
        cutoff_at: cutoff,
        window_start,
        top_n: cfg.top_n,
        stories: list(ranked, true),
        watch: list(watch, false),
        problems,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::news::cluster::ClusterItem;
    use crate::news::shows::{JPLAUNCH_SHOW, builtin_show};
    use std::collections::BTreeSet;
    use url::Url;

    fn def() -> &'static ShowDef {
        builtin_show(JPLAUNCH_SHOW).unwrap()
    }

    fn item(id: &str, title: &str, role: &str, host: &str, primary: bool) -> ClusterItem {
        ClusterItem {
            id: id.into(),
            source_id: format!("src-{role}"),
            role: role.into(),
            publisher_host: host.into(),
            canonical_url: Url::parse(&format!("https://{host}/{id}")).unwrap(),
            title: title.into(),
            first_seen_at: 1_800_000_000,
            is_primary: primary,
            links: vec![],
            standalone: true,
            unconfirmed: false,
        }
    }

    fn cand(items: Vec<ClusterItem>) -> Candidate {
        Candidate {
            key: items[0].id.clone(),
            publishers: crate::news::rank::count_publishers(&items, &def().ranking),
            items,
            hn_points_per_hour: None,
            jp_covered: BTreeSet::new(),
        }
    }

    fn verdict_of(c: &Candidate) -> Verdict {
        verdict(c, category(c, def()), &def().ranking)
    }

    #[test]
    fn keyword_category_beats_role() {
        let c = cand(vec![item(
            "a",
            "宿泊税を引き上げ",
            "anime_press",
            "a.example",
            false,
        )]);
        assert_eq!(category(&c, def()).id, "travel_rules");
    }

    #[test]
    fn ascii_keywords_ignore_case() {
        let c = cand(vec![item(
            "a",
            "New JR PASS price",
            "trade_press",
            "a.example",
            false,
        )]);
        assert_eq!(category(&c, def()).id, "transport");
    }

    #[test]
    fn role_category_when_no_keyword() {
        let c = cand(vec![item(
            "a",
            "新作発表",
            "anime_press",
            "a.example",
            false,
        )]);
        assert_eq!(category(&c, def()).id, "anime");
    }

    #[test]
    fn role_uses_the_earliest_standalone_item() {
        let mut lead = item("a", "新作発表", "transport", "a.example", false);
        lead.standalone = false;
        lead.first_seen_at -= 100;
        let c = cand(vec![
            lead,
            item("b", "新作発表", "anime_press", "b.example", false),
        ]);
        assert_eq!(category(&c, def()).id, "anime");
    }

    #[test]
    fn unmatched_story_is_other() {
        let c = cand(vec![item(
            "a",
            "新作発表",
            "trade_press",
            "a.example",
            false,
        )]);
        assert_eq!(category(&c, def()).id, "other");
    }

    #[test]
    fn travel_rules_without_official_goes_to_watch() {
        let press = vec![
            item("a", "JESTA導入へ", "trade_press", "a.example", false),
            item("b", "JESTA導入へ", "trade_press", "b.example", false),
        ];
        assert_eq!(verdict_of(&cand(press.clone())), Verdict::Watch);
        let mut with_official = press;
        with_official.push(item("c", "JESTA導入へ", "official", "c.go.jp", true));
        assert_eq!(verdict_of(&cand(with_official)), Verdict::Rank);
    }

    #[test]
    fn anime_needs_issuer_or_two_anime_publishers() {
        let mixed = cand(vec![
            item("a", "新作アニメ", "anime_press", "a.example", false),
            item("b", "New anime", "english_press", "b.example", false),
        ]);
        assert_eq!(verdict_of(&mixed), Verdict::Drop);
        let two = cand(vec![
            item("a", "新作アニメ", "anime_press", "a.example", false),
            item("b", "新作アニメ", "anime_press", "b.example", false),
        ]);
        assert_eq!(verdict_of(&two), Verdict::Rank);
        let issuer = cand(vec![item("a", "新作アニメ", "issuer", "a.example", true)]);
        assert_eq!(verdict_of(&issuer), Verdict::Rank);
        assert_eq!(tier(&issuer, &def().ranking), Some(Tier::B));
    }

    #[test]
    fn plain_story_needs_a_tier() {
        let one = cand(vec![item(
            "a",
            "新作発表",
            "trade_press",
            "a.example",
            false,
        )]);
        assert_eq!(verdict_of(&one), Verdict::Drop);
    }

    fn cl(key: &str, category: &str) -> Classified {
        Classified {
            candidate: Candidate {
                key: key.into(),
                items: vec![],
                publishers: 0,
                hn_points_per_hour: None,
                jp_covered: BTreeSet::new(),
            },
            category: category.into(),
        }
    }

    fn keys(v: &[Classified]) -> Vec<&str> {
        v.iter().map(|c| c.candidate.key.as_str()).collect()
    }

    fn spec() -> &'static SpreadSpec {
        def().spread.as_ref().unwrap()
    }

    #[test]
    fn spread_caps_a_category_at_three() {
        let input = vec![
            cl("s1", "seasonal"),
            cl("s2", "seasonal"),
            cl("s3", "seasonal"),
            cl("s4", "seasonal"),
            cl("s5", "seasonal"),
            cl("t", "travel_rules"),
            cl("a1", "anime"),
            cl("tr", "transport"),
            cl("a2", "anime"),
        ];
        let out = spread(input, spec());
        assert_eq!(
            keys(&out),
            ["s1", "s2", "s3", "t", "a1", "tr", "a2", "s4", "s5"]
        );
    }

    #[test]
    fn spread_lifts_a_sightseeing_story_into_the_top_five() {
        let cats = [
            "seasonal",
            "anime",
            "transport",
            "other",
            "seasonal",
            "anime",
            "transport",
            "other",
        ];
        let mut input: Vec<Classified> = cats
            .iter()
            .enumerate()
            .map(|(n, c)| cl(&format!("p{}", n + 1), c))
            .collect();
        input.push(cl("sight", "sightseeing"));
        input.push(cl("p10", "other"));
        let out = spread(input, spec());
        assert_eq!(
            keys(&out),
            [
                "p1", "p2", "p3", "p4", "sight", "p5", "p6", "p7", "p8", "p10"
            ]
        );
    }

    #[test]
    fn spread_fills_from_overflow_when_others_run_out() {
        let mut input: Vec<Classified> =
            (1..=5).map(|n| cl(&format!("s{n}"), "seasonal")).collect();
        input.push(cl("a1", "anime"));
        input.push(cl("a2", "anime"));
        // The two anime stories come after the cap is hit, so they enter top.
        let out = spread(input, spec());
        assert_eq!(keys(&out), ["s1", "s2", "s3", "a1", "a2", "s4", "s5"]);
    }

    #[test]
    fn spread_keeps_order_without_an_eligible_must_include() {
        let input: Vec<Classified> = (1..=8)
            .map(|n| cl(&format!("p{n}"), if n % 2 == 0 { "anime" } else { "other" }))
            .collect();
        let out = spread(input, spec());
        // The cap defers p7 and p8, which were last anyway: order is kept.
        assert_eq!(keys(&out), ["p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"]);
    }

    #[test]
    fn spread_with_fewer_stories_than_within() {
        let input = vec![cl("a", "other"), cl("b", "anime"), cl("c", "seasonal")];
        assert_eq!(keys(&spread(input, spec())), ["a", "b", "c"]);
    }

    #[test]
    fn spread_inserts_at_the_end_when_top_is_short() {
        let input = vec![cl("a", "other"), cl("b", "anime"), cl("c", "sightseeing")];
        let out = spread(input, spec());
        assert_eq!(keys(&out), ["a", "b", "c"]);
        let input = vec![cl("a", "other"), cl("b", "anime")];
        assert_eq!(keys(&spread(input, spec())), ["a", "b"]);
    }

    #[test]
    fn watch_is_capped_at_three() {
        let cfg =
            NewsConfig::from_def(builtin_show(JPLAUNCH_SHOW).unwrap(), chrono_tz::Asia::Tokyo);
        let candidates: Vec<Candidate> = (0..5)
            .map(|n| {
                cand(vec![item(
                    &format!("w{n}"),
                    "入国ルール変更",
                    "trade_press",
                    &format!("w{n}.example"),
                    false,
                )])
            })
            .collect();
        let prepared = Prepared {
            window_start: 0,
            candidates,
            problems: vec![],
        };
        let (ranked, watch) = rank_week(prepared, &cfg);
        assert!(ranked.is_empty());
        assert_eq!(keys(&watch), ["w0", "w1", "w2"]);
    }

    #[test]
    fn rank_week_truncates_and_build_week_numbers_from_one() {
        let cfg =
            NewsConfig::from_def(builtin_show(JPLAUNCH_SHOW).unwrap(), chrono_tz::Asia::Tokyo);
        let candidates: Vec<Candidate> = (0..17)
            .map(|n| {
                cand(vec![item(
                    &format!("r{n}"),
                    "新作発表",
                    "official",
                    &format!("r{n}.go.jp"),
                    true,
                )])
            })
            .collect();
        let prepared = Prepared {
            window_start: 5,
            candidates,
            problems: vec![],
        };
        let (ranked, _) = rank_week(prepared, &cfg);
        assert_eq!(ranked.len(), MAX_STORIES);
        let w = cand(vec![item(
            "w",
            "入国ルール",
            "trade_press",
            "w.example",
            false,
        )]);
        let watch_in = [Classified {
            candidate: w,
            category: "travel_rules".into(),
        }];
        let date = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
        let doc = build_week(&cfg, date, 10, 5, &ranked, &watch_in, vec![]);
        assert_eq!(doc.schema, SCHEMA);
        assert_eq!(doc.run_date, "2026-12-11");
        assert_eq!(doc.stories[0].position, 1);
        assert_eq!(doc.stories[0].tier, Some(Tier::B));
        assert_eq!(doc.stories[0].category_label, "その他");
        assert!(!doc.stories[0].unconfirmed);
        assert_eq!(doc.watch[0].position, 1);
        assert_eq!(doc.watch[0].tier, None);
        assert!(doc.watch[0].unconfirmed);
        let json = serde_json::to_value(&doc).unwrap();
        assert!(json.get("showId").is_some() && json["stories"][0].get("categoryLabel").is_some());
    }
}
