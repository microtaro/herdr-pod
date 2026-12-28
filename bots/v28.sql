ALTER TABLE suggestions ADD COLUMN resolved INTEGER;
ALTER TABLE suggestions ADD COLUMN match_key TEXT;
ALTER TABLE suggestions ADD COLUMN title_key TEXT;
ALTER TABLE suggestions ADD COLUMN plan TEXT;
CREATE INDEX suggestion_age ON suggestions(bot,state,kind,created);
CREATE INDEX suggestion_identity ON suggestions(bot,match_key);
CREATE VIEW visible_suggestions AS SELECT * FROM suggestions WHERE state='open'
 AND (kind<>'look' OR created >= CAST((julianday('now')-2440587.5)*86400000 AS INTEGER) - 259200000);
ALTER TABLE chats ADD COLUMN work_since INTEGER NOT NULL DEFAULT 0;
ALTER TABLE look_policy ADD COLUMN seen_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE look_policy ADD COLUMN enabled_at INTEGER NOT NULL DEFAULT 0;
