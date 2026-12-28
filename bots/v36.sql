-- Public group turns retain the sender and agent present at delivery.
-- For older turns only the last known profile is available.
ALTER TABLE messages ADD COLUMN at_turn TEXT;
CREATE VIEW group_actor AS
SELECT c.id AS chat, json_object('id',coalesce(c.bot,c.former_bot),
  'name',coalesce(b.name,c.former_name), 'face',b.face, 'emoji',b.emoji,
  'color',b.color, 'outfit',b.outfit,'portrait',b.portrait,'agent',c.agent) AS profile
FROM chats c LEFT JOIN bots b ON b.id=c.bot WHERE c.room IS NOT NULL;
UPDATE messages SET at_turn=(SELECT profile FROM group_actor WHERE chat=messages.chat)
 WHERE chat IN (SELECT chat FROM group_actor);
UPDATE messages SET operation=lower(hex(randomblob(16)))
 WHERE at_turn IS NOT NULL AND role IN ('peer','answer','report','automation','notice')
 AND operation IS NULL AND delivery!='saved' AND root IN (SELECT id FROM messages WHERE sequence IS NOT NULL);
CREATE TRIGGER group_capture AFTER INSERT ON messages
WHEN EXISTS (SELECT 1 FROM chats WHERE id=new.chat AND room IS NOT NULL)
BEGIN
 UPDATE messages SET at_turn=coalesce(
    (SELECT at_turn FROM messages WHERE id=new.reply_to AND chat=new.chat AND new.role IN ('agent','failure')),
    (SELECT profile FROM group_actor WHERE chat=new.chat)),
    operation=CASE WHEN new.role IN ('peer','answer','report','automation','notice') AND new.delivery!='saved'
      AND EXISTS (SELECT 1 FROM messages WHERE id=new.root AND sequence IS NOT NULL)
      THEN lower(hex(randomblob(16))) ELSE new.operation END
 WHERE id=new.id;
END;
CREATE INDEX group_turn_by_root ON messages(root,id) WHERE operation IS NOT NULL;
