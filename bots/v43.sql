-- Delivery to the model and an explicit mailbox read share the same read bit.
UPDATE messages SET consumed=1 WHERE role IN ('peer','answer','failure','report','notice')
  AND delivery='sent' AND consumed=0;
CREATE TRIGGER take_chat_mail AFTER UPDATE OF delivery ON messages
  WHEN NEW.delivery IN ('running','sent') AND NEW.consumed=0 AND NEW.role IN ('peer','answer','failure','report','notice')
  BEGIN
    UPDATE messages SET consumed=1 WHERE id=NEW.id;
  END;
CREATE INDEX unanswered_worker_questions ON messages(mail_dispatch,source)
  WHERE role='peer' AND purpose='question' AND outcome='';
-- A question created after a report can still receive an answer. Only settle
-- the ones already in the mailbox at the time of this particular transition.
CREATE TRIGGER close_dispatch_questions AFTER UPDATE OF state ON dispatches
  WHEN OLD.state IN ('running','waiting') AND NEW.state IN ('stopped','failed','abandoned','reported','canceled')
  BEGIN
    UPDATE messages SET outcome='closed',consumed=1,
      delivery=CASE WHEN delivery IN ('queued','held') THEN 'saved' ELSE delivery END
    WHERE mail_dispatch=NEW.id AND source=NEW.worker AND role='peer' AND purpose='question' AND outcome='';
  END;
