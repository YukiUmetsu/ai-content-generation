-- When update_offset last advanced (epoch seconds). After a week with no
-- updates Telegram may restart update ids below the stored offset, so a
-- stale offset is polled without one. NULL: never advanced since this column.
ALTER TABLE news_telegram ADD COLUMN offset_advanced_at INTEGER;
