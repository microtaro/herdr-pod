-- Only GitHub's numeric identities are authoritative. Credentials stay with gh.
CREATE TABLE github_accounts(
 user_id TEXT PRIMARY KEY, login TEXT NOT NULL,
 default_bot TEXT REFERENCES bots ON DELETE SET NULL
);
CREATE TABLE github_routes(
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 owner TEXT NOT NULL REFERENCES github_accounts ON DELETE CASCADE,
 repo_id TEXT NOT NULL, repo TEXT NOT NULL COLLATE NOCASE,
 bot TEXT NOT NULL REFERENCES bots ON DELETE CASCADE,
 handle TEXT NOT NULL COLLATE NOCASE, members TEXT NOT NULL DEFAULT '[]',
 auto_run INTEGER NOT NULL DEFAULT 0, auto_post INTEGER NOT NULL DEFAULT 0,
 created TEXT NOT NULL, since TEXT NOT NULL, next_check INTEGER NOT NULL DEFAULT 0,
 error TEXT NOT NULL DEFAULT '',
 UNIQUE(owner,repo_id,bot), UNIQUE(owner,repo_id,handle)
);
CREATE TABLE github_inbox(
 id INTEGER PRIMARY KEY AUTOINCREMENT, route INTEGER NOT NULL REFERENCES github_routes ON DELETE CASCADE,
 origin TEXT NOT NULL, number INTEGER NOT NULL, kind TEXT NOT NULL, thread INTEGER,
 author_id TEXT NOT NULL, author TEXT NOT NULL, url TEXT NOT NULL, body TEXT NOT NULL,
 state TEXT NOT NULL DEFAULT 'pending', created INTEGER NOT NULL, marker TEXT NOT NULL UNIQUE,
 chat TEXT REFERENCES chats ON DELETE CASCADE, message INTEGER REFERENCES messages ON DELETE CASCADE,
 auto_reply INTEGER NOT NULL DEFAULT 0, posted TEXT, posted_url TEXT, UNIQUE(route,origin)
);
CREATE INDEX github_threads ON github_inbox(route,number,thread,author_id);
CREATE INDEX github_pending ON github_inbox(state,id);
CREATE INDEX github_replies ON github_inbox(message);
