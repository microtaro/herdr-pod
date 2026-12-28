-- Protect read/stop cursors, journal markers and delayed UI actions from reused IDs.
CREATE TABLE tmp_items (
 id INTEGER PRIMARY KEY AUTOINCREMENT, bot TEXT REFERENCES bots, chat TEXT REFERENCES chats,
 title TEXT NOT NULL, goal TEXT NOT NULL, state TEXT NOT NULL
 CHECK(state IN ('planned','working','waiting','needs_you','done','canceled')),
 reason TEXT DEFAULT '', snoozed INTEGER DEFAULT 0, updated INTEGER NOT NULL, revision INTEGER DEFAULT 1
, personal INTEGER NOT NULL DEFAULT 0, description TEXT NOT NULL DEFAULT '', run INTEGER REFERENCES runs, seen INTEGER DEFAULT 0, checked INTEGER DEFAULT 0, CHECK(personal=1 OR (bot IS NOT NULL AND chat IS NOT NULL)));
INSERT INTO tmp_items SELECT * FROM items;
DROP TABLE items;
ALTER TABLE tmp_items RENAME TO items;
CREATE INDEX related_tasks ON items(run,state);
CREATE TABLE tmp_events (
 id INTEGER PRIMARY KEY AUTOINCREMENT, item INTEGER NOT NULL REFERENCES items, actor TEXT NOT NULL,
 kind TEXT NOT NULL, body TEXT NOT NULL, created INTEGER NOT NULL
);
INSERT INTO tmp_events SELECT * FROM events;
DROP TABLE events;
ALTER TABLE tmp_events RENAME TO events;
CREATE TABLE tmp_questions (
 id INTEGER PRIMARY KEY AUTOINCREMENT, item INTEGER NOT NULL REFERENCES items, origin TEXT NOT NULL REFERENCES chats,
 prompt TEXT NOT NULL, options TEXT NOT NULL, recommended INTEGER, answer TEXT, answered INTEGER, canceled INTEGER DEFAULT 0
);
INSERT INTO tmp_questions SELECT * FROM questions;
DROP TABLE questions;
ALTER TABLE tmp_questions RENAME TO questions;
CREATE TABLE tmp_messages (
 id INTEGER PRIMARY KEY AUTOINCREMENT, chat TEXT NOT NULL REFERENCES chats, role TEXT NOT NULL, body TEXT NOT NULL,
 created INTEGER NOT NULL, delivery TEXT NOT NULL, item INTEGER REFERENCES items, question INTEGER REFERENCES questions,
 source TEXT REFERENCES chats, error TEXT DEFAULT '', reply_to INTEGER REFERENCES messages,
 nonce TEXT UNIQUE, depth INTEGER DEFAULT 0
, root INTEGER REFERENCES messages, purpose TEXT DEFAULT '', outcome TEXT DEFAULT '', finished INTEGER, attachments TEXT NOT NULL DEFAULT '[]', steer INTEGER DEFAULT 0);
INSERT INTO tmp_messages SELECT * FROM messages;
DROP TABLE messages;
ALTER TABLE tmp_messages RENAME TO messages;
CREATE INDEX thread_messages ON messages(chat,id);
CREATE INDEX delivery_queue ON messages(chat,delivery,id);
CREATE INDEX root_messages ON messages(root,id);
CREATE INDEX message_replies ON messages(reply_to,role);
CREATE INDEX peer_wait ON messages(source,reply_to,role,outcome);
CREATE INDEX updates_by_chat ON messages(chat,delivery,id);
CREATE TABLE tmp_revisions (
 id INTEGER PRIMARY KEY AUTOINCREMENT, bot TEXT NOT NULL REFERENCES bots, file TEXT NOT NULL, body TEXT NOT NULL, created INTEGER NOT NULL
);
INSERT INTO tmp_revisions SELECT * FROM revisions;
DROP TABLE revisions;
ALTER TABLE tmp_revisions RENAME TO revisions;
CREATE TABLE tmp_schedules (
 id INTEGER PRIMARY KEY AUTOINCREMENT, chat TEXT NOT NULL REFERENCES chats, title TEXT NOT NULL, prompt TEXT NOT NULL,
 at TEXT NOT NULL, days TEXT NOT NULL, enabled INTEGER DEFAULT 0, last_run TEXT DEFAULT ''
, timezone TEXT DEFAULT '', catchup INTEGER DEFAULT 0, item INTEGER REFERENCES items, checked INTEGER DEFAULT 0, kind TEXT DEFAULT 'normal');
INSERT INTO tmp_schedules SELECT * FROM schedules;
DROP TABLE schedules;
ALTER TABLE tmp_schedules RENAME TO schedules;
CREATE TABLE tmp_requests (
 id INTEGER PRIMARY KEY AUTOINCREMENT, chat TEXT NOT NULL REFERENCES chats, item INTEGER NOT NULL REFERENCES items,
 title TEXT NOT NULL, body TEXT NOT NULL, project TEXT NOT NULL, created INTEGER NOT NULL,
 state TEXT NOT NULL DEFAULT 'open', auto INTEGER NOT NULL DEFAULT 0
, origin INTEGER REFERENCES messages, agent TEXT, model TEXT);
INSERT INTO tmp_requests SELECT * FROM requests;
DROP TABLE requests;
ALTER TABLE tmp_requests RENAME TO requests;
CREATE TABLE tmp_links (
 id INTEGER PRIMARY KEY AUTOINCREMENT, item INTEGER NOT NULL REFERENCES items, name TEXT NOT NULL, target TEXT NOT NULL, state TEXT NOT NULL DEFAULT '',
 UNIQUE(item,target)
);
INSERT INTO tmp_links SELECT * FROM links;
DROP TABLE links;
ALTER TABLE tmp_links RENAME TO links;
CREATE TABLE tmp_runs(id INTEGER PRIMARY KEY AUTOINCREMENT,chat TEXT REFERENCES chats,title TEXT,state TEXT DEFAULT 'active',created INTEGER);
INSERT INTO tmp_runs SELECT * FROM runs;
DROP TABLE runs;
ALTER TABLE tmp_runs RENAME TO runs;
CREATE TABLE tmp_dispatches(id INTEGER PRIMARY KEY AUTOINCREMENT,item INTEGER REFERENCES items,worker TEXT REFERENCES chats,origin INTEGER REFERENCES messages,created INTEGER,ended INTEGER,state TEXT,summary TEXT, parent TEXT REFERENCES chats, settled INTEGER NOT NULL DEFAULT 0, acknowledged INTEGER NOT NULL DEFAULT 0, kept INTEGER NOT NULL DEFAULT 0, release_at INTEGER);
INSERT INTO tmp_dispatches SELECT * FROM dispatches;
DROP TABLE dispatches;
ALTER TABLE tmp_dispatches RENAME TO dispatches;
CREATE INDEX worker_dispatch ON dispatches(worker);
CREATE TABLE tmp_gates(id INTEGER PRIMARY KEY AUTOINCREMENT,run INTEGER REFERENCES runs,body TEXT,answer TEXT,created INTEGER);
INSERT INTO tmp_gates SELECT * FROM gates;
DROP TABLE gates;
ALTER TABLE tmp_gates RENAME TO gates;
CREATE TABLE tmp_executions(id INTEGER PRIMARY KEY AUTOINCREMENT,job INTEGER,chat TEXT REFERENCES chats,message INTEGER REFERENCES messages,slot TEXT,created INTEGER,prompt TEXT);
INSERT INTO tmp_executions SELECT * FROM executions;
DROP TABLE executions;
ALTER TABLE tmp_executions RENAME TO executions;
CREATE INDEX execution_target ON executions(job,slot);
CREATE TABLE tmp_suggestions(id INTEGER PRIMARY KEY AUTOINCREMENT,bot TEXT REFERENCES bots,body TEXT,created INTEGER,state TEXT DEFAULT 'open',kind TEXT,base TEXT);
INSERT INTO tmp_suggestions SELECT * FROM suggestions;
DROP TABLE suggestions;
ALTER TABLE tmp_suggestions RENAME TO suggestions;
ALTER TABLE revisions ADD COLUMN after_hash TEXT;
ALTER TABLE suggestions ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE suggestions ADD COLUMN title TEXT;
ALTER TABLE suggestions ADD COLUMN source INTEGER REFERENCES messages ON DELETE SET NULL;
ALTER TABLE suggestions ADD COLUMN revision INTEGER REFERENCES revisions ON DELETE SET NULL;
ALTER TABLE approvals ADD COLUMN questions TEXT;
ALTER TABLE approvals ADD COLUMN response TEXT;
ALTER TABLE executions ADD COLUMN spec TEXT;
CREATE TABLE imports(bot TEXT PRIMARY KEY REFERENCES bots ON DELETE CASCADE, folder TEXT NOT NULL, created INTEGER NOT NULL);
CREATE TABLE workspaces(chat TEXT PRIMARY KEY REFERENCES chats ON DELETE CASCADE, folder TEXT NOT NULL, goal TEXT NOT NULL, created INTEGER NOT NULL);
INSERT INTO workspaces SELECT c.id,c.cwd,c.title,c.created FROM chats c JOIN bots b ON c.bot=b.id WHERE c.kind='chat' AND c.cwd!=b.home;
CREATE TABLE subscriptions(id TEXT PRIMARY KEY, channel TEXT NOT NULL, scope TEXT NOT NULL, expires INTEGER NOT NULL);
CREATE INDEX chat_messages_by_source ON messages(source,id);
CREATE INDEX job_executions ON executions(job,id);
ALTER TABLE messages ADD COLUMN consumed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE suggestions ADD COLUMN why TEXT;
ALTER TABLE suggestions ADD COLUMN link TEXT;
CREATE TABLE look_policy(bot TEXT PRIMARY KEY REFERENCES bots ON DELETE CASCADE, job INTEGER REFERENCES schedules ON DELETE SET NULL, policy TEXT NOT NULL);
CREATE TABLE resends(execution INTEGER PRIMARY KEY REFERENCES executions ON DELETE CASCADE, message INTEGER REFERENCES messages ON DELETE CASCADE);
