-- Bot-specific opt-in for the owner's locally managed shared list.
ALTER TABLE bots ADD COLUMN host_mcp INTEGER NOT NULL DEFAULT 0;
CREATE TABLE probes(bot TEXT REFERENCES bots ON DELETE CASCADE,name TEXT,config TEXT,error TEXT,created INTEGER,PRIMARY KEY(bot,name));
