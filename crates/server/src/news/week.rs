//! The weekly show: categories, verdicts and the spread rule (pure: no
//! database, no network), then the weekly cutoff run, which stores the
//! ranked stories, the 【未確認】 watch list and the default selections.

use chrono::{Days, NaiveDate};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::NewsError;
use super::config::NewsConfig;
use super::rank::{
    self, Candidate, ItemRef, MAX_STORIES, Prepared, RunId, SourceProblem, Tier, item_ref, tier,
};
use super::schedule::{cutoff_at, pick_deadline, run_date_for};
use super::shows::{CategorySpec, PublisherRule, RankingSpec, SelectionSpec, ShowDef, SpreadSpec};
use super::sources;

pub const SCHEMA: &str = "news-week/v1";
/// At most this many unconfirmed stories are listed.
pub const WATCH_MAX: usize = 3;

const OTHER: &str = "other";
/// The week before a cutoff in which a show must have read items for its
/// run to count as missed.
const WEEK_SECONDS: i64 = 7 * 24 * 3600;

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

/// Whether `keyword` is in `title`. An ASCII keyword matches whole words,
/// ignoring ASCII case: `visa` is in "New visa rules" and "e-visa" but not
/// in "advisable". A neighbour that is not an ASCII letter or digit, such as
/// a space, `-` or a Japanese character, ends a word. Any other keyword
/// (Japanese has no spaces) matches anywhere in the title.
fn keyword_in(title: &str, keyword: &str) -> bool {
    if !keyword.is_ascii() {
        return title.contains(keyword);
    }
    if keyword.is_empty() {
        return false;
    }
    // ASCII lowercasing keeps every byte offset, so the offsets below index
    // `title` too; a byte of a multi-byte character is never alphanumeric.
    let (title, keyword) = (title.to_ascii_lowercase(), keyword.to_ascii_lowercase());
    let bytes = title.as_bytes();
    let outside_word = |at: Option<&u8>| at.is_none_or(|b| !b.is_ascii_alphanumeric());
    title.match_indices(&keyword).any(|(start, found)| {
        let before = start.checked_sub(1).and_then(|i| bytes.get(i));
        outside_word(before) && outside_word(bytes.get(start + found.len()))
    })
}

/// Whether any of the category's keywords is in `title` once its excluded
/// words are taken out.
fn category_keyword_in(title: &str, cat: &CategorySpec) -> bool {
    let mut rest = title.to_string();
    for word in cat.exclude_keywords.iter().filter(|w| !w.is_empty()) {
        // A space ends an ASCII word, so no keyword spans the gap.
        rest = rest.replace(word.as_str(), " ");
    }
    cat.keywords.iter().any(|k| keyword_in(&rest, k))
}

/// The first category with a keyword in any item's title, else the first
/// whose roles hold the earliest standalone item's role, else `other`.
pub fn category<'a>(c: &Candidate, def: &'a ShowDef) -> &'a CategorySpec {
    let by_keyword = def
        .categories
        .iter()
        .find(|cat| c.items.iter().any(|i| category_keyword_in(&i.title, cat)));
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

/// Whether one group of items that may back each other (see
/// `Candidate::backing_groups`) has `rule.at_least` publishers in the
/// rule's roles and enough publishers for tier C.
fn enough_in_roles(c: &Candidate, rule: &PublisherRule, rules: &RankingSpec) -> bool {
    c.backing_groups().iter().any(|group| {
        rank::hosts_in_roles(group, &rule.roles) >= rule.at_least
            && rank::hosts_in_roles(group, &rules.publisher_roles) >= rules.tier_c_min_publishers
    })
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
        Some(rule) if !(enough_in_roles(c, rule, rules) && ranks) => Verdict::Drop,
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
    /// Watched pages that re-baselined in the window: no item came from
    /// them in that read. Left out when empty, as before this field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relisted: Vec<RelistedPage>,
}

/// A watched page that re-baselined at `at` (a redesign or a changed
/// prefix). Not a failure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelistedPage {
    pub name: String,
    pub at: i64,
}

/// The show's watched pages that re-baselined in `[from, to)`.
pub fn relisted_pages(
    conn: &Connection,
    show_id: &str,
    from: i64,
    to: i64,
) -> Result<Vec<RelistedPage>, NewsError> {
    Ok(sources::relisted(conn, show_id, from, to)?
        .into_iter()
        .map(|(name, at)| RelistedPage { name, at })
        .collect())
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
        relisted: Vec::new(),
    }
}

// ---- the weekly run ----

/// A story's place in the long video and the shorts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub position: u8,
    pub kept: bool,
    pub short: bool,
    /// False while the row is the show's default.
    pub by_creator: bool,
}

/// Whether the show read any item in the week before `cutoff`: an item of a
/// source joined to it (enabled or not) first seen in
/// `[cutoff - 7 d, cutoff)`. A weekly run is recorded missed only then.
pub fn polled_before_cutoff(
    conn: &Connection,
    cfg: &NewsConfig,
    cutoff: i64,
) -> Result<bool, NewsError> {
    Ok(conn.query_row(
        "SELECT EXISTS(
            SELECT 1 FROM news_items i
            JOIN news_show_sources j ON j.source_id = i.source_id AND j.show_id = ?1
            WHERE i.first_seen_at >= ?2 AND i.first_seen_at < ?3)",
        params![cfg.id, cutoff.saturating_sub(WEEK_SECONDS), cutoff],
        |r| r.get(0),
    )?)
}

/// The week's document for a run ending at `cutoff`, and its ranked
/// stories. Reads only.
fn week_doc(
    conn: &Connection,
    cfg: &NewsConfig,
    run_date: NaiveDate,
    cutoff: i64,
) -> Result<(WeekDoc, Vec<Classified>), NewsError> {
    let mut prepared = rank::prepare(conn, cfg, cutoff)?;
    let window_start = prepared.window_start;
    let problems = std::mem::take(&mut prepared.problems);
    let (ranked, watch) = rank_week(prepared, cfg);
    let mut doc = build_week(
        cfg,
        run_date,
        cutoff,
        window_start,
        &ranked,
        &watch,
        problems,
    );
    doc.relisted = relisted_pages(conn, &cfg.id, window_start, cutoff)?;
    Ok((doc, ranked))
}

/// What the show's next weekly run would list if its cutoff were `now`:
/// the document `run_week_cutoff` stores, built from stored items the same
/// way. No network and no write. The run date is the latest cutoff's, or
/// the next one's once the latest has a run or its late window is over.
pub fn preview(conn: &Connection, cfg: &NewsConfig, now: i64) -> Result<WeekDoc, NewsError> {
    let latest = run_date_for(now, cfg);
    let late_over =
        now >= cutoff_at(latest, cfg.cutoff_jst).saturating_add(cfg.cadence.late_start_seconds());
    let has_run =
        rank::existing_run(conn, &cfg.id, &latest.format("%Y-%m-%d").to_string())?.is_some();
    let run_date = if late_over || has_run {
        latest.checked_add_days(Days::new(7)).unwrap_or(latest)
    } else {
        latest
    };
    Ok(week_doc(conn, cfg, run_date, now)?.0)
}

/// Ranks the week and stores the run, its stories and the default
/// selections in one `IMMEDIATE` transaction. No network. Idempotent per
/// show and run date: a second call returns the first run's id. Watch
/// stories are kept only in the stored document.
pub fn run_week_cutoff(
    conn: &mut Connection,
    cfg: &NewsConfig,
    run_date: NaiveDate,
    cutoff_at: i64,
    now: i64,
) -> Result<RunId, NewsError> {
    let limits = cfg
        .def
        .selection
        .as_ref()
        .ok_or_else(|| NewsError::Invalid(format!("{}: no selection limits", cfg.id)))?;
    let date_text = run_date.format("%Y-%m-%d").to_string();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(id) = rank::existing_run(&tx, &cfg.id, &date_text)? {
        return Ok(id);
    }
    let (doc, ranked) = week_doc(&tx, cfg, run_date, cutoff_at)?;
    let window_start = doc.window_start;
    let ranked_json = serde_json::to_string(&doc)
        .map_err(|e| NewsError::Invalid(format!("week document: {e}")))?;
    let problems_json = serde_json::to_string(&doc.problems)
        .map_err(|e| NewsError::Invalid(format!("problems document: {e}")))?;

    let run_id = rank::new_run_id()?;
    tx.execute(
        "INSERT INTO news_runs
            (id, show_id, run_date, state, cutoff_at, window_start, ranked_json, problems_json,
             created_at, pick_deadline_at)
         VALUES (?1, ?2, ?3, 'ranked', ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            run_id,
            cfg.id,
            date_text,
            cutoff_at,
            window_start,
            ranked_json,
            problems_json,
            now,
            pick_deadline(now, cfg, run_date),
        ],
    )?;
    for (classified, story) in ranked.iter().zip(&doc.stories) {
        let tier = story
            .tier
            .ok_or_else(|| NewsError::Invalid("a ranked weekly story has no tier".into()))?;
        tx.execute(
            "INSERT INTO news_run_stories
                (run_id, story_key, position, tier, headline, primary_item_id,
                 publishers, hn_points_per_hour, jp_covered, category)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, 0, ?8)",
            params![
                run_id,
                story.key,
                story.position,
                tier.as_str(),
                story.headline,
                story.primary.as_ref().map(|p| p.id.as_str()),
                story.publishers,
                story.category,
            ],
        )?;
        for item in &classified.candidate.items {
            tx.execute(
                "INSERT INTO news_run_story_items(run_id, story_key, item_id) VALUES (?1, ?2, ?3)",
                params![run_id, story.key, item.id],
            )?;
        }
    }
    let shown = doc.stories.len().min(usize::from(cfg.top_n));
    for story in &doc.stories[..shown] {
        let kept = story.position <= limits.keep_default;
        // A short is always kept (the table checks it).
        let short = kept && story.position <= limits.shorts_default;
        tx.execute(
            "INSERT INTO news_run_selections
                (run_id, position, kept, short, changed_by, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'default', ?5)",
            params![run_id, story.position, kept, short, now],
        )?;
    }
    tx.commit()?;
    Ok(RunId(run_id))
}

/// The run's selections by position.
pub fn selections(conn: &Connection, run_id: &str) -> Result<Vec<Selection>, NewsError> {
    let mut statement = conn.prepare(
        "SELECT position, kept, short, changed_by FROM news_run_selections
         WHERE run_id = ?1 ORDER BY position",
    )?;
    let rows = statement.query_map([run_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, bool>(1)?,
            r.get::<_, bool>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (position, kept, short, changed_by) = row?;
        let position = u8::try_from(position)
            .map_err(|_| NewsError::Invalid(format!("selection position {position}")))?;
        out.push(Selection {
            position,
            kept,
            short,
            by_creator: changed_by == "creator",
        });
    }
    Ok(out)
}

/// Which mark a weekly button changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionField {
    /// In or out of the long video.
    Keep,
    /// A short or not.
    Short,
}

/// What a press did to a run's selections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Toggle {
    /// Every row of the run after the press.
    Changed(Vec<Selection>),
    /// Why the press was refused. Nothing changed.
    Refused(String),
}

/// Flips one mark of the story at `position` within the show's limits and
/// stores the rows it changed as the creator's. The minimums are at most the
/// number of stories shown. A short is always kept, so marking a dropped
/// story as a short also keeps it, and dropping a short also unmarks it; when
/// that second change breaks a limit, the press is refused and nothing
/// changes. Deadlines are the caller's.
pub fn toggle(
    conn: &Connection,
    run_id: &str,
    position: u8,
    field: SelectionField,
    limits: &SelectionSpec,
    now: i64,
) -> Result<Toggle, NewsError> {
    let mut rows = selections(conn, run_id)?;
    let Some(at) = rows.iter().position(|s| s.position == position) else {
        return Ok(Toggle::Refused(super::telegram::NOT_FOUND.to_string()));
    };
    let shown = u8::try_from(rows.len()).unwrap_or(u8::MAX);
    let keep_min = limits.keep_min.min(shown);
    let shorts_min = limits.shorts_min.min(shown);
    let count =
        |rows: &[Selection], f: fn(&Selection) -> bool| rows.iter().filter(|s| f(s)).count();
    let kept = count(&rows, |s| s.kept);
    let shorts = count(&rows, |s| s.short);
    let row = rows[at];
    let (new_kept, new_short) = match field {
        SelectionField::Keep if row.kept => (false, false),
        SelectionField::Keep => (true, false),
        SelectionField::Short if row.short => (true, false),
        SelectionField::Short => (true, true),
    };
    let after = |total: usize, was: bool, now: bool| total - usize::from(was) + usize::from(now);
    let kept_after = after(kept, row.kept, new_kept);
    let shorts_after = after(shorts, row.short, new_short);
    let refusal = if kept_after > kept && kept_after > usize::from(limits.keep_max) {
        Some(format!(
            "動画は{}本までです。先にほかを外してください。",
            limits.keep_max
        ))
    } else if kept_after < kept && kept_after < usize::from(keep_min) {
        Some(format!("動画は{keep_min}本より少なくできません。"))
    } else if shorts_after > shorts && shorts_after > usize::from(limits.shorts_max) {
        Some(format!("ショートは{}本までです。", limits.shorts_max))
    } else if shorts_after < shorts && shorts_after < usize::from(shorts_min) {
        Some(format!("ショートは{shorts_min}本より少なくできません。"))
    } else {
        None
    };
    if let Some(text) = refusal {
        return Ok(Toggle::Refused(text));
    }
    conn.execute(
        "UPDATE news_run_selections SET kept = ?3, short = ?4, changed_by = 'creator',
            updated_at = ?5
         WHERE run_id = ?1 AND position = ?2",
        params![run_id, position, new_kept, new_short, now],
    )?;
    rows[at] = Selection {
        position,
        kept: new_kept,
        short: new_short,
        by_creator: true,
    };
    Ok(Toggle::Changed(rows))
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
            published_at: None,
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
            backing_parts: None,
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
    fn ascii_keywords_match_whole_words() {
        assert!(!keyword_in("It is advisable to book early", "visa"));
        assert!(!keyword_in("Visas, visitors and more", "visa"));
        assert!(!keyword_in("Superanime week", "anime"));
        assert!(keyword_in("New VISA rules for visitors", "visa"));
        assert!(keyword_in("e-visa: apply online", "visa"));
        assert!(keyword_in("Changes to tax-free shopping", "tax-free"));
        assert!(keyword_in("JR Pass価格改定", "JR Pass"));
        assert!(keyword_in("新しいvisa制度", "visa"));
        assert!(keyword_in("Visit Japan Web", "Visit Japan Web"));
        // The second occurrence counts when the first is inside a word.
        assert!(keyword_in("advisable visa", "visa"));
        let c = cand(vec![item(
            "a",
            "It is advisable to book early",
            "trade_press",
            "a.example",
            false,
        )]);
        assert_ne!(category(&c, def()).id, "travel_rules");
    }

    #[test]
    fn non_ascii_keywords_match_inside_text() {
        assert!(keyword_in("訪日客の免税制度を見直し", "免税"));
        assert!(keyword_in("桜の開花予想", "開花"));
        assert!(!keyword_in("桜の開花予想", "紅葉"));
    }

    fn category_of(title: &str) -> &'static str {
        let c = cand(vec![item("a", title, "trade_press", "a.example", false)]);
        category(&c, def()).id.as_str()
    }

    #[test]
    fn a_duty_free_shop_is_not_a_rule_change() {
        assert_ne!(
            category_of("羽田空港に新しい免税店がオープン"),
            "travel_rules"
        );
        // The rule itself still is.
        assert_eq!(category_of("訪日客の免税制度を見直し"), "travel_rules");
        assert_eq!(
            category_of("免税店で使える新しい免税手続きへ"),
            "travel_rules",
            "a second, plain 免税 still counts"
        );
    }

    #[test]
    fn visitor_numbers_are_not_a_rule_change() {
        assert_ne!(
            category_of("訪日外国人の入国者数、11月は過去最多"),
            "travel_rules"
        );
        assert_ne!(category_of("10月の出入国者数を公表"), "travel_rules");
        assert_ne!(category_of("出入国者の統計速報"), "travel_rules");
        assert_eq!(category_of("入国審査の顔認証ゲートを拡大"), "travel_rules");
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

    const DAY: i64 = 24 * 3600;

    fn on_day(mut item: ClusterItem, day: i64) -> ClusterItem {
        item.first_seen_at += day * DAY;
        item
    }

    /// The verdicts of the stories the show makes from `items`, clustered
    /// the way the weekly run does (its stop terms, a 10-day window).
    fn week_verdicts(items: Vec<ClusterItem>) -> Vec<(Vec<String>, Verdict)> {
        let by_id: std::collections::HashMap<String, ClusterItem> =
            items.into_iter().map(|i| (i.id.clone(), i)).collect();
        rank::candidates_of(&by_id, def(), 10 * DAY)
            .iter()
            .map(|c| {
                let ids = c.items.iter().map(|i| i.id.clone()).collect();
                (ids, verdict_of(c))
            })
            .collect()
    }

    fn assert_none_ranks(items: Vec<ClusterItem>) {
        let verdicts = week_verdicts(items.clone());
        assert!(
            verdicts.iter().all(|(_, v)| *v != Verdict::Rank),
            "{verdicts:?}"
        );
        for one in items {
            assert_eq!(week_verdicts(vec![one])[0].1, Verdict::Drop);
        }
    }

    #[test]
    fn two_season_2_titles_are_not_one_ranked_story() {
        assert_none_ranks(vec![
            on_day(
                item(
                    "frieren",
                    "Frieren Anime Season 2 Reveals New Visual",
                    "anime_press",
                    "www.animenewsnetwork.com",
                    false,
                ),
                0,
            ),
            on_day(
                item(
                    "dandadan",
                    "Dandadan Anime Season 2 Premieres in July",
                    "anime_press",
                    "animecorner.me",
                    false,
                ),
                6,
            ),
        ]);
    }

    #[test]
    fn generic_english_version_words_are_stop_terms() {
        let stop: BTreeSet<String> = def()
            .cluster
            .stop_terms
            .iter()
            .map(|t| t.to_lowercase())
            .collect();
        for title in [
            "Frieren Season 2",
            "Haneda Terminal 2 opens",
            "Top 10 onsen towns",
            "Part 2 of the series",
            "Blu-ray Vol 2 release",
            "Episode 12 preview",
            "Chapter 3 out now",
            "Day 1 report",
        ] {
            assert!(
                crate::news::cluster::distinctive_terms(title, &stop).is_empty(),
                "{title}"
            );
        }
    }

    #[test]
    fn two_generic_japanese_words_do_not_back_a_story() {
        assert_none_ranks(vec![
            on_day(
                item(
                    "jtb",
                    "JTB、北海道ツアーを販売",
                    "trade_press",
                    "www.traicy.com",
                    false,
                ),
                0,
            ),
            on_day(
                item(
                    "his",
                    "HIS、沖縄ツアーを販売",
                    "trade_press",
                    "www.travelvoice.jp",
                    false,
                ),
                1,
            ),
            on_day(
                item(
                    "okinawa",
                    "沖縄の新ホテル、訪日客向けツアーを販売",
                    "trade_press",
                    "yamatogokoro.jp",
                    false,
                ),
                2,
            ),
        ]);
        assert_none_ranks(vec![
            on_day(
                item(
                    "shibuya",
                    "渋谷に新ホテルがオープン、訪日客を狙う",
                    "trade_press",
                    "www.traicy.com",
                    false,
                ),
                0,
            ),
            on_day(
                item(
                    "umeda",
                    "梅田に新ホテルがオープン",
                    "trade_press",
                    "honichi.com",
                    false,
                ),
                3,
            ),
        ]);
    }

    /// The candidates of `items`, clustered as the weekly run does, for `show`.
    fn candidates_for(items: Vec<ClusterItem>, show: &ShowDef) -> Vec<Candidate> {
        let by_id: std::collections::HashMap<String, ClusterItem> =
            items.into_iter().map(|i| (i.id.clone(), i)).collect();
        rank::candidates_of(&by_id, show, 10 * DAY)
    }

    /// Two outlets telling one event in their own words often share only
    /// its name and what happened. Seen within the show's
    /// `termCorroborationHours`, they back each other and the story ranks.
    #[test]
    fn two_outlets_on_one_event_within_72_hours_corroborate() {
        assert_eq!(def().cluster.term_corroboration_hours, Some(72));
        let pairs = [
            (
                ("姫路城で冬のライトアップ", "trade_press", "www.traicy.com"),
                (
                    "姫路城ライトアップが始まる",
                    "english_press",
                    "www.tokyoweekender.com",
                ),
                1,
            ),
            (
                (
                    "JR東日本、新幹線の運賃を値上げ",
                    "trade_press",
                    "www.traicy.com",
                ),
                (
                    "JR東日本が運賃改定を申請、新幹線も対象",
                    "trade_press",
                    "www.travelvoice.jp",
                ),
                2,
            ),
            (
                (
                    "『葬送のフリーレン』第2期、2026年1月より放送開始！PV第2弾公開",
                    "anime_press",
                    "animeanime.jp",
                ),
                (
                    "TVアニメ『葬送のフリーレン』第2期の放送日が決定",
                    "anime_press",
                    "natalie.mu",
                ),
                3,
            ),
        ];
        for ((a, a_role, a_host), (b, b_role, b_host), days) in pairs {
            let items = vec![
                item("a", a, a_role, a_host, false),
                // Just inside 72 hours at three days.
                ClusterItem {
                    first_seen_at: 1_800_000_000 + days * DAY - i64::from(days == 3),
                    ..item("b", b, b_role, b_host, false)
                },
            ];
            let stories = candidates_for(items, def());
            assert_eq!(stories.len(), 1, "{a} / {b}");
            assert_eq!(stories[0].publishers, 2, "{a} / {b}");
            assert_eq!(verdict_of(&stories[0]), Verdict::Rank, "{a} / {b}");
        }
    }

    /// Two shared words still group items seen days apart, but the older
    /// one is a different event: the two never back each other.
    #[test]
    fn shared_words_days_apart_group_but_do_not_corroborate() {
        let items = vec![
            item(
                "a",
                "京都市、宿泊税の引き上げを検討",
                "trade_press",
                "www.traicy.com",
                false,
            ),
            on_day(
                item(
                    "b",
                    "京都市の宿泊税、来年から変更",
                    "trade_press",
                    "www.travelvoice.jp",
                    false,
                ),
                5,
            ),
        ];
        let stories = candidates_for(items.clone(), def());
        assert_eq!(stories.len(), 1, "two shared words still group");
        assert_eq!(stories[0].publishers, 1);
        assert_ne!(verdict_of(&stories[0]), Verdict::Rank);
        // A show that leaves the setting unset counts the whole story.
        let mut unset = def().clone();
        unset.cluster.term_corroboration_hours = None;
        let stories = candidates_for(items, &unset);
        assert_eq!(stories.len(), 1);
        assert_eq!(stories[0].publishers, 2);
    }

    /// After the Mac was off for days, one poll first sees a whole backlog
    /// at once. The window then compares when each item was published.
    #[test]
    fn a_backlog_seen_in_one_poll_is_timed_by_publication() {
        let pair = |a_published: Option<i64>, b_published: Option<i64>| {
            let seen = 1_800_000_000 + 6 * DAY;
            vec![
                ClusterItem {
                    first_seen_at: seen,
                    published_at: a_published,
                    ..item(
                        "a",
                        "東京タワー、冬のイルミネーション点灯式",
                        "trade_press",
                        "www.traicy.com",
                        false,
                    )
                },
                ClusterItem {
                    first_seen_at: seen,
                    published_at: b_published,
                    ..item(
                        "b",
                        "東京タワーのイルミネーション、来年は中止へ",
                        "trade_press",
                        "www.travelvoice.jp",
                        false,
                    )
                },
            ]
        };
        let day = |d: i64| Some(1_800_000_000 + d * DAY);
        // Published 5 days apart: grouped, but each counts alone.
        let stories = candidates_for(pair(day(0), day(5)), def());
        assert_eq!(stories.len(), 1);
        assert_eq!(stories[0].publishers, 1);
        assert_eq!(verdict_of(&stories[0]), Verdict::Drop);
        // Published 2 days apart: they back each other.
        let stories = candidates_for(pair(day(3), day(5)), def());
        assert_eq!(stories[0].publishers, 2);
        assert_eq!(verdict_of(&stories[0]), Verdict::Rank);
        // No publication time: first seen together, as before.
        let stories = candidates_for(pair(None, None), def());
        assert_eq!(stories[0].publishers, 2);
        // One unknown: the known one is still timed by its publication.
        let stories = candidates_for(pair(day(0), None), def());
        assert_eq!(stories[0].publishers, 1);
        // A publication time after first seen is not trusted over it.
        let stories = candidates_for(pair(day(30), day(31)), def());
        assert_eq!(stories[0].publishers, 2);
    }

    /// Generic words are stop terms, so without them two titles from one
    /// day group, and corroborate, as one story.
    #[test]
    fn without_stop_terms_generic_words_would_corroborate() {
        let mut bare = def().clone();
        bare.cluster.stop_terms.clear();
        let items = vec![
            item(
                "shibuya",
                "渋谷に新ホテルがオープン",
                "trade_press",
                "www.traicy.com",
                false,
            ),
            item(
                "umeda",
                "梅田に新ホテルがオープン",
                "trade_press",
                "honichi.com",
                false,
            ),
        ];
        let stories = candidates_for(items.clone(), &bare);
        assert_eq!(stories.len(), 1);
        assert_eq!(stories[0].publishers, 2);
        assert_eq!(
            candidates_for(items, def()).len(),
            2,
            "the stop terms split them"
        );
    }

    /// The same story told by two publishers, sharing three terms, still
    /// counts both.
    #[test]
    fn three_shared_terms_corroborate() {
        let items = [
            item(
                "a",
                "京都市、宿泊税を最大1万円に引き上げへ",
                "trade_press",
                "www.traicy.com",
                false,
            ),
            on_day(
                item(
                    "b",
                    "京都市の宿泊税、1万円に 来年3月から",
                    "trade_press",
                    "www.travelvoice.jp",
                    false,
                ),
                1,
            ),
        ];
        let by_id: std::collections::HashMap<String, ClusterItem> =
            items.into_iter().map(|i| (i.id.clone(), i)).collect();
        let stories = rank::candidates_of(&by_id, def(), 10 * DAY);
        assert_eq!(stories.len(), 1);
        assert_eq!(stories[0].publishers, 2);
    }

    fn cl(key: &str, category: &str) -> Classified {
        Classified {
            candidate: Candidate {
                key: key.into(),
                items: vec![],
                publishers: 0,
                hn_points_per_hour: None,
                jp_covered: BTreeSet::new(),
                backing_parts: None,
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
        assert!(doc.relisted.is_empty());
        assert!(json.get("relisted").is_none(), "an empty list is left out");
    }

    // ---- the weekly run ----

    mod run {
        use super::super::*;
        use crate::db;
        use crate::news::rank::preview;
        use crate::news::schedule::cutoff_at;
        use crate::news::shows::{JPLAUNCH_SHOW, builtin_show};
        use chrono::NaiveTime;
        use rusqlite::{Connection, params};

        fn cfg() -> NewsConfig {
            NewsConfig::from_def(
                builtin_show(JPLAUNCH_SHOW).unwrap(),
                chrono_tz::America::Chicago,
            )
        }

        fn jst(date: &str, hm: &str) -> i64 {
            let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
            cutoff_at(d, NaiveTime::parse_from_str(hm, "%H:%M").unwrap())
        }

        fn friday() -> NaiveDate {
            NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()
        }

        fn cutoff() -> i64 {
            jst("2026-12-11", "21:00")
        }

        /// A migrated database with one official source joined to the
        /// weekly show.
        fn setup() -> Connection {
            let mut conn = db::open_in_memory().unwrap();
            db::migrate(&mut conn).unwrap();
            conn.execute_batch(
                "INSERT INTO news_shows(id,name,cadence) VALUES('jplaunch-news','Jplaunch News','weekly');
                 INSERT INTO news_sources(id,name,url,language,capture_pages,poll_active_minutes,poll_idle_minutes)
                    VALUES('gov','Gov','https://gov.example/feed','ja',0,120,120);
                 INSERT INTO news_show_sources(show_id,source_id,role,standalone,unconfirmed,enabled)
                    VALUES('jplaunch-news','gov','official',1,0,1);",
            )
            .unwrap();
            conn
        }

        fn add(conn: &Connection, id: &str, title: &str, first_seen: i64, published: Option<i64>) {
            conn.execute(
                "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,published_at,language)
                 VALUES(?1,'gov',?1,?2,?3,?4,?5,'ja')",
                params![id, format!("https://gov.example/{id}"), title, first_seen, published],
            )
            .unwrap();
        }

        const WORDS: [&str; 9] = [
            "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india",
        ];

        /// `n` unrelated official stories first seen on Thursday.
        fn stories(conn: &Connection, n: usize) {
            for (k, word) in WORDS.iter().take(n).enumerate() {
                let at = jst("2026-12-10", "12:00") + i64::try_from(k).unwrap();
                add(
                    conn,
                    &format!("i{k}"),
                    &format!("plain {word} story"),
                    at,
                    None,
                );
            }
        }

        fn count(conn: &Connection, sql: &str) -> i64 {
            conn.query_row(sql, [], |r| r.get(0)).unwrap()
        }

        fn stored(conn: &Connection, id: &RunId) -> WeekDoc {
            let json: String = conn
                .query_row(
                    "SELECT ranked_json FROM news_runs WHERE id = ?1",
                    [&id.0],
                    |r| r.get(0),
                )
                .unwrap();
            serde_json::from_str(&json).unwrap()
        }

        #[test]
        fn weekly_run_is_once_per_show_and_date() {
            let mut conn = setup();
            stories(&conn, 3);
            let now = cutoff() + 60;
            let first = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), now).unwrap();
            let again = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), now + 60).unwrap();
            assert_eq!(first, again);
            assert!(
                first.0.starts_with("nr_") && first.0.len() == 27,
                "{first:?}"
            );
            assert_eq!(count(&conn, "SELECT count(*) FROM news_runs"), 1);
            assert_eq!(count(&conn, "SELECT count(*) FROM news_run_stories"), 3);
            assert_eq!(count(&conn, "SELECT count(*) FROM news_run_selections"), 3);
            let (show, date, state, deadline, created): (String, String, String, i64, i64) = conn
                .query_row(
                    "SELECT show_id, run_date, state, pick_deadline_at, created_at FROM news_runs",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .unwrap();
            assert_eq!(
                (show.as_str(), date.as_str(), state.as_str()),
                (JPLAUNCH_SHOW, "2026-12-11", "ranked")
            );
            assert_eq!(deadline, jst("2026-12-12", "09:00"));
            assert_eq!(created, now);
            let doc = stored(&conn, &first);
            assert_eq!(doc.schema, SCHEMA);
            assert_eq!(doc.show_id, JPLAUNCH_SHOW);
            assert_eq!(doc.cutoff_at, cutoff());
            // The first weekly run looks back a week.
            assert_eq!(doc.window_start, cutoff() - 7 * 24 * 3600);
            let row: (String, String, i64, Option<f64>, i64) = conn
                .query_row(
                    "SELECT tier, category, publishers, hn_points_per_hour, jp_covered
                     FROM news_run_stories WHERE run_id = ?1 AND position = 1",
                    [&first.0],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                )
                .unwrap();
            assert_eq!(row, ("B".into(), "other".into(), 0, None, 0));
            assert_eq!(count(&conn, "SELECT count(*) FROM news_run_story_items"), 3);
        }

        #[test]
        fn preview_is_the_run_document_without_a_write() {
            let mut conn = setup();
            stories(&conn, 3);
            let changes = |conn: &Connection| count(conn, "SELECT total_changes()");
            let before = changes(&conn);
            let early = super::super::preview(&conn, &cfg(), jst("2026-12-11", "20:00")).unwrap();
            assert_eq!(early.run_date, "2026-12-11");
            let previewed = super::super::preview(&conn, &cfg(), cutoff()).unwrap();
            assert_eq!(changes(&conn), before, "the preview wrote nothing");
            assert_eq!(count(&conn, "SELECT count(*) FROM news_runs"), 0);
            let id = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), cutoff()).unwrap();
            assert_eq!(
                stored(&conn, &id),
                previewed,
                "the same document as the run"
            );
            // Once the week has its run, a preview is of the next one.
            for now in [jst("2026-12-12", "10:00"), jst("2026-12-14", "08:00")] {
                let next = super::super::preview(&conn, &cfg(), now).unwrap();
                assert_eq!(next.run_date, "2026-12-18");
                assert!(next.stories.is_empty(), "{next:?}");
            }
        }

        #[test]
        fn default_selection_keeps_five_and_shorts_three() {
            let mut conn = setup();
            stories(&conn, 9);
            let id = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), cutoff() + 60).unwrap();
            assert_eq!(stored(&conn, &id).stories.len(), 9);
            assert_eq!(count(&conn, "SELECT count(*) FROM news_run_stories"), 9);
            let rows = selections(&conn, &id.0).unwrap();
            assert_eq!(rows.len(), 7);
            for s in &rows {
                assert_eq!(s.kept, s.position <= 5, "{s:?}");
                assert_eq!(s.short, s.position <= 3, "{s:?}");
                assert!(!s.by_creator);
            }
            let positions: Vec<u8> = rows.iter().map(|s| s.position).collect();
            assert_eq!(positions, [1, 2, 3, 4, 5, 6, 7]);
            assert_eq!(
                count(
                    &conn,
                    "SELECT count(*) FROM news_run_selections WHERE changed_by = 'default'"
                ),
                7
            );
        }

        #[test]
        fn thin_week_defaults() {
            let mut conn = setup();
            stories(&conn, 2);
            let id = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), cutoff() + 60).unwrap();
            let rows = selections(&conn, &id.0).unwrap();
            assert_eq!(rows.len(), 2);
            assert!(rows.iter().all(|s| s.kept && s.short && !s.by_creator));
        }

        #[test]
        fn empty_week_has_a_run_and_no_selections() {
            let mut conn = setup();
            let id = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), cutoff() + 60).unwrap();
            assert!(stored(&conn, &id).stories.is_empty());
            assert!(selections(&conn, &id.0).unwrap().is_empty());
        }

        #[test]
        fn watch_stories_stay_out_of_the_stored_stories() {
            let mut conn = setup();
            conn.execute_batch(
                "INSERT INTO news_sources(id,name,url,language,capture_pages,poll_active_minutes,poll_idle_minutes)
                    VALUES('trade','Trade','https://trade.example/feed','ja',0,180,360);
                 INSERT INTO news_show_sources(show_id,source_id,role,standalone,unconfirmed,enabled)
                    VALUES('jplaunch-news','trade','trade_press',1,0,1);",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language)
                 VALUES('w','trade','w','https://trade.example/w','JESTA導入へ',?1,'ja')",
                [jst("2026-12-10", "12:00")],
            )
            .unwrap();
            stories(&conn, 1);
            let id = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), cutoff() + 60).unwrap();
            let doc = stored(&conn, &id);
            assert_eq!(doc.watch.len(), 1);
            assert_eq!(doc.stories.len(), 1);
            assert_eq!(count(&conn, "SELECT count(*) FROM news_run_stories"), 1);
            assert_eq!(
                count(
                    &conn,
                    "SELECT count(*) FROM news_run_story_items WHERE item_id = 'w'"
                ),
                0
            );
            assert_eq!(selections(&conn, &id.0).unwrap().len(), 1);
        }

        #[test]
        fn mac_off_mid_week_items_still_count() {
            let mut conn = setup();
            // Published Tue 09:00 JST, first seen Thu 12:00 JST: 51 h later.
            let seen = jst("2026-12-10", "12:00");
            add(
                &conn,
                "late",
                "plain kilo story",
                seen,
                Some(jst("2026-12-08", "09:00")),
            );
            // Published Wed 09:00: 27 h before it was seen.
            add(
                &conn,
                "fresh",
                "plain lima story",
                seen + 1,
                Some(jst("2026-12-09", "09:00")),
            );
            let id = run_week_cutoff(&mut conn, &cfg(), friday(), cutoff(), cutoff() + 60).unwrap();
            let weekly: Vec<String> = stored(&conn, &id)
                .stories
                .iter()
                .map(|s| s.headline.clone())
                .collect();
            assert!(
                weekly.contains(&"plain kilo story".to_string()),
                "{weekly:?}"
            );
            assert!(
                weekly.contains(&"plain lima story".to_string()),
                "{weekly:?}"
            );
            // The same show ranked daily keeps the 48 h backlog rule.
            let mut daily = cfg();
            daily.cadence = crate::news::config::Cadence::Daily;
            let value = preview(&conn, &daily, jst("2026-12-10", "13:00")).unwrap();
            let headlines: Vec<&str> = value["stories"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["headline"].as_str().unwrap())
                .collect();
            assert_eq!(headlines, ["plain lima story"]);
        }

        #[test]
        fn polled_counts_items_of_the_show_in_the_week_before_the_cutoff() {
            let conn = setup();
            assert!(!polled_before_cutoff(&conn, &cfg(), cutoff()).unwrap());
            // Seen after the cutoff, or more than a week before: not this week.
            add(&conn, "after", "plain after story", cutoff(), None);
            add(
                &conn,
                "old",
                "plain old story",
                cutoff() - 7 * 24 * 3600 - 1,
                None,
            );
            assert!(!polled_before_cutoff(&conn, &cfg(), cutoff()).unwrap());
            add(
                &conn,
                "in",
                "plain in story",
                cutoff() - 7 * 24 * 3600,
                None,
            );
            assert!(polled_before_cutoff(&conn, &cfg(), cutoff()).unwrap());
            // A source the show turned off still shows that the show polled.
            conn.execute_batch("UPDATE news_show_sources SET enabled = 0")
                .unwrap();
            assert!(polled_before_cutoff(&conn, &cfg(), cutoff()).unwrap());
            // Another show's items do not count.
            conn.execute_batch("DELETE FROM news_show_sources").unwrap();
            assert!(!polled_before_cutoff(&conn, &cfg(), cutoff()).unwrap());
        }
    }
}
