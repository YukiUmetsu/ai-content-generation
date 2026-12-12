-- Links a watched news-list page has shown, so a poll can tell which are new.
-- The URL is stored as the page listed it (canonical form); it is untrusted text.
CREATE TABLE news_page_links (
    source_id TEXT NOT NULL REFERENCES news_sources(id) ON DELETE CASCADE,
    url TEXT NOT NULL CHECK (length(trim(url)) > 0),
    first_seen_at INTEGER NOT NULL,
    PRIMARY KEY (source_id, url)
) STRICT;
