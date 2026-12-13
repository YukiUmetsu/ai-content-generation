-- When each stored page link was last listed, so a poll compares the page
-- with its previous listing rather than with every link ever seen. Links
-- stored before this column all count as the previous listing: each takes
-- the newest first_seen_at of its source.
ALTER TABLE news_page_links ADD COLUMN last_listed_at INTEGER NOT NULL DEFAULT 0;

UPDATE news_page_links SET last_listed_at = (
    SELECT max(l.first_seen_at) FROM news_page_links l
    WHERE l.source_id = news_page_links.source_id
);

-- When a watched page last re-baselined (a redesign or a changed prefix).
-- It is not a failure: it stays until the next relisting overwrites it, and
-- the status and the weekly message show it from the cutoff before it.
ALTER TABLE news_sources ADD COLUMN page_relisted_at INTEGER;
