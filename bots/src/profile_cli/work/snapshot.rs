//! A read-only Codex sandbox may have no access to hc's local socket.
//! Its supervisor can export just the same verified, projected list while
//! this turn is active. No write operation or alternate selector uses it.
use super::*;

pub(super) fn live(db: &Store, p: &V, claim: Option<&str>) -> Result<V> {
    let out = call_local(db, "bots.work.list", p.clone(), claim)?;
    projected(db, p.s("botId"), out)
}

fn projected(db: &Store, bot: &str, mut out: V) -> Result<V> {
    remote_items(db, bot, &mut out)?;
    for w in out["workspaces"].as_array_mut().into_iter().flatten() {
        *w = json!({"id":w["id"],"name":w["name"],"agent":if w.yes("closed"){V::Null}else{w["agent"].clone()}});
    }
    Ok(out)
}

pub(crate) fn publish(db: &Store, c: &V, mid: i64, dir: &Path, token: &str) -> Result<()> {
    let actor = profile_cli::caller(db, token)?;
    ensure!(
        actor["id"] == c["id"] && actor["bot"] == c["bot"],
        "会話が変わりました"
    );
    check_background(db, "bots.work.list", c.s("id"))?;
    let bot = c.s("bot");
    let mut data = db.tx(false, || {
        projected(db, bot, chats::work_projection(db, bot, false, false)?)
    })?;
    data["asOf"] = json!(now());
    let body = json!({"message":mid,"bot":c["bot"],"chat":c["id"],"work":data}).to_string();
    ensure!(body.len() <= 8 * 1024 * 1024, "一覧が大きすぎます");
    atomic(&dir.join("work.json"), &body)
}

pub(super) fn fallback(
    db: &Store,
    p: &V,
    claim: Option<&str>,
    err: &anyhow::Error,
) -> Option<Result<V>> {
    let claim = claim?;
    let detail = err.to_string();
    let error: V = serde_json::from_str(detail.strip_prefix("hc get ")?).ok()?;
    if error["error"]["kind"] != "unavailable" {
        return None;
    }
    let directory = fs::read_to_string(turns::route(&db.root, claim)).ok()?;
    let directory = Path::new(&directory);
    if directory.is_symlink() || !directory.file_name()?.to_str()?.starts_with(".herdr-turn-") {
        return None;
    }
    let file = platform::read_regular(&directory.join("work.json"), true).ok()?;
    let saved: V = serde_json::from_reader(file.take(8 * 1024 * 1024)).ok()?;
    Some(read(db, p, claim, &saved))
}

fn read(db: &Store, p: &V, claim: &str, saved: &V) -> Result<V> {
    let c = db.chat(saved.field("chat", 128)?)?;
    db.ready(&c)?;
    ensure!(
        arguments::session_claim(&c).as_deref() == Some(claim)
            && c["agent"] == "codex"
            && matches!(c.s("kind"), "home" | "chat")
            && c["room"].is_null()
            && c.n("pid") > 0
            && c["bot"] == saved["bot"]
            && p["botId"] == c["bot"]
            && db.has(
                "SELECT 1 FROM provider_turns t JOIN messages m ON m.id=t.message
            WHERE t.message=? AND t.chat=? AND m.chat=t.chat AND t.generation=? AND t.pid=?
            AND t.released IS NULL AND m.delivery='running'",
                params![saved["message"], c["id"], c["token"], c["pid"]]
            )?,
        "実行中の本人のターンでのみ一覧を確認できます"
    );
    check_background(db, "bots.work.list", c.s("id"))?;
    Ok(saved["work"].clone())
}

#[test]
fn only_the_current_private_turn_can_read_its_projection() -> Result<()> {
    let root = env::temp_dir().join(uid());
    let db = Store::open(&root)?;
    let made = db.call("bot.save", &json!({"name":"Read","agent":"codex"}))?;
    let id = made.s("chat");
    db.exec("UPDATE chats SET pid=123,token='g' WHERE id=?", [id])?;
    let c = db.chat(id)?;
    let claim = arguments::session_claim(&c).unwrap();
    let mid = db.add(id, "owner", "test", true, &V::Null)?;
    db.exec("UPDATE messages SET delivery='running' WHERE id=?", [mid])?;
    db.exec(
        "INSERT INTO provider_turns(message,chat,generation,host,pid,session,guard,settings)
        VALUES (?,?,'g','test',123,'test','test','{}')",
        params![mid, id],
    )?;
    let saved = json!({"message":mid,"bot":c["bot"],"chat":id,"work":{"items":[]}});
    let p = json!({"botId":c["bot"]});
    assert_eq!(read(&db, &p, &claim, &saved)?, saved["work"]);
    assert!(read(&db, &p, "wrong", &saved).is_err());
    assert!(read(&db, &json!({"botId":"other"}), &claim, &saved).is_err());
    db.exec(
        "UPDATE provider_turns SET released=1 WHERE message=?",
        [mid],
    )?;
    assert!(read(&db, &p, &claim, &saved).is_err());
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
