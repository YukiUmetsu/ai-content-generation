-- Runs are keyed by (show_id, run_date) instead of the JST date alone, so
-- several shows can each have a run on one day. Every run stored so far
-- belongs to the AI show. The tables are rebuilt: create the new ones, copy,
-- drop the children before their parent (foreign keys are ON), then rename.
CREATE TABLE news_runs (
    id TEXT NOT NULL PRIMARY KEY,
    show_id TEXT NOT NULL REFERENCES news_shows(id) ON DELETE RESTRICT,
    run_date TEXT NOT NULL
        CHECK (run_date GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'),
    state TEXT NOT NULL CHECK (state IN ('ranked', 'missed', 'failed')),
    cutoff_at INTEGER NOT NULL,
    window_start INTEGER NOT NULL,
    ranked_json TEXT NOT NULL CHECK (json_valid(ranked_json)),
    problems_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(problems_json)),
    created_at INTEGER NOT NULL,
    pick_deadline_at INTEGER,
    UNIQUE (show_id, run_date)
) STRICT;

CREATE TABLE news_run_stories_v28 (
    run_id TEXT NOT NULL REFERENCES news_runs(id) ON DELETE CASCADE,
    story_key TEXT NOT NULL CHECK (length(trim(story_key)) > 0),
    position INTEGER NOT NULL CHECK (position >= 1),
    tier TEXT NOT NULL CHECK (tier IN ('A', 'B', 'C')),
    headline TEXT NOT NULL,
    primary_item_id TEXT REFERENCES news_items(id) ON DELETE RESTRICT,
    publishers INTEGER NOT NULL DEFAULT 0 CHECK (publishers >= 0),
    hn_points_per_hour REAL,
    jp_covered INTEGER NOT NULL DEFAULT 0 CHECK (jp_covered IN (0, 1)),
    category TEXT,
    PRIMARY KEY (run_id, story_key),
    UNIQUE (run_id, position)
) STRICT;

CREATE TABLE news_run_story_items_v28 (
    run_id TEXT NOT NULL,
    story_key TEXT NOT NULL,
    item_id TEXT NOT NULL REFERENCES news_items(id) ON DELETE RESTRICT,
    PRIMARY KEY (run_id, story_key, item_id),
    FOREIGN KEY (run_id, story_key) REFERENCES news_run_stories_v28(run_id, story_key)
        ON DELETE CASCADE
) STRICT;

CREATE TABLE news_run_picks_v28 (
    run_id TEXT NOT NULL PRIMARY KEY REFERENCES news_runs(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 5),
    source TEXT NOT NULL CHECK (source IN ('creator', 'deadline')),
    picked_at INTEGER NOT NULL
) STRICT;

CREATE TABLE news_telegram_messages_v28 (
    run_id TEXT NOT NULL REFERENCES news_runs(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('top3', 'pick-confirm', 'problem', 'week', 'week-confirm')),
    body TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'sent', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    telegram_message_id INTEGER,
    last_error TEXT,
    sent_at INTEGER,
    next_attempt_at INTEGER,
    last_error_kind TEXT,
    PRIMARY KEY (run_id, kind)
) STRICT;

INSERT INTO news_runs(id, show_id, run_date, state, cutoff_at, window_start, ranked_json,
                      problems_json, created_at, pick_deadline_at)
    SELECT id, 'jp-ai-news', jst_date, state, cutoff_at, window_start, ranked_json,
           problems_json, created_at, pick_deadline_at
    FROM news_daily_runs;
INSERT INTO news_run_stories_v28(run_id, story_key, position, tier, headline, primary_item_id,
                                 publishers, hn_points_per_hour, jp_covered)
    SELECT run_id, story_key, position, tier, headline, primary_item_id,
           us_publishers, hn_points_per_hour, jp_covered
    FROM news_run_stories;
INSERT INTO news_run_story_items_v28(run_id, story_key, item_id)
    SELECT run_id, story_key, item_id FROM news_run_story_items;
INSERT INTO news_run_picks_v28(run_id, position, source, picked_at)
    SELECT run_id, position, source, picked_at FROM news_run_picks;
INSERT INTO news_telegram_messages_v28(run_id, kind, body, state, attempts, telegram_message_id,
                                       last_error, sent_at, next_attempt_at, last_error_kind)
    SELECT run_id, kind, body, state, attempts, telegram_message_id,
           last_error, sent_at, next_attempt_at, last_error_kind
    FROM news_telegram_messages;

DROP TABLE news_run_story_items;
DROP TABLE news_run_stories;
DROP TABLE news_run_picks;
DROP TABLE news_telegram_messages;
DROP TABLE news_daily_runs;

ALTER TABLE news_run_stories_v28 RENAME TO news_run_stories;
ALTER TABLE news_run_story_items_v28 RENAME TO news_run_story_items;
ALTER TABLE news_run_picks_v28 RENAME TO news_run_picks;
ALTER TABLE news_telegram_messages_v28 RENAME TO news_telegram_messages;
