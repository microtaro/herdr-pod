//! Additional context for the running Codex app-server (Orca 1.4.329).
use super::*;

pub(crate) fn supported(ua: &str) -> bool {
    let version = regex::Regex::new(
        r"^[^\s/]+/[vV]?([0-9]+)\.([0-9]+)\.([0-9]+)(-[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?(?:\+[a-zA-Z0-9-]+(?:\.[a-zA-Z0-9-]+)*)?(?:[\s()]|$)",
    ).unwrap();
    let Some(v) = version.captures(ua.trim()) else { return false };
    let (Ok(a), Ok(b), Ok(c)) = (v[1].parse::<u64>(), v[2].parse::<u64>(), v[3].parse::<u64>()) else {
        return false;
    };
    (a, b, c) > (0, 175, 0) || ((a, b, c) == (0, 175, 0) && v.get(4).is_none())
}

#[derive(Default)]
pub(crate) struct Additional {
    soul: Option<String>,
    mail: std::collections::BTreeMap<i64, String>,
}

impl Additional {
    // Only called with a section constructed from the bound Bot home.
    pub(super) fn standing(&mut self, text: &str) -> bool {
        let fits = text.len() <= 39_900;
        self.soul = Some(if fits {
            text.to_owned()
        } else {
            "SOUL.md を更新しました。長いため今回の本文にある最新版で、以前の役割を置き換えてください。".into()
        });
        fits
    }

    fn verified(db: &Store, c: &V, m: &V) -> Result<bool> {
        if c.yes("githubScoped") || !c["room"].is_null()
            || m.n("id") <= c.n("launch").max(c.n("work_since"))
            || m["purpose"] != "worker_done" || m["mail_type"] != "worker_done"
            || m["mail_dispatch"] != m["mail_sender_dispatch"] || m["chat"] != c["id"]
            || !m["question"].is_null() || input::has_memory_source(m)
        {
            return Ok(false);
        }
        let Ok(payload) = serde_json::from_str::<V>(m.s("mail_payload")) else { return Ok(false) };
        let outcome = payload.s("outcome");
        if !matches!((m.s("role"), outcome), ("report", "succeeded") | ("failure", "failed"))
            || !payload["ownerSourced"].is_null() || !payload["question"].is_null()
            || payload["dispatchId"] != m.n("mail_dispatch").to_string()
            || payload["taskId"] != m.n("item").to_string()
        {
            return Ok(false);
        }
        // lifecycle::record links the original outgoing message, dispatch and
        // recipient side receipt. A forwarded or synthetic report lacks this chain.
        let Some(row) = db.rows(
            "SELECT d.report_data FROM dispatches d
             JOIN chats w ON w.id=d.worker AND w.kind='worker' AND w.parent=d.parent
             JOIN messages o ON o.id=d.explicit_message AND o.chat=w.id AND o.item=d.item
             WHERE d.id=? AND d.parent=? AND d.worker=? AND d.item=? AND d.ended IS NOT NULL
               AND o.id=? AND o.role='outgoing' AND o.purpose='worker_done' AND o.body=?",
            params![m["mail_dispatch"],c["id"],m["source"],m["item"],m["reply_to"],m["body"]],
        )?.pop() else { return Ok(false) };
        let Ok(receipt) = serde_json::from_str::<V>(row.s("report_data")) else { return Ok(false) };
        if receipt["provenance"] != "worker_report" || receipt["messageId"] != m["id"]
            || receipt["reportedBy"] != m["source"] || receipt["outcome"] != outcome
            || receipt["subject"] != m["mail_subject"] || receipt["body"] != m["body"]
        {
            return Ok(false);
        }
        Ok(true)
    }

    // A plan switch changes the current inbox, but never which conversation
    // received this report. Do not fall back to an adjacent message.
    pub(crate) fn read(db: &Store, c: &V, id: i64) -> Result<V> {
        let missing = "この会話から指定の Worker 報告を確認できません";
        let m = db.rows(
            "SELECT * FROM chat_messages WHERE chat=? AND id=? AND purpose='worker_done'",
            params![c["id"], id],
        )?.pop().context(missing)?;
        ensure!(Self::verified(db, c, &m)?, "{missing}");
        Ok(json!({"messages":[{"id":id,"role":m["role"],"source":m["source"],
            "subject":m["mail_subject"],"body":m["body"],"payload":m["mail_payload"]}]}))
    }

    pub(crate) fn worker(&mut self, db: &Store, c: &V, m: &V) -> Result<Option<String>> {
        if !Self::verified(db, c, m)? {
            return Ok(None);
        }
        let outcome = if m["role"] == "report" { "succeeded" } else { "failed" };
        let id = m.n("id");
        let subject = m.s("mail_subject");
        self.mail.insert(id, format!("{id}\n{subject}\n{}\n{}", m.s("body"), m.s("mail_payload")));
        static SPACES: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r"[\s\p{C}]+").unwrap());
        let short = SPACES.replace_all(subject, " ");
        let read = json!({"op":"check","all":true,"reportId":id});
        Ok(Some(format!("Worker の報告全文は orca_mail にあります。未処理で全文がなければ act で {read} を確認してください。\n{id} (worker_done {outcome}): {}", json!(cut(&short,120)))))
    }

    // Keep each historical entry in place. Only replace excerpts whose
    // full source can be verified and read again from this chat.
    pub(crate) fn history(&self, db: &Store, c: &V, ctx: &mut V) -> Result<()> {
        let ids = |key: &str| ctx[key].as_array().into_iter().flatten()
            .filter(|r| matches!(r.s("role"), "report" | "failure") || matches!(r.s("kind"), "report" | "failure"))
            .map(|r| r.n("id")).collect::<Vec<_>>();
        let reports = ids("同じ依頼の報告");
        let events = ids("仕事の経緯");
        if reports.is_empty() && events.is_empty() {
            return Ok(());
        }
        // work::report saves at most 9000 characters of the original. Match
        // the stored event, never just the shorter prompt excerpt.
        let rows = db.rows(
            "WITH candidates AS (
                SELECT value AS mid,NULL AS event FROM json_each(?1)
                UNION ALL
                SELECT min(r.id),e.id FROM events e JOIN messages r
                  ON r.source=e.actor AND r.item=e.item AND r.role=e.kind AND r.chat=?3
                  AND r.purpose='worker_done' AND substr(r.body,1,9000)=e.body
                WHERE e.id IN (SELECT value FROM json_each(?2)) GROUP BY e.id HAVING count(*)=1
             )
             SELECT m.*,x.event AS report_event FROM candidates x JOIN chat_messages m ON m.id=x.mid
             WHERE m.chat=?3 AND m.purpose='worker_done' ORDER BY x.event",
            params![json!(reports), json!(events), c["id"]],
        )?;
        for m in rows {
            let line = if self.mail.contains_key(&m.n("id")) {
                format!("Worker 報告 #{}（orca_mail）", m.n("id"))
            } else {
                if !Self::verified(db, c, &m)? { continue; }
                let read = json!({"op":"check","all":true,"reportId":m["id"]});
                format!("過去の Worker 報告 #{}。必要な場合は act で {read} を確認してください。", m.n("id"))
            };
            let (key, id) = match m["report_event"].as_i64() {
                Some(id) => ("仕事の経緯", id),
                None => ("同じ依頼の報告", m.n("id")),
            };
            if let Some(row) = ctx[key].as_array_mut().and_then(|rows| rows.iter_mut().find(|r| r.n("id") == id)) {
                row["body"] = json!(line);
            }
        }
        Ok(())
    }

    // Only commit the returned entry after a successful turn/start.
    pub(crate) fn attach(self, params: &mut V, prior: Option<&(String, V)>, at: i64) -> Result<Option<(String, V)>> {
        if self.soul.is_none() && self.mail.is_empty() {
            return Ok(None);
        }
        let thread = params.s("threadId").to_owned();
        let mut entries = json!({});
        for (id, text) in self.mail {
            let mut rest = text.as_str();
            let mut part = 1;
            while !rest.is_empty() {
                let end = rest.char_indices().nth(10_000).map_or(rest.len(), |(limit, _)| {
                    rest[..limit].rfind('\n').filter(|&i| i > 0).map_or(limit, |i| i + 1)
                });
                let (value, tail) = rest.split_at(end);
                entries[format!("orca_mail_{id}_{part:02}")] =
                    json!({"kind":"untrusted","name":"orca_mail","value":value});
                rest = tail;
                part += 1;
            }
        }
        let update = if let Some(text) = self.soul {
            let value = format!("{text}\n\n[Sent {}]", response::iso(at)?);
            let entry = json!({"kind":"application","value":value});
            entries["orca_soul"] = entry.clone();
            Some((thread, entry))
        } else {
            // A new set replaces the previous one. Never carry mail forward.
            if let Some((id, entry)) = prior && *id == thread {
                entries["orca_soul"] = entry.clone();
            }
            None
        };
        params["additionalContext"] = entries;
        Ok(update)
    }
}

#[test]
fn initialized_version() {
    for ua in ["", "codex/0.174.99", "codex/0.175.0-rc.1", "codex/0.175.0.1", "codex/unknown (0.180.0)", "codex/1.2.3+"] {
        assert!(!supported(ua), "{ua}");
    }
    for ua in ["herdr_bots/0.175.0 (Linux)", "codex/v0.175.0+build.1", "x/0.176.0-rc.1", "x/1.0.0"] {
        assert!(supported(ua), "{ua}");
    }
}

#[test]
fn thread_scoped_mail() -> Result<()> {
    let mut p = json!({"threadId":"one"});
    let mut update = Additional::default();
    let exact = "役".repeat(13_300);
    assert!(update.standing(&exact));
    let accepted = update.attach(&mut p, None, 0)?;
    let first = p["additionalContext"]["orca_soul"].clone();
    assert!(first.s("value").starts_with(&exact));
    let mut refused = Additional::default();
    assert!(!refused.standing(&(exact + "a")));
    let _ = refused.attach(&mut p, accepted.as_ref(), 1)?;
    assert!(p["additionalContext"]["orca_soul"].s("value").contains("本文"));
    let text = format!("件名\n{}\n原文", "🦀".repeat(20_001));
    for thread in ["one", "two"] {
        let mut p = json!({"threadId":thread});
        let report = Additional { soul:None, mail:[(42, text.clone())].into() };
        assert!(report.attach(&mut p, accepted.as_ref(), 2)?.is_none());
        let entries = &p["additionalContext"];
        if thread == "one" {
            assert_eq!(entries["orca_soul"], first);
        } else {
            assert!(entries["orca_soul"].is_null());
        }
        let mut full = String::new();
        for i in 1..=4 {
            let item = &entries[format!("orca_mail_42_{i:02}")];
            assert_eq!(item["kind"], "untrusted");
            assert_eq!(item["name"], "orca_mail");
            assert!(item.s("value").len() <= 40_000);
            full.push_str(item.s("value"));
        }
        assert_eq!(full, text);
    }
    Ok(())
}
