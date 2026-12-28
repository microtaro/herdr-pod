-- Keep explicit orchestration states across item edits. "pending" is distinct
-- from "ready" even if no prerequisite has been registered.
ALTER TABLE items ADD COLUMN task_phase TEXT CHECK(task_phase IN ('pending','ready'));
CREATE TRIGGER clear_item_phase AFTER UPDATE OF state ON items WHEN NEW.state != 'planned' AND NEW.task_phase IS NOT NULL
BEGIN
 UPDATE items SET task_phase=NULL WHERE id=NEW.id;
END;
CREATE TRIGGER promote_dependents AFTER UPDATE OF state ON items WHEN NEW.state='done' AND OLD.state!='done'
BEGIN
 UPDATE items SET task_phase='ready'
 WHERE task_phase='pending' AND id IN (SELECT item FROM deps WHERE requires=NEW.id)
 AND NOT EXISTS (SELECT 1 FROM deps d JOIN items r ON d.requires=r.id WHERE d.item=items.id AND r.state!='done');
END;
DROP VIEW task_list;
CREATE VIEW task_list AS SELECT i.*,
 CASE
 WHEN i.state='done' THEN 'completed'
 WHEN i.state='canceled' THEN 'failed'
 WHEN EXISTS (SELECT 1 FROM gates g WHERE g.run=i.run AND (g.task=i.id OR g.task IS NULL) AND g.answer IS NULL) OR i.state IN ('waiting','needs_you') THEN 'blocked'
 WHEN i.state='working' THEN 'dispatched'
 WHEN i.task_phase IS NOT NULL THEN i.task_phase
 WHEN EXISTS (SELECT 1 FROM deps d JOIN items r ON d.requires=r.id WHERE d.item=i.id AND r.state!='done') THEN 'pending'
 ELSE 'ready' END AS status,
 (SELECT max(id) FROM dispatches d WHERE d.item=i.id) AS dispatchId
 FROM items i;
