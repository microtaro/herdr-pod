-- The owner's choice applies to future admissions. A previously admitted
-- message keeps its own selection, even when the owner leaves Plan.
ALTER TABLE chats ADD COLUMN plan_mode TEXT CHECK(plan_mode IN ('plan','default'));
ALTER TABLE chats ADD COLUMN plan_version INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN interaction_agent TEXT;
ALTER TABLE messages ADD COLUMN interaction_model TEXT;
ALTER TABLE messages ADD COLUMN home_target TEXT;
ALTER TABLE messages ADD COLUMN interaction_version INTEGER;
ALTER TABLE messages ADD COLUMN interaction_permission TEXT;
ALTER TABLE messages ADD COLUMN interaction_receipt TEXT;
ALTER TABLE approvals ADD COLUMN plan_version INTEGER;
ALTER TABLE queue_withdrawals ADD COLUMN interaction_mode TEXT;
ALTER TABLE queue_withdrawals ADD COLUMN interaction_receipt TEXT;

CREATE TRIGGER clear_plan_on_agent_change AFTER UPDATE OF agent ON chats
WHEN OLD.agent IS NOT NEW.agent AND OLD.plan_version>0
BEGIN
    UPDATE chats SET plan_mode=NULL,plan_version=OLD.plan_version+1 WHERE id=NEW.id;
END;
