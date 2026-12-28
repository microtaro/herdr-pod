-- The durable request id is independent from a conversation's message id.
CREATE TABLE mutations (
 request_id TEXT PRIMARY KEY, method TEXT NOT NULL, params_hash TEXT NOT NULL,
 created INTEGER NOT NULL, updated INTEGER NOT NULL, receipt TEXT
);
ALTER TABLE messages ADD COLUMN mail_type TEXT;
ALTER TABLE messages ADD COLUMN mail_priority TEXT;
ALTER TABLE messages ADD COLUMN mail_subject TEXT;
ALTER TABLE messages ADD COLUMN mail_payload TEXT;
ALTER TABLE messages ADD COLUMN mail_options TEXT;
ALTER TABLE messages ADD COLUMN mail_thread TEXT;
ALTER TABLE messages ADD COLUMN mail_run INTEGER REFERENCES runs ON DELETE SET NULL;
ALTER TABLE messages ADD COLUMN mail_dispatch INTEGER REFERENCES dispatches ON DELETE SET NULL;
CREATE INDEX messages_inbox ON messages(chat,consumed,mail_type,id DESC);
CREATE INDEX messages_pending ON messages(mail_run,outcome,id DESC) WHERE role='peer';
