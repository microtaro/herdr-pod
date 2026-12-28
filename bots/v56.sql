-- The budget belongs to the task. A failed worker report settles a task
-- directly, whereas a process loss consumes one dispatch attempt.
ALTER TABLE dispatches ADD COLUMN failure_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE dispatches ADD COLUMN process_failed INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER dispatch_prior_failures AFTER INSERT ON dispatches
BEGIN
  UPDATE dispatches SET failure_count=(
    SELECT max(failure_count) FROM dispatches WHERE item=NEW.item
  ) WHERE id=NEW.id;
END;
