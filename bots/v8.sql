ALTER TABLE links ADD COLUMN state TEXT NOT NULL DEFAULT '';
ALTER TABLE dispatches ADD COLUMN parent TEXT REFERENCES chats;
CREATE INDEX related_tasks ON items(run,state);
CREATE INDEX peer_wait ON messages(source,reply_to,role,outcome);
CREATE INDEX execution_target ON executions(job,slot);
CREATE INDEX updates_by_chat ON messages(chat,delivery,id);
CREATE TABLE draft_memory(message INTEGER PRIMARY KEY REFERENCES messages,base TEXT);
