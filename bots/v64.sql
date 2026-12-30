-- Addresses are scoped to one contact and replaced whenever sharing is renewed.
-- Existing contacts exchange only handwritten messages until a bot is shared.
ALTER TABLE lan_contacts ADD COLUMN roster TEXT;
CREATE TABLE lan_shares (
  contact TEXT NOT NULL REFERENCES lan_contacts(id) ON DELETE CASCADE,
  bot TEXT NOT NULL REFERENCES bots(id) ON DELETE CASCADE,
  recipient TEXT NOT NULL UNIQUE,
  PRIMARY KEY(contact,bot)
);
ALTER TABLE lan_mail ADD COLUMN recipient TEXT;
ALTER TABLE lan_mail ADD COLUMN recipient_name TEXT;
ALTER TABLE lan_mail ADD COLUMN decision TEXT;
ALTER TABLE lan_mail ADD COLUMN report INTEGER NOT NULL DEFAULT 0;
CREATE INDEX lan_reports ON lan_mail(contact,report,seq) WHERE report=1;
