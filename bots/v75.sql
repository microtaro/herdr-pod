-- An explicit composer mode belongs to the owner input, including queued retries.
ALTER TABLE messages ADD COLUMN interaction_mode TEXT CHECK(interaction_mode IN ('plan','default'));
