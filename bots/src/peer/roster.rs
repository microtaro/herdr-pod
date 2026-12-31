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
#[cfg(test)]
pub fn prepare(db: &Store, p: &V) -> Result<V> {
    prepare_for(db, p, true)
}

pub fn prepare_for(db: &Store, p: &V, editing: bool) -> Result<V> {
    let requests = p["remoteBots"]
        .as_array()
        .context("別のサーバーのメンバーを確認してください")?;
    ensure!(requests.len() <= 31, "ほかの実行先のメンバーは31体までです");
    let saved = if editing { members(db, p.s("room"))? } else { vec![] };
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
            let catalog = servers::send(&host, "peer.roster", json!({"includeWithoutHome":true})).map_err(|error| {
                let message = format!("{error:#}");
                let host = host.s("name");
                if message.contains("サーバー操作を確認") || message.contains("この操作は手元のホストで") {
                    anyhow!("{host} の Pod はグループからの質問に対応していません。更新してください")
                } else {
                    anyhow!("{host} の名簿を確認できませんでした。{message}")
                }
            })?;
            ensure!(catalog["questionProtocol"].is_null() || catalog["questionProtocol"] == 1,
                "{} の Pod はグループからの質問に対応していません。更新してください", host.s("name"));
            ensure!(catalog["botsEnabled"] != false, "{} の Bots はオフです", host.s("name"));
            machines.insert(env, (host, catalog));
        }
        let (host, catalog) = &machines[env];
        if !pick["expectedRoot"].is_null() || !pick["expectedEnvironment"].is_null() {
            ensure!(pick["expectedRoot"] == catalog["root"] && pick["expectedEnvironment"] == catalog["environmentId"],
                "{} の接続先または保存先が変更されました。もう一度開いてください", host.s("name"));
        }
        let mut member = catalog["bots"]
            .as_array()
            .with_context(|| format!("{} の Pod はグループからの質問に対応していません。更新してください", host.s("name")))?
            .iter()
            .find(|m| m["botId"] == id)
            .with_context(|| format!("{} に対象のボットが見つかりません", host.s("name")))?
            .clone();
        ensure!(!member.s("chatSessionId").is_empty(),
            "{} と一度チャットを開いてから追加してください", member.s("name"));
        ensure!(
            pick.s("chatSessionId").is_empty() || pick["chatSessionId"] == member["chatSessionId"],
            "ホームチャットが変わりました。選び直してください"
        );
        ensure!(catalog["environmentId"]==env && !catalog.s("root").is_empty(),"グループの接続先が変わりました");
        member["binding"]=json!({"route":route(host),"root":catalog["root"]});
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
    ensure!(roster.len() <= 31, "ほかの実行先のメンバーは31体までです");
    if roster.is_empty() {
        if !previous.is_empty() {
            db.exec("DELETE FROM peer_seats WHERE room=?", [id])?;
        }
        return Ok(roster);
    }
    ensure!(
        !local.is_empty(),
        "このコンピューターのボットを1体以上選んでください"
    );
    let mut keys = HashSet::new();
    ensure!(roster.iter().all(|m| keys.insert(address(m))), "同じボットを2回選べません");
    let was_local: HashSet<_> = db.rows("SELECT bot FROM chats WHERE room=? AND closed=0", [id])?
        .into_iter().map(|row| row.s("bot").to_owned()).collect();
    let mut names = Vec::new();
    for bid in local {
        names.push((mentions::fold(db.bot(bid)?.s("name")), !was_local.contains(bid)));
    }
    let after = db
        .one(
            "SELECT last AS n FROM room_last_sequence WHERE room=?",
            [id],
        )?
        .n("n");
    for m in &mut roster {
        let key = address(m);
        if let Some(old) = previous.iter().find(|b| address(b) == key) {
            *m = old.clone();
        } else {
            if parent.is_none() {
                let host = servers::lookup(db, m.field("environmentId", 64)?)?;
                ensure!(m["binding"].is_null() || m["binding"]["route"]==route(&host), "登録先が変更されました");
            }
            m.field("chatSessionId", 128)?;
            if parent.is_none() { m["joinedAfter"] = json!(after); }
        }
        names.push((mentions::fold(m.s("name")), !previous.iter().any(|old| address(old) == key)));
    }
    if parent.is_none() {
        for (index, (name, joining)) in names.iter().enumerate() {
            ensure!(!joining || !names.iter().enumerate().any(|(at, (other, other_joining))|
                at != index && (at < index || !other_joining) && name == other),
                "同じ名前のボットがいます。名前を変更してください");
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

pub(super) fn route(host:&V)->String {
    store::hash(&json!([host["environmentId"],host["core"],host["cli"],host["created"]]).to_string())
}
pub(crate) fn public(mut member:V)->V {
    if let Some(obj)=member.as_object_mut(){obj.remove("binding");}
    member
}
pub(crate) fn published(db:&Store,room:&str)->Result<V>{
    Ok(V::Array(members(db,room)?.into_iter().map(public).collect()))
}
pub fn annotate(db: &Store, rows: &mut V) -> Result<()> {
    for room in rows.as_array_mut().into_iter().flatten() {
        if room["main"].is_null() && !db.has("SELECT 1 FROM chats WHERE room=? AND closed=0", [room.s("id")])? {
            room["empty"]=json!(true);
        }
        room["remoteMembers"] = published(db,room.s("id"))?;
    }
    Ok(())
}
