-- Messages carry only model image inputs. Keep the desktop attachment order
-- separately so returning a prompt never interprets typed text as a file.
CREATE TABLE composer_attachments (
    message INTEGER PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    signature TEXT NOT NULL,
    paths TEXT NOT NULL
);
