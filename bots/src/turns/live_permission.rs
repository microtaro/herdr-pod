//! Link an owner's saved choice to the same still-running turn.
use super::*;

impl Turn<'_> {
    pub(super) fn permission_target(&self, pid: u32, session: &str) -> Result<Option<String>> {
        let c = &self.c;
        if self.quiet
            || session.is_empty()
            || c.yes("githubScoped")
            || !matches!(c.s("kind"), "home" | "group" | "chat")
            || !matches!(c.s("agent"), "claude" | "codex")
            || !matches!(c.s("launch_arguments"), "" | "[]")
        {
            return Ok(None);
        }
        let Some(mut row) = self.db.rows(
            "SELECT b.permission, b.agent AS bot_agent, c.agent,c.kind,
                s.value AS permission_choice,
                (SELECT json_extract(value,'$.permission') FROM settings WHERE name IN
                ('chat.switch/'||c.id,'chat.blockedSwitch/'||c.id) AND json_valid(value)) AS switch_permission
             FROM chats c JOIN bots b ON c.bot=b.id JOIN messages m ON c.id=m.chat
             LEFT JOIN settings s ON s.name='chat.permission/'||c.id
             WHERE c.id=? AND c.bot=? AND c.kind=? AND c.room IS ? AND c.agent=?
                AND c.session=? AND c.pid=? AND c.token=? AND c.launch IS ? AND m.id=?
                AND m.delivery='running' AND c.closed=0 AND b.paused=0 AND b.archived=0",
            params![c["id"],c["bot"],c["kind"],c["room"],c["agent"],session,pid,
                c["token"],c["launch"],self.m["id"]],
        )?.pop() else {
            return Ok(None);
        };
        // A bot-wide choice targets only Home and active group seats. An
        // ordinary chat takes an explicit choice in that chat alone.
        if c["kind"] == "chat"
            && row["permission_choice"] == c["permission_choice"]
            && row["permission"] != self.b["permission"]
        {
            return Ok(None);
        }
        let bot = json!({"agent":row["bot_agent"].take(),"permission":row["permission"].take()});
        let mode = provider::permission(&row, &bot, &self.m);
        Ok(provider::permits(c.s("agent"), mode).then(|| mode.to_owned()))
    }

    pub(super) fn record_permission(
        &mut self,
        pid: u32,
        session: &str,
        selected: &str,
        applied: bool,
        deferred: bool,
    ) -> Result<bool> {
        let cid = self.c.s("id");
        let mut confirmed = None;
        let changed = self.db.delivery_tx(self.writes, || {
            if self.permission_target(pid, session)?.as_deref() != Some(selected) {
                return Ok(false);
            }
            self.valid()?;
            if applied {
                let chat = self.db.chat(cid)?;
                let bot = self.db.bot(chat.s("bot"))?;
                confirmed = Some((chat["permission_choice"].clone(),bot["permission"].clone()));
                self.db.exec("UPDATE provider_turns SET settings=json_set(settings,'$.permission',?)
                    WHERE message=? AND chat=? AND generation=? AND pid=? AND session=? AND released IS NULL",
                    params![selected,self.opener,cid,self.c["token"],pid,session])?;
            }
            let prior = self.db.rows(
                "SELECT id FROM messages WHERE chat=? AND reply_to=? AND role='notice'
                AND purpose='permission-next-message' LIMIT 1", params![cid,self.opener])?.pop();
            if deferred {
                let label = match selected {
                    "ask" => "承認を求める",
                    "read" => "読み取り専用",
                    "accept-edits" => "編集を許可",
                    "auto" => "自動",
                    "full-access" => "フルアクセス",
                    _ => "通常",
                };
                let body = format!("権限の変更は次のメッセージから反映されます（{label}）。");
                if let Some(prior) = prior {
                    self.db.exec("UPDATE messages SET body=? WHERE id=?",params![body,prior["id"]])?;
                } else {
                    self.db.add(cid,"notice",&body,false,
                        &json!({"purpose":"permission-next-message","reply_to":self.opener}))?;
                }
            } else if let Some(prior) = prior {
                self.db.exec("DELETE FROM messages WHERE id=?", [prior.n("id")])?;
            }
            Ok(true)
        })?;
        if let Some((choice, policy)) = confirmed {
            self.c["permission_choice"] = choice;
            self.b["permission"] = policy;
        }
        if changed {
            self.db.signal_room(self.c["room"].as_str())?;
        }
        Ok(changed)
    }
}
