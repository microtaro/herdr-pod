-- Preserve the command independently of the original post and the current roster.
ALTER TABLE messages ADD COLUMN compact TEXT;
