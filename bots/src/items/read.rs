//! Build the owner and bot views from the same item and event snapshot.
use super::*;
use std::collections::HashMap;

fn dispatch(l: &V, key: &str) -> V {
    let state = match l.s("worker_state") {
        _ if l["start_issue"] == "unconfirmed" => "unknown",
        "running" | "waiting" => "working",
        "reported" | "done" => "completed",
        "quota" => "working",
        "failed" => "failed",
        "stopped" | "abandoned" | "canceled" => "stopped",
        "" if l["latest_dispatch"].is_null() => "missing",
        _ => "unknown",
    };
    let report =
        (!l.s("summary").is_empty()).then(|| json!({"subject":l["name"],"body":l["summary"]}));
    let latest = l["latest_dispatch"]
        .as_i64()
        .map(|id| id.to_string())
        .filter(|id| id != key);
    let mut view = json!({"kind":"dispatch","ref":key,"state":state,"latest":latest,"title":l["title"],"host":"local","startedAt":l["started"],"settledAt":l["ended"],"report":report,"pr":l["pr"]});
    if l.yes("idle") {
        view["idle"] = json!(true);
    }
    if state == "failed" && l["ready"].is_null() && l["start_issue"].is_string() {
        view["neverStarted"] = json!(true);
    }
    if matches!(state, "stopped" | "unknown" | "failed") {
        view["reason"] = l["summary"].clone();
    }
    if !l.s("agent").is_empty() {
        view["agent"] = l["agent"].clone()
    }
    view
}

fn link(l: &V) -> V {
    let target = l.s("target");
    let key = |kind: &str| target.strip_prefix(&format!("{kind}:")).unwrap_or(target);
    match l.s("kind") {
        "dispatch" => dispatch(l, key("dispatch")),
        "automation" => {
            json!({"kind":"automation","ref":key("automation"),"name":l["job"],"active":l.yes("enabled"),"trigger":l["days"],"nextRunAt":if l.yes("enabled"){&l["next_run"]}else{&V::Null}})
        }
        "pr" => json!({"kind":"pr","ref":key("pr"),"pr":{"state":l["state"],"ref":key("pr")}}),
        "url" if l["state"] == "open" => json!({"kind":"url","ref":target,"active":true}),
        "url" => json!({"kind":"url","ref":target}),
        _ => json!({"kind":"file","ref":target}),
    }
}

// Batch the joins, including the unpaginated open list.
pub(super) fn enrich(db: &Store, items: &mut [V], summary: bool) -> Result<()> {
    if items.is_empty() {
        return Ok(());
    }
    let ids = json!(items.iter().map(|i| i.n("id")).collect::<Vec<_>>());
    let mut links = HashMap::<i64, Vec<V>>::new();
    let github = db.features()?.github;
    for mut l in db.rows("SELECT l.*,d.state AS worker_state,d.created AS started,d.ended,d.summary,d.start_issue,d.ready,d.pull_request,d.branch,d.worktree,
        EXISTS(SELECT 1 FROM worker_rest WHERE dispatch=d.id) AS idle,c.title,c.agent,s.title AS job,s.enabled,s.days,s.next_run FROM item_link_activity l
        LEFT JOIN dispatches d ON d.id=l.latest_dispatch
        LEFT JOIN chats c ON c.id=d.worker
        LEFT JOIN schedules s ON l.kind='automation' AND CAST(s.id AS TEXT)=substr(l.target,12)
        WHERE l.item IN (SELECT value FROM json_each(?)) ORDER BY l.id",params![ids])?{
        if github && let Some(pr)=super::pr::cached(db,&l) {l["pr"]=pr;}
        links.entry(l.n("item")).or_default().push(link(&l));
    }
    let peers = db.rows("SELECT DISTINCT item FROM peer_questions WHERE finished IS NULL AND item IN (SELECT value FROM json_each(?))",params![ids])?
        .into_iter().map(|r|r.n("item")).collect::<HashSet<_>>();
    let mut questions = HashMap::<i64, Vec<V>>::new();
    for q in db.rows("SELECT q.item,q.prompt,q.event_id,q.answer FROM questions q JOIN items i ON i.id=q.item WHERE q.item IN (SELECT value FROM json_each(?)) AND i.state IN ('needs_you','working') AND q.canceled=0 AND (q.event_id=(SELECT max(p.event_id) FROM questions p WHERE p.item=i.id AND p.canceled=0 AND p.answer IS NULL) OR (q.event_id IS NULL AND q.answer IS NULL)) ORDER BY q.id",params![ids])?{
        questions.entry(q.n("item")).or_default().push(q)
    }
    for row in items.iter_mut() {
        let id = row.n("id");
        let personal = row.yes("personal");
        let closed = matches!(row.s("state"), "done" | "canceled");
        let owner = json!({"botId":row.s("bot"),"name":row["owner_name"]});
        let mut assignee = owner.clone();
        assignee["kind"] = json!("bot");
        row["assignee"] = if personal {
            json!({"kind":"owner"})
        } else {
            assignee
        };
        row["owner"] = owner;
        row["madeBy"] = if !row.s("made_by").is_empty() && !row.s("maker_bot").is_empty() {
            json!({"chatId":row["made_by"],"botId":row["maker_bot"],"name":row["maker_name"]})
        } else {
            V::Null
        };
        let kind = match row.s("chat_kind") {
            "home" => "home",
            "automation" | "auto" => "automation",
            "seat" | "group" | "thread" => "thread",
            _ => "chat",
        };
        row["chat"] = json!({"id":row.s("chatId"),"kind":kind,"title":row["chat_title"]});
        row["links"] = json!(links.remove(&id).unwrap_or_default());
        row["question"] = V::Null;
        if let Some(qs) = questions.remove(&id) {
            let open = qs
                .iter()
                .filter(|q| q["answer"].is_null())
                .map(|q| q.s("prompt"))
                .collect::<Vec<_>>();
            if !open.is_empty() {
                let event = qs[0]["event_id"]
                    .as_i64()
                    .or(row["question_event"].as_i64())
                    .unwrap_or(row.n("last_event"));
                row["question"] = json!({"eventId":format!("e{event}"),"text":open.join("\n")});
                if open.len() < qs.len() {
                    row["question"]["partiallyAnswered"] = json!(true);
                }
            }
        }
        let state_at = row["state_at"].as_i64().unwrap_or_else(|| row.n("updated"));
        row.as_object_mut().unwrap().remove("state_at");
        row["hasActiveWork"] = json!(
            peers.contains(&id)
                || row["links"].as_array().unwrap().iter().any(|l| matches!(
                    l.s("state"),
                    "working" | "unknown"
                ) || l.yes("active")
                    || matches!(l["pr"].s("state"), "open" | "draft"))
        );
        row["wait"] = if row["state"] == "waiting" && !row.s("reason").is_empty() {
            json!({"text":row["reason"],"at":state_at})
        } else {
            V::Null
        };
        row["closeNote"] = if closed && !row.s("reason").is_empty() {
            row["reason"].clone()
        } else {
            V::Null
        };
        row["closedAt"] = if closed { json!(state_at) } else { V::Null };
        row["updatedAt"] = row["updated"].clone();
        row["snoozedUntil"] = if row.n("snoozed") > 0 {
            row["snoozed"].clone()
        } else {
            V::Null
        };
        for k in ["description", "doneMeans"] {
            if row.s(k).is_empty() {
                row[k] = V::Null;
            }
        }
        if summary {
            if !row.s("description").is_empty() {
                row["descriptionSnippet"] = json!(cut(
                    &row.s("description")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                    160
                ));
            }
            for k in ["description", "doneMeans", "closeNote"] {
                row[k] = V::Null;
            }
        }
        let values = row.as_object_mut().unwrap();
        for k in [
            "owner_name",
            "maker_bot",
            "maker_name",
            "chat_kind",
            "chat_title",
        ] {
            values.remove(k);
        }
    }
    Ok(())
}

pub(super) fn event(record: &mut V) -> Result<()> {
    let id = record.n("id");
    let original = record.s("kind").to_string();
    let actor = record.s("actor");
    let by = if actor == "owner" {
        json!({"kind":"owner"})
    } else if let Some(bot) = record["actor_bot"].as_str() {
        json!({"kind":"bot","botId":bot,"chatId":actor})
    } else {
        json!({"kind":"orca","why":actor})
    };
    let mut data: V = serde_json::from_str(record.s("detail"))?;
    if !data.is_object() {
        data = json!({});
    }
    let (kind, key) = match original.as_str() {
        "add" => ("made", "title"),
        "state" => ("status", "to"),
        "link" => ("linked", "ref"),
        "assign" => ("reassigned", "to"),
        "edit" => ("edited", "note"),
        "snooze" => ("snoozed", "until"),
        "unsnooze" => ("unsnoozed", "note"),
        "wait_ended" => ("wait_ended", "note"),
        _ => ("commented", "text"),
    };
    if original != "unsnooze"
        && data[key].is_null()
        && !(original == "edit" && !data["fields"].is_null()
            || original == "link" && !data["links"].is_null())
    {
        data[key] = record["body"].clone();
    }
    record["data"] = data;
    record["eventId"] = event_key(id);
    record["eventNumber"] = json!(id);
    record["id"] = record["eventId"].clone();
    record["localKind"] = json!(original);
    record["kind"] = json!(kind);
    record["at"] = record["created"].clone();
    record["actorId"] = record["actor"].clone();
    record["actor"] = by;
    record.as_object_mut().unwrap().remove("actor_bot");
    Ok(())
}
