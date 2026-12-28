ALTER TABLE runs ADD COLUMN concurrency INTEGER NOT NULL DEFAULT 4 CHECK(concurrency BETWEEN 1 AND 64);
CREATE INDEX pending_run_items ON items(run,personal,state);
CREATE INDEX inbox_chat ON messages(chat,consumed,id);
