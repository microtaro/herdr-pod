-- A source reservation fences the local create and dismiss paths too.
CREATE TABLE bot_offer_sources (
 source TEXT NOT NULL, offer TEXT NOT NULL, reservation TEXT NOT NULL, result TEXT,
 PRIMARY KEY(source,offer),
 FOREIGN KEY(source,offer) REFERENCES bot_offer_choices(source,offer) ON DELETE CASCADE
);
-- Keep final receipts even after a Bot is deleted. Receipts must never recreate it.
CREATE TABLE bot_offer_receipts (
 attempt TEXT PRIMARY KEY, reservation TEXT NOT NULL,
 status TEXT NOT NULL CHECK(status IN ('pending','created','abandoned')),
 target TEXT, kickoff TEXT
);
-- Keep the authoritative text in revisions, not in a second transcript copy.
CREATE TABLE bot_memory_receipts (
 opener INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 revision INTEGER REFERENCES revisions(id) ON DELETE SET NULL,
 notes TEXT NOT NULL, other_changes INTEGER NOT NULL, UNIQUE(opener,revision)
);
