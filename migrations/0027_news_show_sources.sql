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
