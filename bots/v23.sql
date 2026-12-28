-- Task dependency edges and decision gates are distinct from a bot's
-- needs-you question. A coordinator consumes registered tasks only.
ALTER TABLE gates ADD COLUMN task INTEGER REFERENCES items ON DELETE CASCADE;
ALTER TABLE gates ADD COLUMN options TEXT NOT NULL DEFAULT '[]';
ALTER TABLE gates ADD COLUMN resolved INTEGER;
CREATE INDEX run_gate ON gates(run,task) WHERE answer IS NULL;
ALTER TABLE items ADD COLUMN parent_task INTEGER REFERENCES items ON DELETE SET NULL;
ALTER TABLE items ADD COLUMN display_name TEXT NOT NULL DEFAULT '';
ALTER TABLE items ADD COLUMN result TEXT;
ALTER TABLE items ADD COLUMN spec TEXT;
ALTER TABLE runs ADD COLUMN spec TEXT;
ALTER TABLE runs ADD COLUMN coordinator TEXT;
ALTER TABLE runs ADD COLUMN poll_ms INTEGER;
ALTER TABLE runs ADD COLUMN worktree TEXT;
ALTER TABLE runs ADD COLUMN generation INTEGER NOT NULL DEFAULT 1;
ALTER TABLE dispatches ADD COLUMN progress_note TEXT;
ALTER TABLE dispatches ADD COLUMN progress_updated INTEGER;
ALTER TABLE dispatches ADD COLUMN recipient TEXT;
ALTER TABLE dispatches ADD COLUMN brief TEXT;
CREATE INDEX dispatch_task ON dispatches(item,id DESC);
CREATE VIEW task_list AS SELECT i.*,
 CASE
 WHEN i.state='done' THEN 'completed'
 WHEN i.state='canceled' THEN 'failed'
 WHEN EXISTS (SELECT 1 FROM gates g WHERE g.run=i.run AND (g.task=i.id OR g.task IS NULL) AND g.answer IS NULL) OR i.state IN ('waiting','needs_you') THEN 'blocked'
 WHEN i.state='working' THEN 'dispatched'
 WHEN EXISTS (SELECT 1 FROM deps d JOIN items r ON d.requires=r.id WHERE d.item=i.id AND r.state='canceled') THEN 'blocked'
 WHEN EXISTS (SELECT 1 FROM deps d JOIN items r ON d.requires=r.id WHERE d.item=i.id AND r.state!='done') THEN 'pending'
 ELSE 'ready' END AS status,
 (SELECT max(id) FROM dispatches d WHERE d.item=i.id) AS dispatchId
 FROM items i;
