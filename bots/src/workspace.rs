//! A Space stays in Herdr. The worktree and its existing terminals stay live;
//! only its place in the Bots tree and the coordinator responsible for it move.
use super::*;

pub fn take(
    db: &Store,
    cid: &str,
    cwd: &Path,
    goal: &str,
    mid: i64,
    p: &V,
    fx: &mut Effects,
) -> Result<()> {
    let space = p["space"].as_str().filter(|s| !s.is_empty());
    if let Some(space) = space {
        ensure!(
            space.len() <= 128
                && space
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "ローカルのスペースを選んでください"
        );
    }
    let owners=db.rows("SELECT w.*,c.bot,c.kind,c.closed,c.session,c.launch,c.stopped FROM workspaces w JOIN chats c ON c.id=w.chat WHERE w.folder=? OR w.space=?",params![cwd,space])?;
    ensure!(
        owners.len() <= 1,
        "同じ場所の引継ぎが複数あります。先に解除してください"
    );
    let previous = owners.first();
    if let Some(old) = previous {
        let id = old.s("chat");
        ensure!(
            old["folder"] == json!(cwd)
                && old["chat"] == p["from"]
                && old["created"] == p["fromStamp"]
                && old["previous"].is_null(),
            "すでに担当がいます。現在の担当を確認してから移してください"
        );
        ensure!(
            db.chat(cid)?["bot"] != old["bot"],
            "同じボットがすでに担当しています"
        );
        ensure!(
            !db.has(
                "SELECT 1 FROM messages WHERE chat=?1 AND delivery IN ('running','queued','held')
            UNION ALL SELECT 1 FROM items WHERE chat=?1 AND state NOT IN ('done','canceled')
            UNION ALL SELECT 1 FROM questions WHERE origin=?1 AND answer IS NULL AND canceled=0
            UNION ALL SELECT 1 FROM schedules WHERE chat=?1 AND enabled=1
            UNION ALL SELECT 1 FROM chats WHERE parent=?1 AND closed=0",
                [id]
            )?,
            "先に担当の未完了の仕事、予定や実行を確認してください"
        );
        let c = db.chat(id)?;
        if c["address"].is_string() {
            rooms::stop(db, &c, fx)?;
        }
        db.exec("UPDATE chats SET closed=CASE WHEN kind='home' THEN 0 ELSE 1 END,cwd=(SELECT home FROM bots WHERE id=chats.bot),session=NULL,launch=?,stopped=? WHERE id=?",params![mid,mid,id])?;
        db.exec("DELETE FROM workspaces WHERE chat=?", [id])?;
    } else {
        ensure!(p.s("from").is_empty(), "作業場所の担当が変わりました");
    }
    let prev = previous.filter(|_| space.is_some()).map(V::to_string);
    db.exec("INSERT INTO workspaces(chat,folder,goal,created,space,handoff,previous,previous_closed) VALUES(?,?,?,?,?,?,?,?)",params![cid,cwd,goal,now(),space,mid,prev,previous.map(|r|r.n("closed"))])?;
    Ok(())
}

// Keep a compare-and-swap guard so a late failure can never undo a newer move.
pub fn settle(db: &Store, r: &V, accepted: bool) -> Result<()> {
    db.tx(true,||{
        let id=r.s("chat");
        let mid=r.n("handoff");
        let Some(w)=db.rows("SELECT * FROM workspaces WHERE chat=? AND handoff=?",params![id,mid])?.pop()else{return Ok(());};
        if accepted||!db.has("SELECT 1 FROM messages WHERE id=? AND delivery='queued'",[mid])?||
            db.has("SELECT 1 FROM messages WHERE chat=? AND id>?",params![id,mid])? {
            db.exec("UPDATE workspaces SET previous=NULL,previous_closed=NULL WHERE chat=?",[id])?;
            return Ok(());
        }
        db.exec("DELETE FROM workspaces WHERE chat=?",[id])?;
        db.exec("DELETE FROM messages WHERE id=?",[mid])?;
        db.exec("DELETE FROM chats WHERE id=?1 AND kind='chat' AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=?1)",[id])?;
        if let Some(raw)=w["previous"].as_str(){
            let old:V=serde_json::from_str(raw)?;
            let c=old.s("chat");
            if db.has("SELECT 1 FROM chats WHERE id=? AND launch=?",params![c,mid])?&&!db.has("SELECT 1 FROM workspaces WHERE chat=?",[c])?{
                db.exec("INSERT INTO workspaces(chat,folder,goal,created,space,handoff) VALUES(?,?,?,?,?,?)",params![c,old["folder"],old["goal"],old["created"],old["space"],old["handoff"]])?;
                db.exec("UPDATE chats SET closed=?,cwd=CASE WHEN kind='home' THEN cwd ELSE ? END,session=?,launch=?,stopped=? WHERE id=?",params![w["previous_closed"],old["folder"],old["session"],old["launch"],old["stopped"],c])?;
            }
        }
        Ok(())
    })?;
    db.signal()
}
pub fn context(db: &Store, c: &V) -> Result<Vec<V>> {
    let mut spaces=db.rows("SELECT w.folder,w.goal,w.space FROM workspaces w JOIN chats owner ON owner.id=w.chat WHERE w.chat=? OR (?='home' AND owner.bot=?)",params![c["id"],c["kind"],c["bot"]])?;
    for w in &mut spaces {
        if let Some(id) = w["space"].as_str() {
            let label = format!("herdr.space={id}");
            let Ok(v) = runtime::hc(&["ls", "--label", &label]) else {
                continue;
            };
            w["稼働中の担当"] = json!(
                v["terminals"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|t| !t["status"].is_null() && t["agent"] != "herdr-bots")
                    .map(
                        |t| json!({"address":t["address"],"agent":t["agent"],"status":t["status"]})
                    )
                    .take(32)
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(spaces)
}
