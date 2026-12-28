-- An hc kill does not identify who closed the terminal. Only an explicit
-- close of the worker chat carries the operator_close cause.
ALTER TABLE dispatches ADD COLUMN exit_reason TEXT;
-- A closed worker's task is ready to be started by the owner, but must not
-- be picked up again by the invocation that was running at the time.
ALTER TABLE dispatches ADD COLUMN closed_in TEXT REFERENCES coordinator_runs ON DELETE SET NULL;
CREATE INDEX closed_invocation ON dispatches(closed_in,item) WHERE closed_in IS NOT NULL;

-- A question can be handed on to several other bots. The watch survives
-- deletion of a child, and a notice never prevents a later real answer.
CREATE TABLE request_children(
 child INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 parent INTEGER NOT NULL REFERENCES messages ON DELETE CASCADE,
 CHECK(child>parent)
);
CREATE INDEX children_by_request ON request_children(parent);
CREATE INDEX workers_by_question ON dispatches(question_link) WHERE question_link IS NOT NULL;
CREATE TABLE request_watches(
 request INTEGER PRIMARY KEY REFERENCES messages ON DELETE CASCADE,
 held INTEGER NOT NULL DEFAULT 0,
 told INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX waiting_requests ON request_watches(request) WHERE told=0;
