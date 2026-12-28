-- The former CLI acknowledges message IDs only after printing the page.
-- Keep these receipts separate from a current mailbox's delivery ID.
CREATE TABLE legacy_receipts(
 chat TEXT NOT NULL, principal TEXT NOT NULL, message INTEGER NOT NULL,
 received INTEGER, PRIMARY KEY(chat,principal,message)
);
