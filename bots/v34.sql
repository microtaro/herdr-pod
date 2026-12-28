-- Existing installations keep the previous scheduling choice. Newly
-- created bots opt into the upstream nightly schedule.
ALTER TABLE bots ADD COLUMN auto_tidy INTEGER NOT NULL DEFAULT 0;
ALTER TABLE bots ADD COLUMN tidy_since INTEGER NOT NULL DEFAULT 0;
ALTER TABLE bots ADD COLUMN tidy_checked INTEGER NOT NULL DEFAULT 0;
ALTER TABLE bots ADD COLUMN tidy_off TEXT;
UPDATE bots SET auto_tidy=1 WHERE tidy_job IN (SELECT id FROM schedules WHERE enabled=1);
