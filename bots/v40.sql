-- Calculate the next occurrence once when a schedule is armed. Don't move
-- it on a title or prompt edit, including an edit during its spread window.
ALTER TABLE schedules ADD COLUMN next_run INTEGER;
ALTER TABLE schedules ADD COLUMN wake_at INTEGER;
ALTER TABLE executions ADD COLUMN scheduled_for INTEGER;
CREATE TRIGGER rearm_job AFTER UPDATE OF enabled,at,days,timezone,dtstart,deadline,kind ON schedules
 WHEN NEW.enabled!=OLD.enabled OR NEW.at!=OLD.at OR NEW.days!=OLD.days
   OR NEW.timezone!=OLD.timezone OR NEW.dtstart!=OLD.dtstart
   OR NEW.deadline IS NOT OLD.deadline OR NEW.kind!=OLD.kind
BEGIN
 UPDATE schedules SET next_run=NULL,wake_at=NULL WHERE id=NEW.id;
END;
