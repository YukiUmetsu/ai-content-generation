//! The weekly show end to end, beside the daily one. One loopback stub
//! serves the feeds, the watched page, robots.txt, Hacker News search and a
//! fake Bot API, and every built-in source of both shows is disabled, so
//! nothing here leaves the machine. Item links name real-looking hosts only
//! as text: no test source captures pages, so no fetch goes there.

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use chrono::{NaiveDate, NaiveTime};
use contentgen_server::credentials::ProviderId;
use contentgen_server::news::config::{self, NewsConfig};
use contentgen_server::news::schedule::{cutoff_at, jst_date, run_date_for};
use contentgen_server::news::shows::{AI_SHOW, JPLAUNCH_SHOW, builtin_show};
use contentgen_server::news::worker::{self, PollStep, TickReport};
use contentgen_server::news::{NewsDeps, rank, sources, telegram};
use contentgen_server::{AppState, build_router, db};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use url::Url;

mod support;
use support::news_stub::{Shared, TOKEN, rss, spawn};

const OWNER: i64 = 4242;
const SHARED_LINK: &str = "https://www.jnto.go.jp/e2e/shared-desk";
/// `SHARED_LINK` as stored: canonical URLs drop `www.`.
const SHARED_CANONICAL: &str = "https://jnto.go.jp/e2e/shared-desk";
const SHARED_TITLE: &str = "訪日客向け案内所を新設 shared desk";

/// Epoch seconds of `h:m` JST on December `day`, 2026 (Fri the 11th).
fn jst(day: u32, h: u32, m: u32) -> i64 {
    let date = NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    cutoff_at(date, NaiveTime::from_hms_opt(h, m, 0).unwrap())
}

const MON: u32 = 7;
const WED: u32 = 9;
const THU: u32 = 10;
const FRI: u32 = 11;
const SAT: u32 = 12;

// ---- the desk ----

struct Desk {
    dir: tempfile::TempDir,
    db_path: PathBuf,
    state: AppState,
    deps: NewsDeps,
    stub: Shared,
    base: Url,
}

/// The ids of every built-in source of `show`, to disable them all.
fn builtin_ids(show: &str) -> Vec<String> {
    builtin_show(show)
        .unwrap()
        .sources
        .iter()
        .map(|s| s.id.clone())
        .collect()
}

impl Desk {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("contentgen.sqlite3");
        let mut conn = db::open(&db_path).unwrap();
        db::migrate(&mut conn).unwrap();
        drop(conn);
        let stub: Shared = Arc::default();
        let base = spawn(stub.clone()).await;
        let state = AppState::isolated(db_path.clone());
        state
            .credentials()
            .put_key(ProviderId::Telegram, TOKEN)
            .unwrap();
        Desk {
            deps: NewsDeps::for_testing(base.clone(), base.clone()).unwrap(),
            dir,
            db_path,
            state,
            stub,
            base,
        }
    }

    fn conn(&self) -> rusqlite::Connection {
        db::open(&self.db_path).unwrap()
    }

    fn url(&self, path: &str) -> String {
        self.base.join(path).unwrap().to_string()
    }

    fn config_path(&self) -> PathBuf {
        self.dir.path().join("news-desk").join("config.json")
    }

    /// Config v2 with each show on or off, every built-in source disabled
    /// and `ai` / `jp` added.
    fn write_config(&self, ai_on: bool, jp_on: bool, ai: &[Value], jp: &[Value]) {
        let config = json!({
            "schema": "news-desk-config/v2",
            "creatorTimeZone": "America/Chicago",
            "shows": {
                AI_SHOW: {
                    "enabled": ai_on,
                    "showName": "E2E AI",
                    "cutoffJst": "04:00",
                    "pickDeadlineJst": "06:00",
                    "topN": 3,
                    "activeWindowJst": {"start": "00:00", "end": "04:00"},
                    "sources": {"disable": builtin_ids(AI_SHOW), "add": ai},
                },
                JPLAUNCH_SHOW: {
                    "enabled": jp_on,
                    "showName": "E2E Jplaunch",
                    "sources": {"disable": builtin_ids(JPLAUNCH_SHOW), "add": jp},
                },
            },
        });
        std::fs::create_dir_all(self.config_path().parent().unwrap()).unwrap();
        std::fs::write(self.config_path(), config.to_string()).unwrap();
    }

    /// A feed source at `/{id}.xml` with `role`, polled every minute.
    fn feed(&self, id: &str, role: &str) -> Value {
        json!({
            "id": id, "name": format!("Feed {id}"), "url": self.url(&format!("{id}.xml")),
            "role": role, "language": "ja", "capturePages": false,
            "pollActiveMinutes": 1, "pollIdleMinutes": 1,
        })
    }

    fn set_feed(&self, id: &str, items: &[(&str, &str)]) {
        self.stub
            .lock()
            .unwrap()
            .feeds
            .insert(format!("/{id}.xml"), rss(items));
    }

    async fn tick(&self, now: i64) -> TickReport {
        worker::tick(&self.state, &self.deps, now).await.unwrap()
    }

    fn hits(&self, path: &str) -> usize {
        self.stub
            .lock()
            .unwrap()
            .by_path
            .get(path)
            .copied()
            .unwrap_or(0)
    }

    fn requests(&self) -> usize {
        self.stub.lock().unwrap().requests
    }

    fn pair(&self) {
        self.conn()
            .execute("UPDATE news_telegram SET chat_id = ?1", [OWNER])
            .unwrap();
    }

    fn count(&self, table: &str) -> i64 {
        self.conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    /// The show's run for `date`: its id and ranked document.
    fn run(&self, show: &str, date: &str) -> (String, Value) {
        let (id, ranked): (String, String) = self
            .conn()
            .query_row(
                "SELECT id, ranked_json FROM news_runs WHERE show_id = ?1 AND run_date = ?2",
                [show, date],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        (id, serde_json::from_str(&ranked).unwrap())
    }

    /// The weekly message the fake Bot API received.
    fn week_message(&self) -> Value {
        let stub = self.stub.lock().unwrap();
        let found: Vec<&Value> = stub
            .sent
            .iter()
            .filter(|b| b["text"].as_str().unwrap().contains("今週のニュース"))
            .collect();
        assert_eq!(found.len(), 1, "one weekly message: {:?}", stub.sent);
        found[0].clone()
    }

    fn sent_texts(&self) -> Vec<String> {
        self.stub
            .lock()
            .unwrap()
            .sent
            .iter()
            .map(|b| b["text"].as_str().unwrap().to_string())
            .collect()
    }

    /// Pairs, then runs the weekly cutoff at Fri 21:00 JST after one poll on
    /// Thursday, and returns the run's document and its message.
    async fn week_after_thursday_poll(&self) -> (Value, Value) {
        let thu = self.tick(jst(THU, 12, 0)).await;
        assert!(thu.failed_steps.is_empty(), "{thu:?}");
        self.pair();
        let fri = self.tick(jst(FRI, 21, 0)).await;
        assert_eq!(fri.cutoffs.get(JPLAUNCH_SHOW).copied(), Some("ranked"));
        assert!(fri.failed_steps.is_empty(), "{fri:?}");
        let (_, doc) = self.run(JPLAUNCH_SHOW, "2026-12-11");
        (doc, self.week_message())
    }
}

fn press(update_id: i64, data: &str) -> Value {
    json!([{"update_id": update_id, "callback_query": {
        "id": format!("cb-{update_id}"), "data": data,
        "message": {"message_id": 1, "chat": {"id": OWNER, "type": "private"}}}}])
}

/// The message's story lines (`<b>N.</b> 【…】…`) by position.
fn story_lines(text: &str) -> Vec<(u32, String)> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("<b>")?;
            let (n, tail) = rest.split_once(".</b> ")?;
            Some((n.parse().ok()?, tail.to_string()))
        })
        .collect()
}

fn keyboard(message: &Value) -> Vec<Value> {
    message["reply_markup"]["inline_keyboard"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn item_urls(story: &Value) -> Vec<String> {
    story["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["url"].as_str().unwrap().to_string())
        .collect()
}

// ---- the weekly run ----

#[tokio::test]
async fn weekly_run_end_to_end() {
    let desk = Desk::new().await;
    // `shared` is one source in both shows: press for the AI show, official
    // for Jplaunch.
    let mut ai_shared = desk.feed("shared", "us_press");
    ai_shared["name"] = json!("Shared feed");
    let mut jp_shared = desk.feed("shared", "official");
    jp_shared["name"] = json!("Shared feed");
    desk.set_feed("shared", &[(SHARED_TITLE, SHARED_LINK)]);
    desk.set_feed(
        "jp-official",
        &[
            (
                "上野恩賜公園で桜の開花を確認",
                "https://www.mlit.go.jp/e2e/1",
            ),
            (
                "表参道のイルミネーション点灯",
                "https://www.mlit.go.jp/e2e/2",
            ),
            (
                "劇場版アニメの舞台挨拶を開催",
                "https://www.mlit.go.jp/e2e/3",
            ),
            ("北陸新幹線の運賃を改定", "https://www.mlit.go.jp/e2e/4"),
            (
                "交通系ICカードの相互利用を拡大",
                "https://www.mlit.go.jp/e2e/5",
            ),
            ("姫路城で冬のライトアップ", "https://www.mlit.go.jp/e2e/6"),
        ],
    );
    desk.write_config(
        true,
        true,
        &[ai_shared],
        &[jp_shared, desk.feed("jp-official", "official")],
    );

    // Before any tick, both shows have `shared` due: one source, two shows.
    let loaded = config::load(&desk.config_path()).unwrap();
    sources::seed(&mut desk.conn(), &loaded).unwrap();
    let due = sources::due(&desk.conn(), jst(FRI, 1, 0), 50).unwrap();
    let shared = due
        .iter()
        .find(|s| s.id == "shared")
        .expect("shared is due");
    assert_eq!(shared.show_ids, [AI_SHOW, JPLAUNCH_SHOW]);

    let night = desk.tick(jst(FRI, 1, 0)).await;
    assert!(night.failed_steps.is_empty(), "{night:?}");
    assert_eq!(desk.hits("/shared.xml"), 1, "polled once for both shows");
    assert_eq!(night.polled, 2, "{night:?}");

    // Fri 04:00 JST: the AI show's daily run.
    let four = desk.tick(jst(FRI, 4, 0)).await;
    assert_eq!(four.cutoff, Some("ranked"), "{four:?}");
    assert_eq!(
        four.cutoffs.get(JPLAUNCH_SHOW),
        None,
        "the week is not over"
    );
    desk.pair();

    // Fri 21:00 JST: the weekly run, with no Hacker News call.
    let hn_before = desk.hits("/api/v1/search");
    let nine = desk.tick(jst(FRI, 21, 0)).await;
    assert_eq!(nine.cutoffs.get(JPLAUNCH_SHOW).copied(), Some("ranked"));
    assert_eq!(nine.cutoff, None, "the AI show already ran today");
    assert!(nine.failed_steps.is_empty(), "{nine:?}");

    // The shared story is in both shows' ranked documents.
    let (_, ai_doc) = desk.run(AI_SHOW, "2026-12-11");
    assert_eq!(ai_doc["schema"], "news-top3/v1");
    let (week_id, week_doc) = desk.run(JPLAUNCH_SHOW, "2026-12-11");
    assert_eq!(week_doc["schema"], "news-week/v1");
    for doc in [&ai_doc, &week_doc] {
        let has_shared = doc["stories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| item_urls(s).iter().any(|u| u == SHARED_CANONICAL));
        assert!(has_shared, "{doc}");
    }

    let week = desk.week_message();
    let text = week["text"].as_str().unwrap();
    assert!(
        text.starts_with("<b>E2E Jplaunch</b> 今週のニュース（12月11日）"),
        "{text}"
    );
    assert_eq!(keyboard(&week).len(), 7, "{week}");
    assert_eq!(story_lines(text).len(), 7, "{text}");

    // The creator makes #4 a short, then drops #2 from the long video. (With
    // the defaults, dropping #2 alone would leave two shorts, under the
    // minimum of three, and is refused.)
    {
        let mut stub = desk.stub.lock().unwrap();
        stub.updates
            .push_back(press(900, &format!("w:{week_id}:4:s")));
        stub.updates
            .push_back(press(901, &format!("w:{week_id}:2:k")));
    }
    let clock = || jst(FRI, 22, 0);
    for _ in 0..2 {
        let step = worker::poll_telegram_once(&desk.state, &desk.deps, 0, &clock)
            .await
            .unwrap();
        assert_eq!(step, PollStep::Polled(1));
    }
    let answered = desk.stub.lock().unwrap().answered.clone();
    assert_eq!(answered.len(), 2, "{answered:?}");
    assert!(
        answered[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("#4をショートにしました。"),
        "{answered:?}"
    );
    assert!(
        answered[1]["text"]
            .as_str()
            .unwrap()
            .starts_with("#2を動画から外しました。"),
        "{answered:?}"
    );
    assert_eq!(
        desk.hits("/api/v1/search"),
        hn_before,
        "the weekly run asks no outside signal"
    );

    // Sat 09:00 JST: the deadline closes the week with the creator's choice.
    let sat = desk.tick(jst(SAT, 9, 0)).await;
    assert!(sat.deadline_picks >= 1, "{sat:?}");
    let kinds: Vec<String> = desk
        .conn()
        .prepare("SELECT kind FROM news_telegram_messages WHERE run_id = ?1 ORDER BY rowid")
        .unwrap()
        .query_map([&week_id], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(kinds, ["week", "week-confirm"]);
    let confirm = desk
        .sent_texts()
        .into_iter()
        .find(|t| t.starts_with("<b>E2E Jplaunch</b>（12月11日の週）\n締め切りになりました。"))
        .expect("the weekly confirm was sent");
    assert!(confirm.contains("（あなたの選択）"), "{confirm}");
    assert!(!confirm.contains("#2 "), "#2 is out: {confirm}");
}

/// Spec §6: each show ranks on its own. A source one show turned off is
/// still polled for the other, and only the other ranks and counts it.
#[tokio::test]
async fn a_source_off_for_one_show_ranks_only_for_the_other() {
    let desk = Desk::new().await;
    let mut ai_shared = desk.feed("shared", "us_press");
    ai_shared["name"] = json!("Shared feed");
    let mut jp_shared = desk.feed("shared", "official");
    jp_shared["name"] = json!("Shared feed");
    jp_shared["enabled"] = json!(false);
    desk.set_feed("shared", &[(SHARED_TITLE, SHARED_LINK)]);
    desk.set_feed(
        "jp-official",
        &[("北陸新幹線の運賃を改定", "https://www.mlit.go.jp/e2e/t1")],
    );
    desk.write_config(
        true,
        true,
        &[ai_shared],
        &[jp_shared, desk.feed("jp-official", "official")],
    );
    let thu = desk.tick(jst(THU, 12, 0)).await;
    assert!(thu.failed_steps.is_empty(), "{thu:?}");
    assert_eq!(desk.hits("/shared.xml"), 1, "still polled for the AI show");
    assert_eq!(desk.count("news_items"), 2);

    let loaded = config::load(&desk.config_path()).unwrap();
    let ai_cfg = loaded.show(AI_SHOW).unwrap().clone();
    let jp_cfg = loaded.show(JPLAUNCH_SHOW).unwrap().clone();
    let has_shared = |stories: &Value| {
        stories
            .as_array()
            .unwrap()
            .iter()
            .any(|s| item_urls(s).iter().any(|u| u == SHARED_CANONICAL))
    };
    let ai = rank::preview(&desk.conn(), &ai_cfg, jst(THU, 13, 0)).unwrap();
    assert!(has_shared(&ai["stories"]), "the AI show ranks it: {ai}");
    let jp = serde_json::to_value(
        contentgen_server::news::week::preview(&desk.conn(), &jp_cfg, jst(THU, 13, 0)).unwrap(),
    )
    .unwrap();
    assert!(
        !has_shared(&jp["stories"]) && !has_shared(&jp["watch"]),
        "Jplaunch turned it off: {jp}"
    );
    assert_eq!(
        jp["stories"][0]["headline"], "北陸新幹線の運賃を改定",
        "{jp}"
    );

    // Today's item count follows the same rule.
    let at = chrono::Utc::now().timestamp() - 1;
    desk.conn()
        .execute("UPDATE news_items SET first_seen_at = ?1", [at])
        .unwrap();
    let app = build_router(desk.state.clone());
    let (_, ai_status) = call(&app, "/api/news/status").await;
    assert_eq!(ai_status["itemsToday"], 1, "{ai_status}");
    let (_, jp_status) = call(&app, "/api/news/status?show=jplaunch-news").await;
    assert_eq!(jp_status["itemsToday"], 1, "{jp_status}");
}

/// The `動画 … ショート …` line under story `n` of a weekly message.
fn marks_of(text: &str, n: u32) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with(&format!("<b>{n}.</b> ")))
        .unwrap_or_else(|| panic!("story {n} in {text}"));
    lines[at + 2].to_string()
}

impl Desk {
    /// Six official stories, ranked and sent at the Friday cutoff. Returns
    /// the run id and the week message.
    async fn sent_week(&self) -> (String, Value) {
        self.set_feed(
            "jp-official",
            &[
                (
                    "上野恩賜公園で桜の開花を確認",
                    "https://www.mlit.go.jp/e2e/1",
                ),
                (
                    "表参道のイルミネーション点灯",
                    "https://www.mlit.go.jp/e2e/2",
                ),
                (
                    "劇場版アニメの舞台挨拶を開催",
                    "https://www.mlit.go.jp/e2e/3",
                ),
                ("北陸新幹線の運賃を改定", "https://www.mlit.go.jp/e2e/4"),
                (
                    "交通系ICカードの相互利用を拡大",
                    "https://www.mlit.go.jp/e2e/5",
                ),
                ("姫路城で冬のライトアップ", "https://www.mlit.go.jp/e2e/6"),
            ],
        );
        self.write_config(true, true, &[], &[self.feed("jp-official", "official")]);
        let (_, message) = self.week_after_thursday_poll().await;
        let (id, _) = self.run(JPLAUNCH_SHOW, "2026-12-11");
        (id, message)
    }

    /// Queues the presses and applies them, one poll each, at `now`.
    async fn press_all(&self, data: &[String], now: i64) {
        // Each update id is above the stored offset, or it is stale.
        let offset: i64 = self
            .conn()
            .query_row("SELECT update_offset FROM news_telegram", [], |r| r.get(0))
            .unwrap();
        {
            let mut stub = self.stub.lock().unwrap();
            for (n, d) in data.iter().enumerate() {
                stub.updates.push_back(press(offset.max(950) + n as i64, d));
            }
        }
        let clock = move || now;
        for _ in data {
            let step = worker::poll_telegram_once(&self.state, &self.deps, 0, &clock)
                .await
                .unwrap();
            assert_eq!(step, PollStep::Polled(1));
        }
    }

    fn edited(&self) -> Vec<Value> {
        self.stub.lock().unwrap().edited.clone()
    }

    /// `(kept, short)` of the selection at `position`.
    fn selection(&self, run: &str, position: i64) -> (bool, bool) {
        self.conn()
            .query_row(
                "SELECT kept, short FROM news_run_selections WHERE run_id = ?1 AND position = ?2",
                rusqlite::params![run, position],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
    }
}

#[tokio::test]
async fn a_press_edits_the_week_message_to_the_current_marks() {
    let desk = Desk::new().await;
    let (run, sent) = desk.sent_week().await;
    let sent_text = sent["text"].as_str().unwrap();
    assert_eq!(marks_of(sent_text, 4), "動画 ✓  ショート –");
    let message_id: i64 = desk
        .conn()
        .query_row(
            "SELECT telegram_message_id FROM news_telegram_messages
             WHERE run_id = ?1 AND kind = 'week'",
            [&run],
            |r| r.get(0),
        )
        .unwrap();

    desk.press_all(&[format!("w:{run}:4:s")], jst(FRI, 22, 0))
        .await;
    let edited = desk.edited();
    assert_eq!(edited.len(), 1, "{edited:?}");
    let edit = &edited[0];
    assert_eq!(edit["chat_id"], OWNER);
    assert_eq!(edit["message_id"], message_id);
    assert_eq!(edit["parse_mode"], "HTML");
    let text = edit["text"].as_str().unwrap();
    assert_eq!(marks_of(text, 4), "動画 ✓  ショート ✓", "{text}");
    for n in [1, 2, 3, 5, 6] {
        assert_eq!(marks_of(text, n), marks_of(sent_text, n), "#{n}: {text}");
    }
    // The same buttons, so the message stays usable.
    assert_eq!(edit["reply_markup"], sent["reply_markup"]);
    assert!(
        desk.stub.lock().unwrap().answered[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("#4をショートにしました。")
    );

    // A later press edits again, from the stored selections.
    desk.press_all(&[format!("w:{run}:5:k")], jst(FRI, 22, 5))
        .await;
    let edited = desk.edited();
    assert_eq!(edited.len(), 2);
    let text = edited[1]["text"].as_str().unwrap();
    assert_eq!(marks_of(text, 4), "動画 ✓  ショート ✓", "{text}");
    assert_eq!(marks_of(text, 5), "動画 –  ショート –", "{text}");
}

/// Two presses in one `getUpdates` batch: one edit, from the final state,
/// so a rate-limited first edit cannot leave stale marks to toggle again.
#[tokio::test]
async fn presses_in_one_batch_make_one_edit_with_the_final_marks() {
    let desk = Desk::new().await;
    let (run, _) = desk.sent_week().await;
    let offset: i64 = desk
        .conn()
        .query_row("SELECT update_offset FROM news_telegram", [], |r| r.get(0))
        .unwrap();
    let first = offset.max(950);
    let mut batch = press(first, &format!("w:{run}:4:s"));
    let second = press(first + 1, &format!("w:{run}:5:k"));
    batch
        .as_array_mut()
        .unwrap()
        .push(second.as_array().unwrap()[0].clone());
    desk.stub.lock().unwrap().updates.push_back(batch);
    let clock = || jst(FRI, 22, 0);
    let step = worker::poll_telegram_once(&desk.state, &desk.deps, 0, &clock)
        .await
        .unwrap();
    assert_eq!(step, PollStep::Polled(2));
    assert_eq!(
        desk.stub.lock().unwrap().answered.len(),
        2,
        "each is answered"
    );
    let edited = desk.edited();
    assert_eq!(edited.len(), 1, "{edited:?}");
    let text = edited[0]["text"].as_str().unwrap();
    assert_eq!(marks_of(text, 4), "動画 ✓  ショート ✓", "{text}");
    assert_eq!(marks_of(text, 5), "動画 –  ショート –", "{text}");
}

/// `/start CODE` from `chat`, as one `getUpdates` batch.
fn start_message(update_id: i64, chat: i64, code: &str) -> Value {
    json!([{"update_id": update_id, "message": {"message_id": 7,
        "chat": {"id": chat, "type": "private"}, "text": format!("/start {code}")}}])
}

impl Desk {
    /// Re-pairs to `chat` at `now` through the bot, then sends what that queued.
    async fn repair(&self, chat: i64, now: i64) {
        let code = telegram::start_pairing(&self.conn(), now).unwrap();
        let offset: i64 = self
            .conn()
            .query_row("SELECT update_offset FROM news_telegram", [], |r| r.get(0))
            .unwrap();
        self.stub
            .lock()
            .unwrap()
            .updates
            .push_back(start_message(offset.max(900), chat, &code));
        let clock = move || now;
        let step = worker::poll_telegram_once(&self.state, &self.deps, 0, &clock)
            .await
            .unwrap();
        assert_eq!(step, PollStep::Polled(1));
        let paired: i64 = self
            .conn()
            .query_row("SELECT chat_id FROM news_telegram", [], |r| r.get(0))
            .unwrap();
        assert_eq!(paired, chat);
        let factory = || Ok(self.conn());
        telegram::send_pending(&self.deps, TOKEN, &factory, &clock)
            .await
            .unwrap();
    }
}

/// Re-pairing mid-week moves the open list to the new chat, with the marks
/// chosen so far, so the creator can keep choosing there.
#[tokio::test]
async fn re_pairing_mid_week_sends_the_open_list_to_the_new_chat() {
    const NEW_CHAT: i64 = 5151;
    let desk = Desk::new().await;
    let (run, _) = desk.sent_week().await;
    desk.press_all(&[format!("w:{run}:4:s")], jst(FRI, 22, 0))
        .await;
    desk.repair(NEW_CHAT, jst(FRI, 23, 0)).await;
    let sent = desk.stub.lock().unwrap().sent.clone();
    let lists: Vec<&Value> = sent
        .iter()
        .filter(|b| b["text"].as_str().unwrap().contains("今週のニュース"))
        .collect();
    assert_eq!(lists.len(), 2, "{sent:?}");
    let moved = lists[1];
    assert_eq!(moved["chat_id"], NEW_CHAT);
    let text = moved["text"].as_str().unwrap();
    assert_eq!(marks_of(text, 4), "動画 ✓  ショート ✓", "{text}");
    assert!(moved["reply_markup"]["inline_keyboard"].is_array());
    // A press from the new chat edits the list there.
    let offset: i64 = desk
        .conn()
        .query_row("SELECT update_offset FROM news_telegram", [], |r| r.get(0))
        .unwrap();
    desk.stub.lock().unwrap().updates.push_back(json!([{
        "update_id": offset, "callback_query": {
        "id": "cb-new", "data": format!("w:{run}:5:k"),
        "message": {"message_id": 1, "chat": {"id": NEW_CHAT, "type": "private"}}}}]));
    let clock = || jst(FRI, 23, 30);
    let step = worker::poll_telegram_once(&desk.state, &desk.deps, 0, &clock)
        .await
        .unwrap();
    assert_eq!(step, PollStep::Polled(1));
    let edited = desk.edited();
    let last = edited.last().unwrap();
    assert_eq!(last["chat_id"], NEW_CHAT);
    assert_eq!(last["message_id"], sent.len());
}

/// Re-pairing the same chat, or after the deadline, sends no list again.
#[tokio::test]
async fn re_pairing_the_same_chat_or_after_the_deadline_sends_nothing() {
    let desk = Desk::new().await;
    desk.sent_week().await;
    let before = desk.stub.lock().unwrap().sent.len();
    desk.repair(OWNER, jst(FRI, 23, 0)).await;
    assert_eq!(desk.stub.lock().unwrap().sent.len(), before);
    desk.repair(6262, jst(SAT, 9, 30)).await;
    let sent = desk.stub.lock().unwrap().sent.clone();
    assert!(
        sent[before..]
            .iter()
            .all(|b| !b["text"].as_str().unwrap().contains("今週のニュース")),
        "{sent:?}"
    );
}

#[tokio::test]
async fn a_refused_press_and_a_press_after_the_deadline_edit_nothing() {
    let desk = Desk::new().await;
    let (run, _) = desk.sent_week().await;
    // #2 is a default short: unmarking it leaves two, under the minimum.
    desk.press_all(&[format!("w:{run}:2:s")], jst(FRI, 22, 0))
        .await;
    let answered = desk.stub.lock().unwrap().answered.clone();
    assert!(
        answered[0]["text"]
            .as_str()
            .unwrap()
            .contains("ショートは3本より少なくできません"),
        "{answered:?}"
    );
    assert_eq!(desk.selection(&run, 2), (true, true), "nothing changed");
    assert!(desk.edited().is_empty(), "{:?}", desk.edited());

    // Sat 09:00 JST closes the week; a press after it edits nothing.
    let sat = desk.tick(jst(SAT, 9, 0)).await;
    assert!(sat.deadline_picks >= 1, "{sat:?}");
    desk.press_all(&[format!("w:{run}:4:s")], jst(SAT, 9, 5))
        .await;
    assert!(desk.edited().is_empty(), "{:?}", desk.edited());
    assert_eq!(desk.selection(&run, 4), (true, false));
}

/// The show is switched off before its deadline and on again later: the
/// week closes silently while it is off, and nothing stale is confirmed.
#[tokio::test]
async fn a_week_whose_deadline_passed_while_off_closes_silently() {
    let desk = Desk::new().await;
    let (run, _) = desk.sent_week().await;
    let jp = [desk.feed("jp-official", "official")];
    // Sat 08:00 JST: the creator switches the show off.
    desk.write_config(true, false, &[], &jp);
    let off = desk.tick(jst(SAT, 10, 0)).await;
    assert!(off.failed_steps.is_empty(), "{off:?}");
    let closed: (String, i64) = desk
        .conn()
        .query_row(
            "SELECT source, closed_at FROM news_run_selection_close WHERE run_id = ?1",
            [&run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(closed, ("deadline".to_string(), jst(SAT, 10, 0)));
    // Back on a week later: no confirm for the old list.
    desk.write_config(true, true, &[], &jp);
    let on = desk.tick(jst(SAT + 7, 10, 0)).await;
    assert!(on.failed_steps.is_empty(), "{on:?}");
    let confirms: i64 = desk
        .conn()
        .query_row(
            "SELECT count(*) FROM news_telegram_messages WHERE kind = 'week-confirm'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(confirms, 0);
    assert!(
        !desk
            .sent_texts()
            .iter()
            .any(|t| t.contains("締め切りになりました")),
        "{:?}",
        desk.sent_texts()
    );
}

#[tokio::test]
async fn a_failed_edit_keeps_the_press() {
    let desk = Desk::new().await;
    let (run, _) = desk.sent_week().await;
    desk.stub.lock().unwrap().edit_fails = true;
    desk.press_all(&[format!("w:{run}:4:s")], jst(FRI, 22, 0))
        .await;
    assert_eq!(desk.edited().len(), 1, "the edit was tried");
    assert_eq!(desk.selection(&run, 4), (true, true), "the press counts");
    let answered = desk.stub.lock().unwrap().answered.clone();
    assert_eq!(answered.len(), 1, "the toast still answers");
    assert!(
        answered[0]["text"]
            .as_str()
            .unwrap()
            .starts_with("#4をショートにしました。")
    );
    // The next press is applied and edits as usual.
    desk.stub.lock().unwrap().edit_fails = false;
    desk.press_all(&[format!("w:{run}:5:s")], jst(FRI, 22, 5))
        .await;
    let edited = desk.edited();
    assert_eq!(edited.len(), 2);
    assert_eq!(
        marks_of(edited[1]["text"].as_str().unwrap(), 5),
        "動画 ✓  ショート ✓"
    );
}

#[tokio::test]
async fn page_watch_change_reaches_the_weekly_list() {
    let desk = Desk::new().await;
    let listing = |links: &[(&str, &str)]| {
        let items: String = links
            .iter()
            .map(|(href, text)| format!(r#"<li><a href="{href}">{text}</a></li>"#))
            .collect();
        format!("<!doctype html><html><body><ul>{items}</ul></body></html>")
    };
    let page_path = "/kankocho/news/";
    let old = ("/kankocho/news/a.html", "観光庁からのお知らせ");
    desk.stub
        .lock()
        .unwrap()
        .pages
        .insert(page_path.into(), listing(&[old]));
    let page = json!({
        "id": "e2e-kankocho", "name": "Watched listing", "kind": "pageWatch",
        "url": desk.url("kankocho/news/"), "linkPrefix": desk.url("kankocho/news/"),
        "role": "official", "language": "ja", "capturePages": false,
        "pollActiveMinutes": 1, "pollIdleMinutes": 1,
    });
    desk.write_config(true, true, &[], &[page]);

    let mon = desk.tick(jst(MON, 10, 0)).await;
    assert_eq!((mon.polled, mon.new_items), (1, 0), "a baseline: {mon:?}");
    desk.stub.lock().unwrap().pages.insert(
        page_path.into(),
        listing(&[("/kankocho/news/tax.html", "免税制度の見直しについて"), old]),
    );
    let wed = desk.tick(jst(WED, 10, 0)).await;
    assert_eq!(wed.new_items, 1, "{wed:?}");
    desk.pair();
    let fri = desk.tick(jst(FRI, 21, 0)).await;
    assert_eq!(fri.cutoffs.get(JPLAUNCH_SHOW).copied(), Some("ranked"));

    let (_, doc) = desk.run(JPLAUNCH_SHOW, "2026-12-11");
    let story = &doc["stories"][0];
    assert_eq!(story["headline"], "免税制度の見直しについて", "{doc}");
    assert_eq!(story["category"], "travel_rules");
    assert_eq!(story["tier"], "B");
    let text = desk.week_message()["text"].as_str().unwrap().to_string();
    assert!(
        text.contains("<b>1.</b> 【ルール】免税制度の見直しについて"),
        "{text}"
    );
    assert!(text.contains("/ 報道 0社 / B"), "{text}");
    assert!(
        !text.contains("観光庁からのお知らせ"),
        "the baseline link is not news"
    );
}

#[tokio::test]
async fn a_relisted_page_is_named_in_the_weekly_list_not_failing() {
    let desk = Desk::new().await;
    let listing = |links: &[(&str, &str)]| {
        let items: String = links
            .iter()
            .map(|(href, text)| format!(r#"<li><a href="{href}">{text}</a></li>"#))
            .collect();
        format!("<!doctype html><html><body><ul>{items}</ul></body></html>")
    };
    let page_path = "/kankocho/news/";
    let set_page = |links: &[(&str, &str)]| {
        desk.stub
            .lock()
            .unwrap()
            .pages
            .insert(page_path.into(), listing(links));
    };
    set_page(&[
        ("/kankocho/news/a.html", "お知らせA"),
        ("/kankocho/news/b.html", "お知らせB"),
    ]);
    let page = json!({
        "id": "e2e-kankocho", "name": "観光庁 新着", "kind": "pageWatch",
        "url": desk.url("kankocho/news/"), "linkPrefix": desk.url("kankocho/news/"),
        "role": "official", "language": "ja", "capturePages": false,
        "pollActiveMinutes": 1, "pollIdleMinutes": 1,
    });
    desk.write_config(true, true, &[], &[page]);
    desk.tick(jst(MON, 10, 0)).await;
    // A redesign: every notice moves to a new address.
    let moved = [
        ("/kankocho/news/2026/a.html", "お知らせA"),
        ("/kankocho/news/2026/b.html", "お知らせB"),
        ("/kankocho/news/2026/c.html", "お知らせC"),
    ];
    set_page(&moved);
    let tue = desk.tick(jst(MON + 1, 10, 0)).await;
    assert_eq!((tue.polled, tue.new_items), (1, 0), "{tue:?}");
    assert_eq!(tue.poll_failures, 0, "a relisting is no failure: {tue:?}");
    let mut next = vec![("/kankocho/news/2026/tax.html", "免税制度の見直しについて")];
    next.extend(moved);
    set_page(&next);
    let wed = desk.tick(jst(WED, 10, 0)).await;
    assert_eq!(wed.new_items, 1, "{wed:?}");
    desk.pair();
    let fri = desk.tick(jst(FRI, 21, 0)).await;
    assert_eq!(fri.cutoffs.get(JPLAUNCH_SHOW).copied(), Some("ranked"));

    let (_, doc) = desk.run(JPLAUNCH_SHOW, "2026-12-11");
    assert_eq!(doc["relisted"][0]["name"], "観光庁 新着", "{doc}");
    assert_eq!(doc["relisted"][0]["at"], jst(MON + 1, 10, 0));
    assert_eq!(doc["problems"], json!([]));
    let text = desk.week_message()["text"].as_str().unwrap().to_string();
    assert!(text.contains("免税制度の見直しについて"), "{text}");
    assert!(text.contains("\n再取得したページ: 観光庁 新着\n"), "{text}");
    assert!(!text.contains("取得できないソース"), "{text}");
    assert!(!text.contains("お知らせC"), "a relisted link is not news");
}

#[tokio::test]
async fn lead_without_backer_is_not_listed() {
    let desk = Desk::new().await;
    let lead_title = "リード専用のユニーク見出しZQX";
    desk.set_feed(
        "jp-official",
        &[(
            "国立公文書館の閲覧時間を変更",
            "https://www.archives.go.jp/e2e/1",
        )],
    );
    desk.set_feed(
        "jp-wire",
        &[(
            lead_title,
            "https://prtimes.jp/main/html/rd/p/e2e-lead.html",
        )],
    );
    let mut wire = desk.feed("jp-wire", "release_wire");
    wire["standalone"] = json!(false);
    desk.write_config(
        true,
        true,
        &[],
        &[desk.feed("jp-official", "official"), wire],
    );
    let (doc, message) = desk.week_after_thursday_poll().await;
    assert_eq!(desk.count("news_items"), 2, "the lead was stored");
    let listed = doc["stories"].to_string() + &doc["watch"].to_string();
    assert!(!listed.contains(lead_title), "{doc}");
    assert_eq!(doc["stories"].as_array().unwrap().len(), 1, "{doc}");
    assert!(!message["text"].as_str().unwrap().contains(lead_title));
}

#[tokio::test]
async fn travel_rules_with_trade_press_only_is_unconfirmed() {
    let desk = Desk::new().await;
    let first = "JESTA導入へ、訪日客に電子渡航認証";
    let second = "JESTA導入へ 訪日客の電子渡航認証を2028年度に";
    desk.set_feed(
        "jp-official",
        &[(
            "国立公文書館の閲覧時間を変更",
            "https://www.archives.go.jp/e2e/1",
        )],
    );
    desk.set_feed(
        "trade-a",
        &[(first, "https://www.traicy.com/posts/e2e-jesta")],
    );
    desk.set_feed(
        "trade-b",
        &[(second, "https://www.travelvoice.jp/e2e-jesta")],
    );
    desk.write_config(
        true,
        true,
        &[],
        &[
            desk.feed("jp-official", "official"),
            desk.feed("trade-a", "trade_press"),
            desk.feed("trade-b", "trade_press"),
        ],
    );
    let (doc, message) = desk.week_after_thursday_poll().await;
    let watch = doc["watch"].as_array().unwrap();
    assert!(!watch.is_empty(), "{doc}");
    for story in watch {
        assert!(
            story["headline"]
                .as_str()
                .unwrap()
                .starts_with("JESTA導入へ"),
            "{story}"
        );
        assert_eq!(story["category"], "travel_rules");
        assert_eq!(story["unconfirmed"], true);
        assert_eq!(story["tier"], Value::Null, "a watch story does not rank");
    }
    let ranked = doc["stories"].to_string();
    assert!(!ranked.contains("JESTA"), "{ranked}");

    let text = message["text"].as_str().unwrap();
    assert!(text.contains("【未確認】JESTA導入へ"), "{text}");
    assert_eq!(story_lines(text).len(), 1, "{text}");
    let rows = keyboard(&message);
    assert_eq!(rows.len(), 1, "one button row: the ranked story");
    assert!(!Value::Array(rows).to_string().contains("JESTA"));
}

#[tokio::test]
async fn category_spread_holds_in_the_message() {
    let desk = Desk::new().await;
    desk.set_feed(
        "jp-official",
        &[
            (
                "上野恩賜公園で桜の開花を確認",
                "https://www.mlit.go.jp/e2e/s1",
            ),
            ("嵐山の紅葉が見頃に", "https://www.mlit.go.jp/e2e/s2"),
            ("隅田川花火大会の日程", "https://www.mlit.go.jp/e2e/s3"),
            (
                "表参道のイルミネーション点灯",
                "https://www.mlit.go.jp/e2e/s4",
            ),
            (
                "弘前城の桜まつりは見頃予想",
                "https://www.mlit.go.jp/e2e/s5",
            ),
            ("劇場版アニメの舞台挨拶", "https://www.mlit.go.jp/e2e/a1"),
            ("北陸新幹線の運賃を改定", "https://www.mlit.go.jp/e2e/t1"),
            (
                "国立公文書館の閲覧時間を変更",
                "https://www.mlit.go.jp/e2e/o1",
            ),
        ],
    );
    // Two publishers back one story only when their titles share three
    // terms (here 姫路城, ライトアップ and 夜間特別公開); two shared words
    // group items but do not count as corroboration.
    desk.set_feed(
        "trade",
        &[(
            "姫路城で冬のライトアップ、夜間特別公開も",
            "https://www.traicy.com/posts/e2e-himeji",
        )],
    );
    desk.set_feed(
        "english",
        &[(
            "姫路城ライトアップと夜間特別公開が始まる",
            "https://www.tokyoweekender.com/e2e-himeji",
        )],
    );
    desk.write_config(
        true,
        true,
        &[],
        &[
            desk.feed("jp-official", "official"),
            desk.feed("trade", "trade_press"),
            desk.feed("english", "english_press"),
        ],
    );
    let (doc, message) = desk.week_after_thursday_poll().await;
    let stories = doc["stories"].as_array().unwrap();
    assert_eq!(stories.len(), 9, "{doc}");
    let sightseeing = stories
        .iter()
        .find(|s| s["category"] == "sightseeing")
        .expect("the sightseeing story ranks");
    assert_eq!(sightseeing["tier"], "C", "{sightseeing}");

    let text = message["text"].as_str().unwrap();
    let lines = story_lines(text);
    assert_eq!(lines.len(), 7, "{text}");
    let seasonal = lines
        .iter()
        .filter(|(_, l)| l.starts_with("【季節】"))
        .count();
    assert_eq!(
        seasonal, 3,
        "at most 3 of one category in the top 7: {text}"
    );
    let at = lines
        .iter()
        .find(|(_, l)| l.starts_with("【観光】"))
        .map(|(n, _)| *n)
        .expect("the sightseeing story is shown");
    assert!(at <= 5, "a sightseeing story in the top 5: {text}");
}

// ---- the API ----

async fn call(app: &Router, uri: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("host", "127.0.0.1:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

fn keys(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

/// PR #163's status keys and the desk-wide `deskEnabled`, sorted.
const STATUS_KEYS: [&str; 12] = [
    "configError",
    "deskEnabled",
    "enabled",
    "itemsToday",
    "lastRun",
    "lastTick",
    "nextCutoff",
    "paired",
    "sourcesFailing",
    "sourcesTotal",
    "telegramFailing",
    "telegramPoll",
];

/// PR #163's `lastTick` keys, sorted.
const TICK_KEYS: [&str; 12] = [
    "at",
    "busy",
    "captured",
    "cutoff",
    "deadlinePicks",
    "enabled",
    "failedSteps",
    "newItems",
    "pollFailures",
    "polled",
    "sent",
    "telegram",
];

#[tokio::test]
async fn status_and_preview_per_show() {
    let desk = Desk::new().await;
    desk.set_feed(
        "jp-official",
        &[
            (
                "国立公文書館の閲覧時間を変更",
                "https://www.archives.go.jp/e2e/1",
            ),
            ("北陸新幹線の運賃を改定", "https://www.mlit.go.jp/e2e/t1"),
        ],
    );
    desk.set_feed(
        "trade",
        &[(
            "JESTA導入へ、訪日客に電子渡航認証",
            "https://www.traicy.com/posts/e2e-jesta",
        )],
    );
    desk.write_config(
        true,
        true,
        &[],
        &[
            desk.feed("jp-official", "official"),
            desk.feed("trade", "trade_press"),
        ],
    );
    let app = build_router(desk.state.clone());
    let loaded = config::load(&desk.config_path()).unwrap();
    let jp_cfg: NewsConfig = loaded.show(JPLAUNCH_SHOW).unwrap().clone();
    let ai_cfg: NewsConfig = loaded.show(AI_SHOW).unwrap().clone();
    // Runs name their show, so the shows are seeded first.
    sources::seed(&mut desk.conn(), &loaded).unwrap();

    // Both shows' current runs are already marked missed (one message each,
    // failed), so this tick, at the real clock, only polls.
    let at = chrono::Utc::now().timestamp() - 1;
    for (cfg, date) in [
        (&ai_cfg, jst_date(at)),
        (&jp_cfg, run_date_for(at, &jp_cfg)),
    ] {
        let run = rank::record_missed(&desk.conn(), cfg, date, at).unwrap();
        telegram::queue_problem(&desk.conn(), &run.0, cfg, "missed").unwrap();
    }
    desk.conn()
        .execute(
            "UPDATE news_telegram_messages SET state = 'failed', attempts = 3,
                last_error_kind = 'network'",
            [],
        )
        .unwrap();
    let report = desk.tick(at).await;
    assert_eq!(report.polled, 2, "{report:?}");
    assert!(report.failed_steps.is_empty(), "{report:?}");

    // The default is the AI show, with #163's keys and nothing of Jplaunch.
    let (status, body) = call(&app, "/api/news/status").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(keys(&body), STATUS_KEYS, "{body}");
    assert_eq!(keys(&body["lastTick"]), TICK_KEYS, "{body}");
    assert_eq!(keys(&body["lastRun"]), ["jstDate", "state"]);
    assert_eq!(keys(&body["nextCutoff"]), ["creatorLocal", "jst"]);
    assert_eq!(body["sourcesTotal"], 0, "the AI show reads no source here");
    assert_eq!(body["itemsToday"], 0);
    assert!(
        body["nextCutoff"]["jst"]
            .as_str()
            .unwrap()
            .ends_with("04:00 JST")
    );
    let ai_failing = body["telegramFailing"].as_array().unwrap();
    assert_eq!(ai_failing.len(), 1, "{body}");
    assert_eq!(
        ai_failing[0]["jstDate"],
        jst_date(at).format("%Y-%m-%d").to_string()
    );
    let (_, explicit) = call(&app, "/api/news/status?show=jp-ai-news").await;
    assert_eq!(keys(&explicit), STATUS_KEYS);

    let (status, jp) = call(&app, "/api/news/status?show=jplaunch-news").await;
    assert_eq!(status, StatusCode::OK, "{jp}");
    assert_eq!(jp["enabled"], true);
    assert_eq!(jp["sourcesTotal"], 2);
    assert_eq!(jp["lastTick"]["polled"], 2);
    let week_date = run_date_for(at, &jp_cfg).format("%Y-%m-%d").to_string();
    assert_eq!(jp["lastRun"]["jstDate"], week_date);
    assert_eq!(
        jp["weekRun"],
        json!({"runDate": week_date, "outcome": "missed"}),
        "{jp}"
    );
    let next = jp["nextCutoff"]["jst"].as_str().unwrap();
    assert!(next.ends_with("21:00 JST"), "{next}");
    let jp_failing = jp["telegramFailing"].as_array().unwrap();
    assert_eq!(jp_failing.len(), 1, "{jp}");
    assert_eq!(jp_failing[0]["jstDate"], week_date);

    for path in ["status", "runs/latest", "preview"] {
        let (status, body) = call(&app, &format!("/api/news/{path}?show=nope")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {body}");
        assert_eq!(body, json!({"error": "unknown-show"}), "{path}");
    }

    let (status, latest) = call(&app, "/api/news/runs/latest?show=jplaunch-news").await;
    assert_eq!(status, StatusCode::OK, "{latest}");
    assert_eq!(latest["jstDate"], week_date);
    assert_eq!(latest["state"], "missed");

    // The weekly preview: built from stored items, with no request and no
    // write.
    let watcher = desk.conn();
    let version = |c: &rusqlite::Connection| -> i64 {
        c.query_row("PRAGMA data_version", [], |r| r.get(0))
            .unwrap()
    };
    let (version_before, requests_before) = (version(&watcher), desk.requests());
    let counts = |desk: &Desk| {
        [
            "news_runs",
            "news_run_stories",
            "news_run_selections",
            "news_telegram_messages",
            "news_items",
        ]
        .map(|t| desk.count(t))
    };
    let counts_before = counts(&desk);
    let (status, preview) = call(&app, "/api/news/preview?show=jplaunch-news").await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["schema"], "news-week/v1");
    assert_eq!(preview["showId"], JPLAUNCH_SHOW);
    let headlines: Vec<&str> = preview["stories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["headline"].as_str().unwrap())
        .collect();
    assert_eq!(headlines.len(), 2, "{preview}");
    assert!(headlines.contains(&"北陸新幹線の運賃を改定"), "{preview}");
    assert_eq!(
        preview["watch"][0]["headline"],
        "JESTA導入へ、訪日客に電子渡航認証"
    );
    assert_eq!(
        version(&watcher),
        version_before,
        "the preview wrote nothing"
    );
    assert_eq!(counts(&desk), counts_before);
    assert_eq!(
        desk.requests(),
        requests_before,
        "the preview made no request"
    );

    let (status, ai_preview) = call(&app, "/api/news/preview").await;
    assert_eq!(status, StatusCode::OK, "{ai_preview}");
    assert_eq!(ai_preview["schema"], "news-top3/v1");
}

#[tokio::test]
async fn the_ai_status_reports_only_its_own_steps() {
    let desk = Desk::new().await;
    desk.set_feed(
        "jp-official",
        &[(
            "国立公文書館の閲覧時間を変更",
            "https://www.archives.go.jp/e2e/1",
        )],
    );
    // The AI show is off; only the weekly show runs.
    desk.write_config(false, true, &[], &[desk.feed("jp-official", "official")]);
    let app = build_router(desk.state.clone());
    desk.tick(jst(THU, 12, 0)).await;
    // The weekly run fails: its selections table is gone.
    desk.conn()
        .execute("DROP TABLE news_run_selections", [])
        .unwrap();
    let fri = desk.tick(jst(FRI, 21, 0)).await;
    assert_eq!(
        fri.failed_steps,
        ["jplaunch-news/cutoff:database"],
        "{fri:?}"
    );

    let (_, ai) = call(&app, "/api/news/status").await;
    assert_eq!(keys(&ai), STATUS_KEYS);
    assert_eq!(ai["enabled"], false);
    // The AI show is off, but the desk is not: Jplaunch still polls.
    assert_eq!(ai["deskEnabled"], true, "{ai}");
    assert_eq!(ai["lastTick"]["enabled"], false, "{ai}");
    assert_eq!(ai["lastTick"]["failedSteps"], json!([]), "{ai}");
    assert_eq!(ai["lastTick"]["cutoff"], Value::Null);

    let (_, jp) = call(&app, "/api/news/status?show=jplaunch-news").await;
    assert_eq!(jp["lastTick"]["enabled"], true, "{jp}");
    assert_eq!(jp["lastTick"]["failedSteps"], json!(["cutoff:database"]));
}
