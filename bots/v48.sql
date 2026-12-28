-- Keep explicit three-day choices when correcting the legacy default.
UPDATE bots SET stale_days=5
 WHERE stale_days=3 AND json_type(preferences,'$.itemsStale') IS NULL;
CREATE INDEX IF NOT EXISTS item_link_kind ON links(item,kind);
CREATE VIEW item_activity_rows AS
 SELECT i.*,b.stale_days,
 coalesce((SELECT e.created FROM events e WHERE e.item=i.id
           AND e.kind NOT IN ('snooze','unsnooze') ORDER BY e.id DESC LIMIT 1),i.updated) AS last_active,
 EXISTS(SELECT 1 FROM events e WHERE e.item=i.id AND e.id>coalesce(c.seen,0)
        AND e.actor!='owner') AS unseen,
 (EXISTS(SELECT 1 FROM dispatches d WHERE d.item=i.id AND d.state IN ('running','waiting'))
  OR EXISTS(SELECT 1 FROM links l JOIN dispatches d ON d.id=CAST(substr(l.target,10) AS INTEGER)
            WHERE l.item=i.id AND l.kind='dispatch' AND d.state IN ('running','waiting'))
  OR EXISTS(SELECT 1 FROM links l JOIN schedules s ON s.id=CAST(substr(l.target,12) AS INTEGER)
            WHERE l.item=i.id AND l.kind='automation' AND s.enabled=1)) AS open_work
 FROM items i LEFT JOIN bots b ON b.id=i.bot LEFT JOIN item_cursors c ON c.bot=i.bot;
