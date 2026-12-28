-- Match the structured journal's item id/revision cursor. Bookkeeping (e.g.
-- consuming a message) must not invalidate an unchanged transcript.
ALTER TABLE messages ADD COLUMN journal_revision INTEGER NOT NULL DEFAULT 1;
CREATE TRIGGER journal_changed AFTER UPDATE OF body,role,created ON messages
WHEN old.body IS NOT new.body OR old.role IS NOT new.role OR old.created IS NOT new.created
BEGIN
 UPDATE messages SET journal_revision=old.journal_revision+1 WHERE id=new.id;
END;
