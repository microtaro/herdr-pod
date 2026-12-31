//! A global edit invalidates all views. Within one generation, remember the
//! last change to each room so a sleeping window can skip unrelated histories
//! even if several notifications coalesced or a CLI wrote between reads.
use super::*;

pub(crate) struct Changes(V);

impl Changes {
    pub(crate) fn read(dir: &Path) -> Self {
        let raw = fs::read_to_string(dir.join("revision")).unwrap_or_default();
        Self(
            serde_json::from_str::<V>(&raw)
                .ok()
                .filter(|v| v["base"].is_string() && v["rooms"].is_object())
                .unwrap_or_else(|| json!({"base":raw,"rooms":{},"version":0})),
        )
    }
    pub(crate) fn revision(&self) -> String {
        let base = self.0.s("base");
        if self.0.n("version") == 0 {
            return base.into();
        }
        format!("{base}.{}", self.0.n("version"))
    }
    pub(crate) fn rooms_after(&self, since: &str) -> Option<Vec<String>> {
        let (base, n) = match since.rsplit_once('.') {
            None => (since, 0),
            Some((base, n)) => (base, n.parse::<i64>().ok()?),
        };
        if base.is_empty() || base != self.0.s("base") || n < 0 || n > self.0.n("version") {
            return None;
        }
        Some(
            self.0["rooms"]
                .as_object()?
                .iter()
                .filter(|(_, v)| v.as_i64().unwrap_or(0) > n)
                .map(|(k, _)| k.clone())
                .collect(),
        )
    }
}

impl Store {
    pub fn signal(&self) -> Result<()> {
        self.signal_room(None)
    }
    pub fn signal_room(&self, room: Option<&str>) -> Result<()> {
        let _lock = runtime::lock(self, "ui-changes")?;
        let dir = self.root.join("updates");
        let path = dir.join("revision");
        let Some(id) = room else {
            return atomic(&path, &uid());
        };
        let mut state = Changes::read(&dir).0;
        if state.s("base").is_empty() {
            state["base"] = json!(uid());
        }
        let n = state.n("version") + 1;
        state["version"] = json!(n);
        state["rooms"][id] = json!(n);
        atomic(&path, &state.to_string())
    }

    pub(super) fn room_delta(&self, p: &V, revision: &str, rooms: &[String]) -> Result<V> {
        let chats=self.rows(&format!("{CHAT_ROWS} WHERE c.room IN (SELECT value FROM json_each(?)) ORDER BY c.created,c.rowid"),params![rooms])?;
        let room_rows = self.rows(
            "SELECT rooms.*,rowid AS threadOrder,(SELECT CAST(value AS INTEGER) FROM settings WHERE name='sidebar.rank/room/'||rooms.id) AS sidebarRank FROM rooms WHERE archived=0 AND id IN (SELECT value FROM json_each(?))",
            params![rooms],
        )?;
        let mut out =
            json!({"revision":revision,"changedRooms":rooms,"chats":chats,"rooms":room_rows});
        peer::roster::annotate(self, &mut out["rooms"])?;
        if !p.yes("rail") {
            out["streams"]=json!(self.rows("SELECT s.* FROM streams s JOIN messages m ON m.id=s.message JOIN chats c ON c.id=s.chat WHERE m.delivery='running' AND c.room IN (SELECT value FROM json_each(?))",params![rooms])?);
            out["pending"] = json!(self.rows(PENDING_ROWS, [])?);
            if let Some(c) = chats.iter().find(|c| c["id"] == p["chat"]) {
                self.transcript(c, p, &mut out)?;
            }
        }
        Ok(out)
    }
}
