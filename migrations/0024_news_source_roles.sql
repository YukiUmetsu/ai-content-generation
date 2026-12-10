ALTER TABLE news_sources ADD COLUMN standalone INTEGER NOT NULL DEFAULT 1 CHECK (standalone IN (0, 1));
ALTER TABLE news_sources ADD COLUMN unconfirmed INTEGER NOT NULL DEFAULT 0 CHECK (unconfirmed IN (0, 1));
