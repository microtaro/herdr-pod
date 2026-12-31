-- Personal messages retain their identity when the Home chat changes.
-- Sessions, tokens and tool secrets are never copied into the queue.
CREATE TABLE queue_cards(
    message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
    settings_hash TEXT,
    live_settings TEXT,
    ready_pid INTEGER,
    predecessor INTEGER,
    agent TEXT,
    explicit INTEGER NOT NULL DEFAULT 0,
    origin_chat TEXT,
    phase TEXT,
    permission TEXT,
    target INTEGER,
    paused TEXT,
    held INTEGER NOT NULL DEFAULT 0,
    revision INTEGER NOT NULL DEFAULT 1,
    original_hash TEXT,
    admission TEXT
) WITHOUT ROWID;
CREATE TABLE queue_edits(
    chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
    owner TEXT NOT NULL,
    edit TEXT NOT NULL,
    message INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
    expires INTEGER NOT NULL,
    PRIMARY KEY(chat,owner,edit)
) WITHOUT ROWID;
CREATE INDEX queue_edit_expiry ON queue_edits(message,expires);
CREATE TABLE queue_requests(
    chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
    operation TEXT NOT NULL,
    request TEXT NOT NULL,
    result TEXT NOT NULL,
    PRIMARY KEY(chat,operation)
) WITHOUT ROWID;
-- Keep a receipt after deleting the original, without retaining withdrawn text.
CREATE TABLE queue_withdrawals(
    message INTEGER PRIMARY KEY,
    chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
    nonce TEXT UNIQUE,
    origin_chat TEXT,
    queued INTEGER NOT NULL,
    original_hash TEXT,
    combined INTEGER
) WITHOUT ROWID;
CREATE TRIGGER queue_revision AFTER UPDATE OF chat,delivery,body,attachments,steer,queue_pos ON messages
WHEN OLD.delivery='queued' OR NEW.delivery='queued' OR OLD.delivery='failed'
BEGIN
    UPDATE queue_cards SET revision=revision+1,phase=CASE
        WHEN NEW.steer=2 THEN 'sending'
        WHEN OLD.steer=2 AND NEW.delivery='sent' THEN 'accepted'
        WHEN OLD.steer=2 AND NEW.delivery='queued' AND NEW.steer=0 THEN 'refused'
        ELSE phase END WHERE message=NEW.id;
    DELETE FROM queue_edits WHERE message=NEW.id AND
        (OLD.chat<>NEW.chat OR OLD.delivery<>NEW.delivery OR OLD.body<>NEW.body
        OR OLD.attachments<>NEW.attachments OR NEW.steer=2);
END;
-- Bind an owner's explicit retry to the failed turn and effective launch policy.
CREATE TABLE queue_continuations(
    chat TEXT PRIMARY KEY REFERENCES continuations ON DELETE CASCADE,
    guard TEXT NOT NULL
) WITHOUT ROWID;
-- A retried message can have a new provider turn, even with the same thread id.
CREATE TABLE queue_live_turns(
    message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
    generation TEXT NOT NULL,
    pid INTEGER NOT NULL,
    thread TEXT NOT NULL,
    turn TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'ready'
) WITHOUT ROWID;

-- A Home replacement moves a queued post, never its steering target or editor.
CREATE TRIGGER queue_transfer AFTER UPDATE OF chat ON messages
WHEN OLD.chat<>NEW.chat AND OLD.delivery='queued' AND OLD.role='owner' AND NEW.role='owner'
BEGIN
    UPDATE queue_cards SET paused=coalesce(paused,'clear'),target=NULL,admission='queued'
        WHERE message=NEW.id;
    DELETE FROM interrupted_inputs WHERE message=NEW.id;
END;

-- A split is delivered in order. Removing a predecessor requires a manual resume.
CREATE TRIGGER queue_split_cancel AFTER DELETE ON queue_cards
BEGIN
    UPDATE queue_cards SET paused='clear',predecessor=NULL,revision=revision+1
        WHERE predecessor=OLD.message AND paused='split';
END;
CREATE INDEX queue_predecessor ON queue_cards(predecessor);
ALTER TABLE executions ADD COLUMN admitted_fingerprint TEXT;
