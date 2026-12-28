-- Version worker details independently of the UI's polling cursor.
CREATE TABLE dock_revision(id INTEGER PRIMARY KEY CHECK(id=1),value INTEGER NOT NULL);
INSERT INTO dock_revision VALUES(1,0);
CREATE TRIGGER dock_insert AFTER INSERT ON dispatches WHEN new.worker IS NOT NULL
BEGIN UPDATE dock_revision SET value=value+1 WHERE id=1; END;
CREATE TRIGGER dock_change AFTER UPDATE ON dispatches WHEN new.worker IS NOT NULL
BEGIN UPDATE dock_revision SET value=value+1 WHERE id=1; END;
CREATE TRIGGER dock_delete AFTER DELETE ON dispatches WHEN old.worker IS NOT NULL
BEGIN UPDATE dock_revision SET value=value+1 WHERE id=1; END;
CREATE TRIGGER dock_term AFTER UPDATE OF address,closed ON chats WHEN new.kind='worker'
BEGIN UPDATE dock_revision SET value=value+1 WHERE id=1; END;
CREATE TABLE dock_stop(dispatch INTEGER REFERENCES dispatches ON DELETE CASCADE,request TEXT,PRIMARY KEY(dispatch,request));
ALTER TABLE approvals ADD COLUMN reason TEXT;
