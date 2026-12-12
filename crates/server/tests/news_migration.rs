use contentgen_server::db;

const NEWS_TABLES: [&str; 17] = [
    "news_sources",
    "news_shows",
    "news_show_sources",
    "news_items",
    "news_item_links",
    "news_items_fts",
    "evidence_passages_trigram_fts",
    "news_runs",
    "news_run_stories",
    "news_run_story_items",
    "news_signals",
    "news_run_picks",
    "news_telegram",
    "news_telegram_messages",
    "news_run_selections",
    "news_run_selection_close",
    "news_page_links",
];

fn table_exists(conn: &rusqlite::Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [name],
        |row| row.get::<_, i64>(0),
    )
    .unwrap()
        == 1
}

/// A run as schema 22..=27 stored it, keyed by its JST date alone.
fn insert_old_run(
    conn: &rusqlite::Connection,
    id: &str,
    jst_date: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO news_daily_runs(id,jst_date,state,cutoff_at,window_start,ranked_json,created_at)
         VALUES(?1,?2,'ranked',100,50,'[]',100)",
        rusqlite::params![id, jst_date],
    )
}

/// A run of `show` on `run_date` in the current schema.
fn insert_run(
    conn: &rusqlite::Connection,
    id: &str,
    show: &str,
    run_date: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO news_runs(id,show_id,run_date,state,cutoff_at,window_start,ranked_json,created_at)
         VALUES(?1,?2,?3,'ranked',100,50,'[]',100)",
        rusqlite::params![id, show, run_date],
    )
}

#[test]
fn fresh_database_has_news_tables() {
    let mut conn = db::open_in_memory().unwrap();
    db::migrate(&mut conn).unwrap();
    for table in NEWS_TABLES {
        assert!(table_exists(&conn, table), "missing table {table}");
    }
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM news_telegram", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
    let id: i64 = conn
        .query_row("SELECT id FROM news_telegram", [], |row| row.get(0))
        .unwrap();
    assert_eq!(id, 1);
}

/// A database left at schema `version`, as an older build would leave it.
fn database_at(version: usize) -> rusqlite::Connection {
    let conn = db::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (
        version INTEGER NOT NULL PRIMARY KEY,name TEXT NOT NULL UNIQUE,
        checksum TEXT NOT NULL,applied_at TEXT NOT NULL) STRICT;",
    )
    .unwrap();
    for migration in db::MIGRATIONS.iter().take(version) {
        conn.execute_batch(migration.sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations(version,name,checksum,applied_at) VALUES(?1,?2,?3,'2026-12-10')",
            rusqlite::params![migration.version, migration.name, migration.checksum()],
        )
        .unwrap();
        conn.pragma_update(None, "user_version", migration.version)
            .unwrap();
    }
    conn
}

#[test]
fn upgrade_from_21_keeps_existing_evidence_searchable() {
    let mut conn = database_at(21);
    let sha = "a".repeat(64);
    conn.execute(
        "INSERT INTO source_records(id,schema_version,source_kind,canonical_uri,title,rights_status,created_at)
         VALUES('rec-1',1,'web','https://example.org/jp','JP page','unknown','2026-12-10T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO source_versions(id,schema_version,source_id,content_sha256,retrieved_at,media_type,byte_size,parser_version,created_at)
         VALUES('ver-1',1,'rec-1',?1,'2026-12-10T00:00:00Z','text/html',10,'p1','2026-12-10T00:00:00Z')",
        [&sha],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO source_passages(id,schema_version,source_version_id,passage_order,locator_kind,locator_json,language,body,body_sha256,created_at)
         VALUES('pas-1',1,'ver-1',0,'line','{}','ja','日本語の検索テスト',?1,'2026-12-10T00:00:00Z')",
        [&sha],
    )
    .unwrap();

    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 21);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);

    let hits: i64 = conn
        .query_row(
            "SELECT count(*) FROM evidence_passages_trigram_fts
             WHERE evidence_passages_trigram_fts MATCH '検索テ'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hits, 1);
}

#[test]
fn news_run_date_is_unique_per_show() {
    let mut conn = db::open_in_memory().unwrap();
    db::migrate(&mut conn).unwrap();
    insert_run(&conn, "run-1", "jp-ai-news", "2026-12-10").unwrap();
    assert!(insert_run(&conn, "run-2", "jp-ai-news", "2026-12-10").is_err());
    insert_run(&conn, "run-3", "jp-ai-news", "2026-12-11").unwrap();
    assert!(
        insert_run(&conn, "run-4", "jplaunch-news", "2026-12-11").is_err(),
        "a run needs its show to exist"
    );
    conn.execute(
        "INSERT INTO news_shows(id, name, cadence) VALUES ('jplaunch-news', 'Jplaunch News', 'weekly')",
        [],
    )
    .unwrap();
    insert_run(&conn, "run-4", "jplaunch-news", "2026-12-11").unwrap();
}

#[test]
fn upgrade_from_22_keeps_telegram_row() {
    let mut conn = database_at(22);
    conn.execute(
        "UPDATE news_telegram SET update_offset = 5, chat_id = 4242 WHERE id = 1",
        [],
    )
    .unwrap();
    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 22);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let row: (i64, Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT update_offset, offset_advanced_at, chat_id FROM news_telegram WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(row, (5, None, Some(4242)));
}

#[test]
fn upgrade_from_23_defaults_source_roles() {
    let mut conn = database_at(23);
    conn.execute(
        "INSERT INTO news_sources(id,name,url,lens,language,capture_pages,enabled,poll_active_minutes,poll_idle_minutes)
         VALUES('old','Old','https://old.example/feed','official','en',1,1,10,60)",
        [],
    )
    .unwrap();
    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 23);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let roles: (i64, i64) = conn
        .query_row(
            "SELECT standalone, unconfirmed FROM news_show_sources WHERE source_id = 'old'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(roles, (1, 0));
}

#[test]
fn upgrade_from_24_keeps_queued_messages_due_now() {
    let mut conn = database_at(24);
    insert_old_run(&conn, "run-1", "2026-12-10").unwrap();
    conn.execute(
        "INSERT INTO news_telegram_messages(run_id, kind, body, attempts, last_error)
         VALUES ('run-1', 'top3', '{}', 1, 'network')",
        [],
    )
    .unwrap();
    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 24);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let row: (String, i64, Option<i64>, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT state, attempts, next_attempt_at, last_error_kind, last_error
             FROM news_telegram_messages WHERE run_id = 'run-1'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        row,
        ("pending".into(), 1, None, None, Some("network".into())),
        "a queued message stays due at once"
    );
}

#[test]
fn upgrade_from_25_reads_old_runs_with_the_configured_deadline() {
    let mut conn = database_at(25);
    insert_old_run(&conn, "run-1", "2026-12-10").unwrap();
    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 25);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let deadline: Option<i64> = conn
        .query_row(
            "SELECT pick_deadline_at FROM news_runs WHERE id = 'run-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        deadline, None,
        "NULL: the configured deadline on the run's date"
    );
    conn.execute(
        "UPDATE news_runs SET pick_deadline_at = 7200 WHERE id = 'run-1'",
        [],
    )
    .unwrap();
}

#[test]
fn upgrade_from_26_moves_source_roles_to_the_ai_show() {
    let mut conn = database_at(26);
    conn.execute(
        "INSERT INTO news_sources(id,name,url,lens,language,capture_pages,enabled,poll_active_minutes,poll_idle_minutes,standalone,unconfirmed)
         VALUES('old','Old','https://old.example/feed','jp_press','en',1,1,10,60,0,1)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language,capture_state)
         VALUES('ni_1','old','g','https://old.example/a','T',1,'en','skipped')",
        [],
    )
    .unwrap();
    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 26);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let join: (String, String, String, i64, i64, i64) = conn
        .query_row(
            "SELECT show_id, source_id, role, standalone, unconfirmed, enabled FROM news_show_sources",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .unwrap();
    assert_eq!(
        join,
        (
            "jp-ai-news".into(),
            "old".into(),
            "jp_press".into(),
            0,
            1,
            1
        )
    );
    let show: (String, String) = conn
        .query_row(
            "SELECT name, cadence FROM news_shows WHERE id = 'jp-ai-news'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(show, ("AI news".into(), "daily".into()));
    let kind: String = conn
        .query_row("SELECT kind FROM news_sources WHERE id = 'old'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(kind, "feed");
    let columns: Vec<String> = conn
        .prepare("PRAGMA table_info(news_sources)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for gone in ["lens", "standalone", "unconfirmed"] {
        assert!(!columns.contains(&gone.to_string()), "{gone} is dropped");
    }
    assert!(columns.contains(&"link_prefix".to_string()));
    let source: String = conn
        .query_row(
            "SELECT source_id FROM news_items WHERE id = 'ni_1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(source, "old", "the item still references its source");
}

#[test]
fn upgrade_from_27_moves_runs_to_the_ai_show() {
    let mut conn = database_at(27);
    conn.execute(
        "INSERT INTO news_sources(id,name,url,language,capture_pages,enabled,poll_active_minutes,poll_idle_minutes)
         VALUES('src','Src','https://src.example/feed','en',1,1,10,60)",
        [],
    )
    .unwrap();
    for n in 1..=2 {
        conn.execute(
            "INSERT INTO news_items(id,source_id,guid,canonical_url,title,first_seen_at,language,capture_state)
             VALUES(?1,'src',?1,?2,'T',1,'en','skipped')",
            rusqlite::params![format!("ni_{n}"), format!("https://src.example/{n}")],
        )
        .unwrap();
    }
    let run = "nr_0123456789abcdef01234567";
    insert_old_run(&conn, run, "2026-12-10").unwrap();
    conn.execute(
        "UPDATE news_daily_runs SET pick_deadline_at = 9000, problems_json = '[1]' WHERE id = ?1",
        [run],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO news_run_stories(run_id,story_key,position,tier,headline,primary_item_id,us_publishers,hn_points_per_hour,jp_covered)
         VALUES(?1,'k',1,'A','Headline','ni_1',2,3.5,1)",
        [run],
    )
    .unwrap();
    for n in 1..=2 {
        conn.execute(
            "INSERT INTO news_run_story_items(run_id,story_key,item_id) VALUES(?1,'k',?2)",
            rusqlite::params![run, format!("ni_{n}")],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO news_run_picks(run_id,position,source,picked_at) VALUES(?1,2,'creator',500)",
        [run],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO news_telegram_messages(run_id,kind,body,state,attempts,telegram_message_id,sent_at,next_attempt_at,last_error_kind)
         VALUES(?1,'top3','{}','sent',1,77,600,700,'network')",
        [run],
    )
    .unwrap();

    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 27);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);

    let r: (String, String, String, i64, Option<i64>, String) = conn
        .query_row(
            "SELECT show_id, run_date, state, cutoff_at, pick_deadline_at, problems_json
             FROM news_runs WHERE id = ?1",
            [run],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        r,
        (
            "jp-ai-news".into(),
            "2026-12-10".into(),
            "ranked".into(),
            100,
            Some(9000),
            "[1]".into()
        )
    );
    let s: (i64, Option<String>, String, f64, i64) = conn
        .query_row(
            "SELECT publishers, category, headline, hn_points_per_hour, jp_covered
             FROM news_run_stories WHERE run_id = ?1 AND story_key = 'k'",
            [run],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(s, (2, None, "Headline".into(), 3.5, 1));
    let items: i64 = conn
        .query_row(
            "SELECT count(*) FROM news_run_story_items WHERE run_id = ?1 AND story_key = 'k'",
            [run],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(items, 2);
    let pick: (i64, String) = conn
        .query_row(
            "SELECT position, source FROM news_run_picks WHERE run_id = ?1",
            [run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(pick, (2, "creator".into()));
    let m: (i64, String, i64, i64, String) = conn
        .query_row(
            "SELECT telegram_message_id, state, sent_at, next_attempt_at, last_error_kind
             FROM news_telegram_messages WHERE run_id = ?1 AND kind = 'top3'",
            [run],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(m, (77, "sent".into(), 600, 700, "network".into()));
    assert!(!table_exists(&conn, "news_daily_runs"));
    for gone in [
        "news_run_stories_v28",
        "news_run_story_items_v28",
        "news_run_picks_v28",
        "news_telegram_messages_v28",
    ] {
        assert!(!table_exists(&conn, gone), "{gone} was renamed");
    }
    // The renames rewrote the foreign keys to the final names.
    for (table, parent) in [
        ("news_run_stories", "news_runs"),
        ("news_run_story_items", "news_run_stories"),
        ("news_run_picks", "news_runs"),
        ("news_telegram_messages", "news_runs"),
    ] {
        let parents: Vec<String> = conn
            .prepare(&format!("PRAGMA foreign_key_list({table})"))
            .unwrap()
            .query_map([], |r| r.get::<_, String>(2))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            parents.contains(&parent.to_string()),
            "{table}: {parents:?}"
        );
    }
    // A new weekly message kind is accepted.
    conn.execute(
        "INSERT INTO news_telegram_messages(run_id,kind,body) VALUES(?1,'week','{}')",
        [run],
    )
    .unwrap();
}

#[test]
fn upgrade_from_28_adds_selections() {
    let mut conn = database_at(28);
    let run = "nr_0123456789abcdef01234567";
    insert_run(&conn, run, "jp-ai-news", "2026-12-10").unwrap();
    conn.execute(
        "INSERT INTO news_run_stories(run_id,story_key,position,tier,headline) VALUES(?1,'k',1,'B','H')",
        [run],
    )
    .unwrap();
    assert!(!table_exists(&conn, "news_run_selections"));

    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 28);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    assert!(table_exists(&conn, "news_run_selections"));
    assert!(table_exists(&conn, "news_run_selection_close"));

    let select = |position: i64, kept: i64, short: i64, by: &str| {
        conn.execute(
            "INSERT OR REPLACE INTO news_run_selections(run_id,position,kept,short,changed_by,updated_at)
             VALUES(?1,?2,?3,?4,?5,10)",
            rusqlite::params![run, position, kept, short, by],
        )
    };
    select(1, 1, 1, "default").unwrap();
    select(1, 1, 0, "creator").unwrap();
    select(1, 0, 0, "creator").unwrap();
    // A short story is always kept.
    assert!(select(1, 0, 1, "creator").is_err());
    assert!(select(1, 1, 1, "someone").is_err());
    assert!(select(1, 2, 0, "default").is_err());
    // A selection names a stored story.
    assert!(select(2, 1, 0, "default").is_err());
    assert!(select(16, 1, 0, "default").is_err());

    conn.execute(
        "INSERT INTO news_run_selection_close(run_id,source,closed_at) VALUES(?1,'deadline',20)",
        [run],
    )
    .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO news_run_selection_close(run_id,source,closed_at) VALUES(?1,'creator',30)",
            [run],
        )
        .is_err(),
        "one close per run"
    );
    assert!(
        conn.execute(
            "INSERT INTO news_run_selection_close(run_id,source,closed_at) VALUES('nr_ghost','deadline',20)",
            [],
        )
        .is_err()
    );

    // Deleting the run removes its selections and its close.
    conn.execute("DELETE FROM news_runs WHERE id = ?1", [run])
        .unwrap();
    let left: i64 = conn
        .query_row(
            "SELECT (SELECT count(*) FROM news_run_selections) + (SELECT count(*) FROM news_run_selection_close)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn upgrade_from_29_adds_page_links() {
    let mut conn = database_at(29);
    conn.execute(
        "INSERT INTO news_sources(id,name,url,language,poll_active_minutes,poll_idle_minutes)
         VALUES('s','Page','https://example.go.jp/news/','ja',360,360)",
        [],
    )
    .unwrap();
    assert!(!table_exists(&conn, "news_page_links"));

    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 29);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    assert!(table_exists(&conn, "news_page_links"));

    let link = |source: &str, url: &str| {
        conn.execute(
            "INSERT INTO news_page_links(source_id,url,first_seen_at) VALUES(?1,?2,10)",
            rusqlite::params![source, url],
        )
    };
    link("s", "https://example.go.jp/news/a").unwrap();
    assert!(
        link("s", "https://example.go.jp/news/a").is_err(),
        "one row per link"
    );
    assert!(link("s", "  ").is_err());
    assert!(link("ghost", "https://example.go.jp/news/b").is_err());

    // Deleting the source removes what it had seen.
    conn.execute("DELETE FROM news_sources WHERE id = 's'", [])
        .unwrap();
    let left: i64 = conn
        .query_row("SELECT count(*) FROM news_page_links", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

/// A daily run #163 stored (schema 27) takes its old `p:` buttons after the
/// upgrade as before: a pick before the deadline, refused after it, and a
/// weekly press on it is not found.
#[test]
fn old_pick_button_on_a_run_from_27_works_as_before() {
    use contentgen_server::news::config::DeskConfig;
    use contentgen_server::news::telegram::{Update, UpdateEffect, apply_update};
    use serde_json::json;

    let mut conn = database_at(27);
    let run = "nr_0123456789abcdef01234567";
    // 2026-12-10 04:00 JST and its 06:00 JST deadline.
    let (cutoff, deadline) = (1_796_842_800_i64, 1_796_850_000_i64);
    let story = |n: u8| {
        json!({
            "key": format!("k{n}"), "position": n, "tier": "A",
            "headline": format!("Story {n}"),
            "primary": {"id": format!("i{n}"), "title": format!("Title {n}"),
                        "url": format!("https://lab.example/{n}"), "publisher": "lab.example"},
            "usPublishers": 2, "hnPointsPerHour": null, "jpCoverage": [],
            "items": [{"id": format!("i{n}"), "title": format!("Title {n}"),
                       "url": format!("https://lab.example/{n}"), "publisher": "lab.example"}],
        })
    };
    // #163's document: no `unconfirmed` on its stories.
    let doc = json!({
        "schema": "news-top3/v1", "jstDate": "2026-12-10", "cutoffAt": cutoff, "topN": 3,
        "stories": [story(1), story(2), story(3)], "jpCoverageGap": null, "problems": [],
    });
    conn.execute(
        "INSERT INTO news_daily_runs(id,jst_date,state,cutoff_at,window_start,ranked_json,created_at,pick_deadline_at)
         VALUES(?1,'2026-12-10','ranked',?2,?3,?4,?2,?5)",
        rusqlite::params![run, cutoff, cutoff - 86_400, doc.to_string(), deadline],
    )
    .unwrap();
    db::migrate(&mut conn).unwrap();
    conn.execute("UPDATE news_telegram SET chat_id = 4242 WHERE id = 1", [])
        .unwrap();

    let desk = DeskConfig::disabled_default();
    let mut next_id = 1;
    let mut press = |conn: &mut rusqlite::Connection, data: String, now: i64| {
        let update: Update = serde_json::from_value(json!({
            "update_id": next_id, "callback_query": {"id": format!("cb-{next_id}"), "data": data,
            "message": {"message_id": 1, "chat": {"id": 4242, "type": "private"}}}}))
        .unwrap();
        next_id += 1;
        apply_update(conn, &desk, &update, now).unwrap()
    };
    let answer = |effect: &UpdateEffect| effect.answer().unwrap().text.clone();

    let picked = press(&mut conn, format!("p:{run}:2"), deadline - 60);
    assert!(
        matches!(
            picked,
            UpdateEffect::Picked {
                position: 2,
                changed: true,
                ..
            }
        ),
        "{picked:?}"
    );
    assert_eq!(answer(&picked), "#2を深掘りします。");
    let pick: (i64, String) = conn
        .query_row(
            "SELECT position, source FROM news_run_picks WHERE run_id = ?1",
            [run],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(pick, (2, "creator".into()));
    let confirm: String = conn
        .query_row(
            "SELECT body FROM news_telegram_messages WHERE run_id = ?1 AND kind = 'pick-confirm'",
            [run],
            |r| r.get(0),
        )
        .unwrap();
    assert!(confirm.contains("#2を深掘りします。"), "{confirm}");

    let late = press(&mut conn, format!("p:{run}:3"), deadline);
    assert!(matches!(late, UpdateEffect::Refused { .. }), "{late:?}");
    assert_eq!(answer(&late), "締め切り後です。#2で進めています。");
    let weekly = press(&mut conn, format!("w:{run}:1:k"), deadline - 30);
    assert!(matches!(weekly, UpdateEffect::Refused { .. }), "{weekly:?}");
    assert_eq!(answer(&weekly), "この候補は見つかりません。");
}

#[test]
fn upgrade_from_30_stores_the_prefix_beside_page_links() {
    let mut conn = database_at(30);
    conn.execute_batch(
        "INSERT INTO news_sources(id,name,url,kind,link_prefix,language,poll_active_minutes,poll_idle_minutes)
            VALUES('p','Page','https://example.go.jp/list/','page_watch','https://example.go.jp/news/','ja',360,360);
         INSERT INTO news_sources(id,name,url,kind,language,poll_active_minutes,poll_idle_minutes)
            VALUES('own','Own','https://example.go.jp/own/','page_watch','ja',360,360);
         INSERT INTO news_page_links(source_id,url,first_seen_at) VALUES('p','https://example.go.jp/news/a',10);
         INSERT INTO news_page_links(source_id,url,first_seen_at) VALUES('own','https://example.go.jp/own/b',10);",
    )
    .unwrap();

    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 30);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let rows: Vec<(String, String, Option<String>, i64)> = conn
        .prepare("SELECT source_id, url, link_prefix, first_seen_at FROM news_page_links ORDER BY source_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            (
                "own".into(),
                "https://example.go.jp/own/b".into(),
                Some("https://example.go.jp/own/".into()),
                10
            ),
            (
                "p".into(),
                "https://example.go.jp/news/a".into(),
                Some("https://example.go.jp/news/".into()),
                10
            ),
        ],
        "the links keep the prefix they were taken with: the source's, else its page"
    );
    conn.execute(
        "INSERT INTO news_page_links(source_id,url,first_seen_at,link_prefix)
         VALUES('p','https://example.go.jp/news/c',20,'https://example.go.jp/news/')",
        [],
    )
    .unwrap();
    assert!(
        conn.execute(
            "INSERT INTO news_page_links(source_id,url,first_seen_at,link_prefix)
             VALUES('p','https://example.go.jp/news/d',20,'  ')",
            [],
        )
        .is_err(),
        "a stored prefix is never blank"
    );
}

#[test]
fn upgrade_from_31_marks_the_stored_links_as_the_last_listing() {
    let mut conn = database_at(31);
    conn.execute_batch(
        "INSERT INTO news_sources(id,name,url,kind,language,poll_active_minutes,poll_idle_minutes,
                                  consecutive_failures,last_error_kind)
            VALUES('p','Page','https://example.go.jp/news/','page_watch','ja',360,360,1,'relisted');
         INSERT INTO news_sources(id,name,url,kind,language,poll_active_minutes,poll_idle_minutes)
            VALUES('q','Quiet','https://example.go.jp/q/','page_watch','ja',360,360);
         INSERT INTO news_page_links(source_id,url,first_seen_at,link_prefix)
            VALUES('p','https://example.go.jp/news/a',10,'https://example.go.jp/news/'),
                  ('p','https://example.go.jp/news/b',30,'https://example.go.jp/news/'),
                  ('q','https://example.go.jp/q/c',20,'https://example.go.jp/q/');",
    )
    .unwrap();

    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 31);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let rows: Vec<(String, String, i64, i64)> = conn
        .prepare(
            "SELECT source_id, url, first_seen_at, last_listed_at FROM news_page_links
             ORDER BY source_id, url",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            ("p".into(), "https://example.go.jp/news/a".into(), 10, 30),
            ("p".into(), "https://example.go.jp/news/b".into(), 30, 30),
            ("q".into(), "https://example.go.jp/q/c".into(), 20, 20),
        ],
        "every stored link of a source counts as its last listing"
    );
    let sources: Vec<(String, Option<i64>, i64, Option<String>)> = conn
        .prepare(
            "SELECT id, page_relisted_at, consecutive_failures, last_error_kind
             FROM news_sources ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        sources,
        [
            ("p".into(), None, 1, Some("relisted".into())),
            ("q".into(), None, 0, None),
        ],
        "no relisting time is invented; the old kind clears on the next poll"
    );
    let never: i64 = conn
        .query_row(
            "INSERT INTO news_page_links(source_id,url,first_seen_at,link_prefix)
             VALUES('q','https://example.go.jp/q/d',40,'https://example.go.jp/q/')
             RETURNING last_listed_at",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(never, 0, "a row that says nothing was never listed");
}
