-- A reserved room turn keeps the exact history the member was shown.
-- The hand-off marker and the resulting turns commit together.
CREATE TABLE room_turns(
 message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 context TEXT,
 reply TEXT,
 handed_off TEXT,
 continued_by TEXT,
 mail_kind TEXT CHECK(mail_kind IN ('fromItems','fromReports','fromChat')),
 subject TEXT
);
CREATE INDEX room_history ON messages(chat,id) WHERE sequence IS NOT NULL OR purpose='mention';

-- Each acknowledged hand-off or mailbox turn is a room line of its own.
-- Preserve the sequence numbers already returned to owners before this upgrade.
WITH existing AS (
 SELECT c.room,coalesce(max(m.sequence),0) AS last FROM chats c JOIN messages m ON m.chat=c.id
 WHERE c.room IS NOT NULL GROUP BY c.room
), numbered AS MATERIALIZED (
 SELECT m.id,e.last + row_number() OVER(PARTITION BY c.room ORDER BY m.id) AS seq
 FROM messages m JOIN chats c ON c.id=m.chat JOIN existing e ON e.room=c.room
 JOIN messages post ON post.id=m.root JOIN chats source ON source.id=post.chat AND source.room=c.room
 WHERE m.operation IS NOT NULL AND m.sequence IS NULL AND post.sequence IS NOT NULL
 AND m.role NOT IN ('owner','copy')
)
UPDATE messages SET sequence=(SELECT seq FROM numbered WHERE numbered.id=messages.id)
 WHERE id IN (SELECT id FROM numbered);

CREATE TRIGGER group_followup_sequence AFTER UPDATE OF operation ON messages
WHEN new.operation IS NOT NULL AND new.sequence IS NULL AND new.role NOT IN ('owner','copy')
 AND EXISTS(SELECT 1 FROM messages post JOIN chats parent ON parent.id=post.chat
            JOIN chats dest ON dest.id=new.chat AND parent.room=dest.room
            WHERE post.id=new.root AND post.sequence IS NOT NULL)
BEGIN
 UPDATE messages SET sequence=(
    SELECT coalesce(max(m.sequence),0)+1 FROM messages m JOIN chats c ON c.id=m.chat
    WHERE c.room=(SELECT room FROM chats WHERE id=new.chat)
 ) WHERE id=new.id;
END;

-- Project the room description, never the private body of a peer request.
CREATE VIEW room_lines AS
SELECT m.id,m.role,m.purpose,m.root,m.chat,m.created,m.sequence,m.compact,m.attachments,m.nonce,m.steer,
  t.mail_kind,post.sequence AS root_sequence,
  CASE WHEN base.mail_kind IS NOT NULL THEN 'mail:'||post.chat||':'||post.id
       ELSE coalesce(post.nonce,cast(post.id AS TEXT)) END AS request_id,
  origin.operation AS source_operation,json_extract(origin.at_turn,'$.id') AS speaker_id,
  json_extract(origin.at_turn,'$.name') AS speaker_name,
  json_extract(m.at_turn,'$.id') AS recipient_id,json_extract(m.at_turn,'$.name') AS recipient_name,
  CASE WHEN t.mail_kind='fromItems' THEN json_extract(m.at_turn,'$.name')||' read a change to its items: '||t.subject
       WHEN t.mail_kind='fromChat' THEN json_extract(m.at_turn,'$.name')||' followed up from another of its chats: '||t.subject
       WHEN t.mail_kind='fromReports' THEN json_extract(m.at_turn,'$.name')||' followed up'
       WHEN m.role='owner' THEN m.body
       WHEN m.role='answer' THEN json_extract(m.at_turn,'$.name')||' read '||json_extract(origin.at_turn,'$.name')||'''s reply'
       WHEN m.role IN ('peer','notice') THEN json_extract(origin.at_turn,'$.name')||
          CASE WHEN m.role='notice' THEN ' told ' ELSE ' asked ' END||json_extract(m.at_turn,'$.name')
       ELSE json_extract(m.at_turn,'$.name')||' followed up' END AS text
FROM messages m LEFT JOIN messages post ON post.id=m.root LEFT JOIN messages origin ON origin.id=m.reply_to
 LEFT JOIN room_turns t ON t.message=m.id LEFT JOIN room_turns base ON base.message=m.root
WHERE m.sequence IS NOT NULL;

-- A report or item notification may finish after later posts have arrived.
-- Range reads follow the anchor. Live catch-up follows the commit id.
CREATE TABLE room_replies(
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 message INTEGER NOT NULL UNIQUE REFERENCES messages ON DELETE CASCADE,
 room TEXT NOT NULL REFERENCES rooms ON DELETE CASCADE,
 anchor INTEGER NOT NULL,
 completed INTEGER NOT NULL
);
CREATE INDEX room_replies_by_anchor ON room_replies(room,anchor);
CREATE INDEX room_replies_by_commit ON room_replies(room,id);
