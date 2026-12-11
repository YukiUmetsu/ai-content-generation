-- Each ranked run keeps its own pick deadline (epoch seconds). A run made
-- after the configured deadline (a late start) gets the run time + 2 h, so
-- the creator can still pick. NULL: the configured deadline on the run's
-- JST date (every run stored before this column).
ALTER TABLE news_daily_runs ADD COLUMN pick_deadline_at INTEGER;
