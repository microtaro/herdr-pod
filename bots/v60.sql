ALTER TABLE github_routes ADD COLUMN enabled INTEGER NOT NULL DEFAULT 1;

-- Bound new automatically issued orchestration receipts separately. Existing
-- receipts and IDs supplied by the caller retain their original lifetime.
ALTER TABLE mutations ADD COLUMN generated INTEGER NOT NULL DEFAULT 0;
CREATE INDEX generated_receipts ON mutations(updated) WHERE generated=1;

-- Peer addresses are bound to a store, not a display name or a recycled hc alias.
CREATE TABLE pod_identity (id TEXT PRIMARY KEY);
INSERT INTO pod_identity VALUES(lower(hex(randomblob(16))));
CREATE TABLE pod_servers (
 id TEXT PRIMARY KEY, machine TEXT UNIQUE NOT NULL, core TEXT NOT NULL, name TEXT NOT NULL,
 cli TEXT NOT NULL, created INTEGER NOT NULL, enabled INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE peer_seats (
 room TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE, seat INTEGER NOT NULL,
 address TEXT NOT NULL, member TEXT NOT NULL, PRIMARY KEY(room,address)
);
-- A remote turn is never a local chat. Only the owning computer can wake it.
CREATE TABLE peer_posts(post INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE);
CREATE TABLE peer_questions (
 request TEXT PRIMARY KEY, post INTEGER REFERENCES messages(id) ON DELETE CASCADE,
 item INTEGER REFERENCES items(id) ON DELETE CASCADE, address TEXT NOT NULL,
 member TEXT NOT NULL, envelope TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'sending',
 requested INTEGER, started INTEGER, due INTEGER NOT NULL DEFAULT 0, answer TEXT, error TEXT,
 observation TEXT, observed INTEGER, reachable INTEGER, response TEXT, response_error TEXT,
 stopped INTEGER NOT NULL DEFAULT 0, unread INTEGER NOT NULL DEFAULT 0, finished INTEGER,
 answer_after INTEGER REFERENCES messages(id) ON DELETE SET NULL,
 UNIQUE(post,address)
);
CREATE INDEX peer_due ON peer_questions(due) WHERE finished IS NULL;
CREATE INDEX peer_unread ON peer_questions(post) WHERE unread=1;
CREATE INDEX peer_item ON peer_questions(item);
CREATE INDEX peer_answer_page ON peer_questions(answer_after) WHERE answer_after IS NOT NULL;
CREATE TABLE peer_receipts (
 origin TEXT NOT NULL, request TEXT NOT NULL, payload TEXT NOT NULL, chat TEXT NOT NULL,
 message INTEGER, dispatch INTEGER, PRIMARY KEY(origin,request)
);

-- A retry may take up only the wait it observed, and only after the new worker is ready.
CREATE TABLE worker_waits (
 dispatch INTEGER PRIMARY KEY REFERENCES dispatches(id) ON DELETE CASCADE,
 target TEXT NOT NULL, wait_event INTEGER NOT NULL REFERENCES events(id) ON DELETE CASCADE
);
