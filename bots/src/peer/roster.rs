use super::*;
use std::collections::{HashMap, HashSet};

pub fn address(member: &V) -> String {
    format!("remote:{}:{}", member.s("environmentId"), member.s("botId"))
}

pub fn members(db: &Store, room: &str) -> Result<Vec<V>> {
    db.rows(
        "SELECT member FROM peer_seats WHERE room=? ORDER BY seat",
        [room],
    )?
    .into_iter()
    .map(|r| Ok(serde_json::from_str(r.s("member"))?))
    .collect()
}

// Resolve only new seats, outside the transaction. An offline member can be kept or removed.
pub fn prepare(db: &Store, p: &V) -> Result<V> {
    let requests = p["remoteBots"]
        .as_array()
        .context("別のサーバーのメンバーを確認してください")?;
    ensure!(requests.len() <= 31, "グループは32体までです");
    let saved = members(db, p.s("room"))?;
    let mut machines = HashMap::new();
    let mut seen = HashSet::new();
    let mut roster = vec![];
    for pick in requests {
        let env = pick.field("environmentId", 64)?;
        let id = pick.field("botId", 128)?;
        let key = address(pick);
        ensure!(seen.insert(key.clone()), "同じボットを2回選べません");
        if let Some(old) = saved.iter().find(|m| address(m) == key) {
            roster.push(old.clone());
            continue;
        }
        if !machines.contains_key(env) {
            let host = servers::lookup(db, env)?;
            let catalog = servers::send(&host, "peer.roster", json!({}))?;
            machines.insert(env, (host, catalog));
        }
        let (host, catalog) = &machines[env];
        let mut member = catalog["bots"]
            .as_array()
            .context("接続先の Pod を更新してください")?
            .iter()
            .find(|m| m["botId"] == id)
            .context("接続先にボットが見つかりません")?
            .clone();
        ensure!(
            pick.s("chatSessionId").is_empty() || pick["chatSessionId"] == member["chatSessionId"],
            "ホームチャットが変わりました。選び直してください"
        );
        member["environmentId"] = json!(env);
        member["computer"] = host["name"].clone();
        roster.push(member);
    }
    let mut args = p.clone();
    args["remoteBots"] = json!(roster);
    Ok(args)
}

pub fn edit(db: &Store, id: &str, local: &[String], p: &V, parent: Option<&str>) -> Result<Vec<V>> {
    let previous = members(db, id)?;
    let mut roster = if let Some(main) = parent {
        members(db, main)?
    } else if let Some(v) = p["remoteBots"].as_array() {
        v.clone()
    } else {
        previous.clone()
    };
    ensure!(local.len() + roster.len() <= 32, "グループは32体までです");
    if roster.is_empty() && previous.is_empty() {
        return Ok(roster);
    }
    ensure!(
        !local.is_empty(),
        "このコンピューターのボットを1体以上選んでください"
    );
    let mut names = HashSet::new();
    for bid in local {
        let name = db.bot(bid)?["name"].clone();
        ensure!(
            names.insert(mentions::fold(name.as_str().unwrap_or_default())),
            "同じ名前のボットがいます。名前を変更してください"
        );
    }
    let after = db
        .one(
            "SELECT ifnull(max(sequence),0) AS n FROM room_order WHERE room=?",
            [id],
        )?
        .n("n");
    for m in &mut roster {
        ensure!(
            names.insert(mentions::fold(m.s("name"))),
            "同じ名前のボットがいます。名前を変更してください"
        );
        let key = address(m);
        if let Some(old) = previous.iter().find(|b| address(b) == key) {
            *m = old.clone();
        } else {
            if parent.is_none() {
                servers::lookup(db, m.field("environmentId", 64)?)?;
            }
            m.field("chatSessionId", 128)?;
            m["joinedAfter"] = json!(after);
        }
    }
    db.exec("DELETE FROM peer_seats WHERE room=?", [id])?;
    for (i, m) in roster.iter().enumerate() {
        db.exec(
            "INSERT INTO peer_seats(room,seat,address,member) VALUES(?,?,?,?)",
            params![id, i, address(m), m],
        )?;
    }
    Ok(roster)
}

pub fn annotate(db: &Store, rows: &mut V) -> Result<()> {
    for room in rows.as_array_mut().into_iter().flatten() {
        let remote = members(db, room.s("id"))?;
        if !remote.is_empty() {
            room["remoteMembers"] = json!(remote);
        }
    }
    Ok(())
}
