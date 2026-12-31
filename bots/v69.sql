-- The receipt stays with the sending chat. A discarded incoming message
-- drops its text and reply pointers but keeps the last known outcome.
CREATE TABLE mail_requests(
 message INTEGER PRIMARY KEY,
 outgoing INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
 source TEXT NOT NULL,
 target TEXT NOT NULL,
 sender TEXT NOT NULL,
 recipient TEXT NOT NULL,
 send_key TEXT,
 root_key TEXT,
 depth INTEGER NOT NULL,
 requesters TEXT NOT NULL,
 item_uid TEXT,
 outcome TEXT NOT NULL DEFAULT '',
 answered INTEGER,
 paused_through INTEGER,
 ended INTEGER
);
CREATE INDEX mail_request_turn ON mail_requests(send_key) WHERE outcome='';
CREATE INDEX mail_request_outgoing ON mail_requests(outgoing);
CREATE INDEX mail_request_target ON mail_requests(target) WHERE ended IS NULL;
CREATE TRIGGER mail_request_result AFTER UPDATE OF outcome,chat,source ON messages
WHEN OLD.role='peer'
BEGIN
 UPDATE mail_requests SET outcome=NEW.outcome,target=NEW.chat,source=coalesce(NEW.source,source)
 WHERE message=NEW.id;
END;
CREATE TABLE mail_waiters(
 id TEXT PRIMARY KEY,
 chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
 dispatch INTEGER REFERENCES dispatches ON DELETE CASCADE,
 question INTEGER REFERENCES messages ON DELETE CASCADE,
 token TEXT,
 types TEXT,
 expires INTEGER NOT NULL
);
CREATE INDEX mail_waiter_scope ON mail_waiters(chat,dispatch,question);
CREATE TABLE worker_questions(
 message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 dispatch INTEGER NOT NULL REFERENCES dispatches ON DELETE CASCADE,
 first_answer INTEGER REFERENCES messages ON DELETE SET NULL,
 generation INTEGER,
 told TEXT
);
ALTER TABLE dispatches ADD COLUMN follow_up_of INTEGER REFERENCES dispatches ON DELETE SET NULL;
CREATE UNIQUE INDEX worker_follow_up ON dispatches(follow_up_of) WHERE follow_up_of IS NOT NULL;
ALTER TABLE messages ADD COLUMN mailbox TEXT;
ALTER TABLE messages ADD COLUMN mail_sender_dispatch INTEGER;
CREATE INDEX mailbox_history ON messages(chat,mailbox,id);

-- A direct owner ask is a real question even without a Worker dispatch.
-- Ordinary send --type question does not create such a record.
ALTER TABLE messages ADD COLUMN mail_ask INTEGER NOT NULL DEFAULT 0;
CREATE VIEW linkable_questions AS
 SELECT m.* FROM messages m
 WHERE m.role='peer' AND m.purpose='question' AND (
  m.mail_ask=1 OR EXISTS(SELECT 1 FROM mail_requests WHERE message=m.id)
  OR EXISTS(SELECT 1 FROM worker_questions WHERE message=m.id)
  OR EXISTS(SELECT 1 FROM peer_receipts WHERE message=m.id AND chat=m.chat AND json_extract(payload,'$.kind')='mail')
 );

-- A stored Run envelope is not an incoming chat message until the Run has
-- an active coordinator. Preserve the history of mail already received.
CREATE VIEW chat_messages AS
 SELECT m.* FROM messages m
 WHERE m.role NOT IN ('peer','notice','report','failure') OR m.mail_run IS NULL OR m.mailbox IS NOT ('run:'||m.mail_run)
  OR m.consumed<>0 OR m.mail_taker IS NOT NULL OR m.outcome<>''
  OR EXISTS(SELECT 1 FROM runs r JOIN chats c ON c.id=r.chat
    WHERE r.id=m.mail_run AND r.chat=m.chat AND c.closed=0);
