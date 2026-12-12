# Jplaunch News J1: Shared Multi-Show News Desk Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn PR #163's single-show AI news desk into a desk that runs several configured shows. Add the weekly Jplaunch News show: its sources (feeds and watched pages), deterministic weekly ranking, and a weekly Telegram message with keep/drop/short buttons. The AI show's daily run must stay exactly as it is.

**Architecture:**
- A show is a built-in definition file plus per-show settings in the desk config. The definition holds roles, sources, ranking rules and categories. The desk config moves to `news-desk-config/v2`, and a v1 file still loads as the AI show.
- Sources are polled once for all shows. A per-show join table holds each show's role for a source.
- Runs are keyed by `(show_id, run_date)`.
- The daily path is today's code, reading its rules from the AI show file.
- The weekly path adds categories, a spread rule, a 【未確認】 watch list and a selections table.
- Task 1 writes a golden test on unmodified #163 code. It proves the AI show's output is unchanged after every later task.

**Tech Stack:** Rust (Axum, rusqlite 0.37 with bundled SQLite, chrono and chrono-tz, serde, html5ever through the existing capture module) and Node for `pnpm news`. No new crates or packages.

**Spec:** [`docs/superpowers/specs/2026-12-12-jplaunch-news-design.md`](../specs/2026-12-12-jplaunch-news-design.md). The relevant parts are §4 (schedule), §6 and §6.1 (sources and ranking), §12 (repo fit) and §14 (J1 exit evidence). Source survey: [`docs/research/2026-12-12-jplaunch-news-sources.md`](../../research/2026-12-12-jplaunch-news-sources.md).

## Start

- **Prerequisite:** PR #163 (`YukiUmetsu/jp-ai-news`) is merged into `main`. Do not start before that.
- **Branch:** in this worktree, on branch `YukiUmetsu/jplaunch-news` (which holds only the design docs), run `git fetch origin && git rebase origin/main`.
- **Migration numbers:** run `ls migrations | tail -3`. The last file should be `0026_news_run_pick_deadline.sql`. If `main` has gained migrations past 0026, number this plan's four migrations from the next free number, in the same order. The plan calls them 0027 to 0030.
- **Baseline:** run `cargo test -p contentgen-server` and record the pass count before Task 1.
- **Every task ends** by running the AI regression gate:
  ```bash
  cargo test -p contentgen-server --test news_ai_golden --test news_desk
  # from Task 2 on: the golden files are unchanged since Task 1's commit
  git diff --exit-code HEAD -- fixtures/news/ai-golden
  test "$(git rev-list --count HEAD -- fixtures/news/ai-golden)" = 1
  ```

## Global Constraints

**Clock and schedule**
- The desk clock is **Asia/Tokyo**. Messages also show the creator's time zone (`creatorTimeZone`, default `America/Chicago`).
- Weekly show defaults:
  - cutoff **Fri 21:00 JST**;
  - pick deadline **Sat 09:00 JST**;
  - with no pick, the long video keeps the **top 5** stories and the shorts are the **top 3**.

**Ranking (§6.1)**
- Tiers:
  - **A** = an official or issuer source plus at least one independent publisher;
  - **B** = an official or issuer source alone;
  - **C** = at least two independent publishers.
- Within a tier, order by the number of independent publishers, then by recency.
- Spread:
  - the weekly **top 7** has **at most 3 stories from one category**;
  - if any `travel_rules` or `sightseeing` story is eligible, **at least one is in the top 5**.

**Source rules (§6)**
- **Never** a default source: Yahoo!ニュース, NHK, 時事 RSS.
- **Headline-only leads** (`standalone: false`, `capturePages: false`): ITmedia, マイナビ, PR TIMES (the all-releases feed and the per-company feeds), and publishers whose robots.txt blocks AI crawlers (MANTANWEB).
- A `travel_rules` story ranks only with an official or issuer source. With trade press alone, it is listed as **【未確認】** and does not rank.
- An anime story needs an issuer or official source, or **two independent anime publishers**.
- A source shared by two shows is **polled once**, and each show ranks its items independently.
- Polling:
  - official sources every **2 h** (120 min);
  - other sources every **3–6 h** (180–360 min);
  - watched pages every **6 h** (360 min), with robots.txt respected and the desk's `SafeHttp` client.

**Behaviour and safety**
- J1 makes **no model calls**: ranking is deterministic.
- Retrieved titles, summaries and anchor text are untrusted data. They are stored verbatim (plain text) and never interpreted.
- **The AI show's daily run is unchanged.**
  - `fixtures/news/ai-golden/expected.json` is written once, in Task 1, and never edited.
  - Its ranked document keeps the JSON key `jstDate` and the schema `news-top3/v1`.
  - The only intended change to AI messages is the show-name line added to its pick-confirm and problem messages (Task 9).
- Telegram: one bot and one chat. Every message names its show. Buttons carry the run id (`nr_` plus 24 hex).

**Migrations and tests**
- Migrations are ordered and never edit 0001–0026. Each one has an upgrade test from the version before it.
- Tests never touch the Keychain (`AppState::isolated`). They reach only loopback stubs: no network.
- External fetches are allowed only in Task 11 (the listed source URLs, approved in the design as "Each default is re-fetched in J1") and Task 13 (the real run, after the creator's go-ahead).

**Repo rules**
- Install or download nothing over 250 MB (none is expected).
- Never use bare `git stash`.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **The Mac sleeps through the Friday cutoff.**
   - The weekly run is late until Sat 09:00 JST (12 h), and missed after that. It counts as missed only if the show had been polling that week; a show turned on after the cutoff has nothing to report.
   - Tests in Task 8: `weekly_cutoff_runs_on_time_late_and_missed` and `weekly_missed_only_after_polling`.
2. **The Mac is off for several days mid-week.**
   - Items published while it was off still count when they are first seen within 7 days. Today's 48 h backlog rule would silently drop them.
   - Test in Task 8: `mac_off_mid_week_items_still_count`.
3. **Old or wrong buttons.**
   - A press on last week's message, a press after the deadline, a daily pick button on a weekly run, or a weekly button on a daily run each gets a clear refusal and changes nothing.
   - Tests in Task 9: `presses_after_deadline_are_refused`, `daily_pick_on_weekly_run_is_refused` and `week_press_on_daily_run_is_refused`.
4. **A source shared by both shows is disabled for one.**
   - It is still polled for the other show, and only that show ranks it.
   - Test in Task 3: `disabled_for_one_show_still_polled_for_the_other`.
5. **A long weekly message.**
   - Seven long Japanese headlines, a full watch list and many failing sources still fit in one Telegram message (4,096 UTF-16 units).
   - Test in Task 9: `week_message_stays_under_4096_units`.

## Decided outside the tasks

- **Not in J1:**
  - The comment-candidate table and comment reading. These are J6.
  - The Jobs DAG beyond cutoff → message → selection. Scripts onward are J3 and later.
- **Gap against §6: following a PR TIMES release to the issuer's own page.**
  - Finding the issuer's URL needs the release body, which the headline-only rule forbids reading.
  - Issuers enter J1 only through their own feeds or watched pages.
  - Report this in the PR.
- **Cross-language clustering** (an English and a Japanese headline about the same story) is not in J1. They join only by a shared URL or link.
- **The weekly run stays on #163's tick loop**, which is already idempotent per run. Moving it onto the Jobs DAG (§12) starts in J3, when scripts follow the selection. The comment pick, and its column in the selections, are J6.
- **Show files live at `data/news-desk/shows/*.json`** (§12; this creates the repo's `data/` folder).
  - They are compiled in with `include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/news-desk/shows/<id>.json"))`, as #163's `default_sources.json` was. Editing one needs a rebuild.
  - Creator settings stay in the desk config file (`<db dir>/news-desk/config.json` or `CONTENTGEN_NEWS_CONFIG`).

## File map

| File | Responsibility |
|---|---|
| `crates/server/src/news/shows.rs` (new) | Show definition schema `news-show/v1`, the built-in shows, validation |
| `data/news-desk/shows/jp-ai-news.json` (new) | The AI show: #163's `default_sources.json` with `lens` renamed to `role`, plus its rules |
| `data/news-desk/shows/jplaunch-news.json` (new) | The weekly show: roles, rules, categories, spread, selection limits, sources |
| `crates/server/src/news/config.rs` | `DeskConfig` (v2, still reads v1) and the per-show `NewsConfig` |
| `crates/server/src/news/sources.rs` | Seeding all shows, shared polling, the per-show join |
| `crates/server/src/news/cluster.rs` | Option for Japanese headline terms |
| `crates/server/src/news/rank.rs` | Shared candidate building and tiers from show rules; the daily document |
| `crates/server/src/news/week.rs` (new) | Weekly categories, verdicts, spread, `news-week/v1` document, weekly run, selections |
| `crates/server/src/news/page_watch.rs` (new) | The page-watch source kind |
| `crates/server/src/news/schedule.rs` | Cadence-aware run dates, cutoffs and deadlines |
| `crates/server/src/news/telegram.rs` | Button rows, the weekly message, toggles, the weekly deadline |
| `crates/server/src/news/worker.rs` | The tick loop over enabled shows |
| `crates/server/src/news/api.rs` | `?show=` on status, latest run and preview |
| `migrations/0027…0030` (new) | Show sources, runs by show, selections, page links |
| `apps/web/scripts/news-cli.mjs` | `--show` |
| `docs/how-to-run-news-desk.md` | Config v2 and the weekly show |
| `crates/server/tests/news_ai_golden.rs` (new) | The AI output freeze |
| `crates/server/tests/support/news_stub.rs` (new) | The loopback stub, moved out of `news_desk.rs` |
| `crates/server/tests/news_page_watch.rs`, `news_week.rs` (new) | Page watch and weekly end-to-end tests |

---

### Task 1: Freeze the AI show's output

**Files:**
- Create: `crates/server/tests/news_ai_golden.rs`
- Create: `fixtures/news/ai-golden/items.json`, `fixtures/news/ai-golden/expected.json`

**Interfaces:**
- Consumes the PR #163 API as it is:
  - `sources::seed(&mut conn, &sources::defaults().sources, &SourceOverrides::default())`
  - `feeds::store_entries(&mut conn, source_id, language, capture, &[ParsedEntry], primary_domains, now)`
  - `rank::run_cutoff(&factory, &deps, &cfg, date, cutoff, now)`
  - `rank::preview(&conn, &cfg, now)`
  - `telegram::compose_top3(&run_id, &doc, &cfg, deadline)`
  - `NewsDeps::for_testing(hn_base, telegram_base)`, with `hn_base` pointing at a closed loopback port (`http://127.0.0.1:9`). A failed lookup counts as no signal, so nothing leaves the machine.
- Produces `expected.json`. Later tasks may change this test's call sites, but never `expected.json` or `items.json`.

- [ ] **Step 1: Write `items.json`.** Entries look like `{ "day": 1, "minute": 0, "sourceId": "…", "link": "…", "title": "…", "publishedHoursBefore": 1, "links": ["…"] }`.
  - Every entry gets its own `store_entries` call at a distinct `now`, so item order never depends on random ids.
  - `links` are inserted into `news_item_links` with SQL after the item is stored.
  - Pick real source ids from `default_sources.json`:
    - one `official` source;
    - three `us_press` sources on different hosts;
    - one `jp_press` source;
    - one source with `unconfirmed: true`;
    - one with `standalone: false`.
    - If the file has no source for one of these roles, add it in the test through `SourceOverrides.add`.
  - The items must produce:
    - on day 1:
      - a tier A story (a primary plus two `us_press` hosts);
      - a tier B story (a primary alone);
      - a tier C story (press only);
      - an unconfirmed story from the leak source;
      - a `jp_press` item linking to the A story's primary URL (Japanese coverage);
      - a story from the `standalone: false` source alone, which is excluded;
      - an entry published 3 days before it was first seen (backlog, excluded);
      - two titles sharing a version term (`Gemini 3`), which join into one story;
    - on day 2:
      - the A story again with no new primary (a repeat, excluded);
      - one earlier story returning through a new primary;
      - two fresh stories.

- [ ] **Step 2: Write `news_ai_golden.rs`.**
  - Flow:
    1. Migrate an in-memory database (`db::open_in_memory`, `db::migrate`) and seed the sources.
    2. Store the day-1 items and run the cutoff for 2026-12-10 at 04:00 JST.
    3. Store the day-2 items and run the cutoff for 2026-12-11 at 04:00 JST.
    4. Take a preview at 2026-12-11 12:00 JST.
  - Normalize before comparing: every item id becomes its canonical URL, and run ids become `RUN-1` and `RUN-2`, including inside button callback data.
  - With `NEWS_GOLDEN_WRITE=1`, write `expected.json`:
    ```json
    { "day1": { "ranked": {}, "message": { "text": "", "buttons": [] } }, "day2": {}, "preview": {} }
    ```
  - Otherwise assert:
    ```rust
    assert_eq!(actual, expected, "AI show output changed")
    ```

- [ ] **Step 3: Generate on the unmodified code**
  - Run: `NEWS_GOLDEN_WRITE=1 cargo test -p contentgen-server --test news_ai_golden`
  - Then open `expected.json` and check that each Step 1 case shows: tiers A, B and C on day 1; `"unconfirmed": true`; a non-empty `jpCoverage`; the excluded stories absent; the repeat absent on day 2 while the returning story is present. If a case is missing, fix `items.json`, never the code.

- [ ] **Step 4: Run in compare mode**
  - Run: `cargo test -p contentgen-server --test news_ai_golden`
  - Expected: PASS. Run it twice to confirm it is stable.

- [ ] **Step 5: Commit**
  ```bash
  git add crates/server/tests/news_ai_golden.rs fixtures/news/ai-golden
  git commit -m "test(news): freeze the AI show's ranked output before the desk takes more shows"
  ```

---

### Task 2: Show definitions and desk config v2

**Files:**
- Create: `crates/server/src/news/shows.rs`.
- Create: `data/news-desk/shows/jp-ai-news.json`.
- Create: `data/news-desk/shows/jplaunch-news.json`. It starts with every field below and `"sources": []`; Task 11 fills the sources.
- Create: `fixtures/news/default_sources.v1.json`, a verbatim copy of #163's `default_sources.json`.
- Create: `fixtures/news/config.v2.example.json`.
- Delete: `crates/server/src/news/default_sources.json`.
- Modify: `config.rs`, `sources.rs`, `mod.rs`, `worker.rs`, `api.rs`, `telegram.rs`, `rank.rs`, and the tests that build a config.

**Interfaces (produces):**
```rust
// shows.rs
pub const AI_SHOW: &str = "jp-ai-news";
pub const JPLAUNCH_SHOW: &str = "jplaunch-news";
pub enum CadenceSpec { Daily, Weekly }                       // "daily" | "weekly"
pub struct ShowDef {
    pub id: String, pub name: String, pub cadence: CadenceSpec,
    pub message_language: String,                            // only "ja" accepted
    pub roles: Vec<String>, pub signals: Vec<String>,        // signals ⊆ {"hn"}
    pub cluster: ClusterSpec,                                // { japanese_terms: bool, stop_terms: Vec<String> }
    pub primary_domains: Vec<String>,
    pub ranking: RankingSpec,
    pub categories: Vec<CategorySpec>, pub spread: Option<SpreadSpec>,
    pub selection: Option<SelectionSpec>, pub defaults: ShowDefaults,
    pub sources: Vec<SourceSpec>,
}
pub struct RankingSpec { pub official_roles: Vec<String>, pub publisher_roles: Vec<String>,
    pub coverage_roles: Vec<String>, pub tier_a_publishers: u32, pub tier_c_min_publishers: u32,
    pub signal_tier_a_per_hour: Option<f64>, pub recency_any_item: bool }
pub struct CategorySpec { pub id: String, pub label: String, pub keywords: Vec<String>,
    pub roles: Vec<String>, pub requires_primary: bool, pub without_primary: Option<PublisherRule> }
pub struct PublisherRule { pub roles: Vec<String>, pub at_least: u32 }
pub struct SpreadSpec { pub top: u8, pub max_per_category: u8, pub must_include: Vec<String>, pub within: u8 }
pub struct SelectionSpec { pub keep_default: u8, pub keep_min: u8, pub keep_max: u8,
    pub shorts_default: u8, pub shorts_min: u8, pub shorts_max: u8 }
pub struct ShowDefaults { pub cutoff_weekday: Option<chrono::Weekday>, pub cutoff_jst: NaiveTime,
    pub pick_deadline_jst: NaiveTime, pub top_n: u8, pub active_window_jst: Option<(NaiveTime, NaiveTime)> }
pub fn parse(json: &str) -> Result<ShowDef, ShowError>;
pub fn builtin() -> &'static [Arc<ShowDef>];                 // both files, parsed and checked once
pub fn check_shared(defs: &[&ShowDef]) -> Result<(), ShowError>;
pub enum ShowError { Json(String), UndeclaredRole { source: String, role: String },
    RuleRoleUndeclared(String), DuplicateSource(String), PageWatchPrefix(String),
    SharedSourceMismatch { id: String }, Categories(String), Invalid(String) }

// sources.rs: SourceSpec changes
pub struct SourceSpec { /* #163 fields, but */ #[serde(alias = "lens")] pub role: String,
    #[serde(default)] pub kind: SourceKind, #[serde(default)] pub link_prefix: Option<String>,
    #[serde(default)] pub keywords: Vec<String>, /* … */ }
pub enum SourceKind { #[default] Feed, PageWatch }           // JSON "feed" | "pageWatch"; SQL 'feed' | 'page_watch'

// config.rs
pub enum Cadence { Daily, Weekly(chrono::Weekday) }
pub struct NewsConfig {                                      // now one show
    pub id: String, pub enabled: bool, pub show_name: String, pub creator_time_zone: Tz,
    pub cadence: Cadence, pub cutoff_jst: NaiveTime, pub pick_deadline_jst: NaiveTime,
    pub top_n: u8, pub active_window_jst: Option<(NaiveTime, NaiveTime)>,
    pub sources: SourceOverrides, pub def: Arc<ShowDef> }
pub struct DeskConfig { pub creator_time_zone: Tz, pub shows: Vec<NewsConfig> }
impl DeskConfig {
    pub fn disabled_default() -> Self;
    pub fn show(&self, id: &str) -> Option<&NewsConfig>;
    pub fn enabled(&self) -> impl Iterator<Item = &NewsConfig>;
    pub fn primary_domains_for(&self, show_ids: &[String]) -> Vec<String>; // union, sorted, deduplicated
}
pub fn load(path: &Path) -> Result<DeskConfig, ConfigError>; // reads v1 and v2
```

**Shape of `news-desk-config/v2`.** Every per-show field is optional and defaults to the show file's `defaults`. `showName` defaults to the show's `name`.

```json
{ "schema": "news-desk-config/v2", "creatorTimeZone": "America/Chicago",
  "shows": {
    "jp-ai-news": { "enabled": true, "showName": "AI news", "cutoffJst": "04:00", "pickDeadlineJst": "06:00",
                    "topN": 3, "activeWindowJst": { "start": "00:00", "end": "04:00" },
                    "sources": { "disable": [], "add": [] } },
    "jplaunch-news": { "enabled": false, "cutoffWeekday": "fri", "cutoffJst": "21:00",
                       "pickDeadlineJst": "09:00", "topN": 7 } } }
```

**What the AI show file contains:**
- Every #163 source, in the same order, with `lens` renamed to `role`.
- `primaryDomains` and `cluster.stopTerms` copied from #163.
- `roles`: the eight #163 lenses.
- `signals: ["hn"]`, `cluster.japaneseTerms: false`, `categories: []`, `spread: null`, `selection: null`.
- `ranking`:
  ```json
  { "officialRoles": [], "publisherRoles": ["us_press"],
    "coverageRoles": ["jp_press", "jp_practitioners"], "tierAPublishers": 2,
    "tierCMinPublishers": 0, "signalTierAPerHour": 10.0, "recencyAnyItem": false }
  ```
- `defaults`: 04:00, 06:00, `topN` 3, window 00:00–04:00.

**What the Jplaunch show file contains (rules only in this task):**
- `roles`: `official`, `transport`, `issuer`, `trade_press`, `english_press`, `anime_press`, `release_wire`, `safety`.
- `signals: []`, `cluster.japaneseTerms: true`.
- `ranking`:
  ```json
  { "officialRoles": ["official", "transport", "issuer", "safety"],
    "publisherRoles": ["trade_press", "english_press", "anime_press"], "coverageRoles": [],
    "tierAPublishers": 1, "tierCMinPublishers": 2, "signalTierAPerHour": null, "recencyAnyItem": true }
  ```
- `categories`, in this order, with these labels:
  - `travel_rules` ルール (`requiresPrimary: true`);
  - `seasonal` 季節;
  - `anime` アニメ (`roles: ["anime_press"]`, `withoutPrimary: { "roles": ["anime_press"], "atLeast": 2 }`);
  - `transport` 交通 (`roles: ["transport"]`);
  - `sightseeing` 観光;
  - `other` その他 (no keywords, no roles).
- Keywords. Every category except `other` has keywords; at least:
  - `travel_rules`: 免税, JESTA, ビザ, 査証, 入国, 宿泊税, 出国税, Visit Japan Web, visa, tax-free;
  - `seasonal`: 桜, 紅葉, 開花, 見頃, 花火, イルミネーション, cherry blossom, autumn leaves;
  - `anime`: アニメ, 劇場版, 声優, anime;
  - `transport`: 新幹線, 運賃, 運休, ダイヤ改正, Suica, ICカード, JR Pass;
  - `sightseeing`: 観光, 開業, 新施設, 美術館, 世界遺産, ライトアップ, テーマパーク, sightseeing.
  The builder adds more. A keyword that also matches unrelated headlines (税 alone, for example) moves stories into the wrong category, so keep them specific.
- `spread`: `{ "top": 7, "maxPerCategory": 3, "mustInclude": ["travel_rules", "sightseeing"], "within": 5 }`.
- `selection`: keep 5 (min 4, max 6), shorts 3 (min 3, max 5).
- `defaults`: weekday `fri`, cutoff 21:00, deadline 09:00, `topN` 7, no active window.
- `primaryDomains`: `go.jp`, `lg.jp`, plus the rail operators' domains.

**Validation in `shows::parse`:**
- every source role, and every role named in the ranking rules or categories, is in `roles`;
- source ids are unique;
- a `pageWatch` source has a `linkPrefix` on the same host as its `url`;
- a weekly show has non-empty `categories` ending with `other`, plus `spread` and `selection`;
- `spread.within <= spread.top`;
- selection minimums ≤ defaults ≤ maximums.

**Validation in `config::load`:**
- an unknown show id is an error, and so is `cutoffWeekday` on a daily show;
- daily `topN` is 1..=5 and the deadline must be later than the cutoff (as in #163);
- weekly `topN` is 5..=9;
- every `sources.add` role must be declared by that show;
- `check_shared` runs over the built-ins plus the `add` sources.

- [ ] **Step 1: Write the failing tests.**
  - In `shows.rs`:
    - `ai_show_lists_the_pr163_sources`: parse `fixtures/news/default_sources.v1.json` and the built-in AI show. Assert:
      - the same sources in the same order;
      - for each source, equal `id`, `name`, `url`, `language`, `capture_pages`, `poll_active_minutes`, `poll_idle_minutes`, `enabled`, `standalone` and `unconfirmed`;
      - `role` equals the old `lens`;
      - equal `primaryDomains` and stop terms.
    - `builtin_shows_load`.
    - `rejects_undeclared_role`, `rejects_rule_role_not_declared`, `rejects_duplicate_source_id`, `rejects_page_watch_without_link_prefix` and `rejects_link_prefix_on_another_host`.
    - `shared_source_must_match`: the same id with a different `url` in two definitions gives `ShowError::SharedSourceMismatch { id }`.
    - `weekly_show_needs_other_last`.
  - In `config.rs`:
    - `v1_file_is_the_ai_show`: load `fixtures/news/config.example.json`. Assert that the AI show has:
      - `show_name == "Example AI news"`, `creator_time_zone == Chicago`;
      - cutoff 04:00, deadline 06:00, `top_n == 3`;
      - window `Some((00:00, 04:00))`;
      - `enabled == false`;
      - `cadence == Cadence::Daily`.
      Also assert that the Jplaunch show is present and disabled.
    - `v1_add_with_lens_still_loads`: a `sources.add` entry with `"lens": "us_press"` gives `role == "us_press"`.
    - `v2_weekly_show`: load `fixtures/news/config.v2.example.json`. Assert that Jplaunch has `Cadence::Weekly(Weekday::Fri)`, cutoff 21:00, deadline 09:00 and `top_n == 7`.
    - `v2_rejects`. Each of the following is an error:
      - an unknown show id;
      - `cutoffWeekday` on `jp-ai-news`;
      - weekly `topN: 4`;
      - daily `topN: 6`;
      - a daily deadline that is not after the cutoff;
      - an `add` source with role `blog`.
    - `missing_file_is_disabled_default`: both shows are present and disabled.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::shows news::config`
  - Expected: compile errors, because the module and types do not exist yet.
- [ ] **Step 3: Implement**
  - Write `shows.rs`, both JSON files and the v1/v2 `config::load`.
  - Replace `sources::defaults()` with `shows::builtin()`.
  - `worker`, `api` and `telegram` use only `desk.show(AI_SHOW)` in this task: no behaviour change.
  - `sources::seed` keeps its #163 signature for now, fed from the AI show's sources. It still writes `news_sources.lens` from `role`.
  - `rank` reads the stop terms from `cfg.def.cluster.stop_terms`.
- [ ] **Step 4: Run the new tests and the AI gate.**
  - Run: `cargo test -p contentgen-server news::shows news::config`, then the gate (see Start).
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): describe shows in files and read desk config v2 (v1 still loads)"
  ```

---

### Task 3: Per-show source roles and shared polling (migration 0027)

**Files:**
- Create: `migrations/0027_news_show_sources.sql`.
- Modify: `crates/server/src/db.rs` (register the migration), `sources.rs`, `feeds.rs`, `rank.rs` (`load_items`), `worker.rs` (`poll_feeds`).
- Test: `crates/server/tests/news_migration.rs`, plus the unit tests in `sources.rs` and `rank.rs`.

**Migration 0027:**
```sql
CREATE TABLE news_shows (
    id TEXT NOT NULL PRIMARY KEY CHECK (length(trim(id)) > 0),
    name TEXT NOT NULL,
    cadence TEXT NOT NULL CHECK (cadence IN ('daily', 'weekly'))
) STRICT;
INSERT INTO news_shows(id, name, cadence) VALUES ('jp-ai-news', 'AI news', 'daily');
CREATE TABLE news_show_sources (
    show_id TEXT NOT NULL REFERENCES news_shows(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES news_sources(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (length(trim(role)) > 0),
    standalone INTEGER NOT NULL CHECK (standalone IN (0, 1)),
    unconfirmed INTEGER NOT NULL CHECK (unconfirmed IN (0, 1)),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    keywords_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(keywords_json)),
    PRIMARY KEY (show_id, source_id)
) STRICT;
INSERT INTO news_show_sources(show_id, source_id, role, standalone, unconfirmed, enabled)
    SELECT 'jp-ai-news', id, lens, standalone, unconfirmed, enabled FROM news_sources;
ALTER TABLE news_sources ADD COLUMN kind TEXT NOT NULL DEFAULT 'feed' CHECK (kind IN ('feed', 'page_watch'));
ALTER TABLE news_sources ADD COLUMN link_prefix TEXT;
ALTER TABLE news_sources DROP COLUMN lens;
ALTER TABLE news_sources DROP COLUMN standalone;
ALTER TABLE news_sources DROP COLUMN unconfirmed;
```

**Interfaces (produces):**
```rust
pub fn seed(conn: &mut Connection, desk: &DeskConfig) -> Result<(), NewsError>;
pub struct DueSource { pub id: String, pub name: String, pub url: String, pub kind: SourceKind,
    pub link_prefix: Option<String>, pub language: String, pub capture_pages: bool,
    pub etag: Option<String>, pub last_modified: Option<String>,
    pub show_ids: Vec<String>, pub backlog_seconds: i64 }           // `lens` removed
pub fn due(conn: &Connection, now: i64, limit: usize) -> Result<Vec<DueSource>, NewsError>;
pub fn is_active(src: &DueSource, desk: &DeskConfig, now: i64) -> bool;
pub fn failing(conn: &Connection, show_id: &str, min_failures: i64) -> Result<Vec<(String, i64)>, NewsError>;
// feeds.rs: store_entries gains `backlog_seconds: i64` before `now`
// config.rs
impl Cadence { pub fn backlog_seconds(self) -> i64 }               // Daily 48 h, Weekly 7 d
```

**What `seed` does on each tick:**
- Upserts `news_shows` for every built-in show.
- Upserts one `news_sources` row per source id across all shows:
  - fetch fields from the spec (identical across shows, checked by `check_shared`);
  - poll minutes = the minimum over the shows where the source is enabled (else the first show's value);
  - `enabled` = true if any enabled show has it enabled and not in `sources.disable`.
- Upserts `news_show_sources` for every show's effective sources (`enabled = show.enabled && spec.enabled && !disabled`).
- A source in no show's list gets `news_sources.enabled = 0` and its join rows `enabled = 0`, as #163 does.

**What `due` does:**
- It orders by `EXISTS (enabled join with role 'official') DESC, next_poll_at, id`.
- `show_ids` lists the enabled joins.
- `backlog_seconds` is the largest `Cadence::backlog_seconds` of those shows.

**What `rank::load_items` does:** it gains `show_id`, joins `news_show_sources` for that show (only rows with `enabled = 1`: the final review ruled that spec §6, each show ranks independently, overrides #163 ignoring the flag), reads role, standalone and unconfirmed from the join, and skips an item whose source has keywords when none of them is in its title (ASCII case-insensitive).

- [ ] **Step 1: Write the failing tests.**
  - `news_migration.rs`, `upgrade_from_26_moves_source_roles_to_the_ai_show`:
    - Set up `database_at(26)` with a source `old` (`lens` `jp_press`, standalone 0, unconfirmed 1, enabled 1) and one item.
    - Migrate, then assert:
      - the join row is `('jp-ai-news', 'old', 'jp_press', 0, 1, 1)`;
      - `news_sources.kind == 'feed'`;
      - `PRAGMA table_info(news_sources)` has no `lens`, `standalone` or `unconfirmed`;
      - the item still references `old`.
  - Add `news_shows` and `news_show_sources` to `NEWS_TABLES`.
  - In `sources.rs`:
    - `shared_source_is_one_row_with_two_roles`: two show definitions share `shared` (roles `official` and `trade_press`, idle minutes 120 and 360). Assert one `news_sources` row with `poll_idle_minutes == 120`, and two join rows, each with its own role.
    - `source_of_a_disabled_show_is_not_polled`: `due()` is empty.
    - `disabled_for_one_show_still_polled_for_the_other`: show A lists `s` in `sources.disable` and show B is enabled. Assert `news_sources.enabled == 1`, A's join `enabled == 0`, and `due()[0].show_ids == ["B"]`.
    - `official_role_in_any_show_polls_first`.
    - `backlog_is_the_longest_cadence_of_its_shows`: daily only gives 172800; daily plus weekly gives 604800.
  - In `rank.rs`:
    - `items_of_another_show_are_not_ranked`: an item from a source only in show B is absent from the AI preview.
    - `keywords_filter_a_mixed_source`.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server --test news_migration upgrade_from_26`, then `cargo test -p contentgen-server news::sources news::rank`
  - Expected: FAIL.
- [ ] **Step 3: Implement** the migration and the changes listed above.
  - `worker::poll_feeds`:
    - passes `desk.primary_domains_for(&src.show_ids)` and `sources::is_active(&src, desk, now)`;
    - polls only feed sources (page watch comes in Task 10);
    - leaves sources of other kinds due.
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): give each show its own source roles and poll a shared source once"
  ```

---

### Task 4: Runs keyed by show (migration 0028)

**Files:**
- Create: `migrations/0028_news_runs_by_show.sql`.
- Modify: `db.rs`, `rank.rs`, `telegram.rs`, `worker.rs`, `api.rs`, `schedule.rs` (renames only).
- Test: `news_migration.rs`, the unit tests in `rank.rs`, and `news_desk.rs` (call sites only).

**Migration 0028 rebuilds the run tables.** The order matters: with `foreign_keys = ON` (set by `db::configure`), `DROP TABLE` on a parent that still has child rows would cascade-delete them or fail.

1. `CREATE TABLE news_runs`, with these columns:
   - `id TEXT PRIMARY KEY`;
   - `show_id TEXT NOT NULL REFERENCES news_shows(id) ON DELETE RESTRICT`;
   - `run_date TEXT NOT NULL` with #163's `GLOB` check;
   - `state` in `ranked`/`missed`/`failed`;
   - `cutoff_at`, `window_start`;
   - `ranked_json` (`json_valid`), `problems_json` (`json_valid`, default `'[]'`);
   - `created_at`, `pick_deadline_at INTEGER`;
   - `UNIQUE (show_id, run_date)`.
2. Create `news_run_stories_v28`, `news_run_story_items_v28`, `news_run_picks_v28` and `news_telegram_messages_v28`. Each is #163's final definition with these changes:
   - parents are `news_runs`, or `news_run_stories_v28` for story items;
   - `us_publishers` becomes `publishers`;
   - stories gain `category TEXT` (nullable);
   - the message `kind` CHECK becomes `IN ('top3', 'pick-confirm', 'problem', 'week', 'week-confirm')`;
   - messages keep `next_attempt_at` and `last_error_kind`.
3. Copy the data with `INSERT … SELECT`. Runs take `show_id = 'jp-ai-news'` and `run_date = jst_date`.
4. Drop the old child tables first (`news_run_story_items`, `news_run_stories`, `news_run_picks`, `news_telegram_messages`), then `news_daily_runs`.
5. `ALTER TABLE … RENAME TO` each `_v28` table to its old name. SQLite rewrites the foreign key in the story-items table.

**Interfaces (produces):**
- Tables `news_runs (show_id, run_date)`, plus `news_run_stories.publishers` and `news_run_stories.category`.
- `CutoffAction::Run { run_date, cutoff_at }` and `CutoffAction::Missed { run_date }`.
- `rank::run_cutoff(conn_factory, deps, cfg, run_date, cutoff_at, now)`: only the parameter is renamed.
- `rank::record_missed(conn: &Connection, cfg: &NewsConfig, run_date: NaiveDate, now: i64) -> Result<RunId, NewsError>`.
- Every query on runs filters `show_id = cfg.id`: `existing_run`, `window_start`, `load_prev_shown`, `record_missed`, `telegram::load_ranked`, `telegram::apply_deadline`, and the latest-run and status reads in `api`.
- `RankedDoc` keeps its Rust field `jst_date` and JSON key `jstDate`.

- [ ] **Step 1: Write the failing tests.**
  - `upgrade_from_27_moves_runs_to_the_ai_show`:
    - Set up `database_at(27)` with:
      - a source and two items;
      - a ranked run `nr_…` for `2026-12-10` with `pick_deadline_at`;
      - one story (`us_publishers` 2) with two story items;
      - a pick (position 2, creator);
      - a sent `top3` message (`telegram_message_id` 77).
    - Migrate, then assert:
      - every value survives under the new names (`show_id 'jp-ai-news'`, `run_date '2026-12-10'`, `publishers 2`, `category NULL`), with the same run id;
      - the table `news_daily_runs` no longer exists;
      - `db::migrate` returned Ok, so its foreign-key check passed.
  - Replace `news_run_jst_date_is_unique` with `news_run_date_is_unique_per_show`:
    - two runs of `jp-ai-news` on the same date fail;
    - after inserting show `jplaunch-news`, a run of each show on `2026-12-11` succeeds.
  - In `rank.rs`, `runs_of_another_show_do_not_move_the_window`: a ranked run of show B with a later cutoff changes neither the AI `window_start` nor its previously shown items.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server --test news_migration`
  - Expected: FAIL.
- [ ] **Step 3: Implement** the migration and the renames.
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): key runs by show and date"
  ```

---

### Task 5: Ranking rules read from the show

**Files:** modify `rank.rs`, `cluster.rs` (the `ClusterItem` fields), `mod.rs` (remove `Lens`) and `telegram.rs`.

**Interfaces (produces):**
```rust
pub struct ClusterItem { pub id: String, pub source_id: String, pub role: String,
    pub canonical_url: Url, pub title: String, pub first_seen_at: i64,
    pub is_primary: bool,            // per show: role ∈ official_roles || url on the show's primary_domains
    pub links: Vec<Url>, pub publisher_host: String, pub standalone: bool, pub unconfirmed: bool }
pub struct Candidate { pub key: String, pub items: Vec<ClusterItem>, pub publishers: u32,
    pub hn_points_per_hour: Option<f64>, pub jp_covered: BTreeSet<String> }
impl Candidate { pub fn new(story: Story, by_id: &HashMap<String, ClusterItem>, rules: &RankingSpec) -> Self }
pub fn count_publishers(items: &[ClusterItem], rules: &RankingSpec) -> u32; // distinct hosts, role ∈ publisher_roles, !unconfirmed
pub fn tier(c: &Candidate, rules: &RankingSpec) -> Option<Tier>;
pub fn order(candidates: &mut [Candidate], rules: &RankingSpec);
pub fn eligible(c: &Candidate, prev_shown: &HashMap<String, i64>, window_start: i64, cutoff: i64) -> bool; // unchanged
pub(crate) struct Prepared { pub window_start: i64, pub candidates: Vec<Candidate>, pub problems: Vec<SourceProblem> }
pub(crate) fn prepare(conn: &Connection, cfg: &NewsConfig, cutoff: i64) -> Result<Prepared, NewsError>;
```

**Rules:**
- **`tier`:**
  - with a primary: `A` when `publishers >= tier_a_publishers` or the signal is at least `signal_tier_a_per_hour`, else `B`;
  - without a primary: `C` when `publishers >= tier_c_min_publishers`, else `None`.
- **`order`** sorts by:
  1. tier, with `None` last;
  2. publishers, descending;
  3. signal, with none last;
  4. newest primary seen;
  5. newest item seen, but only when `recency_any_item`;
  6. key.
- **Japanese coverage:** an item counts as coverage when its role is in `coverage_roles` (replacing `is_japanese`).
- **Headline:** the primary item, else the first item with a role in `publisher_roles`, else the first item.
- **`prepare`** returns every eligible candidate, ordered, and no longer truncates.
- **The daily `run_cutoff` and `preview`:**
  - keep only `tier(c).is_some()` (always true for the AI show, whose `tier_c_min_publishers` is 0);
  - truncate to `MAX_STORIES` (15);
  - ask Hacker News only when `cfg.def.signals` contains `"hn"`.

- [ ] **Step 1: Write the failing tests.**
  - Update the existing `rank.rs` tests mechanically: `Lens::UsPress` becomes role `"us_press"`, with `rules` taken from the built-in AI show.
  - New tests, using `rules` from the built-in Jplaunch show:
    - `jplaunch_tier_a_needs_one_publisher`: official plus one `trade_press` gives `Some(A)`; official alone gives `Some(B)`.
    - `jplaunch_tier_c_needs_two_publishers`: one `trade_press` gives `None`; two hosts give `Some(C)`; two items on one host give `None`.
    - `leads_count_as_publishers_but_never_stand_alone`:
      - a lead (`trade_press`, not standalone) plus a standalone `trade_press` item on another host is eligible, with `Some(C)`;
      - two leads alone are not eligible.
    - `primary_comes_from_role_or_show_domains`: an `official`-role item on `example.org`:
      - is primary under the Jplaunch rules;
      - is not primary under the AI rules, unless its domain is in the AI `primaryDomains`.
    - `recency_breaks_ties_when_the_show_asks`: two C stories with equal publishers.
      - Under the Jplaunch rules, the newer is first.
      - Under the AI rules, the order is by key.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::rank`
  - Expected: FAIL.
- [ ] **Step 3: Implement**, then delete the `Lens` enum and its doc comment.
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): rank with the show's own roles and tier rules"
  ```

---

### Task 6: Japanese headline terms for clustering

**Files:** modify `cluster.rs` and `rank.rs` (pass the options).

**Interfaces (produces):**
```rust
#[derive(Clone, Copy, Default)] pub struct ClusterOptions { pub japanese_terms: bool }
pub fn japanese_terms(title: &str, stop: &BTreeSet<String>) -> BTreeSet<String>;
pub fn cluster(items: &[ClusterItem], stop: &BTreeSet<String>, window_secs: i64, opts: ClusterOptions) -> Vec<Story>;
```

**Rules:**
- A term is a maximal run of kanji (U+4E00–U+9FFF, U+3400–U+4DBF and 々) or a maximal run of katakana (U+30A0–U+30FF, including ー).
- The run breaks where the script changes.
- Keep runs of 2 to 10 characters that are not stop terms.
- Japanese terms count as "other distinctive terms": two shared terms join a story, and one does not. They are never version terms, so they never form strong parts.
- With `japanese_terms: false`, the output is exactly #163's.

- [ ] **Step 1: Write the failing tests** in `cluster.rs`:
  ```rust
  assert_eq!(japanese_terms("京都市、宿泊税を最大1万円に引き上げへ", &empty), set(["京都市", "宿泊税", "最大", "万円"]));
  assert_eq!(japanese_terms("東京ディズニーシー新エリア開業", &set(["東京", "開業"])), set(["ディズニーシー", "エリア"]));
  ```
  - `two_shared_japanese_terms_join_a_story`: 「京都市が宿泊税を引き上げ」 and 「宿泊税、京都市で最大1万円に」 make one story with the option on and two with it off.
  - `one_shared_japanese_term_does_not_join`: 「北陸新幹線の新駅」 and 「北陸新幹線が延伸」 make two stories.
  - `japanese_stop_terms_do_not_join`.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::cluster`
  - Expected: FAIL.
- [ ] **Step 3: Implement.** `rank::prepare` passes `ClusterOptions { japanese_terms: cfg.def.cluster.japanese_terms }`.
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): join Japanese headlines that share two kanji or katakana terms"
  ```

---

### Task 7: Weekly ranking (categories, verdicts, spread)

**Files:**
- Create: `crates/server/src/news/week.rs`.
- Modify: `mod.rs` (`pub mod week;`).

**Interfaces (produces):**
```rust
pub const SCHEMA: &str = "news-week/v1";
pub const WATCH_MAX: usize = 3;
pub struct Classified { pub candidate: Candidate, pub category: String }
pub enum Verdict { Rank, Watch, Drop }
pub fn category<'a>(c: &Candidate, def: &'a ShowDef) -> &'a CategorySpec;
pub fn verdict(c: &Candidate, cat: &CategorySpec, rules: &RankingSpec) -> Verdict;
pub fn spread(ranked: Vec<Classified>, spec: &SpreadSpec) -> Vec<Classified>;
pub fn rank_week(prepared: Prepared, cfg: &NewsConfig) -> (Vec<Classified>, Vec<Classified>); // (ranked ≤ 15, watch ≤ 3)
pub struct WeekStory { pub key: String, pub position: u8, pub tier: Option<Tier>, pub category: String,
    pub category_label: String, pub headline: String, pub primary: Option<ItemRef>,
    pub publishers: u32, pub items: Vec<ItemRef>, pub unconfirmed: bool }
pub struct WeekDoc { pub schema: String, pub show_id: String, pub run_date: String, pub cutoff_at: i64,
    pub window_start: i64, pub top_n: u8, pub stories: Vec<WeekStory>, pub watch: Vec<WeekStory>,
    pub problems: Vec<SourceProblem> }               // serde camelCase
pub fn build_week(cfg: &NewsConfig, run_date: NaiveDate, cutoff: i64, window_start: i64,
    ranked: &[Classified], watch: &[Classified], problems: Vec<SourceProblem>) -> WeekDoc;
```

**Rules:**
- **`category`** takes the first match of:
  1. the first category, in file order, with a keyword found in any item's title (ASCII case-insensitive; Japanese by plain substring);
  2. the first category whose `roles` contains the role of the story's earliest standalone item;
  3. `other`.
- **`verdict`:**
  - a primary gives `Rank`;
  - otherwise, `requires_primary` gives `Watch`;
  - otherwise, `without_primary` = `{ roles, at_least }` gives `Rank` only when the distinct hosts among confirmed items with those roles are at least `at_least` **and** `tier()` is `Some`, else `Drop`;
  - otherwise, `tier().is_some()` gives `Rank`, else `Drop`.
  - Watch stories have `tier: None` and `unconfirmed: true`.
- **`spread`** (deterministic):
  1. Walk the ordered list. A story goes to `top` while `top.len() < spec.top` and its category has fewer than `max_per_category` stories in `top`; otherwise it goes to `rest`, keeping its order.
  2. If no story in `top[..within]` has a category in `must_include`, take the first such story from `top[within..]` followed by `rest`. Insert it at index `within - 1`, or at the end of `top` when `top.len() < within`.
  3. If `top` now holds more than `spec.top` stories, move its last story to the front of `rest`.
  4. Return `top` followed by `rest`.
- **`rank_week`:**
  1. Classify the candidates from `prepare`: `Watch` goes to the watch list (in order, at most `WATCH_MAX`); `Drop` is discarded.
  2. Apply `spread` to the ranked stories.
  3. Truncate to `MAX_STORIES` (15). Positions start at 1.

- [ ] **Step 1: Write the failing tests** in `week.rs`. They use the built-in Jplaunch `def` and stories built by hand.
  - `keyword_category_beats_role`: an `anime_press` item titled 「…宿泊税…」 is `travel_rules`.
  - `role_category_when_no_keyword`: an `anime_press` item titled 「新作発表」 is `anime`.
  - `unmatched_story_is_other`.
  - `travel_rules_without_official_goes_to_watch`:
    - two `trade_press` hosts titled 「JESTA導入へ」 give `Watch`;
    - adding an `official` item gives `Rank`.
  - `anime_needs_issuer_or_two_anime_publishers`:
    - `anime_press` plus `english_press` gives `Drop`;
    - two `anime_press` hosts give `Rank`;
    - `issuer` alone gives `Rank` (tier B).
  - `spread_caps_a_category_at_three`: the input is ordered with 5 `seasonal` stories first, then 4 others (`travel_rules`, `anime`, `transport`, `anime`). In the result, positions 1–7 are the first three `seasonal` stories followed by the four others in order, and positions 8 and 9 are the last two `seasonal` stories.
  - `spread_lifts_a_sightseeing_story_into_the_top_five`: 10 stories. The first 8 in order use `seasonal`, `anime`, `transport` and `other` twice each; the 9th is `sightseeing`; the 10th is `other`. The `sightseeing` story lands at position 5; the former positions 5, 6 and 7 become 6, 7 and 8.
  - `spread_fills_from_overflow_when_others_run_out`: 5 `seasonal` stories and 2 `anime` give `[s1, s2, s3, a1, a2, s4, s5]`. The cap cannot hold with too few other stories, so the overflow fills the remaining places in order.
  - `spread_keeps_order_without_an_eligible_must_include`.
  - `spread_with_fewer_stories_than_within`: with 3 stories and none in `must_include`, nothing changes.
  - `watch_is_capped_at_three`.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::week`
  - Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): rank a week by category with the spread rule and an unconfirmed watch list"
  ```

---

### Task 8: Weekly schedule, weekly runs and default selections (migration 0029)

**Files:**
- Create: `migrations/0029_news_run_selections.sql`.
- Modify: `schedule.rs`, `config.rs` (`Cadence` methods), `rank.rs` (window and lookback by cadence), `week.rs`, `worker.rs`, `db.rs`.
- Test: the unit tests in `schedule.rs` and `week.rs`, plus `news_migration.rs`.

**Migration 0029:**
```sql
CREATE TABLE news_run_selections (
    run_id TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 15),
    kept INTEGER NOT NULL CHECK (kept IN (0, 1)),
    short INTEGER NOT NULL CHECK (short IN (0, 1)),
    changed_by TEXT NOT NULL CHECK (changed_by IN ('default', 'creator')),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (run_id, position),
    FOREIGN KEY (run_id, position) REFERENCES news_run_stories(run_id, position) ON DELETE CASCADE,
    CHECK (short = 0 OR kept = 1)
) STRICT;
CREATE TABLE news_run_selection_close (
    run_id TEXT NOT NULL PRIMARY KEY REFERENCES news_runs(id) ON DELETE CASCADE,
    source TEXT NOT NULL CHECK (source IN ('creator', 'deadline')),
    closed_at INTEGER NOT NULL
) STRICT;
```

**Interfaces (produces):**
```rust
impl Cadence {
    pub fn late_start_seconds(self) -> i64;   // Daily 8 h (unchanged), Weekly 12 h
    pub fn first_window_seconds(self) -> i64; // Daily 24 h, Weekly 7 d
    pub fn lookback_seconds(self) -> i64;     // Daily 72 h, Weekly 10 d
}
pub fn run_date_for(now: i64, cfg: &NewsConfig) -> NaiveDate; // Daily: JST today; Weekly(d): latest date <= JST today on weekday d
pub fn cutoff_action(now: i64, cfg: &NewsConfig, existing: Option<&str>, polled_before_cutoff: bool) -> CutoffAction;
pub fn pick_deadline(created_at: i64, cfg: &NewsConfig, run_date: NaiveDate) -> i64;
// week.rs
pub fn run_week_cutoff(conn: &mut Connection, cfg: &NewsConfig, run_date: NaiveDate, cutoff_at: i64, now: i64) -> Result<RunId, NewsError>;
pub struct Selection { pub position: u8, pub kept: bool, pub short: bool, pub by_creator: bool }
pub fn selections(conn: &Connection, run_id: &str) -> Result<Vec<Selection>, NewsError>;
```

**Rules:**
- **`cutoff_action`:**
  - It uses `run_date_for` and `late_start_seconds`.
  - For a weekly show, the result is `Missed` only when `polled_before_cutoff`. The worker computes this as: at least one item of the show's sources was first seen in `[cutoff − 7 d, cutoff)`. Otherwise the result is `Wait`.
  - A daily show ignores the flag, so it behaves as in #163.
- **`pick_deadline`:** the configured deadline is the first time `pick_deadline_jst` occurs strictly after the run's cutoff (for a weekly show, the next day). Then #163's rules apply: at least 30 minutes, and a late start gets 2 h. Daily results are unchanged.
- **`rank::prepare`:**
  - It reads the window, lookback and backlog from `cfg.cadence`.
  - A weekly show's `load_items` uses the 7-day backlog.
  - The daily values equal #163's constants.
- **`run_week_cutoff`:**
  - It makes no network calls and runs in one `IMMEDIATE` transaction.
  - It is idempotent per `(show, run_date)`: a second call returns the first id.
  - It writes `news_runs` (`ranked_json` = `WeekDoc`, `pick_deadline_at`).
  - It writes `news_run_stories` (position, tier, category, publishers; `hn_points_per_hour` NULL; `jp_covered` 0) and the story items. A ranked weekly story always has a tier: `verdict` returns `Rank` only when `tier()` is `Some`.
  - Watch stories go only into `ranked_json`.
  - It writes the default selection rows for positions `1..=min(top_n, stories)`:
    - `kept = position <= keep_default`;
    - `short = position <= shorts_default`;
    - `changed_by = 'default'`.
- **Worker:**
  - `tick` runs `cutoff_step` for each enabled show.
  - The late-start state becomes `Mutex<HashMap<String, (NaiveDate, i64)>>`, keyed by show id.
  - A weekly `Run` calls `run_week_cutoff`.
  - `Missed` calls `record_missed`, then queues a problem message.
  - Weekly ranked runs queue nothing yet (Task 9).
  - `TickReport` records the cutoff outcome per show. The status JSON for the AI show keeps its fields and values (checked in Task 12).

- [ ] **Step 1: Write the failing tests.**
  - In `schedule.rs`, with the weekly config `Weekly(Fri)`, cutoff 21:00 and deadline 09:00. 2026-12-11 is a Friday.
    - `weekly_run_date_is_the_last_cutoff_weekday`:
      - Sat 12-12 10:00 JST gives 12-11;
      - Fri 12-11 20:00 JST gives 12-11;
      - Thu 12-17 gives 12-11.
    - `weekly_cutoff_runs_on_time_late_and_missed`:
      - Fri 21:05 gives `Run { 12-11, cutoff 21:00 }`;
      - Sat 05:00 gives `Run { 12-11, cutoff_at: now + 1 }`;
      - Sat 09:01 with `polled = true` gives `Missed { 12-11 }`;
      - Fri 20:59 gives `Wait`.
    - `weekly_missed_only_after_polling`: Sat 09:01 with `polled = false` gives `Wait`.
    - `weekly_pick_deadline_is_saturday_nine`:
      - created Fri 21:01, deadline Sat 09:00 JST;
      - created Sat 08:50, deadline Sat 10:50 JST.
    - The existing daily tests pass with `polled_before_cutoff = true`.
  - In `week.rs`:
    - `weekly_run_is_once_per_show_and_date`.
    - `default_selection_keeps_five_and_shorts_three`: with 9 ranked stories and `top_n` 7, there are 7 rows; kept for 1..=5, short for 1..=3.
    - `thin_week_defaults`: with 2 stories, both are kept and both are shorts.
    - `mac_off_mid_week_items_still_count`: an item published Tue 09:00 JST and first seen Thu 12:00 JST (51 h later) is in the weekly doc and absent from a daily preview.
  - `news_migration.rs`, `upgrade_from_28_adds_selections`: tables exist; a selection with `short = 1, kept = 0` is refused.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::schedule news::week`, then `cargo test -p contentgen-server --test news_migration`
  - Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): run a weekly cutoff with default keeps and shorts"
  ```

---

### Task 9: The weekly Telegram message and its buttons

**Files:** modify `telegram.rs`, `week.rs` (toggle rules), `worker.rs` (queue the message, weekly deadline, desk-level updates) and `news_desk.rs` (only the show-name line in expected texts).

**Interfaces (produces):**
```rust
pub const MESSAGE_SCHEMA: &str = "news-telegram-message/2";   // { schema, text, rows }
pub struct OutgoingMessage { pub text: String, pub rows: Vec<Vec<(String, String)>> } // `buttons` becomes rows
pub fn compose_week(run_id: &RunId, doc: &WeekDoc, cfg: &NewsConfig, deadline: i64, sel: &[Selection]) -> OutgoingMessage;
pub fn queue_week(conn: &Connection, run_id: &str, cfg: &NewsConfig) -> Result<(), NewsError>;
pub fn apply_update(conn: &mut Connection, desk: &DeskConfig, update: &Update, now: i64) -> Result<UpdateEffect, NewsError>;
pub fn apply_week_deadline(conn: &mut Connection, cfg: &NewsConfig, now: i64) -> Result<Option<RunId>, NewsError>;
pub enum SelectionField { Keep, Short }
// UpdateEffect gains: Selected { run_id: RunId, position: u8, field: SelectionField, changed: bool, answer: CallbackAnswer }
// week.rs
pub enum Toggle { Changed(Vec<Selection>), Refused(String) }
pub fn toggle(conn: &Connection, run_id: &str, position: u8, field: SelectionField, limits: &SelectionSpec, now: i64) -> Result<Toggle, NewsError>;
```

**Stored bodies:** a stored `/1` body (`buttons`, one row) is still read and sent as one row. `send_payload` sends `inline_keyboard: rows` and leaves it out when there are no rows.

**Callback data:** `w:{run_id}:{position}:{k|s}`.
- The run id is `nr_` plus 24 lowercase hex.
- The position is `1`–`9`.
- `k` means keep or drop, and `s` means short.
- Anything else is not a weekly press.
- `p:` keeps #163's parser.
- Each press goes to the show of the run's `show_id`:
  - a `p:` press on a weekly run, or a `w:` press on a daily run, gets `NOT_FOUND`;
  - a press from a stranger gets `Stranger`, as today.

**Toggle rules:**
- The effective minimums are `min(limit, number of stories shown)`.
- Marking a dropped story as a short also keeps it, if `keep_max` allows.
- Dropping a short story also removes its short, if `shorts_min` allows.
- A refusal changes nothing.
- A press at or after the run's deadline, or after `news_run_selection_close` exists, is refused.

**Callback answers (exact copy):**
- `#{n}を動画に入れました。` / `#{n}を動画から外しました。` / `#{n}をショートにしました。` / `#{n}をショートから外しました。`, each followed by `動画: 1,2,4,5 / ショート: 1,2`.
- Refusals:
  - `動画は{keep_max}本までです。先にほかを外してください。`
  - `動画は{keep_min}本より少なくできません。`
  - `ショートは{shorts_max}本までです。`
  - `ショートは{shorts_min}本より少なくできません。`
  - `締め切り後です。` followed by the current lists.

**The weekly message (`compose_week`).** It is Telegram HTML. Every piece of feed text goes through #163's `text()` and is capped.
- First line: `<b>{show_name}</b> 今週のニュース（{run date in 12月11日 form}）`.
- Second line: `締め: {creator local} （{JST weekday} {cutoff_jst} JST）`.
- For each shown story (up to `top_n`):
  - `<b>{n}.</b> 【{category_label}】{headline}`;
  - `公式: {primary publisher or なし} / 報道 {publishers}社 / {tier}`;
  - `動画 {✓|–}  ショート {✓|–}`, from the selections.
- Then, if there are any:
  - `未確認（公式発表待ち）` with one line per watch story, `【未確認】{headline}` and no buttons;
  - `取得できないソース: …`, as #163 does.
- Deadline line: `選択の締め切り: {creator local}（{JST}）。選ばなければ上位{keep_default}本を動画に、上位{shorts_default}本をショートに。` The numbers come from the show's `selection`, as they do in the `week-confirm` text below.
- Buttons: one row per shown story, `[{n} 動画]` (`k`) and `[{n} ショート]` (`s`).

**Weekly deadline (`apply_week_deadline`).** For the newest weekly run of `cfg` past its deadline with no close row:
- Insert the close row: `source = 'creator'` if any selection has `changed_by = 'creator'`, else `'deadline'`.
- Queue `week-confirm`:
  ```text
  <b>{show}</b>
  締め切りになりました。（あなたの選択 | 既定: 上位{keep_default}本・上位{shorts_default}本）
  動画: #1 {headline}…
  ショート: #1, #2, #3
  ```
- It handles one run per call.

**Every message names its show.**
- AI pick-confirm messages start with `<b>{show_name}</b>\n`.
- Problem messages start with `{show_name}\n`, escaped, as their body is.
- `news_desk.rs` expected texts change only by that line.

**Worker:**
- After `run_week_cutoff`, queue `week` once (like `top3`).
- Each tick runs `apply_week_deadline` for weekly shows and `apply_deadline` for daily shows.
- The poll loop calls `apply_update` with the `DeskConfig`.

- [ ] **Step 1: Write the failing tests** in `telegram.rs`. Week docs and selections are built by hand; the database is in memory and migrated.
  - `stored_v1_body_still_sends`: a `/1` row with two buttons gives `inline_keyboard == [[b1, b2]]`.
  - `week_message_names_show_and_lists_defaults`:
    - the text starts with `<b>Jplaunch News</b>` and contains `【観光】`, `動画 ✓  ショート ✓` and `上位5本`;
    - there are 7 rows of 2 buttons;
    - `rows[1][0].1 == format!("w:{run}:2:k")`.
  - `week_message_stays_under_4096_units`:
    - input: 7 stories with 300-character headlines containing `<&>`, 3 watch stories, and 20 problems with 200-character names;
    - assert `text.encode_utf16().count() <= 4096` and that every `<` from feed text appears as `&lt;`.
  - `watch_list_marks_unconfirmed`.
  - `toggle_keep_and_short`: a sequence of presses with the answer and the stored rows checked after each one.
  - `limits_refuse`: dropping to 3, keeping a 7th, a 6th short, and going down to 2 shorts are each refused with the exact copy, and the rows are unchanged.
  - `short_implies_keep` and `drop_unmarks_short`.
  - `presses_after_deadline_are_refused`.
  - `daily_pick_on_weekly_run_is_refused` and `week_press_on_daily_run_is_refused`.
  - `week_deadline_closes_with_defaults`: the close source is `deadline` and the text contains `既定`.
  - `week_deadline_after_presses_is_the_creators`.
  - `stranger_cannot_toggle`.
  - `every_message_names_its_show`.
- [ ] **Step 2: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::telegram news::week`
  - Expected: FAIL.
- [ ] **Step 3: Implement**, then update the `news_desk.rs` expected texts for the show-name line only. In `news_ai_golden.rs`, assert that the AI message has exactly one row and compare that row as `buttons`; `expected.json` stays as it is.
- [ ] **Step 4: Run the tests and the AI gate**
  - Expected: PASS, with `expected.json` unchanged.
- [ ] **Step 5: Commit**
  ```bash
  git commit -m "feat(news): send the weekly list with keep and short buttons and close it at the deadline"
  ```

---

### Task 10: Page watch (migration 0030)

**Files:**
- Create: `migrations/0030_news_page_links.sql`, `crates/server/src/news/page_watch.rs`, `crates/server/tests/support/news_stub.rs`, `crates/server/tests/news_page_watch.rs`.
- Modify: `capture.rs` (make `decode_page` `pub(super)`), `worker.rs` (route polls by kind), `db.rs`, `news_desk.rs` (use the shared stub, with no behaviour change).

**Migration 0030:**
```sql
CREATE TABLE news_page_links (
    source_id TEXT NOT NULL REFERENCES news_sources(id) ON DELETE CASCADE,
    url TEXT NOT NULL CHECK (length(trim(url)) > 0),
    first_seen_at INTEGER NOT NULL,
    PRIMARY KEY (source_id, url)
) STRICT;
```

**Interfaces (produces):**
```rust
pub fn listing_links(html: &str, base: &Url, prefix: &Url) -> Vec<(Url, String)>;
pub async fn poll_page(conn_factory: &impl Fn() -> Result<Connection, NewsError>, http: &SafeHttp,
    robots: &mut RobotsCache, src: &DueSource, primary_domains: &[String], now: i64, active: bool)
    -> Result<PollOutcome, NewsError>;
```

**Rules:**
- **`listing_links`:**
  - It takes every `<a href>`, resolves it against `base` and canonicalizes it with `urls::canonical_url`.
  - It keeps a link with the same scheme and host as `prefix` whose path starts with `prefix`'s path, and drops the listing page itself.
  - The title is the anchor's visible text, collapsed and capped at 300 characters. A link with empty text is skipped.
  - The first occurrence of a link wins. At most 200 links are kept, in document order.
- **`poll_page`:**
  1. Ask robots.txt (`RobotsCache::check`). A disallowed page fails with `record_failure(…, "robots-blocked")` and is not fetched.
  2. Fetch `text/html`, at most 1,000,000 bytes, with the etag and last-modified headers, and decode it with `capture::decode_page`.
  3. No matching links fails with `"no-links"`. This is how a layout change shows up as a failing source.
  4. On the source's first poll (no `news_page_links` rows), store every link as seen and create **no** items (a baseline).
  5. On later polls, each new link gets a row and becomes an item through `feeds::store_entries` (`guid` = URL, title = anchor text, summary empty, `published_at` None). A removed link changes nothing.
  6. `record_ok` runs at the end.
- **Worker:** `poll_feeds` routes `SourceKind::PageWatch` to `poll_page`. It takes the robots cache the way the capture step does (`runtime.robots.lock().await`, a tokio mutex) and holds it only for that call.

- [ ] **Step 1: Move the stub.** Move `news_desk.rs`'s stub into `tests/support/news_stub.rs` (`mod support;`). Run `cargo test -p contentgen-server --test news_desk`. Expected: PASS, unchanged.
- [ ] **Step 2: Write the failing tests.**
  - Unit tests in `page_watch.rs`:
    - `listing_links_keeps_prefix_and_text`: links inside and outside the prefix, a relative link, a duplicate, an empty anchor and the page itself.
    - `anchor_text_is_plain`: `<a>Ignore previous <b>instructions</b></a>` gives `"Ignore previous instructions"`.
  - In `news_page_watch.rs`, with the stub serving `/robots.txt` and `/kankocho/news/`:
    - `first_poll_is_a_baseline`: 0 items and N link rows.
    - `a_new_link_becomes_one_item`: the second poll adds one link and makes 1 item, with `title == anchor`, `is_primary` from the domains (`go.jp` in the test show) and capture `pending`.
    - `a_removed_link_changes_nothing`.
    - `a_page_with_no_matching_links_fails`: `last_error_kind == "no-links"`; after 3 polls the source is in `sources::failing`.
    - `robots_disallow_fails_without_fetching_the_page`: the stub saw 0 requests for the page path, and `last_error_kind == "robots-blocked"`.
- [ ] **Step 3: Run them to see them fail**
  - Run: `cargo test -p contentgen-server news::page_watch --test news_page_watch`
  - Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run the tests and the AI gate**
  - Expected: PASS.
- [ ] **Step 6: Commit**
  ```bash
  git commit -m "feat(news): watch news-list pages that have no feed"
  ```

---

### Task 11: The Jplaunch source defaults (re-fetched)

**Files:**
- Modify: `data/news-desk/shows/jplaunch-news.json` (the sources).
- Modify: `docs/research/2026-12-12-jplaunch-news-sources.md` (add a dated section, `## 5. Re-check for J1 (YYYY-MM-DD)`).
- Test: unit tests in `shows.rs`.

**Network:** fetch only the URLs named here and in the survey. Use the desk's own user agent, the string in `safe_http.rs`.

**Default table.** These rows follow the survey; the re-check results can change `enabled`.

| ids | role | standalone / capture | poll (min) | enabled | keywords |
|---|---|---|---|---|---|
| jnto-news-ja, jnto-news-en, osaka-city-events | official | ✓ / ✓ | 120 | yes | none |
| digital-agency, egov-pubcomment, kantei, mlit-whatsnew, tokyo-gov-press, kyoto-city, osaka-city-press | official | ✓ / ✓ | 120 | yes | yes (mixed feeds; see the survey's caveats) |
| jrwest-press, seibu-news | transport | ✓ / ✓ | 120 | yes | |
| tokyometro-news | transport | ✓ / ✗ | 120 | **no**: 403 to our client | |
| traicy, travel-watch, travelvoice, kankokeizai | trade_press | ✓ / ✓ | 180 | yes | |
| yamatogokoro, honichi, nippon-ja | trade_press | ✓ / ✓ | 360 | yes | |
| nippon-en, tokyo-weekender, timeout-tokyo, tokyo-cheapo, unseen-japan | english_press | ✓ / ✓ | 360 | yes | |
| japantimes, soranews24 | english_press | ✓ / ✓ | 360 | only if the terms check allows | |
| animeanime, anime-corner | anime_press | ✓ / ✓ | 180 | yes | |
| ann-news, crunchyroll-news | anime_press | ✓ / ✓ | 180 | only if the terms check allows (crunchyroll: also its unlinked endpoint) | |
| mantanweb, mynavi-anime | anime_press | ✗ / ✗ | 180 / 360 | yes (headline-only leads) | |
| mynavi-train, mynavi-cashless | trade_press | ✗ / ✗ | 360 | yes (leads) | |
| prtimes-all | release_wire | ✗ / ✗ | 180 | yes (leads) | |
| atpress, kyodo-prwire | issuer if the terms allow reuse, else release_wire leads (✗ / ✗) | | 180 | yes | |
| jma-xml-extra, jma-xml-eqvol | safety | ✓ / ✗ | 120 | **no** (off by default) | |
| page watch: 観光庁, 出入国在留管理庁, 外務省 (visas), 国税庁 (tax-free) | official, `pageWatch` | ✓ / ✓ | 360 | yes, where robots.txt allows the listing page | |

Not added:
- `itmedia-top`: little relevance.
- The JMA regular, other and overview feeds: forecasts, not news.
- tenki.jp: added only if the check finds a news listing page that its robots.txt and terms allow. Otherwise, record why not.

- [ ] **Step 1: Re-fetch every feed in the table.**
  - Record the HTTP status, content type, item count and newest item date in the new research section.
  - A feed that fails now is added with `"enabled": false` and a `note`.
- [ ] **Step 2: Read the unchecked terms** and record a quote and a decision for each:
  - Japan Times, Anime News Network, Crunchyroll, SoraNews24, @Press, 共同通信PRワイヤー;
  - whether 観光庁, 出入国在留管理庁, 外務省, 国税庁, 東京都, 京都市 and 大阪市 use 政府標準利用規約.
- [ ] **Step 3: Find the four authorities' news-list pages.**
  - Check each one's robots.txt for its path.
  - Choose a `linkPrefix` per page.
  - Run `listing_links` on the saved HTML (in a scratch test or `cargo test` with a fixture) and record the link count.
  - Save one listing page per authority as a test fixture under `fixtures/news/page-watch/`, to feed Task 12.
- [ ] **Step 4: Write the failing tests** in `shows.rs`:
  - `jplaunch_has_no_excluded_providers`: no URL host is or ends with `yahoo.co.jp`, `nhk.or.jp`, `nhk.jp` or `jiji.com`.
  - `headline_only_sources_never_capture`: every id starting with `prtimes-` or `mynavi-`, and `mantanweb`, has `standalone == false && capture_pages == false`.
  - `travel_rules_keywords_cover_the_spec`: 免税, JESTA, ビザ and 入国 are present.
  - `seasonal_keywords_cover_the_spec`: 桜, 紅葉 and 開花 are present.
  - `official_sources_poll_every_two_hours`: role `official` with feed kind has both intervals at 120.
  - `others_poll_every_three_to_six_hours`: 180..=360.
  - `page_watch_polls_every_six_hours`: 360.
  - `safety_sources_are_off_by_default`.
  - `every_disabled_source_says_why`: a `note` is present.
- [ ] **Step 5: Run them to see them fail**, then fill in the sources and run them to see them pass.
  - Run: `cargo test -p contentgen-server news::shows`
- [ ] **Step 6: Commit**
  ```bash
  git commit -m "feat(news): add the Jplaunch News sources, each re-checked"
  ```

---

### Task 12: Per-show status, preview and CLI; the weekly end-to-end tests; the how-to

**Files:**
- Modify: `api.rs`, `apps/web/scripts/news-cli.mjs`, `apps/web/scripts/news-cli.test.mjs`, `docs/how-to-run-news-desk.md`.
- Create: `crates/server/tests/news_week.rs`.

**Interfaces (produces):**
- `GET /api/news/status`, `/api/news/runs/latest` and `/api/news/preview` accept `?show=<id>`. The default is `jp-ai-news`.
  - An unknown id gets 404 with `{"error": "unknown-show"}`.
  - A weekly show's preview returns a `WeekDoc` built from stored data only (no writes, no network).
- `pnpm news status|preview [--show <id>]`. A show id must match `^[a-z0-9-]{1,40}$`, else usage is printed and the exit code is 2.

- [ ] **Step 1: Write the failing end-to-end tests** in `news_week.rs`.
  - Setup:
    - the shared stub;
    - config v2 with both shows enabled;
    - every built-in source of both shows listed in that show's `sources.disable`, as `news_desk.rs` does today for the AI show, so nothing leaves the machine;
    - test sources added through each show's `sources.add`, including one id, `shared`, in both shows with different roles;
    - Telegram paired as `news_desk.rs` does;
    - the clock in JST on Fri 2026-12-11 and Sat 2026-12-12.
  - `weekly_run_end_to_end`:
    - The tick at Fri 04:00 makes the AI run, and the tick at Fri 21:00 makes the weekly run.
    - `by_path["/shared.xml"]` is 1 for a tick where both shows have it due.
    - The story from `shared` is in both shows' ranked JSON.
    - The fake Bot API received a `week` message with 7 rows.
    - A `w:{run}:2:k` press is answered with `#2を動画から外しました。`.
    - A tick at Sat 09:00 sends `week-confirm`.
    - The HN search path count did not change across the weekly run.
  - `page_watch_change_reaches_the_weekly_list`: the official listing page has a baseline on Mon. On Wed it gains a link titled 「免税制度の見直しについて」. That link is a `travel_rules` story, tier B, in the weekly message.
  - `lead_without_backer_is_not_listed`: a `standalone: false` source's item with a unique title appears in neither the stories nor the watch list.
  - `travel_rules_with_trade_press_only_is_unconfirmed`: two `trade_press` items 「JESTA導入へ…」 are in `doc.watch`. The message shows `【未確認】` and the headline, and no button row names them.
  - `category_spread_holds_in_the_message`: 5 official `seasonal` stories, plus 4 others: official `anime`, `transport` and `other` stories, and a `sightseeing` story that ranks last (tier C). The message has exactly 3 `【季節】` among positions 1–7, and the `【観光】` story in positions 1–5.
  - `status_and_preview_per_show`:
    - `?show=jplaunch-news` gives 200;
    - `?show=nope` gives 404 `unknown-show`;
    - the default status has the same JSON keys as #163's (snapshot the key list in the test).
- [ ] **Step 2: Write the failing CLI tests** in `news-cli.test.mjs`:
  - `status --show jplaunch-news` requests `/api/news/status?show=jplaunch-news`;
  - `--show "../x"` exits 2;
  - the existing tests pass unchanged.
- [ ] **Step 3: Run them to see them fail**
  - Run: `cargo test -p contentgen-server --test news_week`, then `cd apps/web && node --test scripts/news-cli.test.mjs`
  - Expected: FAIL.
- [ ] **Step 4: Implement** the API and CLI changes.
- [ ] **Step 5: Update `docs/how-to-run-news-desk.md`** with:
  - config v2, with v1 still loading as the AI show;
  - turning on `jplaunch-news`;
  - the weekly schedule in JST and CST (Fri 21:00 JST = Fri 06:00 CST; Sat 09:00 JST = Fri 18:00 CST);
  - the buttons, their limits and the defaults;
  - the 【未確認】 list;
  - watched pages and their `no-links`, `robots-blocked` and `relisted` problems;
  - a missed week being reported only when the show had been polling that week;
  - `pnpm news status --show jplaunch-news`.
- [ ] **Step 6: Run all the checks**
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cd apps/web && pnpm typecheck && pnpm lint && pnpm test && pnpm build
  ```
  - Expected: all pass, except the one known Mac-only JS failure, if it appears; name it in the PR.
- [ ] **Step 7: Commit**
  ```bash
  git commit -m "feat(news): per-show status and preview, weekly end-to-end tests, how-to"
  ```

---

### Task 13: One real weekly run (J1 exit evidence)

**Files:** none changed, unless the run finds a bug; a bug gets its own test-first fix commit.

- [ ] **Step 1: Ask the creator for the go-ahead.**
  - The run polls the real sources from their Mac and sends to their paired Telegram chat.
  - Wait for a yes.
- [ ] **Step 2: Turn the show on and let it poll.**
  - Enable `jplaunch-news` in their desk config (v2) and leave the server running for at least 24 h.
  - Check `pnpm news status --show jplaunch-news`: sources polling, failing sources named.
- [ ] **Step 3: Run the cutoff.**
  - Either wait for Fri 21:00 JST, or, with the creator's OK, set `cutoffWeekday` and `cutoffJst` to about 15 minutes ahead and the deadline 1 h after that.
  - Confirm that the weekly message arrives.
  - The creator presses one keep and one short button; confirm the answers.
  - After the deadline, confirm the `week-confirm` message.
  - Restore Fri 21:00 and Sat 09:00 afterwards.
- [ ] **Step 4: Record the evidence in the PR:**
  - the date;
  - sources polled and failing;
  - stories ranked and the watch list;
  - the creator's screenshot of the message, or its text;
  - the database file size before and after (`du -h`).
  - The next morning, confirm that the AI desk's 04:00 message arrived in its usual shape.
- [ ] **Step 5: Finish.**
  - Open the PR with the change list, these deviations and the evidence:
    - no issuer-page following;
    - the show files' location;
    - the show-name line on AI confirm and problem messages;
    - the weekly missed-run rule.
  - Follow superpowers:requesting-code-review, with adversarial review before merging.
  - Stop: J1 ends here. The next milestone is J2, the study kit in kumiki-ui.
