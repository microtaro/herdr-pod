-- A plan survives a stop and another start. Each scheduler invocation has
-- its own receipt and can only settle once.
CREATE TABLE coordinator_runs(
 id TEXT PRIMARY KEY NOT NULL,
 plan INTEGER REFERENCES runs ON DELETE CASCADE,
 spec TEXT NOT NULL,
 coordinator_handle TEXT NOT NULL,
 poll_interval_ms INTEGER NOT NULL,
 status TEXT NOT NULL CHECK(status IN ('running','failed','completed')),
 created_at INTEGER NOT NULL, completed_at INTEGER,
 all_plans INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX active_coordinator ON coordinator_runs(status) WHERE status='running';
CREATE INDEX coordinator_plan ON coordinator_runs(plan);
CREATE TABLE coordinator_targets(
 invocation TEXT REFERENCES coordinator_runs ON DELETE CASCADE NOT NULL,
 plan INTEGER REFERENCES runs ON DELETE CASCADE NOT NULL,
 status TEXT NOT NULL DEFAULT 'running' CHECK(status IN ('running','failed','completed')),
 PRIMARY KEY(invocation,plan)
);
CREATE UNIQUE INDEX scheduled_plan ON coordinator_targets(plan) WHERE status='running';
-- Retain the receipt already returned by an older scheduler in progress.
INSERT INTO coordinator_runs
 SELECT CAST(id AS TEXT),id,coalesce(spec,title),chat,coalesce(poll_ms,2000),
        'running',coalesce(updated_at,created),NULL,0
 FROM runs WHERE state='active' AND coordinator='running';
INSERT INTO coordinator_targets(invocation,plan) SELECT id,plan FROM coordinator_runs;
CREATE VIEW scheduled_plans AS
 SELECT r.*,t.invocation FROM coordinator_targets t JOIN runs r ON r.id=t.plan
 WHERE t.status='running' AND r.state='active' AND r.coordinator='running';
CREATE TRIGGER settle_coordinator AFTER UPDATE OF state,coordinator ON runs
WHEN OLD.state='active' AND OLD.coordinator='running' AND
     (NEW.state IS NOT 'active' OR NEW.coordinator IS NOT 'running')
BEGIN
 UPDATE coordinator_targets
 SET status=CASE WHEN NEW.state='done' AND NEW.coordinator IS NOT 'failed'
           AND NOT EXISTS(SELECT 1 FROM items WHERE run=NEW.id AND state='canceled')
           THEN 'completed' ELSE 'failed' END
 WHERE plan=NEW.id AND status='running';
END;
CREATE TRIGGER settle_scheduler AFTER UPDATE OF status ON coordinator_targets
WHEN OLD.status='running' AND NEW.status!='running'
BEGIN
 UPDATE coordinator_runs
 SET status=CASE WHEN EXISTS(SELECT 1 FROM coordinator_targets
                              WHERE invocation=NEW.invocation AND status='failed')
                 THEN 'failed' ELSE 'completed' END,
     completed_at=cast(unixepoch('subsec')*1000 AS INTEGER)
 WHERE id=NEW.invocation AND status='running'
   AND NOT EXISTS(SELECT 1 FROM coordinator_targets WHERE invocation=NEW.invocation AND status='running');
END;
CREATE TRIGGER removed_coordinator_target AFTER DELETE ON coordinator_targets
WHEN OLD.status='running'
BEGIN
 UPDATE coordinator_runs SET status='failed',completed_at=cast(unixepoch('subsec')*1000 AS INTEGER)
 WHERE id=OLD.invocation AND status='running'
   AND NOT EXISTS(SELECT 1 FROM coordinator_targets WHERE invocation=OLD.invocation AND status='running');
END;
CREATE INDEX run_messages ON messages(mail_run,chat) WHERE mail_run IS NOT NULL;
