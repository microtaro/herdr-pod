//! Only owner commands reach here. Build the same deletion set twice, inside
//! a write transaction on confirmation. Keep ordinary conversations and git worktrees.
use super::*;

pub fn apply(db: &Store, op: &str, p: &V) -> Result<V> {
    let mut moved = None;
    let mut fx = Effects::default();
    let result = db.tx(true, || {
        let scope = match op {
            "bots.delete" => "bot",
            "bots.groups.delete" => "group",
            _ => {
                let names = ["all", "tasks", "messages"].into_iter().filter(|k| p.yes(k) || p["scope"] == *k).collect::<Vec<_>>();
                ensure!(names.len() == 1, "リセット範囲を一つ指定してください");
                names[0]
            }
        };
        if matches!(scope, "bot" | "group") {
            rooms::verify_origin(db, p)?;
        }
        let bot = if scope == "bot" { db.bot(p.field("bot", 100)?)? } else { V::Null };
        let group = if scope == "group" { db.one("SELECT * FROM rooms WHERE id=?", [p.s("room")])? } else { V::Null };
        let tasks = matches!(scope, "all" | "tasks");
        let mail = matches!(scope, "all" | "messages");
        db.conn.execute_batch(
            "
            DROP TABLE IF EXISTS temp.del_retired;
            CREATE TEMP TABLE del_retired(id TEXT PRIMARY KEY);
            DROP TABLE IF EXISTS temp.del_room; DROP TABLE IF EXISTS temp.del_chat;
            DROP TABLE IF EXISTS temp.del_run; DROP TABLE IF EXISTS temp.del_item;
            DROP TABLE IF EXISTS temp.del_msg; DROP TABLE IF EXISTS temp.del_worker;
            DROP TABLE IF EXISTS temp.del_q; DROP TABLE IF EXISTS temp.del_dispatch;
            CREATE TEMP TABLE del_room(id TEXT PRIMARY KEY);
            CREATE TEMP TABLE del_chat(id TEXT PRIMARY KEY);
            CREATE TEMP TABLE del_run(id INTEGER PRIMARY KEY);
            CREATE TEMP TABLE del_item(id INTEGER PRIMARY KEY);
            CREATE TEMP TABLE del_msg(id INTEGER PRIMARY KEY);
            CREATE TEMP TABLE del_worker(id TEXT PRIMARY KEY);
            CREATE TEMP TABLE del_q(id INTEGER PRIMARY KEY);
            CREATE TEMP TABLE del_dispatch(id INTEGER PRIMARY KEY);
        ",
        )?;
        db.exec("INSERT INTO del_room SELECT id FROM rooms WHERE id=?1 OR main=?1", params![group["id"]])?;
        db.exec("INSERT INTO del_chat SELECT id FROM chats WHERE bot=? OR room IN del_room", params![bot["id"]])?;
        db.exec("INSERT INTO del_run SELECT id FROM runs WHERE chat IN del_chat OR ?", [scope == "all"])?;
        db.exec("INSERT INTO del_item SELECT id FROM items WHERE ((chat IN del_chat OR bot=?) AND personal=0) OR (? AND run IS NOT NULL)", params![bot["id"], tasks])?;
        db.exec("INSERT INTO del_msg SELECT id FROM messages WHERE chat IN del_chat OR (? AND (role IN ('notice','peer','answer','failure','outgoing') OR reply_to IN (SELECT id FROM messages WHERE role IN ('peer','answer','failure'))))", [mail])?;
        if scope=="bot" {
            db.exec("INSERT INTO del_retired SELECT id FROM chats WHERE kind='group' AND bot=?",params![bot["id"]])?;
            db.exec("DELETE FROM del_msg WHERE id IN (SELECT m.id FROM messages m JOIN messages post ON post.id=m.root WHERE m.chat IN del_retired AND post.sequence IS NOT NULL AND m.role IN ('owner','copy','agent','answer','failure'))",[])?;
        }
        db.exec("INSERT INTO del_dispatch SELECT id FROM dispatches WHERE ? OR parent IN del_chat OR worker IN del_chat OR item IN del_item OR origin IN del_msg", [tasks])?;
        db.conn.execute_batch(
            "
            INSERT INTO del_worker SELECT id FROM chats WHERE kind='worker' AND id NOT IN del_chat AND
            (item IN del_item OR parent IN del_chat OR id IN (SELECT worker FROM dispatches WHERE id IN del_dispatch));
            INSERT INTO del_q SELECT id FROM questions WHERE item IN del_item OR origin IN del_chat;
        ",
        )?;
        ensure!(
            !db.has("SELECT 1 FROM messages WHERE (chat IN del_chat OR chat IN del_worker OR source IN del_chat OR item IN del_item OR id IN del_msg) AND delivery IN ('queued','running','held')", [])?,
            "対象に進行中の依頼があります。先に停止してください"
        );
        let mut preview = json!({"scope":scope,"name": if scope=="bot"{&bot["name"]}else{&group["name"]}});
        if scope=="bot"{
            ensure!(p["deleteFolder"].is_null()||p["deleteFolder"].is_boolean(),"削除する範囲を指定してください");
            preview["deleteFolder"]=json!(p.yes("deleteFolder"));
            preview["home"]=bot["home"].clone();
            preview["draftChats"]=json!(db.rows("SELECT id,bot FROM chats WHERE bot=? AND room IS NULL ORDER BY id",params![bot["id"]])?);
            preview["draftItems"]=json!(db.rows("SELECT id,bot FROM items WHERE bot=? AND id IN del_item ORDER BY id",params![bot["id"]])?);
            preview["publishedSeats"]=db.one("SELECT count(*) AS n FROM del_retired",[])?["n"].clone();
        }
        let mut target = String::new();
        for (name, key) in [("room", "groups"), ("chat", "chats"), ("run", "runs"), ("item", "items"), ("worker", "detached"), ("msg", "messages"), ("dispatch", "dispatches"), ("q", "questions")] {
            let counts = db.one(&format!("SELECT count(*) AS n,group_concat(id) AS ids FROM (SELECT id FROM del_{name} ORDER BY id)"), [])?;
            preview[key] = counts["n"].clone();
            target.push_str(&format!("{name}={}", counts.s("ids")));
        }
        preview["schedules"] = db.one("SELECT count(*) AS n FROM schedules WHERE chat IN del_chat OR item IN del_item", [])?["n"].clone();
        let owned_jobs=if scope=="bot"{
            let jobs=db.rows("SELECT id,version FROM schedules WHERE chat IN del_chat AND kind='normal'
                AND json_valid(definition) AND json_extract(definition,'$.bot.botId')=? ORDER BY id",params![bot["id"]])?;
            target.push_str(&json!(jobs).to_string());
            jobs
        }else{vec![]};
        let rev = fs::read_to_string(db.root.join("updates/revision")).unwrap_or_default();
        let qualified = format!("{op}|{preview}|{}|{target}|{rev}", bot["id"]);
        let key = if matches!(scope, "bot" | "group") {
            let origin = json!([servers::identity(db)?, db.root]);
            hash(&format!("{qualified}|{origin}"))
        } else {
            hash(&qualified)
        };
        if p.s("confirm").is_empty() {
            preview["confirm"] = json!(key);
            if op=="orchestration.reset"{mail::commit(db,p,&mut preview)?;}
            return Ok(preview);
        }
        ensure!(key == p["confirm"], "件数または記録が変わりました。もう一度確認してください");
        fx.stop = db.rows("SELECT * FROM chats WHERE id IN del_chat AND address IS NOT NULL", [])?;
        if scope=="bot" && let Err(error)=db.exec(
            "INSERT OR IGNORE INTO settings(name,value)
             SELECT 'work.closed/'||id,json_object('reason','bot_gone','at',?1) FROM del_dispatch",[now()]) {
            eprintln!("削除したボットの仕事を整理できません　{error:#}");
        }
        if scope=="bot"{
            // Verify the chosen directory first, then retire the Bot's plans
            // before a group seat loses its owner. Roll back on any failure.
            if p.yes("deleteFolder") {
                let home=PathBuf::from(bot.s("home"));
                homes::check(&bot)?;
                ensure!(home.resolved()?==home && home.parent()==Some(db.root.join("bots").as_path()),
                    "専用ホームの保存先を確認してください");
            }
            for job in &owned_jobs {
                ensure!(db.exec("DELETE FROM schedules WHERE id=? AND version=? AND chat IN del_chat",
                    params![job["id"],job["version"]])?==1,"予定が更新されました。削除対象を確認してください");
            }
            db.exec("DELETE FROM settings WHERE name IN (SELECT 'chat.background/'||id FROM del_chat UNION ALL SELECT 'chat.work/'||id FROM del_chat UNION ALL SELECT 'chat.goal-stop/'||id FROM del_chat UNION ALL SELECT 'chat.goal-held/'||id FROM del_chat)",[])?;
            // Keep immutable owner history under its existing UID. del_item
            // still drives the cleanup of live mail, links, questions and jobs.
            db.exec("UPDATE item_identity SET retired_bot=? WHERE item IN del_item",params![bot["id"]])?;
            db.exec("UPDATE items SET state='canceled',reason='Bot deleted',question_event=NULL,
                snoozed=0,updated=max(updated+1,?),revision=revision+1 WHERE id IN del_item AND state NOT IN ('done','canceled')",[now()])?;
            for row in db.rows("SELECT id FROM chats WHERE id IN del_retired AND closed=0",[])? {
                group::record::freeze(db,row.s("id"))?;
            }
            db.exec("UPDATE rooms SET revision=revision+1,mode=CASE WHEN mode=? THEN 'mention' ELSE mode END WHERE id IN (SELECT room FROM chats WHERE id IN del_retired AND closed=0)",params![bot["id"]])?;
            db.exec("UPDATE chats SET former_bot=bot,former_name=?,bot=NULL,closed=1,stopped=1,session=NULL,token=NULL,address=NULL,pid=NULL,retry_at=NULL,retry_message=NULL,cwd='',seen=coalesce((SELECT max(id) FROM messages WHERE chat=chats.id),0) WHERE id IN del_retired",params![bot["name"]])?;
            db.exec("DELETE FROM settings WHERE name IN (SELECT 'bot.kickoff/'||id FROM del_chat)",[])?;
            db.exec("DELETE FROM continuations WHERE chat IN del_retired",[])?;
            db.exec("DELETE FROM workspaces WHERE chat IN del_retired",[])?;
        }
        db.exec("DELETE FROM settings WHERE name IN (SELECT 'chat.project/'||id FROM del_chat)",[])?;
        db.exec("DELETE FROM settings WHERE name IN (SELECT 'worker.transcript/'||id FROM del_chat UNION ALL SELECT 'worker.transcript/'||id FROM del_worker)",[])?;
        let watermark=db.one("SELECT coalesce(max(seq),0) AS seq FROM removed_work",[])?.n("seq");
        db.conn.execute_batch(include_str!("../cleanup.sql"))?;
        if scope=="all" {
            db.exec("DELETE FROM mailbox_runs",[])?;
            db.exec("INSERT INTO mailbox_runs VALUES('run_legacy_local',?)",[now()])?;
        }
        db.exec("UPDATE removed_work SET record=json_set(record,'$.deps',json(t.deps),'$.createdAt',t.created,'$.status',t.status) FROM reset_tasks t
            WHERE seq>? AND kind='task' AND entity=CAST(t.id AS TEXT)",[watermark])?;
        if tasks{
            db.exec("DELETE FROM coordinator_runs WHERE plan IS NULL",[])?;
            db.exec("DELETE FROM worker_pages",[])?;
            db.exec("DELETE FROM legacy_receipts",[])?;
        }
        if scope=="tasks"{
            let mut summary=db.one("SELECT count(DISTINCT run) AS runs, count(*) FILTER(WHERE kind='task') AS tasks,
                count(*) FILTER(WHERE kind='dispatch') AS dispatches,count(DISTINCT entity) FILTER(WHERE kind='worker') AS workers,
                count(DISTINCT entity) FILTER(WHERE kind='worker' AND active=1) AS possiblyRunning
                FROM removed_work WHERE seq>?",[watermark])?;
            summary["runIds"]=json!(db.rows("SELECT DISTINCT CAST(run AS TEXT) AS id FROM removed_work WHERE seq>? ORDER BY run",[watermark])?.iter().map(|v|v.s("id")).collect::<Vec<_>>());
            preview["removed"]=summary;
        }
        if scope=="all"{
            db.exec("DELETE FROM removed_work",[])?;
        }
        if tasks {
            db.exec("DELETE FROM gates", [])?;
            db.exec("UPDATE messages SET outcome=CASE WHEN purpose='question' THEN 'closed' ELSE 'stopped' END WHERE role='peer' AND outcome=''", [])?;
        }
        if scope == "bot" {
            let id = bot.s("id");
            db.exec("DELETE FROM settings WHERE name IN ('tidy.firstFrom/'||?1,'tidy.through/'||?1,'tidy.offeredAt/'||?1,'bot.project/'||?1)",[id])?;
            db.exec("DELETE FROM revisions WHERE bot=?", [id])?;
            db.exec("DELETE FROM suggestions WHERE bot=?", [id])?;
            connectors::forget(db, id)?;
            mcp::forget(db,&bot)?;
            db.exec("DELETE FROM bots WHERE id=?", [id])?;
            if !p.yes("deleteFolder"){preview["retainedFolder"]=bot["home"].clone();}
        }
        preview["deleted"]=json!(matches!(scope,"group"|"bot"));
        if (scope=="bot"&&p.yes("deleteFolder")) || (scope=="group"&&group["main"].is_null()&&group["home"].is_string()){
            // The existing owner confirmation covers the chosen directory.
            // Keep recovery outside the active homes and never follow a link.
            let home=PathBuf::from(if scope=="bot"{homes::check(&bot)?;bot.s("home")}else{group.s("home")});
            let shared = scope=="group" && db.has("SELECT 1 FROM rooms WHERE home=?1
                UNION ALL SELECT 1 FROM bots WHERE home=?1
                UNION ALL SELECT 1 FROM chats WHERE cwd=?1
                UNION ALL SELECT 1 FROM workspaces WHERE folder=?1", params![home])?;
            if shared {
                preview["retainedFolder"]=json!(home);
                preview["warnings"]=json!(["別の会話や作業場所が参照しているためフォルダーを残しました。"]);
            } else {
            ensure!(home.resolved()?==home,"削除対象の保存先が違います");
            ensure!(home.parent()==Some(db.root.join("bots").as_path()), "専用ホームの保存先を確認してください");
            let trash = db.root.join("trash");
            ensure!(!trash.is_symlink(), "退避先を確認してください");
            fs::create_dir_all(&trash)?;
            let dst = trash.join(uid());
            fs::rename(&home, &dst)?;
            preview["backup"] = json!(dst);
            moved = Some((home, dst));
            }
        }
        mail::requests::reconcile(db,&mut fx)?;
        ensure!(!db.has("PRAGMA foreign_key_check", [])?, "記録に参照が残っています");
        preview["applied"] = json!(true);
        if op=="orchestration.reset"{mail::commit(db,p,&mut preview)?;}
        Ok(preview)
    });
    if result.is_err()
        && let Some((old, new)) = moved
    {
        fs::rename(new, old)?;
    }
    let mut result = result?;
    if result.yes("applied") {
        let errors = if matches!(op,"bots.groups.delete"|"bots.delete") {
            let errors = runtime::flush(db, fx);
            if let Err(error) = db.signal() {
                result["warnings"] = json!([format!("削除済みですが、更新を通知できませんでした。{error:#}")]);
            }
            errors
        } else {
            db.signal()?;
            runtime::flush(db, fx)
        };
        if !errors.is_empty() {
            result["errors"] = json!(errors);
        }
    }
    Ok(result)
}
