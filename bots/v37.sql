-- Schedule history and presentation are separate from the last scheduler check.
ALTER TABLE schedules ADD COLUMN updated_at INTEGER;
UPDATE schedules SET updated_at = coalesce(created_at, nullif(checked,0),dtstart);
CREATE TRIGGER job_created AFTER INSERT ON schedules
BEGIN
 UPDATE schedules SET updated_at=CAST((julianday('now')-2440587.5)*86400000 AS INTEGER) WHERE id=new.id;
END;
CREATE TRIGGER job_edited AFTER UPDATE OF chat,title,prompt,at,days,timezone,enabled,definition,dtstart,deadline ON schedules
BEGIN
 UPDATE schedules SET updated_at=max(coalesce(old.updated_at,0)+1,CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)) WHERE id=new.id;
END;
