ALTER TABLE messages ADD COLUMN queue_pos INTEGER;
-- Paths and member selection are local to the executing host.
CREATE TABLE pod_projects(root TEXT PRIMARY KEY, revision INTEGER NOT NULL, data TEXT NOT NULL);
CREATE TABLE task_folders(id TEXT PRIMARY KEY, root TEXT NOT NULL, parent TEXT, path TEXT NOT NULL UNIQUE,
 branch TEXT NOT NULL, members TEXT NOT NULL, created INTEGER NOT NULL);
ALTER TABLE dispatches ADD COLUMN parent_workspace TEXT;
ALTER TABLE dispatches ADD COLUMN repository TEXT;
ALTER TABLE dispatches ADD COLUMN pull_request TEXT;
CREATE INDEX IF NOT EXISTS worker_placement ON dispatches(worker,id);
