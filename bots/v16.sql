-- The original agent constraint allowed just three names. Keep all IDs and
-- references stable. Executable selection is also checked by the Rust registry.
CREATE TABLE bots_v16 (
 id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE UNIQUE, home TEXT NOT NULL UNIQUE,
 face TEXT NOT NULL, color TEXT NOT NULL, folder TEXT NOT NULL, project TEXT NOT NULL,
 agent TEXT NOT NULL CHECK(agent IN ('codex','claude','agy','grok','opencode','omp','pi','cursor','hermes','copilot','opencode2','kimi','kiro','aug','goose','kilo','mimo-code','gemini','droid','qwen-code','cline','devin','codebuddy','muse','dsh','qoder-cn')),
 model TEXT NOT NULL, paused INTEGER DEFAULT 0, muted INTEGER DEFAULT 0, archived INTEGER DEFAULT 0,
 created INTEGER NOT NULL, revision INTEGER DEFAULT 1,
 delegate INTEGER NOT NULL DEFAULT 0, outfit TEXT NOT NULL DEFAULT '',
 effort TEXT NOT NULL DEFAULT '', permission TEXT NOT NULL DEFAULT 'standard',
 idle INTEGER NOT NULL DEFAULT 30, follow TEXT NOT NULL DEFAULT 'queue', position INTEGER NOT NULL DEFAULT 0,
 tools TEXT NOT NULL DEFAULT '{}', portrait TEXT NOT NULL DEFAULT '', host_mcp INTEGER NOT NULL DEFAULT 0
);
INSERT INTO bots_v16 SELECT * FROM bots;
DROP TABLE bots;
ALTER TABLE bots_v16 RENAME TO bots;
