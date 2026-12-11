-- Daily news desk: sources, items, ranked runs, creator picks, Telegram state.
-- News tables store epoch seconds (UTC); evidence tables keep RFC 3339 TEXT.
-- Retrieved titles and summaries are untrusted data and are stored verbatim.
CREATE TABLE news_sources (
    id TEXT NOT NULL PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    url TEXT NOT NULL CHECK (length(trim(url)) > 0),
    lens TEXT NOT NULL CHECK (lens IN (
        'official', 'us_press', 'us_practitioners', 'critics_regulators',
        'jp_press', 'jp_practitioners', 'jp_context', 'other')),
    language TEXT NOT NULL CHECK (length(trim(language)) > 0),
    capture_pages INTEGER NOT NULL DEFAULT 0 CHECK (capture_pages IN (0, 1)),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    poll_active_minutes INTEGER NOT NULL CHECK (poll_active_minutes > 0),
    poll_idle_minutes INTEGER NOT NULL CHECK (poll_idle_minutes > 0),
    etag TEXT,
    last_modified TEXT,
    next_poll_at INTEGER NOT NULL DEFAULT 0 CHECK (next_poll_at >= 0),
    consecutive_failures INTEGER NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
    last_error_kind TEXT,
    last_ok_at INTEGER,
    last_checked_at INTEGER
) STRICT;

CREATE TABLE news_items (
    id TEXT NOT NULL PRIMARY KEY,
    source_id TEXT NOT NULL REFERENCES news_sources(id) ON DELETE RESTRICT,
    guid TEXT NOT NULL CHECK (length(trim(guid)) > 0),
    canonical_url TEXT NOT NULL CHECK (length(trim(canonical_url)) > 0),
    title TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    published_at INTEGER,
    first_seen_at INTEGER NOT NULL CHECK (first_seen_at >= 0),
    language TEXT NOT NULL CHECK (length(trim(language)) > 0),
    is_primary INTEGER NOT NULL DEFAULT 0 CHECK (is_primary IN (0, 1)),
    capture_state TEXT NOT NULL DEFAULT 'pending'
        CHECK (capture_state IN ('pending', 'captured', 'skipped', 'failed', 'blocked')),
    capture_attempts INTEGER NOT NULL DEFAULT 0 CHECK (capture_attempts >= 0),
    source_version_id TEXT REFERENCES source_versions(id) ON DELETE RESTRICT,
    UNIQUE (source_id, guid)
) STRICT;

CREATE INDEX news_items_canonical_url ON news_items(canonical_url);
CREATE INDEX news_items_first_seen_at ON news_items(first_seen_at);

CREATE TABLE news_item_links (
    item_id TEXT NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
    url TEXT NOT NULL CHECK (length(trim(url)) > 0),
    PRIMARY KEY (item_id, url)
) STRICT;

-- Trigram index so Japanese titles and summaries are searchable.
CREATE VIRTUAL TABLE news_items_fts USING fts5(
    title,
    summary,
    content = 'news_items',
    content_rowid = 'rowid',
    tokenize = 'trigram'
);

CREATE TRIGGER news_items_fts_insert AFTER INSERT ON news_items BEGIN
    INSERT INTO news_items_fts(rowid, title, summary)
    VALUES (new.rowid, new.title, new.summary);
END;

-- The unicode61 evidence index cannot search Japanese; add a trigram index
-- over the same immutable passages and index those written before this.
CREATE VIRTUAL TABLE evidence_passages_trigram_fts USING fts5(
    body,
    content = 'source_passages',
    content_rowid = 'rowid',
    tokenize = 'trigram'
);

INSERT INTO evidence_passages_trigram_fts(evidence_passages_trigram_fts) VALUES ('rebuild');

CREATE TRIGGER source_passages_trigram_fts_insert AFTER INSERT ON source_passages BEGIN
    INSERT INTO evidence_passages_trigram_fts(rowid, body) VALUES (new.rowid, new.body);
END;

CREATE TABLE news_daily_runs (
    id TEXT NOT NULL PRIMARY KEY,
    jst_date TEXT NOT NULL UNIQUE
        CHECK (jst_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    state TEXT NOT NULL CHECK (state IN ('ranked', 'missed', 'failed')),
    cutoff_at INTEGER NOT NULL,
    window_start INTEGER NOT NULL,
    ranked_json TEXT NOT NULL CHECK (json_valid(ranked_json)),
    problems_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(problems_json)),
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE news_run_stories (
    run_id TEXT NOT NULL REFERENCES news_daily_runs(id) ON DELETE CASCADE,
    story_key TEXT NOT NULL CHECK (length(trim(story_key)) > 0),
    position INTEGER NOT NULL CHECK (position >= 1),
    tier TEXT NOT NULL CHECK (tier IN ('A', 'B', 'C')),
    headline TEXT NOT NULL,
    primary_item_id TEXT REFERENCES news_items(id) ON DELETE RESTRICT,
    us_publishers INTEGER NOT NULL DEFAULT 0 CHECK (us_publishers >= 0),
    hn_points_per_hour REAL,
    jp_covered INTEGER NOT NULL DEFAULT 0 CHECK (jp_covered IN (0, 1)),
    PRIMARY KEY (run_id, story_key),
    UNIQUE (run_id, position)
) STRICT;

CREATE TABLE news_run_story_items (
    run_id TEXT NOT NULL,
    story_key TEXT NOT NULL,
    item_id TEXT NOT NULL REFERENCES news_items(id) ON DELETE RESTRICT,
    PRIMARY KEY (run_id, story_key, item_id),
    FOREIGN KEY (run_id, story_key) REFERENCES news_run_stories(run_id, story_key)
        ON DELETE CASCADE
) STRICT;

CREATE TABLE news_signals (
    item_id TEXT NOT NULL REFERENCES news_items(id) ON DELETE CASCADE,
    provider TEXT NOT NULL CHECK (provider IN ('hn')),
    observed_at INTEGER NOT NULL,
    points INTEGER NOT NULL CHECK (points >= 0),
    comments INTEGER NOT NULL CHECK (comments >= 0),
    external_id TEXT NOT NULL CHECK (length(trim(external_id)) > 0),
    external_created_at INTEGER NOT NULL,
    PRIMARY KEY (item_id, provider, observed_at)
) STRICT;

CREATE TABLE news_run_picks (
    run_id TEXT NOT NULL PRIMARY KEY REFERENCES news_daily_runs(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 5),
    source TEXT NOT NULL CHECK (source IN ('creator', 'deadline')),
    picked_at INTEGER NOT NULL
) STRICT;

CREATE TABLE news_telegram (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    chat_id INTEGER,
    pairing_code_sha256 TEXT,
    pairing_expires_at INTEGER,
    update_offset INTEGER NOT NULL DEFAULT 0,
    paired_at INTEGER
) STRICT;

INSERT INTO news_telegram(id) VALUES (1);

CREATE TABLE news_telegram_messages (
    run_id TEXT NOT NULL REFERENCES news_daily_runs(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('top3', 'pick-confirm', 'problem')),
    body TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'sent', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    telegram_message_id INTEGER,
    last_error TEXT,
    sent_at INTEGER,
    PRIMARY KEY (run_id, kind)
) STRICT;
