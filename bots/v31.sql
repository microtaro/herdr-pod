-- Bind a reviewed setup to one checkout and one chat. Never evaluate a later edit.
CREATE TABLE workspace_setup (
 chat TEXT PRIMARY KEY REFERENCES chats ON DELETE CASCADE,
 root TEXT NOT NULL, script TEXT NOT NULL, receipt TEXT NOT NULL,
 result TEXT, started INTEGER, finished INTEGER
);
