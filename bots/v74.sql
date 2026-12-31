-- Direct mail has one admission and at most one terminal result per conversation.
-- A lost acknowledgment can be retried without reopening a completed question.
ALTER TABLE peer_receipts ADD COLUMN mail_acked INTEGER NOT NULL DEFAULT 0;
-- The masked terminal result belongs to the receipt even if the chat is deleted.
ALTER TABLE peer_receipts ADD COLUMN mail_result TEXT;
ALTER TABLE peer_questions ADD COLUMN mail_ack INTEGER NOT NULL DEFAULT 0;
ALTER TABLE peer_questions ADD COLUMN mail_notify INTEGER NOT NULL DEFAULT 0;
CREATE INDEX peer_mail_ack_due ON peer_questions(due) WHERE mail_ack>0 AND stopped=0;
