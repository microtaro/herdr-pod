-- Keep the exact dispatch that requested a decision, even when the same task is retried.
ALTER TABLE gates ADD COLUMN requester INTEGER REFERENCES dispatches ON DELETE SET NULL;
ALTER TABLE gates ADD COLUMN responded INTEGER;
ALTER TABLE dispatches ADD COLUMN last_heartbeat INTEGER;
ALTER TABLE dispatches ADD COLUMN explicit_message INTEGER;
ALTER TABLE dispatches ADD COLUMN report_data TEXT;
CREATE INDEX pending_worker_gates ON gates(requester,answer);
