ALTER TABLE approvals ADD COLUMN answered_at INTEGER;
ALTER TABLE approvals ADD COLUMN answered_by TEXT;
CREATE TRIGGER approval_settled AFTER UPDATE OF state ON approvals
WHEN new.state!=old.state AND new.state!='open'
BEGIN
 UPDATE approvals SET answered_at=CAST(unixepoch('subsec')*1000 AS INTEGER) WHERE id=new.id;
END;
