-- Group questions may have one notice and several answers. A sender owns its
-- receipt cursor. Saving a page and advancing that cursor is a single write.
ALTER TABLE peer_questions ADD COLUMN room_cursor INTEGER;
ALTER TABLE peer_questions ADD COLUMN room_watch INTEGER NOT NULL DEFAULT 0;
ALTER TABLE peer_questions ADD COLUMN room_cut INTEGER NOT NULL DEFAULT 0;
ALTER TABLE peer_questions ADD COLUMN room_local INTEGER;
ALTER TABLE peer_questions ADD COLUMN room_placed INTEGER;
ALTER TABLE peer_questions ADD COLUMN room_position INTEGER;
ALTER TABLE peer_questions ADD COLUMN room_preview TEXT;
ALTER TABLE peer_receipts ADD COLUMN room_silent TEXT;
CREATE INDEX peer_room_watch ON peer_questions(due) WHERE room_watch=1;

CREATE TABLE peer_room_answers (
    id TEXT PRIMARY KEY,
    request TEXT NOT NULL REFERENCES peer_questions(request) ON DELETE CASCADE,
    sequence INTEGER NOT NULL,
    after_post INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    body TEXT NOT NULL,
    preview TEXT,
    last_local INTEGER NOT NULL,
    placed INTEGER NOT NULL,
    position INTEGER NOT NULL,
    received INTEGER NOT NULL,
    truncated INTEGER NOT NULL,
    unread INTEGER NOT NULL,
    UNIQUE(request,sequence)
);
CREATE INDEX peer_room_answer_page ON peer_room_answers(after_post);
CREATE INDEX peer_room_news ON peer_room_answers(request) WHERE unread=1;
-- Locate only the answers that changed since the last ordinary host refresh.
CREATE INDEX peer_room_replies ON messages(id,reply_to,chat)
    WHERE role='agent' AND reply_to IS NOT NULL;
CREATE INDEX peer_receipt_message ON peer_receipts(message,origin);
CREATE INDEX peer_room_target ON peer_questions(json_extract(member,'$.environmentId'))
    WHERE post IS NOT NULL AND item IS NULL AND stopped=0 AND finished IS NOT NULL AND state='sent';
