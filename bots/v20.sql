-- A manual stop remains retryable but is not a provider failure.
ALTER TABLE messages ADD COLUMN manual_stop INTEGER NOT NULL DEFAULT 0;
UPDATE messages SET manual_stop=1 WHERE delivery='failed' AND error='停止しました。再送前に作業結果を確認してください。';
ALTER TABLE schedules ADD COLUMN dtstart INTEGER NOT NULL DEFAULT 0;
