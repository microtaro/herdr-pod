-- The hc seat outlives the desktop. Identify a second, short-lived writer
-- (the provider process) only while an admitted turn is running.
CREATE TABLE provider_turns(
 message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
 generation TEXT NOT NULL, host TEXT NOT NULL, pid INTEGER NOT NULL,
 started TEXT, session TEXT NOT NULL, guard TEXT NOT NULL,
 settings TEXT NOT NULL, accepted INTEGER, released INTEGER, exited INTEGER
);
CREATE INDEX provider_chat ON provider_turns(chat,accepted);
CREATE TABLE restart_offers(
 chat TEXT PRIMARY KEY REFERENCES chats ON DELETE CASCADE,
 message INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
 marker TEXT NOT NULL UNIQUE, recorded INTEGER NOT NULL,
 uncertain INTEGER NOT NULL, waiting INTEGER NOT NULL, revision INTEGER NOT NULL DEFAULT 1,
 reserved TEXT UNIQUE, taken INTEGER, failed INTEGER, outcome TEXT, reason TEXT,
 transient INTEGER, declined INTEGER
);
-- One fresh continuation per reservation. Never requeue the interrupted prompt.
CREATE TABLE restart_attempts(
 message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
 marker TEXT NOT NULL, reservation TEXT NOT NULL UNIQUE,
 created INTEGER NOT NULL, submitted INTEGER, admitted INTEGER, writer TEXT
);
CREATE INDEX restart_marker ON restart_attempts(marker);
CREATE TABLE restart_automatic(
 marker TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
 acquired INTEGER NOT NULL
);
CREATE INDEX restart_recent ON restart_automatic(chat,acquired);
CREATE TABLE prompt_receipts(
 prompt TEXT PRIMARY KEY REFERENCES approvals ON DELETE CASCADE,
 generation TEXT, request TEXT, result TEXT, unconfirmed INTEGER
);
CREATE TABLE prompt_skips(
 chat TEXT PRIMARY KEY REFERENCES chats ON DELETE CASCADE,
 through INTEGER NOT NULL
);
