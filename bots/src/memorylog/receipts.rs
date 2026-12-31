//! Render a completed owner's edit on that turn, without creating a new model input.
use super::*;

pub(super) fn record(db: &Store, window: &Window, edits: &provider::Edits) -> Result<()> {
    if window.ask.is_empty()
        || context::github_chat(db, &window.chat)?
        || !context::only_owner(db, window.opener)?
    {
        return Ok(());
    }
    // A single turn may issue explicit edits or a forget before directly
    // editing a note. Only acknowledge revisions attributed to this chat.
    let revisions = db.rows(
        "SELECT id,json_extract(author,'$.indexChanged') AS changed FROM revisions
        WHERE bot=?1 AND file='MEMORY.md' AND id>?2 AND json_extract(author,'$.sessionId')=?3
        AND json_extract(author,'$.kind') IN ('chat','bot') ORDER BY id DESC",
        params![window.bot, window.revision, window.chat],
    )?;
    let mut notes = edits.memory_notes(&window.home);
    if revisions.is_empty() && notes.is_empty() {
        return Ok(());
    }
    for i in 0..revisions.len().max(1) {
        let r = revisions.get(i);
        db.exec("INSERT OR IGNORE INTO bot_memory_receipts(opener,revision,notes,other_changes)
            SELECT m.id,?1,?2,?3 FROM messages m JOIN chats c ON c.id=m.chat WHERE m.id=?4 AND c.id=?5
            AND c.bot=?6 AND c.kind IN ('home','chat') AND c.room IS NULL AND m.role='owner'
            AND m.source IS NULL AND m.purpose IN ('','task','owner')",
            params![r.map(|r|r.n("id")),json!(notes),r.is_some_and(|r|r.yes("changed")),window.opener,window.chat,window.bot])?;
        notes.clear();
    }
    Ok(())
}

pub(crate) fn annotate(db: &Store, c: &V, p: &V, messages: &mut [V], page: &V) -> Result<()> {
    if !matches!(c.s("kind"), "home" | "chat")
        || !c["room"].is_null()
        || store::offers::owner(p).is_err()
        || context::github_chat(db, c.s("id"))?
    {
        return Ok(());
    }
    let mut budget = 48_000usize;
    for mut receipt in db.rows(
        "SELECT u.opener,u.notes,u.other_changes,r.changes
        FROM bot_memory_receipts u JOIN messages m ON m.id=u.opener
        LEFT JOIN revisions r ON r.id=u.revision AND r.bot=?1 AND r.file='MEMORY.md' AND
        json_extract(r.author,'$.sessionId')=?2 AND r.created>=?4
        WHERE m.chat=?2 AND u.opener IN (SELECT value FROM json_each(?3)) AND m.created>=?4
        ORDER BY u.opener DESC,u.revision ASC",
        params![c["bot"], c["id"], page, now() - DAYS],
    )? {
        let Some(m) = messages
            .iter_mut()
            .find(|m| m["id"] == receipt["opener"] && context::owner(c, m))
        else {
            continue;
        };
        if protect(&mut receipt).is_err() {
            continue;
        }
        let delta = serde_json::from_str::<V>(receipt.s("changes")).unwrap_or_default();
        let notes = serde_json::from_str::<Vec<String>>(receipt.s("notes")).unwrap_or_default();
        let mut update = m["memoryUpdate"].take();
        if update.is_null() {
            update = json!({"botId":c["bot"],"otherChanges":false});
        }
        if receipt.yes("other_changes") && !delta.is_null() {
            update["otherChanges"] = json!(true);
        }
        for key in ["added", "removed", "notes"] {
            let mut lines = update[key].as_array().cloned().unwrap_or_default();
            let input = if key == "notes" {
                notes.iter().map(String::as_str).collect::<Vec<_>>()
            } else {
                rows(&delta, key).map(|line| line.s("line")).collect()
            };
            for line in input {
                if line.len() > budget || lines.len() >= 64 {
                    update["truncated"] = json!(true);
                    break;
                }
                lines.push(json!(snapshot(line)));
                budget -= line.len();
            }
            update[key] = json!(lines);
        }
        if update.yes("otherChanges")
            || update.yes("truncated")
            || ["added", "removed", "notes"]
                .iter()
                .any(|&key| update[key] != json!([]))
        {
            m["memoryUpdate"] = update;
        }
    }
    Ok(())
}
