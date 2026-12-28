-- Keep a retired member's session frozen when the same bot rejoins.
CREATE TABLE rooms_v22 (
 id TEXT PRIMARY KEY,name TEXT NOT NULL,created INTEGER NOT NULL,
 folder TEXT NOT NULL DEFAULT '', mode TEXT NOT NULL DEFAULT 'mention',
 main TEXT REFERENCES rooms, archived INTEGER DEFAULT 0, position INTEGER NOT NULL DEFAULT 0,
 stopped INTEGER NOT NULL DEFAULT 0, muted INTEGER NOT NULL DEFAULT 0, revision INTEGER NOT NULL DEFAULT 1,
 untitled INTEGER NOT NULL DEFAULT 0
);
INSERT INTO rooms_v22 SELECT *,0 FROM rooms;
DROP TABLE rooms;
ALTER TABLE rooms_v22 RENAME TO rooms;
UPDATE rooms SET revision=(SELECT revision FROM rooms r WHERE r.id=rooms.main) WHERE main IS NOT NULL;
CREATE INDEX group_threads ON rooms(main,created);
CREATE TABLE chats_v22 (
 id TEXT PRIMARY KEY, bot TEXT NOT NULL REFERENCES bots, title TEXT NOT NULL,
 kind TEXT NOT NULL CHECK(kind IN ('home','chat','worker','group','auto')),
 parent TEXT REFERENCES chats, room TEXT REFERENCES rooms, item INTEGER REFERENCES items,
 cwd TEXT NOT NULL, address TEXT, token TEXT, session TEXT, agent TEXT NOT NULL, model TEXT NOT NULL,
 created INTEGER NOT NULL, closed INTEGER DEFAULT 0, seen INTEGER DEFAULT 0,
 pid INTEGER, stopped INTEGER NOT NULL DEFAULT 0, launch INTEGER, retry_at INTEGER, retry_message INTEGER,
 seat INTEGER NOT NULL DEFAULT 0
);
INSERT INTO chats_v22 SELECT *,0 FROM chats ORDER BY rowid;
DROP TABLE chats;
ALTER TABLE chats_v22 RENAME TO chats;
CREATE UNIQUE INDEX home_per_bot ON chats(bot) WHERE kind='home';
CREATE UNIQUE INDEX active_group_member ON chats(room,bot) WHERE room IS NOT NULL AND closed=0;
CREATE INDEX chat_group ON chats(room,seat);
ALTER TABLE messages ADD COLUMN sequence INTEGER;
ALTER TABLE messages ADD COLUMN operation TEXT;
WITH numbered AS (
 SELECT m.id, row_number() OVER(PARTITION BY c.room ORDER BY m.id) AS seq FROM messages m JOIN chats c ON c.id=m.chat
 WHERE c.room IS NOT NULL AND m.role='owner'
)
UPDATE messages SET sequence=(SELECT seq FROM numbered WHERE id=messages.id) WHERE id IN (SELECT id FROM numbered);
UPDATE messages SET operation=lower(hex(randomblob(16))) WHERE role IN ('owner','copy') AND chat IN (SELECT id FROM chats WHERE room IS NOT NULL);
CREATE UNIQUE INDEX group_operation ON messages(operation) WHERE operation IS NOT NULL;
CREATE INDEX message_order ON messages(chat,sequence) WHERE sequence IS NOT NULL;
