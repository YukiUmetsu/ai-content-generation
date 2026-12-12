use contentgen_server::db;

const NEWS_TABLES: [&str; 14] = [
    "news_sources",
    "news_shows",
    "news_show_sources",
    "news_items",
    "news_item_links",
    "news_items_fts",
    "evidence_passages_trigram_fts",
    "news_daily_runs",
    "news_run_stories",
    "news_run_story_items",
    "news_signals",
    "news_run_picks",
    "news_telegram",
    "news_telegram_messages",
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

fn insert_run(conn: &rusqlite::Connection, id: &str, jst_date: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT INTO news_daily_runs(id,jst_date,state,cutoff_at,window_start,ranked_json,created_at)
         VALUES(?1,?2,'ranked',100,50,'[]',100)",
        rusqlite::params![id, jst_date],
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
fn news_run_jst_date_is_unique() {
    let mut conn = db::open_in_memory().unwrap();
    db::migrate(&mut conn).unwrap();
    insert_run(&conn, "run-1", "2026-12-10").unwrap();
    assert!(insert_run(&conn, "run-2", "2026-12-10").is_err());
    insert_run(&conn, "run-3", "2026-12-11").unwrap();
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
    insert_run(&conn, "run-1", "2026-12-10").unwrap();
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
    insert_run(&conn, "run-1", "2026-12-10").unwrap();
    let report = db::migrate(&mut conn).unwrap();
    assert_eq!(report.from_version, 25);
    assert_eq!(report.to_version, db::MIGRATION_VERSION);
    let deadline: Option<i64> = conn
        .query_row(
            "SELECT pick_deadline_at FROM news_daily_runs WHERE id = 'run-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        deadline, None,
        "NULL: the configured deadline on the run's date"
    );
    conn.execute(
        "UPDATE news_daily_runs SET pick_deadline_at = 7200 WHERE id = 'run-1'",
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
