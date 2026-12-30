-- Only acknowledgement metadata belongs here. Never duplicate prompt or note bodies.
CREATE TABLE turn_context(chat TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
    scope TEXT NOT NULL, generation INTEGER NOT NULL, pending INTEGER NOT NULL,
    receipt TEXT NOT NULL);
-- Record only accepted joins. A queued request must never change an earlier turn's audience.
CREATE TABLE turn_inputs(opener INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    message INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE, kind TEXT NOT NULL,
    PRIMARY KEY(opener,message,kind));
-- Short-lived hashes of actual completed file edits. Each peer needs only the overlapping turn.
CREATE TABLE turn_edits(message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    proof TEXT NOT NULL);
-- Public instructions and sender facts only. No tool credentials, turn
-- capability, dynamic prompt, home notes or second copy of the user's task.
CREATE TABLE worker_inputs(
 message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 dispatch INTEGER NOT NULL UNIQUE REFERENCES dispatches(id) ON DELETE CASCADE,
 sender TEXT NOT NULL, prefix TEXT NOT NULL
);
-- Host processes take an admission slot with the same write lock used
-- to mark their message running. Stop, failure or deletion releases it.
CREATE TABLE tidy_wait(
 seq INTEGER PRIMARY KEY AUTOINCREMENT,
 message INTEGER UNIQUE NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 urgent INTEGER NOT NULL
);
CREATE INDEX running_tidy ON messages(chat) WHERE purpose='tidy' AND delivery='running';
CREATE TRIGGER tidy_no_longer_waiting AFTER UPDATE OF delivery ON messages
WHEN old.purpose='tidy' AND old.delivery='queued' AND new.delivery<>'queued'
BEGIN
 DELETE FROM tidy_wait WHERE message=old.id;
END;
-- Retain the decision and month selected at the beginning of a tidy run.
ALTER TABLE draft_memory ADD COLUMN move_plan TEXT;
-- Journal entries typed by hand have no corresponding removal in history.
CREATE TABLE memory_moves(
 bot TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
 source TEXT NOT NULL,
 month TEXT NOT NULL,
 revision INTEGER NOT NULL REFERENCES revisions(id) ON DELETE CASCADE,
 moved_at INTEGER NOT NULL,
 state TEXT NOT NULL DEFAULT 'moved',
 expiries INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(bot,source)
);
-- A direct, unqueued owner send is eligible only until provider submission.
-- Store references, never a second copy of the words or attachments.
CREATE TABLE interrupted_inputs(
 message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
 stopped INTEGER NOT NULL DEFAULT 0,
 carried_by INTEGER
);
CREATE INDEX interrupted_by_chat ON interrupted_inputs(chat,stopped,carried_by,message);
-- Quiet automation results are status rows, not mailbox sends. Claim them
-- with one owner message before writing it to the provider. Keeping the ID
-- after that carrier is trimmed prevents accidental replay.
CREATE TABLE automation_notes(
    message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    chat TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    run INTEGER NOT NULL UNIQUE, meta TEXT NOT NULL, read_with INTEGER
);
CREATE INDEX unread_automation_notes ON automation_notes(chat,message) WHERE read_with IS NULL;
CREATE INDEX automation_notes_by_carrier ON automation_notes(read_with) WHERE read_with IS NOT NULL;
-- A hidden tab is still a running conversation, including when the desktop restarts.
ALTER TABLE chats ADD COLUMN tab_hidden INTEGER NOT NULL DEFAULT 0;
ALTER TABLE draft_memory ADD COLUMN pilot INTEGER NOT NULL DEFAULT 0;
ALTER TABLE draft_memory ADD COLUMN input_chats INTEGER;
ALTER TABLE timings ADD COLUMN dispatch_failure TEXT;
ALTER TABLE mutations ADD COLUMN presented INTEGER NOT NULL DEFAULT 0;
ALTER TABLE timings ADD COLUMN background_pause TEXT;
ALTER TABLE timings ADD COLUMN limited_until INTEGER;
-- Owner resolution and provider handoff are separate. NULL predates the mark
-- or means the write finished without evidence of its result.
ALTER TABLE approvals ADD COLUMN handed_off INTEGER;
-- A submitted worker task can be explicitly declined, or lack a receipt.
ALTER TABLE dispatches ADD COLUMN start_issue TEXT;
-- Preserve the launch placement and first hc address even after release.
ALTER TABLE dispatches ADD COLUMN start_facts TEXT;
CREATE TABLE worker_rest(
 dispatch INTEGER PRIMARY KEY REFERENCES dispatches(id) ON DELETE CASCADE,
 message INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 due INTEGER
);
CREATE INDEX worker_rest_due ON worker_rest(due) WHERE due IS NOT NULL;
-- Finishing setup belongs to a bot, including across a home replacement.
ALTER TABLE bots ADD COLUMN first_run INTEGER NOT NULL DEFAULT 0;
UPDATE bots SET first_run=1
 WHERE EXISTS (SELECT 1 FROM chats c WHERE c.bot=bots.id AND c.kind='home')
   AND NOT EXISTS (SELECT 1 FROM chats c JOIN messages q ON q.chat=c.id
     WHERE c.bot=bots.id AND (c.kind='home' OR c.title='以前のホーム')
       AND q.role='owner' AND q.source IS NULL AND q.delivery='sent'
       AND q.purpose IN ('','task','owner') AND q.compact IS NULL);
ALTER TABLE bots ADD COLUMN tool_epoch INTEGER NOT NULL DEFAULT 0;
CREATE INDEX turn_history ON messages(chat,role,id);
CREATE TABLE takeover_notes(message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    workspace TEXT NOT NULL, agents TEXT NOT NULL, has_goal INTEGER NOT NULL);

-- Retry lineage survives editing the schedule and trimming intermediate runs.
ALTER TABLE executions ADD COLUMN run_number INTEGER;
ALTER TABLE executions ADD COLUMN rerun_root INTEGER;
ALTER TABLE executions ADD COLUMN scheduled_zone TEXT;
WITH numbered AS MATERIALIZED (
 SELECT id,row_number() OVER (PARTITION BY job ORDER BY id) AS n FROM executions
)
UPDATE executions SET run_number=(SELECT n FROM numbered WHERE numbered.id=executions.id),
 scheduled_zone=CASE WHEN json_valid(spec) THEN nullif(json_extract(spec,'$.timezone'),'') END;
CREATE UNIQUE INDEX job_run_number ON executions(job,run_number);
CREATE INDEX job_message_lookup ON executions(message);
CREATE INDEX job_rerun_lookup ON executions(job,rerun_root);
CREATE INDEX job_retry_source ON executions(job,rerun_of);
WITH RECURSIVE ancestry(id,job,root,due,zone) AS (
 SELECT id,job,id,coalesce(scheduled_for,created),scheduled_zone FROM executions WHERE rerun_of IS NULL
 UNION ALL
 SELECT e.id,e.job,a.root,a.due,a.zone FROM ancestry a JOIN executions e
 ON e.job=a.job AND e.rerun_of=a.id AND e.id>a.id
)
UPDATE executions AS e SET rerun_root=a.root,scheduled_for=a.due,scheduled_zone=a.zone
 FROM ancestry a WHERE a.id=e.id AND e.rerun_of IS NOT NULL;
-- Snapshot the agent before any later schedule edit. Chat admission or provider acceptance
-- and the cancellation of a watch have separate timestamps from process start.
ALTER TABLE executions ADD COLUMN usage_agent TEXT;
ALTER TABLE executions ADD COLUMN ack_at INTEGER;
ALTER TABLE executions ADD COLUMN canceled_at INTEGER;
ALTER TABLE executions ADD COLUMN usage_record TEXT;
UPDATE executions SET ack_at=(SELECT started FROM timings WHERE timings.message=executions.message)
 WHERE EXISTS(SELECT 1 FROM messages m WHERE m.id=executions.message AND m.delivery IN ('sent','saved'));
CREATE TRIGGER number_execution AFTER INSERT ON executions WHEN new.run_number IS NULL BEGIN
 UPDATE executions SET usage_agent=(SELECT agent FROM chats WHERE id=new.chat),
 run_number=1+coalesce((SELECT max(run_number) FROM executions WHERE job=new.job),0),
 scheduled_zone=CASE WHEN json_valid(new.spec) THEN nullif(json_extract(new.spec,'$.timezone'),'') END
 WHERE id=new.id;
END;

-- Bounded public quote captured when a hand-off reserves its turn.
ALTER TABLE room_turns ADD COLUMN serves TEXT;

-- These two Run addresses are for inspecting mail, not schedulable plans.
CREATE TABLE mailbox_runs (
 id TEXT PRIMARY KEY CHECK(id IN ('run_legacy_local','run_unbound')),
 created INTEGER NOT NULL
);
CREATE VIEW unbound_mail AS SELECT id,created FROM messages WHERE mail_run IS NULL
 AND (role IN ('peer','notice','failure','answer','report')
   OR (role IN ('owner','item','handoff') AND purpose IN ('item','reassign') AND mail_payload IS NOT NULL))
 AND purpose NOT IN ('bot-offer','offer-answer','bot-created','schedule');
INSERT INTO mailbox_runs SELECT 'run_legacy_local',
 min(ifnull((SELECT min(created) FROM runs),9223372036854775807),
     ifnull((SELECT min(created) FROM messages),9223372036854775807),
     CAST(strftime('%s','now') AS INTEGER)*1000);
INSERT INTO mailbox_runs SELECT 'run_unbound',created FROM unbound_mail ORDER BY id LIMIT 1;
CREATE INDEX runs_in_creation_order ON runs(created,id);

-- Placement is separate from the durable delivery. A mail line can travel
-- with its reply. A person's post keeps an empty marker for each moved turn.
CREATE TABLE room_ends(
 message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
 post INTEGER NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
 room TEXT NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
 sequence INTEGER NOT NULL, whole INTEGER NOT NULL, created INTEGER NOT NULL,
 UNIQUE(room,sequence)
);
CREATE INDEX room_ends_at_post ON room_ends(post,whole);
CREATE VIEW room_order AS
 SELECT c.room,m.sequence,m.id AS post,NULL AS moved,0 AS whole,m.created
 FROM messages m JOIN chats c ON c.id=m.chat
 WHERE m.sequence IS NOT NULL AND c.room IS NOT NULL
   AND NOT EXISTS(SELECT 1 FROM room_ends e WHERE e.post=m.id AND e.whole=1)
 UNION ALL
 SELECT room,sequence,post,message,whole,created FROM room_ends;
DROP TRIGGER group_followup_sequence;
CREATE TRIGGER group_followup_sequence AFTER UPDATE OF operation ON messages
WHEN new.operation IS NOT NULL AND new.sequence IS NULL AND new.role NOT IN ('owner','copy')
 AND EXISTS(SELECT 1 FROM messages post JOIN chats parent ON parent.id=post.chat
            JOIN chats dest ON dest.id=new.chat AND parent.room=dest.room
            WHERE post.id=new.root AND post.sequence IS NOT NULL)
BEGIN
 UPDATE messages SET sequence=(SELECT coalesce(max(sequence),0)+1 FROM room_order
    WHERE room=(SELECT room FROM chats WHERE id=new.chat)) WHERE id=new.id;
END;
