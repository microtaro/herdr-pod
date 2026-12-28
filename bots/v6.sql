-- SQLite cannot change the existing provider CHECK in place.
CREATE TABLE bots_new (
 id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE UNIQUE, home TEXT NOT NULL UNIQUE,
 face TEXT NOT NULL, color TEXT NOT NULL, folder TEXT NOT NULL, project TEXT NOT NULL,
 agent TEXT NOT NULL CHECK(agent IN ('codex','claude','agy')), model TEXT NOT NULL,
 paused INTEGER DEFAULT 0, muted INTEGER DEFAULT 0, archived INTEGER DEFAULT 0,
 created INTEGER NOT NULL, revision INTEGER DEFAULT 1,
 delegate INTEGER NOT NULL DEFAULT 0, outfit TEXT NOT NULL DEFAULT ''
);
INSERT INTO bots_new SELECT id,name,home,face,color,folder,project,agent,model,
 paused,muted,archived,created,revision,delegate,outfit FROM bots;
DROP TABLE bots;
ALTER TABLE bots_new RENAME TO bots;
