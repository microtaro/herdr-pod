-- Event IDs are monotone even when the item that held the cursor changes.
CREATE TABLE item_cursors(
 bot TEXT PRIMARY KEY REFERENCES bots(id) ON DELETE CASCADE,
 seen INTEGER NOT NULL DEFAULT 0,cleared INTEGER NOT NULL DEFAULT 0
);
INSERT INTO item_cursors(bot,seen,cleared)
 SELECT i.bot,max(CASE WHEN i.seen>=i.updated THEN e.id ELSE 0 END),0
 FROM items i JOIN events e ON e.item=i.id WHERE i.bot IS NOT NULL AND i.personal=0 GROUP BY i.bot;
CREATE TABLE item_marks(
 bot TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
 item INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
 seen INTEGER NOT NULL, cleared INTEGER NOT NULL, unread INTEGER NOT NULL,
 PRIMARY KEY(bot,item)
);
