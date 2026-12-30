//! Public method results at the JSON boundary. The native mod commands keep
//! their row keys; the RPC methods expose the client views and string IDs.
use super::*;
mod orchestration;

// Snapshot outcomes while the request lock is held. Inbox reads and answers
// retain their delivery cursors and use mailbox-specific recovery.
pub(super) fn snapshot(op: &str) -> bool {
    matches!(
        op,
        "orchestration.workerStart"
            | "orchestration.workerStop"
            | "orchestration.workerDockStop"
            | "orchestration.workerAbandon"
            | "orchestration.workerRetain"
            | "orchestration.workerRelease"
            | "orchestration.gateCreate"
            | "orchestration.gateResolve"
            | "orchestration.taskCreate"
            | "orchestration.taskUpdate"
            | "orchestration.runCreate"
            | "orchestration.runUse"
            | "orchestration.reset"
    )
}
pub(super) fn receipt(db: &Store, op: &str, p: &V, out: &mut V) -> Result<()> {
    orchestration::present(db, op, p, out)
}

pub(super) fn iso(ms: i64) -> Result<String> {
    let t = schedule::local(ms, "UTC")?;
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec,
        ms.rem_euclid(1000)
    ))
}

pub(crate) fn present(db: &Store, op: &str, p: &V, mut out: V) -> Result<V> {
    match op {
        "bots.create" | "bots.update" if out["bot"].is_string() => {
            out["botId"] = out["bot"].take();
            out["bot"] = catalog::record(db, &out["botId"])?;
        }
        "bots.items.add"
        | "bots.items.cancel"
        | "bots.items.comment"
        | "bots.items.done"
        | "bots.items.link"
        | "bots.items.reassign"
        | "bots.items.owner.reassign"
        | "bots.items.set"
            if out["item"].is_number() =>
        {
            out["itemId"] = out["item"].take();
            out["item"] = items::receipt(db, out.n("itemId"))?;
        }
        _ if op.starts_with("orchestration.") => {
            if !snapshot(op) || !out["mutation"].is_object() {
                orchestration::present(db, op, p, &mut out)?;
            }
        }
        "bots.share.review" if out.get("review").is_none() => out["review"] = V::Null,
        "bots.share.view" if !out["files"].is_array() => {
            let full = out["files"].is_null();
            if !full {
                out["contents"] = out["files"].take();
            }
            out["files"] = json!(sharing::documents(&out, full));
        }
        "bots.avatar.upload" if out["bot"].is_null() => {
            out["bot"] = if p["bot"].is_string() {
                catalog::record(db, &p["bot"])?
            } else {
                V::Null
            };
        }
        "bots.chats.close" => {
            let id = out["chats"][0]["chatId"]
                .as_str()
                .unwrap_or(p.s("chat"))
                .to_owned();
            let chat = db.chat(&id)?;
            out["bot"] = db.bot(chat.s("bot"))?["name"].take();
            if out["chats"].is_null() {
                out["chats"] =
                    json!([{"chatId":id,"status":"closed","closed":true,"title":chat["title"]}]);
            }
        }
        "bots.groups.send" if out["message"].is_number() => {
            let mut message = out.clone();
            out["messageId"] = message.as_object_mut().unwrap().remove("message").unwrap();
            out["message"] = message;
        }
        "bots.chats.seen" | "bots.groups.reorder" => out["ok"] = json!(true),
        "bots.chats.unseen" if out["unseen"].is_null() => {
            let row = db.chat(p.s("chat"))?;
            let unread=db.one("SELECT count(*) AS n FROM messages WHERE chat=? AND id>? AND role IN ('agent','peer','report','failure','answer')",params![row["id"],row["seen"]])?;
            out["unseen"] = json!({(row.s("id")):unread["n"]});
        }
        "bots.chats.own" if out["chats"].is_array() => {
            out["rows"] = out["chats"].take();
            out["chats"] = out["byBot"].clone();
        }
        "bots.delete" | "bots.groups.delete" if out["deleted"].is_null() => {
            out["deleted"] = json!(out.yes("applied"))
        }
        "bots.import.plan" | "bots.import.done" if out["message"].is_number() => {
            out["messageId"] = out["message"].take();
            out["message"] = json!(out.n("messageId").to_string());
        }
        "bots.takeOver" => out["sessionId"] = out["chat"].clone(),
        "bots.tools.problems" if out["problems"].is_array() => {
            let mut map = json!({});
            for problem in out["problems"].as_array().unwrap() {
                map[problem.s("name")] = json!({"kind":"failed","detail":problem["problem"]});
            }
            out["problemRows"] = out["problems"].take();
            out["problems"] = map;
        }
        "bots.tools.connect"
            if out.get("attemptId").is_none() && out["authorizationUrl"].is_null() =>
        {
            // A local stdio server completes without an interactive login link.
            out["authorizationUrl"] = V::Null;
            if out["finished"].is_null() {
                out["finished"] = p["name"].clone();
            }
        }
        "bots.items.owner.opened" => {
            let n = if let Some(id) = out["seenEventId"].as_i64() {
                id
            } else {
                db.one(
                    "SELECT coalesce(max(id),0) AS id FROM events WHERE item=?",
                    params![p["item"]],
                )?
                .n("id")
            };
            out["seenEventId"] = json!(format!("e{n}"));
        }
        _ => (),
    }
    Ok(out)
}
