-- The provider used for a look is transient. Never put its identity or
-- its usage limit in the owner's resumable chat.
ALTER TABLE look_policy ADD COLUMN armed_at INTEGER;
CREATE TABLE look_runs(
 message INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 bot TEXT NOT NULL REFERENCES bots ON DELETE CASCADE,
 session TEXT NOT NULL UNIQUE, opening TEXT NOT NULL UNIQUE,
 slot INTEGER, policy TEXT NOT NULL, sent INTEGER, alerted INTEGER NOT NULL DEFAULT 0,
 displaced TEXT, steps TEXT NOT NULL DEFAULT '[]',
 CHECK(session<>opening)
);
CREATE INDEX look_by_bot ON look_runs(bot,message);
CREATE TABLE look_past(
 session TEXT PRIMARY KEY, bot TEXT NOT NULL REFERENCES bots ON DELETE CASCADE
);
CREATE TABLE look_dismissals(
 bot TEXT NOT NULL REFERENCES bots ON DELETE CASCADE, match_key TEXT NOT NULL,
 title_key TEXT NOT NULL, title TEXT NOT NULL, link TEXT, dismissed INTEGER NOT NULL,
 PRIMARY KEY(bot,match_key)
);
CREATE VIEW current_looks AS SELECT r.*,m.chat,m.created,m.finished,m.delivery,m.error,
 t.background_pause,t.limited_until FROM look_runs r JOIN messages m ON m.id=r.message
 LEFT JOIN timings t ON t.message=m.id;
CREATE VIEW active_suggestions AS SELECT s.* FROM visible_suggestions s
 JOIN bots b ON b.id=s.bot LEFT JOIN look_policy l ON l.bot=s.bot
 WHERE s.kind!='look' OR (b.agent IN ('claude','codex') AND b.archived=0
 AND CASE WHEN json_valid(l.policy) THEN coalesce(json_extract(l.policy,'$.on'),1) ELSE 1 END);
