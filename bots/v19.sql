-- A session grant is only available if the running provider offered it.
ALTER TABLE approvals ADD COLUMN session_option INTEGER NOT NULL DEFAULT 0;
ALTER TABLE approvals ADD COLUMN for_session INTEGER NOT NULL DEFAULT 0;
ALTER TABLE rooms ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;
