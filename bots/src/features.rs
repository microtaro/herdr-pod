//! Execution switches belong to the host. A hidden UI must never affect dispatch.
use super::*;

pub struct Features {
    pub bots: bool,
    pub automations: bool,
    pub github: bool,
}

impl Features {
    pub fn json(&self) -> V {
        json!({"bots":self.bots, "automations":self.automations, "github":self.github})
    }
}

impl Store {
    pub fn features(&self) -> Result<Features> {
        // Old databases have no switches. Store only explicit opt-outs.
        let mut stmt = self.conn.prepare_cached(
            "SELECT name FROM settings WHERE name IN ('mods/off/bots','mods/off/automations','mods/off/github')",
        )?;
        let mut flags = Features {
            bots: true,
            automations: true,
            github: true,
        };
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            match row.get_ref(0)?.as_str()? {
                "mods/off/bots" => flags.bots = false,
                "mods/off/automations" => flags.automations = false,
                "mods/off/github" => flags.github = false,
                _ => unreachable!(),
            }
        }
        Ok(flags)
    }
}

pub fn set(db: &Store, p: &V, fx: &mut Effects) -> Result<V> {
    let name = p.s("feature");
    ensure!(
        matches!(name, "bots" | "automations" | "github"),
        "対象の機能を確認してください"
    );
    let enabled = p["enabled"]
        .as_bool()
        .context("オン・オフを指定してください")?;
    let key = format!("mods/off/{name}");
    if p.yes("emptyOnly") {
        ensure!(
            name == "bots" && !enabled && !db.has("SELECT 1 FROM bots WHERE archived=0", [])?,
            "ボットが追加されました。状態を確認してください"
        );
    }
    let resumed = if enabled {
        db.exec("DELETE FROM settings WHERE name=?", [&key])? > 0
    } else {
        db.exec(
            "INSERT OR IGNORE INTO settings(name,value) VALUES(?, 'true')",
            [&key],
        )?;
        false
    };
    let flags = db.features()?;
    // Do not change individual bot, schedule or repository settings while paused.
    if resumed && flags.bots {
        for c in db.rows(
            "SELECT DISTINCT c.id FROM chats c JOIN bots b ON c.bot=b.id JOIN messages m ON c.id=m.chat
             WHERE m.delivery='queued' AND c.closed=0 AND b.archived=0 AND b.paused=0
             AND (?1 OR m.role!='automation') AND (?2 OR m.purpose!='github')
             AND (?3='bots' OR (?3='automations' AND m.role='automation') OR (?3='github' AND m.purpose='github'))",
            params![flags.automations,flags.github,name],
        )? {
            fx.wake.push(c.s("id").to_owned());
        }
    }
    Ok(json!({"features":flags.json()}))
}
