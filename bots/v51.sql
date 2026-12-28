-- Removal is a physical deletion, distinct from a stop or a cancellation.
-- The marker is set once so pre-migration Runs report partial coverage.
CREATE TABLE removed_since (id INTEGER PRIMARY KEY CHECK(id=1), stamp INTEGER NOT NULL);
INSERT INTO removed_since VALUES (1, CAST(unixepoch('subsec')*1000 AS INTEGER));
CREATE TABLE removed_work (
 seq INTEGER PRIMARY KEY AUTOINCREMENT, run INTEGER NOT NULL, kind TEXT NOT NULL,
 entity TEXT NOT NULL, record TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 0,
 stamp INTEGER NOT NULL DEFAULT (CAST(unixepoch('subsec')*1000 AS INTEGER))
);
CREATE INDEX removed_work_scope ON removed_work(run,seq);

CREATE TRIGGER removed_task BEFORE DELETE ON items WHEN OLD.run IS NOT NULL BEGIN
 INSERT INTO removed_work(run,kind,entity,record)
 SELECT OLD.run,'task',OLD.id,json_object(
   'parentTaskId',CAST(OLD.parent_task AS TEXT),'title',OLD.title,
   'createdByHandle',NULL,'createdByPaneKey',NULL,
   'deps',(SELECT json_group_array(CAST(requires AS TEXT)) FROM deps WHERE item=OLD.id),
   'status',(SELECT status FROM task_list WHERE id=OLD.id),
   'createdAt',coalesce((SELECT min(created) FROM events WHERE item=OLD.id),OLD.updated));
END;

-- A local dispatch holds the worker and the terminal. Preserve only lineage
-- and lifecycle data. Never copy session tokens, capabilities, or prompts.
CREATE TRIGGER removed_dispatch BEFORE DELETE ON dispatches
WHEN (SELECT run FROM items WHERE id=OLD.item) IS NOT NULL BEGIN
 INSERT INTO removed_work(run,kind,entity,record)
 SELECT i.run,'dispatch',OLD.id,json_object(
   'taskId',CAST(OLD.item AS TEXT),'retryOfDispatchId',CAST(OLD.retry_of AS TEXT),
   'creatorDispatchId',(SELECT CAST(id AS TEXT) FROM dispatches WHERE worker=OLD.parent AND created<=OLD.created ORDER BY id DESC LIMIT 1),
   'creatorHandle',OLD.parent,'creatorPaneKey',NULL,'creatorOrcaSessionId',NULL,
   'assigneeHandle',coalesce(c.address,OLD.recipient),'assigneePaneKey',c.address,
   'assigneeOrcaSessionId',NULL,'hostScope',NULL,'depth',OLD.depth,
   'status',CASE WHEN OLD.ended IS NULL THEN 'dispatched' WHEN OLD.state IN ('reported','done') THEN 'completed' ELSE 'failed' END,
   'terminationReason',CASE WHEN OLD.state IN ('stopped','canceled') THEN 'operator_close' WHEN OLD.state='failed' THEN 'unknown' END,
   'createdAt',OLD.created)
 FROM items i LEFT JOIN chats c ON c.id=OLD.worker WHERE i.id=OLD.item;
 INSERT INTO removed_work(run,kind,entity,record,active)
 SELECT i.run,'worker',OLD.id,json_object(
   'state',CASE WHEN OLD.state IN ('running','waiting') THEN 'ready' WHEN OLD.state IN ('reported','done') THEN 'succeeded'
     WHEN OLD.state='canceled' THEN 'stopped' ELSE OLD.state END,
   'stage',CASE WHEN c.closed=1 THEN 'released' WHEN OLD.ended IS NULL THEN 'ready' ELSE 'settled' END,
   'worktreeId',OLD.worktree,'terminalHandle',c.address,'createdAt',OLD.created),
   c.closed=0 AND OLD.state NOT IN ('stopped','canceled') AND (c.address IS NOT NULL OR OLD.ended IS NULL)
 FROM items i JOIN chats c ON c.id=OLD.worker WHERE i.id=OLD.item;
 INSERT INTO removed_work(run,kind,entity,record)
 SELECT i.run,'terminal',c.id,json_object(
   'originDispatchId',CAST(OLD.id AS TEXT),'ownerDispatchId',CAST(OLD.id AS TEXT),'priorOwnerDispatchIds',json_array(),
   'terminalHandle',c.address,'paneKey',c.address,'worktreeId',OLD.worktree,'hostScope',NULL,
   'ownershipState',CASE WHEN c.closed=1 THEN 'released' ELSE 'owned' END,
   'releaseState',CASE WHEN c.closed=1 THEN 'released' WHEN OLD.kept=1 THEN 'retained' WHEN OLD.ended IS NULL THEN 'active' ELSE 'reclaimable' END,
   'createdAt',OLD.created)
 FROM items i JOIN chats c ON c.id=OLD.worker WHERE i.id=OLD.item AND c.address IS NOT NULL;
END;
