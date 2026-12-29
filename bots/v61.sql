-- No listener and no key before the owner explicitly turns on LAN requests.
CREATE TABLE lan_config (
 single INTEGER PRIMARY KEY CHECK (single = 1),
 enabled INTEGER NOT NULL, address TEXT NOT NULL, public TEXT NOT NULL
);
CREATE TABLE lan_contacts (
 id TEXT PRIMARY KEY, public TEXT NOT NULL UNIQUE, name TEXT NOT NULL,
 address TEXT NOT NULL, enabled INTEGER NOT NULL, last_ok INTEGER, last_error INTEGER
);
-- Only a local owner's explicit action can create a chat or an outgoing message.
CREATE TABLE lan_mail (
 seq INTEGER PRIMARY KEY, contact TEXT NOT NULL REFERENCES lan_contacts(id),
 id TEXT NOT NULL, incoming INTEGER NOT NULL, reply TEXT NOT NULL, body TEXT NOT NULL,
 state TEXT NOT NULL, created INTEGER NOT NULL, chat TEXT REFERENCES chats(id) ON DELETE SET NULL,
 UNIQUE(contact, incoming, id)
);
CREATE INDEX lan_pending ON lan_mail(contact,state,seq);
CREATE INDEX lan_state ON lan_mail(state);
