//! U193. Restrict a cross-host reference to the owner's selected recipient.
//! Only a direct, registered Pod server is a mail endpoint. A machine alias,
//! a display name and a previously seen client are not reverse routes.
use super::personal::{Target, client_pair, matches_pick, order_active, picks};
use super::*;

pub fn menu(snapshot: &V, chat: &str) -> V {
    let own = snapshot["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["id"] == chat)
        .map(|row| row.s("bot"));
    let mut bots: Vec<_> = snapshot["bots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|b| !b.yes("archived") && !b.yes("shareViewer"))
        .collect();
    order_active(&mut bots, |b| Some(b.s("id")) == own, true);
    let host = Target::Server(snapshot.s("environmentId").into());
    let client = Target::Client(snapshot.s("environmentId").into());
    let homes: std::collections::HashMap<_, _> = snapshot["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["kind"] == "home" && !c.yes("closed") && c["room"].is_null())
        .map(|c| (c.s("bot"), c.s("id")))
        .collect();
    let choices: Vec<_> = bots
        .into_iter()
        .map(|b| {
            let id = b.s("id");
            json!({"id":id, "token":host.token(id,b.s("name")),
               "clientToken":client.token(id,b.s("name")),"clientChat":homes.get(id),
               "disabled":host.unavailable(b.yes("paused"),false)})
        })
        .collect();
    json!({"version":1,"clientProtocol":1,"chat":chat,"choices":choices})
}

pub(crate) fn binding(host: &V) -> String {
    // Same row and hash as proposals::bindings in the owner's snapshot.
    store::hash(&host.to_string())
}

// Input from the owner-only sendReferenced request, never from the rendered
// transcript. Pasted tokens alone may identify a bot but never enable a send.
pub fn remote_refs(db: &Store, c: &V, p: &V) -> Result<Vec<V>> {
    let mut selected = Vec::new();
    let refs = p["references"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| !r["server"].is_null() || !r["client"].is_null());
    let mut tokens = None;
    for r in refs {
        store::offers::owner(p)?;
        let server = r.field("server", 128)?;
        let id = r.field("bot", 128)?;
        let target = Target::remote(Some(server), r["client"].as_str());
        let pair = if r["client"].is_null() {
            ensure!(
                r["clientChat"].is_null() && r["returnBinding"].is_null(),
                "指名先を確認してください"
            );
            V::Null
        } else {
            let origin = servers::identity(db)?;
            ensure!(
                r["client"] == server && p["expectedEnvironment"] == origin,
                "指名した端末を確認してください"
            );
            client_pair(&origin, server, r.s("clientChat"), r.s("returnBinding"))
                .context("端末と実行先の両方で接続を登録してください")?
        };
        ensure!(
            r["host"] == server
                && r["chat"].is_null()
                && server != p.s("expectedEnvironment")
                && p["botId"] == c["bot"]
                && tokens
                    .get_or_insert_with(|| picks(p.s("body")))
                    .iter()
                    .any(|pick| pick.id == id && pick.target == target),
            "指名先のボットと実行先を確認してください"
        );
        let host = servers::lookup(db, server)?;
        ensure!(
            r["binding"] == binding(&host),
            "指名した実行先の登録が変わりました"
        );
        if r["picked"] == true {
            let mut row = json!({"bot":id,"server":server,"binding":binding(&host)});
            if !pair.is_null() {
                row["pair"] = pair;
            }
            selected.push(row);
        }
    }
    Ok(selected)
}

pub fn record(db: &Store, c: &V, mid: i64, body: &str, selected: Vec<V>) -> Result<()> {
    if !selected.is_empty() {
        context::input::save(
            db,
            c.s("id"),
            mid,
            &json!({"mentionTargets":selected,
            "mentionChat":c["id"],"mentionMessage":mid,"mentionBody":store::hash(body)}),
        )?;
    }
    Ok(())
}

pub(crate) fn scoped(m: &V) -> bool {
    context::input::fields(m)["mentionTargets"].is_array()
}

fn selected(c: &V, m: &V, host: &V, bot: &str, kind: &str, target: &Target) -> Option<V> {
    let fields = context::input::fields(m);
    if !context::owner(c, m)
        || !m["item"].is_null()
        || !m.s("purpose").is_empty()
        || m["chat"] != c["id"]
        || fields["mentionChat"] != c["id"]
        || fields["mentionMessage"] != m["id"]
        || fields["mentionBody"] != store::hash(m.s("body"))
    {
        return None;
    }
    let route = binding(host);
    fields["mentionTargets"]
        .as_array()?
        .iter()
        .find(|r| matches_pick(target, bot, kind, host.s("environmentId"), &route, r))
        .cloned()
}

pub fn destination(db: &Store, c: &V, m: &V, id: &str, target: &Target) -> Option<V> {
    let (server, flag) = match target {
        Target::Client(id) => (id.as_str(), "--on-client"),
        _ => (target.resolve(None, &[])?, "--on"),
    };
    let host = servers::lookup(db, server).ok()?;
    let mut dest = json!({"server":server,"computer":context::inline(host.s("name"),80)});
    if let Some(row) = selected(c, m, &host, id, "question", target) {
        if matches!(target, Target::Client(_)) {
            let pair = &row["pair"];
            if pair["origin"] != servers::identity(db).ok()? {
                return None;
            }
            dest["client"] = json!(server);
            dest["chat"] = pair["clientChat"].clone();
        }
        for kind in ["question", "handoff"] {
            dest[kind] = json!(format!(
                "herdr-bots orchestration send {flag} {server} --to bot:{id} --type {kind} --subject … --body …"
            ));
        }
    } else {
        dest["issue"] = json!("この発言では送信できません。入力欄で相手を選び直してください");
    }
    Some(dest)
}

// These credentials are valid only in the originating hc session. Never
// include them in a subject, body or response, even if pasted as plain text.
pub(crate) fn has_credential(c: &V, text: &str) -> bool {
    let token = c.s("token");
    !token.is_empty()
        && (text.contains(token)
            || text.contains(&store::hash(token))
            || arguments::session_claim(c).is_some_and(|claim| text.contains(&claim)))
}

// Check again inside the write transaction, after the remote identity probe.
// The caller may name a client but never supplies its Home or return route.
pub fn authorized(db: &Store, c: &V, p: &V) -> Result<(i64, V)> {
    ensure!(
        p["on"].is_null() != p["onClient"].is_null(),
        "指名先を一つ指定してください"
    );
    let server = p.field(if p["on"].is_null() { "onClient" } else { "on" }, 128)?;
    let target = Target::remote(p["on"].as_str(), p["onClient"].as_str());
    let bot = p
        .s("target")
        .strip_prefix("bot:")
        .context("指名したボットを指定してください")?;
    let host = servers::lookup(db, server)?;
    let current = db.chat(c.s("id"))?;
    db.ready(&current)?;
    ensure!(
        p["_mailActor"] == store::hash(current.s("token"))
            && current.n("pid") > 0
            && !current.s("token").is_empty()
            && !has_credential(&current, p.s("subject"))
            && !has_credential(&current, p.s("body"))
            && !context::github_chat(db, c.s("id"))?
            && provider::settings(&current, &db.bot(current.s("bot"))?, &V::Null)["permission"]
                != "read"
            && [
                "item",
                "files",
                "destinationChat",
                "payload",
                "threadId",
                "replyTo",
                "interrupt"
            ]
            .iter()
            .all(|key| p[*key].is_null()),
        "この会話から別の実行先には送れません"
    );
    let rows = db.rows(
        "SELECT * FROM messages WHERE chat=? AND delivery='running' LIMIT 2",
        [c.s("id")],
    )?;
    ensure!(
        rows.len() == 1
            && rows[0].n("id") > current.n("stopped")
            && !rows[0].yes("manual_stop")
            && !db.has(
                "SELECT 1 FROM turn_inputs WHERE opener=?1
                UNION ALL SELECT 1 FROM queue_live_turns WHERE message=?1 AND state IN ('pending','confirmed','unknown')",
                [rows[0].n("id")],
            )?
            && p.get("_mentionMessage")
                .is_none_or(|id| *id == rows[0]["id"]),
        "現在の発言で本人が指名したボットにだけ送信できます"
    );
    let pick = selected(&current, &rows[0], &host, bot, p.s("type"), &target)
        .context("現在の発言で本人が指名したボットにだけ送信できます")?;
    if matches!(target, Target::Client(_)) {
        let pair = &pick["pair"];
        ensure!(
            client_pair(
                &servers::identity(db)?,
                server,
                pair.s("clientChat"),
                pair.s("returnBinding")
            )
            .as_ref()
                == Some(pair),
            "端末の指名を確認してください"
        );
    }
    Ok((rows[0].n("id"), pick))
}

#[cfg(test)]
pub fn sending(db: &Store, c: &V, p: &V) -> Result<i64> {
    Ok(authorized(db, c, p)?.0)
}
