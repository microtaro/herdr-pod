ALTER TABLE runs ADD COLUMN updated_at INTEGER;
UPDATE runs SET updated_at=created;
CREATE TRIGGER stamp_run AFTER UPDATE OF chat,title,state,generation,coordinator,concurrency,spec ON runs
BEGIN
    UPDATE runs SET updated_at=max(coalesce(updated_at,created),cast(unixepoch('subsec')*1000 AS INTEGER)) WHERE id=new.id;
END;
