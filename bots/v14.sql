ALTER TABLE dispatches ADD COLUMN brief_fetched INTEGER;
CREATE INDEX parent_dispatch ON dispatches(parent,id);
