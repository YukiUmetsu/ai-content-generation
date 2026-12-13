-- Spaced send retries. A failed send waits 1 minute, then 5, before the next
-- attempt. NULL: due now (every row queued before this column).
ALTER TABLE news_telegram_messages ADD COLUMN next_attempt_at INTEGER;
-- The kind of the last failure as fixed text (`network`, `timeout`,
-- `telegram-refused`, ...), shown in the status API. Never Telegram's words.
ALTER TABLE news_telegram_messages ADD COLUMN last_error_kind TEXT;
