-- Local replica of the bounded worker-list snapshot store. Only dispatch
-- ids are pinned. An earlier result never overwrites the current state.
CREATE TABLE worker_pages(
 id TEXT PRIMARY KEY, scope TEXT NOT NULL, members TEXT NOT NULL, touched INTEGER NOT NULL
);
