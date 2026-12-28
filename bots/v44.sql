-- An unlabelled reply occupies the next open line. A later reply that
-- explicitly names it may supersede that assignment, preserving both events.
ALTER TABLE questions ADD COLUMN by_order INTEGER NOT NULL DEFAULT 0;
ALTER TABLE questions ADD COLUMN answer_event INTEGER REFERENCES events ON DELETE SET NULL;
CREATE INDEX question_group ON questions(item,event_id,id);
