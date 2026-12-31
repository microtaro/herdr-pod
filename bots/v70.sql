-- The parent and its threads share one posting sequence. Reads and stops
-- remain scoped to the requested room.
CREATE VIEW room_last_sequence AS
SELECT r.id AS room, coalesce((
  SELECT max(o.sequence) FROM rooms family JOIN room_order o ON o.room=family.id
  WHERE family.id=coalesce(r.main,r.id) OR family.main=coalesce(r.main,r.id)
),0) AS last FROM rooms r;

DROP TRIGGER group_followup_sequence;
CREATE TRIGGER group_followup_sequence AFTER UPDATE OF operation ON messages
WHEN new.operation IS NOT NULL AND new.sequence IS NULL AND new.role NOT IN ('owner','copy')
 AND EXISTS(SELECT 1 FROM messages post JOIN chats parent ON parent.id=post.chat
            JOIN chats dest ON dest.id=new.chat AND parent.room=dest.room
            WHERE post.id=new.root AND post.sequence IS NOT NULL)
BEGIN
 UPDATE messages SET sequence=(
    SELECT last+1 FROM room_last_sequence WHERE room=(SELECT room FROM chats WHERE id=new.chat)
 ) WHERE id=new.id;
END;

-- Scope immutable display material to the original seat and operation.
CREATE TABLE room_archives(
 message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 operation TEXT NOT NULL UNIQUE,
 rows TEXT NOT NULL, turn TEXT NOT NULL
);
CREATE TABLE room_attachments(
 post INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 path TEXT NOT NULL, PRIMARY KEY(post,chat,path)
);
CREATE TABLE room_completions(
 ordinal INTEGER PRIMARY KEY AUTOINCREMENT,
 room TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 message INTEGER NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
 operation TEXT NOT NULL UNIQUE, after_sequence INTEGER NOT NULL,
 ended INTEGER NOT NULL, settled INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX room_pending_completion ON room_completions(ordinal) WHERE settled=0;
CREATE INDEX room_completion_order ON room_completions(room,after_sequence,ordinal);
ALTER TABLE rooms ADD COLUMN home_agent TEXT;
ALTER TABLE room_turns ADD COLUMN peer_answer TEXT;

-- Only a group post may promote a staged image to a stored attachment.
CREATE TABLE room_uploads(
 room TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 nonce TEXT NOT NULL, slot INTEGER NOT NULL, part INTEGER NOT NULL,
 digest TEXT NOT NULL, bytes INTEGER NOT NULL, chunk TEXT NOT NULL,
 created INTEGER NOT NULL, PRIMARY KEY(room,chat,nonce,slot,part)
);
CREATE INDEX room_upload_expiry ON room_uploads(created);

-- New seats inherit their bot's effective setting, unless the owner selects
-- a per-seat override. Record the initial value without pinning it.
CREATE TABLE room_seat_modes(
 chat TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
 agent TEXT NOT NULL, permission TEXT NOT NULL
);
-- Questions posted explicitly to the group are distinct from a provider
-- permission prompt. The answer is a public owner post, never an approval.
CREATE TABLE room_questions(
 prompt TEXT PRIMARY KEY, chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 message INTEGER NOT NULL UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
 operation TEXT NOT NULL, questions TEXT NOT NULL,
 answered INTEGER UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
 answer_operation TEXT
);
CREATE INDEX room_questions_waiting ON room_questions(chat) WHERE answered IS NULL;

-- Released transfers keep no image data. A short-lived cancellation marker
-- prevents a late sender from recreating a discarded draft across restarts.
CREATE TABLE room_upload_attempts(
 room TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 nonce TEXT NOT NULL, attempt TEXT NOT NULL, released INTEGER NOT NULL,
 touched INTEGER NOT NULL, PRIMARY KEY(room,chat,nonce,attempt)
);
CREATE INDEX room_attempt_expiry ON room_upload_attempts(touched);
