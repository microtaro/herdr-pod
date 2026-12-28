ALTER TABLE workspaces ADD COLUMN space TEXT;
ALTER TABLE workspaces ADD COLUMN handoff INTEGER;
CREATE UNIQUE INDEX single_space_owner ON workspaces(space) WHERE space IS NOT NULL;
