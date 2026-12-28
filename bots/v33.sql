-- Keep a reversible difference per memory change in addition to the private backup.
ALTER TABLE revisions ADD COLUMN author TEXT;
ALTER TABLE revisions ADD COLUMN changes TEXT;
ALTER TABLE revisions ADD COLUMN undoable INTEGER NOT NULL DEFAULT 1;
CREATE INDEX revisions_bot_file ON revisions(bot,file,id);
