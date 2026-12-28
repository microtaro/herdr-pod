-- A retry requires one explicit confirmation for this particular failure.
CREATE TABLE continuations(
 chat TEXT PRIMARY KEY REFERENCES chats ON DELETE CASCADE,
 message INTEGER NOT NULL UNIQUE REFERENCES messages ON DELETE CASCADE,
 due INTEGER NOT NULL, requested INTEGER NOT NULL,
 item_revision INTEGER
);
CREATE INDEX continuation_due ON continuations(due);
