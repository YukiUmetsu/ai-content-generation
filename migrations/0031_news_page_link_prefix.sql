-- The link prefix each stored page link was taken with. When a watched
-- page's configured prefix differs from it, the next poll records the page
-- as a new baseline instead of reading every listed link as news. Links
-- stored before this column take their source's prefix, or its page address
-- when it has none (the prefix a poll defaults to).
ALTER TABLE news_page_links
    ADD COLUMN link_prefix TEXT CHECK (link_prefix IS NULL OR length(trim(link_prefix)) > 0);

UPDATE news_page_links SET link_prefix = (
    SELECT COALESCE(s.link_prefix, s.url) FROM news_sources s
    WHERE s.id = news_page_links.source_id
);
