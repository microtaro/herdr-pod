-- A deleted Bot can no longer receive a delivery, but its published
-- group turns still belong to the room. Never reassign them to another Bot.
CREATE TABLE chats_v35 (
 id TEXT PRIMARY KEY, bot TEXT REFERENCES bots, title TEXT NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('home','chat','worker','group','auto')),
 parent TEXT REFERENCES chats, room TEXT REFERENCES rooms, item INTEGER REFERENCES items,
 cwd TEXT NOT NULL, address TEXT, token TEXT, session TEXT, agent TEXT NOT NULL, model TEXT NOT NULL,
 created INTEGER NOT NULL, closed INTEGER DEFAULT 0, seen INTEGER DEFAULT 0,
 pid INTEGER, stopped INTEGER NOT NULL DEFAULT 0, launch INTEGER, retry_at INTEGER, retry_message INTEGER,
 seat INTEGER NOT NULL DEFAULT 0, agent_effort TEXT, work_since INTEGER NOT NULL DEFAULT 0,
 former_bot TEXT, former_name TEXT, stopped_through INTEGER,
 CHECK(bot IS NOT NULL OR (kind='group' AND closed=1 AND former_bot IS NOT NULL))
);
INSERT INTO chats_v35 SELECT *,NULL,NULL,NULL FROM chats ORDER BY rowid;
DROP TABLE chats;
ALTER TABLE chats_v35 RENAME TO chats;
CREATE UNIQUE INDEX home_per_bot ON chats(bot) WHERE kind='home';
CREATE UNIQUE INDEX active_group_member ON chats(room,bot) WHERE room IS NOT NULL AND closed=0;
CREATE INDEX chat_group ON chats(room,seat);
CREATE TRIGGER dock_term AFTER UPDATE OF address,closed ON chats WHEN new.kind='worker'
BEGIN UPDATE dock_revision SET value=value+1 WHERE id=1; END;
