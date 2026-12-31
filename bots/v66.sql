-- Capture only the identities known at binding/creation. Older rows have
-- no such evidence. A current chat address is not evidence of a past one.
CREATE TABLE run_bindings (
    run INTEGER PRIMARY KEY REFERENCES runs ON DELETE CASCADE,
    generation INTEGER NOT NULL,
    pane TEXT NOT NULL,
    handle TEXT,
    incarnation TEXT
);
CREATE TABLE task_origins (
    item INTEGER PRIMARY KEY REFERENCES items ON DELETE CASCADE,
    generation INTEGER NOT NULL,
    pane TEXT NOT NULL,
    handle TEXT,
    incarnation TEXT
);
CREATE TABLE mutation_callers (
    request TEXT PRIMARY KEY REFERENCES mutations(request_id) ON DELETE CASCADE,
    caller TEXT NOT NULL
);
CREATE TABLE gate_timeouts (
    gate INTEGER PRIMARY KEY REFERENCES gates ON DELETE CASCADE,
    expired INTEGER NOT NULL
);
CREATE TABLE approval_reasons (
    approval TEXT PRIMARY KEY REFERENCES approvals ON DELETE CASCADE,
    message INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE
);
CREATE TABLE worker_handoffs (
    source TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
    target TEXT NOT NULL REFERENCES chats ON DELETE CASCADE,
    message INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
    sent INTEGER NOT NULL,
    PRIMARY KEY(source,target)
);
CREATE INDEX worker_handoff_message ON worker_handoffs(message);
CREATE INDEX worker_handoff_target ON worker_handoffs(target);
CREATE INDEX approval_reason_message ON approval_reasons(message);

-- Preserve the newest known direct handoff per pair. Group fanout, missing
-- endpoints, self-addressed messages and unrelated chats do not create links.
INSERT INTO worker_handoffs(source,target,message,sent)
SELECT source,chat,id,created FROM (
    SELECT m.source,m.chat,m.id,m.created,
      row_number() OVER (PARTITION BY m.source,m.chat ORDER BY m.created DESC,m.id DESC) AS pos
    FROM messages m JOIN chats s ON s.id=m.source JOIN chats t ON t.id=m.chat
    WHERE m.mail_type='handoff' AND m.source<>m.chat AND s.room IS NULL AND t.room IS NULL
) WHERE pos=1;
