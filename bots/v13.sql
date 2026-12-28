-- Clearing a row in Activity hides only the events the owner actually saw.
ALTER TABLE items ADD COLUMN cleared_event INTEGER NOT NULL DEFAULT 0;
CREATE INDEX item_events ON events(item,id);
