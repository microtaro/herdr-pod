-- Keep the old integer foreign keys, even on clients which display a UID.
CREATE TABLE item_identity(
    item INTEGER PRIMARY KEY REFERENCES items ON DELETE CASCADE,
    uid TEXT NOT NULL UNIQUE,
    retired_bot TEXT
);
INSERT INTO item_identity(item,uid) SELECT id,'i_'||lower(hex(randomblob(16))) FROM items;
CREATE TRIGGER item_new_identity AFTER INSERT ON items BEGIN
    INSERT INTO item_identity(item,uid) VALUES(NEW.id,'i_'||lower(hex(randomblob(16))));
END;
-- Single-event actions and pre-migration events use the event's own ID.
CREATE TABLE item_actions(
    event INTEGER PRIMARY KEY REFERENCES events ON DELETE CASCADE,
    first_event INTEGER NOT NULL
);
CREATE INDEX item_dispatch_retry ON dispatches(retry_of);
CREATE INDEX item_history_by_kind ON events(item,kind,id DESC);
CREATE VIEW item_link_activity AS
 SELECT l.*,
 CASE WHEN l.kind='dispatch' THEN
    (WITH RECURSIVE attempts(id) AS (
       SELECT id FROM dispatches WHERE id=CAST(substr(l.target,10) AS INTEGER)
          AND 'dispatch:'||id=l.target
       UNION SELECT d.id FROM dispatches d JOIN attempts a ON d.retry_of=a.id
    ) SELECT max(id) FROM attempts)
 END AS latest_dispatch
 FROM links l;
DROP VIEW item_activity_rows;
CREATE VIEW item_activity_rows AS
 SELECT i.*,identity.uid,identity.retired_bot,b.stale_days,
 coalesce((SELECT min(created) FROM events WHERE item=i.id),i.updated) AS createdAt,
 coalesce((SELECT max(id) FROM events WHERE item=i.id AND actor!='owner'),0) AS others_event,
 coalesce((SELECT max(id) FROM events WHERE item=i.id),0) AS last_event,
 coalesce((SELECT e.created FROM events e WHERE e.item=i.id
           AND e.kind NOT IN ('snooze','unsnooze','wait_ended')
           AND e.actor NOT IN ('waiting-check-back','usage-limit','bot-deleted')
           ORDER BY e.id DESC LIMIT 1),i.updated) AS last_active,
 EXISTS(SELECT 1 FROM events e WHERE e.item=i.id AND e.id>coalesce(c.seen,0)
        AND e.actor!='owner') AS unseen,
 (EXISTS(SELECT 1 FROM dispatches d WHERE d.item=i.id AND d.state IN ('running','waiting','quota'))
  OR EXISTS(SELECT 1 FROM peer_questions p WHERE p.item=i.id AND p.finished IS NULL)
  OR EXISTS(SELECT 1 FROM item_link_activity l
    LEFT JOIN dispatches d ON d.id=l.latest_dispatch
    LEFT JOIN schedules s ON l.kind='automation' AND s.id=CAST(substr(l.target,12) AS INTEGER)
        AND 'automation:'||s.id=l.target
    WHERE l.item=i.id AND ((l.kind='pr' AND lower(l.state) IN ('open','draft'))
        OR (l.kind='dispatch' AND d.id IS NOT NULL AND coalesce(d.state,'') NOT IN
           ('reported','done','failed','stopped','abandoned','canceled'))
        OR s.enabled=1))) AS open_work
 FROM items i JOIN item_identity identity ON identity.item=i.id
 LEFT JOIN bots b ON b.id=i.bot LEFT JOIN item_cursors c ON c.bot=i.bot;
