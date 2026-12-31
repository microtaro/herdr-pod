-- All del_* tables are private to this connection. Never touch a project on disk.
-- Preserve task lineage before clearing events, dependencies and pending gates.
CREATE TEMP TABLE IF NOT EXISTS reset_tasks(id INTEGER PRIMARY KEY, deps TEXT, created INTEGER, status TEXT);
DELETE FROM reset_tasks;
INSERT INTO reset_tasks
 SELECT t.id,(SELECT json_group_array(CAST(requires AS TEXT)) FROM deps WHERE item=t.id),
   coalesce((SELECT min(created) FROM events WHERE item=t.id),t.updated),t.status
 FROM task_list t WHERE t.id IN del_item AND t.run IS NOT NULL;
DELETE FROM approvals WHERE message IN del_msg OR chat IN del_chat;
DELETE FROM receipts WHERE msg IN del_msg;
DELETE FROM timings WHERE message IN del_msg;
DELETE FROM draft_memory WHERE message IN del_msg;
DELETE FROM streams WHERE message IN del_msg OR chat IN del_chat;
DELETE FROM executions WHERE message IN del_msg OR chat IN del_chat;
DELETE FROM schedules WHERE chat IN del_chat OR item IN del_item;
DELETE FROM requests WHERE item IN del_item OR chat IN del_chat;
UPDATE requests SET origin=NULL WHERE origin IN del_msg;
DELETE FROM dispatches WHERE id IN del_dispatch;
UPDATE chats SET kind='chat',parent=NULL,item=NULL WHERE id IN del_worker;
UPDATE chats SET parent=NULL WHERE parent IN del_chat;
UPDATE chats SET item=NULL WHERE item IN del_item;
DELETE FROM journal WHERE item IN del_item OR bot IN (SELECT bot FROM chats WHERE kind='home' AND id IN del_chat);
DELETE FROM links WHERE item IN del_item;
DELETE FROM deps WHERE item IN del_item OR requires IN del_item;
DELETE FROM events WHERE item IN del_item AND item NOT IN (SELECT item FROM item_identity WHERE retired_bot IS NOT NULL);
UPDATE messages SET source=NULL,outcome=CASE WHEN outcome='' THEN 'stopped' ELSE outcome END WHERE source IN del_chat;
UPDATE messages SET reply_to=NULL WHERE reply_to IN del_msg;
UPDATE messages SET root=id WHERE root IN del_msg;
UPDATE messages SET item=NULL WHERE item IN del_item;
UPDATE messages SET question=NULL WHERE question IN del_q;
DELETE FROM messages WHERE id IN del_msg;
DELETE FROM questions WHERE id IN del_q;
DELETE FROM items WHERE id IN del_item AND id NOT IN (SELECT item FROM item_identity WHERE retired_bot IS NOT NULL);
UPDATE items SET personal=1,bot=NULL,chat=NULL WHERE id IN del_item;
UPDATE items SET bot=NULL,chat=NULL WHERE personal=1 AND chat IN del_chat;
UPDATE items SET run=NULL,revision=revision+1 WHERE run IN del_run;
DELETE FROM gates WHERE run IN del_run;
DELETE FROM settings WHERE name IN (SELECT 'run/'||id FROM del_chat) OR (name LIKE 'run/%' AND CAST(value AS INTEGER) IN del_run);
DELETE FROM settings WHERE name IN (SELECT 'chat.permission/'||id FROM del_chat);
DELETE FROM runs WHERE id IN del_run;
DELETE FROM chats WHERE id IN del_chat AND id NOT IN del_retired;
DELETE FROM rooms WHERE id IN del_room;
