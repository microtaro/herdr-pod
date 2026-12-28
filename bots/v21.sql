-- Item events keep the structured data consumed by the owner and the bot.
ALTER TABLE events ADD COLUMN detail TEXT NOT NULL DEFAULT '{}';
ALTER TABLE events ADD COLUMN request_key TEXT;
CREATE UNIQUE INDEX item_requests ON events(item,request_key) WHERE request_key IS NOT NULL;
ALTER TABLE questions ADD COLUMN event_id INTEGER;
ALTER TABLE questions ADD COLUMN multi INTEGER NOT NULL DEFAULT 0;
ALTER TABLE questions ADD COLUMN details TEXT NOT NULL DEFAULT '[]';
ALTER TABLE items ADD COLUMN made_by TEXT;
ALTER TABLE items ADD COLUMN question_event INTEGER;
CREATE INDEX item_activity ON items(bot, updated DESC, id DESC);
ALTER TABLE links ADD COLUMN kind TEXT NOT NULL DEFAULT 'file';
UPDATE links SET kind=CASE WHEN state!='' THEN 'pr' ELSE 'url' END WHERE target LIKE 'https://%';
