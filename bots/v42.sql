-- A chat may take a question before it is marked read. Keep that ownership
-- across delivery, worker restarts and subsequent changes of the run owner.
ALTER TABLE messages ADD COLUMN mail_taker TEXT;
ALTER TABLE messages ADD COLUMN mail_body TEXT;
CREATE INDEX question_taken ON messages(mail_taker,id DESC)
  WHERE role='peer' AND purpose='question' AND outcome='';
CREATE TRIGGER take_question AFTER UPDATE OF consumed,delivery ON messages
  WHEN NEW.role='peer' AND NEW.purpose='question' AND NEW.mail_taker IS NULL
    AND (NEW.consumed=1 OR NEW.delivery='running')
  BEGIN
    UPDATE messages SET mail_taker=NEW.chat WHERE id=NEW.id;
  END;
-- A check hands over its entire batch and acknowledges it in the same transaction.
CREATE TABLE mail_receipts(
 id TEXT PRIMARY KEY,
 chat TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
 run INTEGER REFERENCES runs ON DELETE CASCADE,
 dispatch INTEGER REFERENCES dispatches ON DELETE CASCADE,
 generation INTEGER NOT NULL,
 message_ids TEXT NOT NULL,
 acknowledged INTEGER NOT NULL
);
