//! Freezes the AI show's ranked output, Telegram message and preview. The
//! items in `fixtures/news/ai-golden/items.json` run through the real
//! seeding, storing, cutoff and message code; the result is compared with
//! `expected.json`. `NEWS_GOLDEN_WRITE=1` rewrites `expected.json`; only
//! Task 1 of the Jplaunch plan does that. Nothing leaves the machine: Hacker
//! News points at a closed loopback port, which counts as no signal.

use std::path::PathBuf;

use chrono::{NaiveDate, NaiveTime};
use contentgen_server::db;
use contentgen_server::news::config::{DeskConfig, NewsConfig};
use contentgen_server::news::feeds::{self, ParsedEntry};
use contentgen_server::news::rank::{self, RankedDoc, RunId};
use contentgen_server::news::schedule::{cutoff_at, pick_deadline};
use contentgen_server::news::shows::{self, AI_SHOW, JPLAUNCH_SHOW};
use contentgen_server::news::{NewsDeps, NewsError, sources, telegram};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    day: u32,
    minute: i64,
    source_id: String,
    link: String,
    title: String,
    published_hours_before: i64,
    #[serde(default)]
    links: Vec<String>,
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/news/ai-golden")
}

fn jst(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
    cutoff_at(
        NaiveDate::from_ymd_opt(y, m, d).unwrap(),
        NaiveTime::from_hms_opt(h, min, 0).unwrap(),
    )
}

/// Items of day 1, 2 and 3 are first seen from 06:00 JST on 12-09, 12-10 and
/// 12-11, one a minute-offset apart, so every `now` is distinct.
fn day_base(day: u32) -> i64 {
    jst(2026, 12, 8 + day, 6, 0)
}

fn store_day(conn: &mut Connection, items: &[Item], day: u32) {
    let defaults = shows::builtin_show(AI_SHOW).unwrap();
    for item in items.iter().filter(|i| i.day == day) {
        let spec = defaults
            .sources
            .iter()
            .find(|s| s.id == item.source_id)
            .unwrap_or_else(|| panic!("no default source {}", item.source_id));
        let now = day_base(day) + item.minute * 60;
        let entry = ParsedEntry {
            guid: item.link.clone(),
            link: item.link.clone(),
            title: item.title.clone(),
            summary: String::new(),
            published_at: Some(now - item.published_hours_before * 3600),
        };
        let stored = feeds::store_entries(
            conn,
            &item.source_id,
            &spec.language,
            false,
            &[entry],
            &defaults.primary_domains,
            48 * 3600,
            now,
        )
        .unwrap();
        assert_eq!(stored, 1, "{} was stored", item.link);
        let canonical: String = conn
            .query_row(
                "SELECT id FROM news_items WHERE source_id = ?1 AND guid = ?2",
                params![item.source_id, item.link],
                |r| r.get(0),
            )
            .unwrap();
        for link in &item.links {
            conn.execute(
                "INSERT INTO news_item_links(item_id, url) VALUES (?1, ?2)",
                params![canonical, link],
            )
            .unwrap();
        }
    }
}

/// Item ids are random: every object with an `id` and a `url` gets its URL as
/// the id. Run ids are replaced by `RUN-n`, also inside callback data.
fn normalize(value: &mut Value, runs: &[(String, &str)]) {
    match value {
        Value::Object(map) => {
            if let Some(Value::String(url)) = map.get("url").cloned()
                && map.contains_key("id")
            {
                map.insert("id".into(), Value::String(url));
            }
            for v in map.values_mut() {
                normalize(v, runs);
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|v| normalize(v, runs)),
        Value::String(text) => {
            for (id, name) in runs {
                *text = text.replace(id.as_str(), name);
            }
        }
        _ => {}
    }
}

fn stored_doc(conn: &Connection, run: &RunId) -> (RankedDoc, i64) {
    let (json, deadline): (String, i64) = conn
        .query_row(
            "SELECT ranked_json, pick_deadline_at FROM news_runs WHERE id = ?1",
            [&run.0],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    (serde_json::from_str(&json).unwrap(), deadline)
}

fn day_output(conn: &Connection, run: &RunId, cfg: &NewsConfig) -> Value {
    let (doc, deadline) = stored_doc(conn, run);
    let message = telegram::compose_top3(run, &doc, cfg, deadline);
    assert_eq!(
        message.rows.len(),
        1,
        "the AI message has one row of buttons"
    );
    json!({
        "ranked": serde_json::to_value(&doc).unwrap(),
        "message": {
            "text": message.text,
            "buttons": message.rows[0].iter().map(|(label, data)| json!({"label": label, "data": data})).collect::<Vec<_>>(),
        },
    })
}

/// The AI show's output for the fixture items, normalized, with the shows
/// of `desk` seeded.
async fn ai_output(desk: DeskConfig) -> Value {
    let items: Vec<Item> =
        serde_json::from_str(&std::fs::read_to_string(dir().join("items.json")).unwrap()).unwrap();

    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("golden.sqlite3");
    let mut conn = db::open(&path).unwrap();
    db::migrate(&mut conn).unwrap();
    sources::seed(&mut conn, &desk).unwrap();
    let factory = || -> Result<Connection, NewsError> { Ok(db::open(&path).unwrap()) };

    // Hacker News is a closed loopback port: no signal, nothing leaves.
    let dead = Url::parse("http://127.0.0.1:9/").unwrap();
    let deps = NewsDeps::for_testing(dead.clone(), dead).unwrap();
    // Five shown stories, so the message also covers tier C and the leak.
    let cfg = NewsConfig {
        top_n: 5,
        ..NewsConfig::disabled_default()
    };

    let day1 = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    store_day(&mut conn, &items, 1);
    let cutoff1 = cutoff_at(day1, cfg.cutoff_jst);
    let run1 = rank::run_cutoff(&factory, &deps, &cfg, day1, cutoff1, cutoff1)
        .await
        .unwrap();

    let day2 = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
    store_day(&mut conn, &items, 2);
    let cutoff2 = cutoff_at(day2, cfg.cutoff_jst);
    let run2 = rank::run_cutoff(&factory, &deps, &cfg, day2, cutoff2, cutoff2)
        .await
        .unwrap();

    store_day(&mut conn, &items, 3);
    let preview = rank::preview(&conn, &cfg, jst(2026, 12, 11, 12, 0)).unwrap();

    // The deadline in the stored run is what the message shows.
    assert_eq!(
        stored_doc(&conn, &run1).1,
        pick_deadline(cutoff1, &cfg, day1)
    );

    let runs: Vec<(String, &str)> = vec![(run1.0.clone(), "RUN-1"), (run2.0.clone(), "RUN-2")];
    let mut actual = json!({
        "day1": day_output(&conn, &run1, &cfg),
        "day2": day_output(&conn, &run2, &cfg),
        "preview": preview,
    });
    normalize(&mut actual, &runs);
    actual
}

fn expected() -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir().join("expected.json")).unwrap()).unwrap()
}

#[tokio::test]
async fn ai_show_output_is_frozen() {
    let mut desk = DeskConfig::disabled_default();
    desk.shows.retain(|show| show.id == AI_SHOW);
    desk.shows[0].enabled = true;
    let actual = ai_output(desk).await;

    if std::env::var_os("NEWS_GOLDEN_WRITE").is_some_and(|v| v == "1") {
        let mut text = serde_json::to_string_pretty(&actual).unwrap();
        text.push('\n');
        std::fs::write(dir().join("expected.json"), &text).unwrap();
        return;
    }
    assert_eq!(actual, expected(), "AI show output changed");
}

/// Seeding the weekly show beside it, on, changes nothing of the AI show.
#[tokio::test]
async fn ai_show_output_is_the_same_with_jplaunch_on() {
    let mut desk = DeskConfig::disabled_default();
    assert_eq!(desk.shows.len(), 2, "both built-in shows are seeded");
    for show in &mut desk.shows {
        show.enabled = true;
    }
    assert!(desk.shows.iter().any(|show| show.id == JPLAUNCH_SHOW));
    assert_eq!(
        ai_output(desk).await,
        expected(),
        "AI show output changed with Jplaunch on"
    );
}
