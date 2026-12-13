-- The weekly show's choices: which ranked stories the long video keeps and
-- which become shorts, first the show's defaults and then the creator's
-- presses, and when the choosing closed.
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
