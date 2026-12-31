CREATE TABLE group_write_answers (
    scope TEXT NOT NULL,
    device TEXT NOT NULL,
    method TEXT NOT NULL,
    write_id TEXT NOT NULL,
    attempt TEXT NOT NULL,
    committed INTEGER,
    settled INTEGER,
    answer TEXT,
    PRIMARY KEY (scope, device, method, write_id)
);
CREATE INDEX group_write_answers_age ON group_write_answers(scope, settled);
CREATE INDEX group_write_answers_expiry ON group_write_answers(settled);
