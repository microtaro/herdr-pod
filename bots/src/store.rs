use super::*;
pub(super) mod changes;
const CHAT_ROWS:&str="SELECT c.*, (SELECT placement FROM dispatches WHERE worker=c.id ORDER BY id DESC LIMIT 1) AS workerPlacement, (SELECT due FROM continuations WHERE chat=c.id) AS resume_at, (SELECT MAX(id) FROM messages WHERE chat=c.id) AS latest,
 (SELECT value FROM settings WHERE name='chat.permission/'||c.id) AS permission_choice,
 (SELECT value FROM settings WHERE name='chat.speed/'||c.id) AS service_tier,
 (SELECT created FROM messages WHERE chat=c.id ORDER BY id DESC LIMIT 1) AS latest_at,
 (SELECT CASE WHEN manual_stop=1 AND delivery='failed' THEN 'stopped' ELSE delivery END FROM messages WHERE chat=c.id AND delivery!='saved' ORDER BY id DESC LIMIT 1) AS last_delivery,
 (SELECT CASE WHEN m.delivery IN ('sent','failed') AND m.manual_stop=0 AND m.purpose NOT IN ('look','tidy','checkback','remote','question')
             AND (m.delivery='failed' OR (
                m.role!='report' AND (c.kind!='worker' OR NOT EXISTS(
                    SELECT 1 FROM dispatches d WHERE d.worker=c.id AND d.state IN ('running','waiting')))))
             AND (m.delivery='failed' OR coalesce(m.error,'')='')
             THEN m.id || ':' || CASE WHEN m.role='automation' THEN 'automation' ELSE c.kind END END
   FROM messages m WHERE m.chat=c.id AND m.delivery!='saved' ORDER BY m.id DESC LIMIT 1) AS result_key,
 (SELECT COUNT(*) FROM messages WHERE chat=c.id AND id>c.seen AND role IN ('agent','peer','report','answer','failure')) + (SELECT count(*) FROM peer_questions q JOIN messages pm ON pm.id=q.post WHERE q.unread=1 AND pm.chat=c.id) AS unread,
 (SELECT COUNT(*) FROM messages WHERE chat=c.id AND delivery='running') AS running,
 (SELECT COUNT(*) FROM messages WHERE chat=c.id AND delivery='queued') AS queued FROM chats c";
const PENDING_ROWS: &str = "SELECT id,chat,source,root,item,body,purpose,created,delivery FROM messages WHERE role='peer' AND outcome='' AND delivery IN ('running','queued','sent','saved') ORDER BY id DESC LIMIT 100";
use sha2::{Digest, Sha256};
pub struct Store {
    pub conn: Connection,
    // Only directories newly reserved by this write transaction are disposable.
    reserved: std::cell::RefCell<Vec<PathBuf>>,
    // The actual Run binding is filled in after insertion, before commit.
    pending_mail: std::cell::Cell<Option<i64>>,
    pub root: PathBuf,
    pub group_delivery: Option<rpc::GroupDelivery>,
    pub mail_wake: Option<std::sync::mpsc::Receiver<()>>,
}
#[derive(Default)]
pub struct Effects {
    pub wake: Vec<String>,
    pub stop: Vec<V>,
    pub launch: Vec<i64>,
}
#[test]
fn lan_address_migration() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA foreign_keys=OFF;BEGIN IMMEDIATE;")?;
    for script in &Store::MIGRATIONS[..63] {
        db.execute_batch(script)?;
    }
    db.execute_batch(
        "INSERT INTO lan_config VALUES(1,1,'','own');
         INSERT INTO lan_contacts VALUES('peer','key','同僚','',1,42,NULL);
         INSERT INTO lan_mail VALUES(7,'peer','in',1,'','受信文','unread',12,NULL);
         INSERT INTO lan_mail VALUES(9,'peer','out',0,'in','手書き','queued',16,NULL);",
    )?;
    db.execute_batch(Store::MIGRATIONS[63])?;
    let check = |sql: &str| db.prepare(sql)?.exists([]);
    assert!(check(
        "SELECT 1 FROM lan_contacts WHERE name='同僚' AND enabled=1 AND last_ok=42 AND roster IS NULL"
    )?);
    assert!(!check("SELECT 1 FROM lan_shares")?);
    assert!(!check(
        "SELECT 1 FROM lan_mail WHERE recipient IS NOT NULL OR decision IS NOT NULL OR report<>0"
    )?);
    assert!(check(
        "SELECT 1 FROM lan_mail WHERE seq=7 AND body='受信文' AND state='unread'"
    )?);
    assert!(check(
        "SELECT 1 FROM lan_mail WHERE seq=9 AND body='手書き' AND reply='in' AND state='queued'"
    )?);
    assert!(!check("PRAGMA foreign_key_check")?);
    db.execute_batch("COMMIT;")?;
    Ok(())
}

#[test]
fn retry_migration() -> Result<()> {
    let db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA foreign_keys=OFF;BEGIN IMMEDIATE;")?;
    for script in &Store::MIGRATIONS[..62] {
        db.execute_batch(script)?;
    }
    db.execute_batch(
        r#"
        INSERT INTO executions(id,job,created,scheduled_for,spec,rerun_of) VALUES
          (2,1,11,9,'{"timezone":"Asia/Tokyo"}',NULL),
          (3,2,12,NULL,NULL,NULL),
          (4,1,13,NULL,'{"timezone":"UTC"}',2),
          (5,1,14,NULL,'{"timezone":"UTC"}',4);
    "#,
    )?;
    db.execute_batch(Store::MIGRATIONS[62])?;
    let row = |id: i64| -> Result<(i64, Option<i64>, Option<i64>, Option<String>)> {
        Ok(db.query_row(
            "SELECT run_number,rerun_root,scheduled_for,scheduled_zone FROM executions WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?)
    };
    assert_eq!(row(3)?, (1, None, None, None));
    assert_eq!(row(5)?, (3, Some(2), Some(9), Some("Asia/Tokyo".into())));
    // Pruning an intermediate run must never reuse the previous title.
    db.execute_batch(
        "DELETE FROM executions WHERE id=4;INSERT INTO executions(id,job,created) VALUES(6,1,20);",
    )?;
    assert_eq!(row(6)?.0, 4);
    assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
    db.execute_batch("COMMIT;")?;
    Ok(())
}

impl Store {
    const MIGRATIONS: &'static [&'static str] = &[
        include_str!("../schema.sql"),
        include_str!("../v2.sql"),
        include_str!("../v3.sql"),
        include_str!("../v4.sql"),
        include_str!("../v5.sql"),
        include_str!("../v6.sql"),
        include_str!("../v7.sql"),
        include_str!("../v8.sql"),
        include_str!("../v9.sql"),
        include_str!("../v10.sql"),
        include_str!("../v11.sql"),
        include_str!("../v12.sql"),
        include_str!("../v13.sql"),
        include_str!("../v14.sql"),
        include_str!("../v15.sql"),
        include_str!("../v16.sql"),
        include_str!("../v17.sql"),
        include_str!("../v18.sql"),
        include_str!("../v19.sql"),
        include_str!("../v20.sql"),
        include_str!("../v21.sql"),
        include_str!("../v22.sql"),
        include_str!("../v23.sql"),
        include_str!("../v24.sql"),
        include_str!("../v25.sql"),
        include_str!("../v26.sql"),
        include_str!("../v27.sql"),
        include_str!("../v28.sql"),
        include_str!("../v29.sql"),
        include_str!("../v30.sql"),
        include_str!("../v31.sql"),
        include_str!("../v32.sql"),
        include_str!("../v33.sql"),
        include_str!("../v34.sql"),
        include_str!("../v35.sql"),
        include_str!("../v36.sql"),
        include_str!("../v37.sql"),
        include_str!("../v38.sql"),
        include_str!("../v39.sql"),
        include_str!("../v40.sql"),
        include_str!("../v41.sql"),
        include_str!("../v42.sql"),
        include_str!("../v43.sql"),
        include_str!("../v44.sql"),
        include_str!("../v45.sql"),
        include_str!("../v46.sql"),
        include_str!("../v47.sql"),
        include_str!("../v48.sql"),
        include_str!("../v49.sql"),
        include_str!("../v50.sql"),
        include_str!("../v51.sql"),
        include_str!("../v52.sql"),
        include_str!("../v53.sql"),
        include_str!("../v54.sql"),
        include_str!("../v55.sql"),
        include_str!("../v56.sql"),
        include_str!("../v57.sql"),
        include_str!("../v58.sql"),
        include_str!("../v59.sql"),
        include_str!("../v60.sql"),
        include_str!("../v61.sql"),
        include_str!("../v62.sql"),
        include_str!("../v63.sql"),
        include_str!("../v64.sql"),
    ];
    pub fn open(path: &Path) -> Result<Self> {
        fs::create_dir_all(path.join("updates"))?;
        let root = path.resolved()?;
        let conn = Connection::open(root.join("bots.sqlite"))?;
        conn.busy_timeout(Duration::from_secs(8))?;
        conn.execute_batch("PRAGMA foreign_keys=ON;PRAGMA synchronous=NORMAL;")?;
        let scripts = Self::MIGRATIONS;
        let version = || {
            conn.query_row("PRAGMA user_version", [], |r| {
                r.get::<_, i64>(0).map(|x| x as usize)
            })
        };
        // Switching SQLite into WAL mode cannot rely on busy_timeout when two
        // first openers try to upgrade a read lock. Serialize only upgrades.
        let current = version()?;
        let _upgrade = if current < scripts.len() {
            Some(runtime::lock_path(&root, "schema")?)
        } else {
            None
        };
        let current = if _upgrade.is_some() {
            version()?
        } else {
            current
        };
        ensure!(current <= scripts.len(), "保存データの版が新しすぎます");
        if current < scripts.len() {
            conn.execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=OFF; BEGIN IMMEDIATE",
            )?;
            for (i, script) in scripts.iter().enumerate().skip(version()?) {
                conn.execute_batch(script)?;
                conn.pragma_update(None, "user_version", (i + 1) as i64)?;
            }
            ensure!(
                !conn.prepare("PRAGMA foreign_key_check")?.exists([])?,
                "外部キーを検証できませんでした"
            );
            conn.execute_batch("COMMIT; PRAGMA foreign_keys=ON;")?;
        }
        Ok(Self {
            conn,
            root,
            group_delivery: None,
            mail_wake: None,
            reserved: Default::default(),
            pending_mail: Default::default(),
        })
    }

    pub fn tx<T>(&self, write: bool, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.conn
            .execute_batch(if write { "BEGIN IMMEDIATE" } else { "BEGIN" })?;
        let value = f();
        let mail = self.pending_mail.take();
        let result = value.and_then(|v| {
            if let Some(first) = mail {
                self.record_mail_run(first)?;
            }
            self.conn.execute_batch("COMMIT")?;
            Ok(v)
        });
        let reserved = self.reserved.take();
        if let Err(e) = result {
            if !self.conn.is_autocommit() {
                self.conn.execute_batch("ROLLBACK")?;
            }
            for home in reserved {
                if let Err(cleanup) = self.discard_reservation(&home) {
                    return Err(e.context(format!(
                        "作成途中のホームを削除できませんでした ({}): {cleanup}",
                        home.display()
                    )));
                }
            }
            return Err(e);
        }
        result
    }
    fn discard_reservation(&self, home: &Path) -> Result<()> {
        ensure!(
            home.parent() == Some(self.root.join("bots").as_path()) && !home.is_symlink(),
            "ホームが変更されました"
        );
        if !home.try_exists()? {
            return Ok(());
        }
        ensure!(
            home.resolved()? == home
                && !self.has(
                    "SELECT 1 FROM bots WHERE home=?1 UNION SELECT 1 FROM rooms WHERE home=?1",
                    params![home]
                )?,
            "ホームが使用中です"
        );
        fs::remove_dir_all(home)?;
        Ok(())
    }
    pub fn rows(&self, q: &str, p: impl Params) -> Result<Vec<V>> {
        let mut stmt = self.conn.prepare_cached(q)?;
        let names = stmt
            .column_names()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut cursor = stmt.query(p)?;
        let mut out = vec![];
        while let Some(r) = cursor.next()? {
            let mut row = json!({});
            for (i, n) in names.iter().enumerate() {
                row[n] = match r.get_ref(i)? {
                    ValueRef::Text(t) => V::from(std::str::from_utf8(t)?),
                    ValueRef::Integer(x) => V::from(x),
                    ValueRef::Real(x) => V::from(x),
                    _ => V::Null,
                };
            }
            out.push(row);
        }
        Ok(out)
    }
    pub fn one(&self, q: &str, p: impl Params) -> Result<V> {
        self.rows(q, p)?
            .into_iter()
            .next()
            .context("指定した記録が見つかりません")
    }
    pub fn has(&self, q: &str, p: impl Params) -> Result<bool> {
        Ok(self.conn.prepare_cached(q)?.exists(p)?)
    }
    pub fn exec(&self, q: &str, p: impl Params) -> Result<usize> {
        Ok(self.conn.execute(q, p)?)
    }
    pub fn last(&self) -> i64 {
        self.conn.last_insert_rowid()
    }
    pub fn bot(&self, k: &str) -> Result<V> {
        let b = self.one("SELECT *, (SELECT value FROM settings WHERE name='bot.speed/'||bots.id) AS service_tier FROM bots WHERE id=?", [k])?;
        homes::check(&b)?;
        Ok(b)
    }
    pub fn chat(&self, k: &str) -> Result<V> {
        self.one("SELECT c.*, (SELECT value FROM settings WHERE name='chat.permission/'||c.id) AS permission_choice, (SELECT value FROM settings WHERE name='chat.speed/'||c.id) AS service_tier FROM chats c WHERE c.id=?", [k])
    }
    pub fn ready(&self, c: &V) -> Result<()> {
        ensure!(self.features()?.bots, "この実行先の Bots はオフです");
        let b = self.bot(c.s("bot"))?;
        ensure!(
            !b.yes("paused") && !b.yes("archived") && !c.yes("closed"),
            "この会話は停止中です"
        );
        Ok(())
    }
    pub fn new_chat(&self, b: &V, title: &str, kind: &str, p: &V) -> Result<String> {
        let id = uid();
        let a = p["agent"]
            .as_str()
            .filter(|a| !a.is_empty())
            .unwrap_or(b.s("agent"));
        provider::validate(a)?;
        ensure!(
            provider::permits(a, b.s("permission")),
            "指定した Agent に権限を引き継げません"
        );
        let model =
            p["model"]
                .as_str()
                .unwrap_or(if a == b.s("agent") { b.s("model") } else { "" });
        ensure!(
            model.len() <= 160 && !model.starts_with('-'),
            "モデル名を確認してください"
        );
        let effort = p["effort"].as_str();
        ensure!(
            effort.is_none_or(|e| models::valid_effort(a, e)),
            "推論量を確認してください"
        );
        self.exec(
            "INSERT INTO chats(id,bot,title,kind,parent,room,item,cwd,agent,model,agent_effort,created) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, b["id"], text(title, 400)?, kind, p["parent"], p["room"], p["item"], p["cwd"].as_str().unwrap_or(b.s("home")), a, model, effort, now()],
        )?;
        Ok(id)
    }
    pub fn add(&self, c: &str, role: &str, body: &str, send: bool, p: &V) -> Result<i64> {
        if send && matches!(role, "owner" | "setup" | "automation") {
            let flags = self.features()?;
            ensure!(flags.bots, "この実行先の Bots はオフです");
            ensure!(
                role != "automation" || flags.automations,
                "オートメーションはオフです"
            );
        }
        let root = p["root"].as_i64().or_else(|| p["reply_to"].as_i64());
        let attachments = match &p["attachments"] {
            V::Array(_) => p["attachments"].to_string(),
            V::String(s) => s.clone(),
            _ => "[]".into(),
        };
        self.exec(
            "INSERT INTO messages(chat,role,body,created,delivery,item,question,source,reply_to,nonce,depth,root,purpose,attachments,steer)
 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![c, role, if body.is_empty() && attachments!="[]"{body}else{text(body, if send && p["group"]!=true { 48000 } else { 400000 })?}, now(), if send { "queued" } else { "saved" }, p["item"], p["question"], p["source"], p["reply_to"], p["nonce"], p.n("depth"), root, p.s("purpose"), attachments, p.yes("steer")],
        )?;
        let id = self.last();
        if root.is_none() {
            self.exec("UPDATE messages SET root=id WHERE id=?", [id])?;
            if send
                && p["item"].is_number()
                && matches!(role, "owner" | "item" | "handoff")
                && !matches!(p.s("purpose"), "worker" | "decision")
            {
                group::inbox::item(self, c, id, p)?;
            }
        }
        if matches!(role, "peer" | "notice" | "failure" | "answer" | "report")
            || matches!(p.s("purpose"), "item" | "reassign")
        {
            if self.conn.is_autocommit() {
                self.record_mail_run(id)?;
            } else {
                self.pending_mail.set(Some(
                    self.pending_mail.get().map_or(id, |first| first.min(id)),
                ));
            }
        }
        Ok(id)
    }
    fn record_mail_run(&self, first: i64) -> Result<()> {
        self.exec("INSERT OR IGNORE INTO mailbox_runs SELECT 'run_unbound',created FROM unbound_mail WHERE id>=? ORDER BY id LIMIT 1",[first])?;
        Ok(())
    }
    fn transcript(&self, c: &V, p: &V) -> Result<V> {
        let id = c.s("id");
        let room_page = p.yes("roomPage") && c["room"].is_string();
        let mut ms = if room_page {
            group::pages::desktop(self, c, p)?
        } else {
            self.rows(
                "SELECT m.* FROM messages m JOIN chats c ON m.chat=c.id
 WHERE (c.id=? OR c.room=?) AND m.role!='copy' AND m.id<? ORDER BY m.id DESC LIMIT ?",
                params![
                    id,
                    c["room"],
                    p["before"].as_i64().filter(|n| *n > 0).unwrap_or(i64::MAX),
                    p["limit"].as_i64().unwrap_or(40).clamp(1, 100)
                ],
            )?
        };
        if !room_page {
            ms.reverse();
            if c["room"].is_null() {
                let pos = |m: &V| m["queue_pos"].as_i64().unwrap_or(m.n("id"));
                let mut queue: Vec<_> = ms
                    .iter()
                    .filter(|r| r["delivery"] == "queued" && r["role"] == "owner")
                    .cloned()
                    .collect();
                queue.sort_by_key(pos);
                for (row, msg) in ms
                    .iter_mut()
                    .filter(|r| r["delivery"] == "queued" && r["role"] == "owner")
                    .zip(queue)
                {
                    *row = msg
                }
            }
        }
        for m in &mut ms {
            if m["role"] == "tool" && m["purpose"] == "automation-result" {
                jobs::notes::display(self, c, m)?;
            }
            if m["role"] == "automation" && m["delivery"] == "failed" {
                m["runCard"] = json!(schedule::run_card(self, m.s("chat"), m.n("id"))?);
            }
            if let Some(s) = m["at_turn"].as_str() {
                m["at_turn"] = serde_json::from_str(s)?;
            }
            if let Some(s) = m["card"].as_str() {
                m["card"] = serde_json::from_str(s)?;
                if m["card"]["botOffer"].is_object() {
                    let row=self.rows("SELECT o.choice,c.id AS chat FROM bot_offer_choices o LEFT JOIN chats c ON c.bot=o.target AND c.kind='home' WHERE o.source=? AND o.offer=?",params![c["bot"],m["card"]["botOffer"]["offerId"]])?.pop();
                    m["card"]["botOffer"]["answer"] = json!(row);
                }
            }
            if m["role"] == "owner" && !c["room"].is_null() {
                if !room_page {
                    let asks = peer::asks(self, m.n("id"))?;
                    if !asks.is_empty() {
                        m["remoteAsks"] = json!(asks);
                    }
                }
                m["copies"] = V::Array(self.rows("SELECT m.id,m.chat,m.reply_to,m.delivery,m.manual_stop,m.error,coalesce(json_extract(m.at_turn,'$.name'),b.name,c.former_name) AS name FROM messages m JOIN chats c ON c.id=m.chat LEFT JOIN bots b ON b.id=c.bot WHERE m.role='copy' AND m.reply_to=?", [m.n("id")])?);
            }
        }
        // Attach decisions to the visible request, including hidden per-seat copies.
        // Never put tool arguments or a synthetic approval message into model context.
        let mut positions = std::collections::HashMap::new();
        for (index, m) in ms.iter().enumerate() {
            positions.insert(m.n("id"), index);
            for copy in m["copies"].as_array().into_iter().flatten() {
                positions.insert(copy.n("id"), index);
            }
        }
        if !positions.is_empty() {
            let page = json!(positions.keys().collect::<Vec<_>>());
            for event in self.rows(
                "SELECT a.message,a.chat,a.answered_at AS at,a.answered_by AS actor,a.state,
                     a.for_session AS session,
                     a.description LIKE 'item/commandExecution/requestApproval'||char(10)||'%' AS command,
                     coalesce(json_extract(m.at_turn,'$.name'),b.name,c.former_name) AS name
                 FROM approvals a JOIN messages m ON m.id=a.message AND a.chat=m.chat
                 JOIN chats c ON c.id=m.chat LEFT JOIN bots b ON b.id=c.bot
                 WHERE a.message IN (SELECT value FROM json_each(?))
                   AND a.state IN ('allowed','denied') AND a.questions IS NULL
                 ORDER BY a.answered_at,a.rowid",
                params![page],
            )? {
                let m = &mut ms[positions[&event.n("message")]];
                if m["decisions"].is_null() {
                    m["decisions"] = json!([]);
                }
                m["decisions"].as_array_mut().unwrap().push(event);
            }
        }
        Ok(V::Array(ms))
    }
    fn snapshot(&self, p: &V) -> Result<V> {
        let changes = changes::Changes::read(&self.root.join("updates"));
        let revision = changes.revision();
        if let Some(rooms) = p["since"].as_str().and_then(|r| changes.rooms_after(r)) {
            return self.room_delta(p, &revision, &rooms);
        }
        let mut out = json!({"unseenSuggestions":self.one("SELECT count(*) AS n FROM visible_suggestions WHERE seen=0",[])?.n("n"),"revision":revision,"root":self.root,"timer":schedule::state(self)});
        out["workerSettings"] = workers::preferences(self)?;
        out["github"] = github::summary(self)?;
        out["features"] = self.features()?.json();
        out["lan"] = lan::summary(self)?;
        if let Some(req)=self.rows("SELECT value FROM settings WHERE name='ui.open' AND json_extract(value,'$.expires')>?",[now()])?.first(){
            out["open"]=serde_json::from_str(req.s("value"))?;
        }
        for (k, sql) in [
            (
                "bots",
                "SELECT id,name,home,face,outfit,color,folder,project,agent,model,paused,muted,archived,created,revision,delegate,effort,permission,idle,follow,position,portrait,emoji,avatar_revision,auto_tidy,stale_days,(SELECT value FROM settings WHERE name='bot.speed/'||bots.id) AS service_tier,CASE WHEN json_valid(preferences) THEN json_extract(preferences,'$.notifications') END AS notification_prefs FROM bots WHERE id NOT LIKE 'project:%' ORDER BY position,created,rowid",
            ),
            (
                "chats",
                &format!(
                    "{CHAT_ROWS} WHERE (c.bot IS NULL OR c.bot NOT LIKE 'project:%') ORDER BY c.created,c.rowid"
                ) as &str,
            ),
            (
                "workspaces",
                "SELECT w.chat,w.folder,w.space,w.created,c.bot FROM workspaces w JOIN chats c ON c.id=w.chat",
            ),
            (
                "rooms",
                "SELECT * FROM rooms WHERE archived=0 ORDER BY position,created,rowid",
            ),
            (
                "items",
                "SELECT * FROM item_activity_rows ORDER BY updated DESC,id DESC",
            ),
            (
                "questions",
                "SELECT q.*,json_extract(e.detail,'$.ask.context') AS context FROM questions q LEFT JOIN events e ON e.id=q.event_id WHERE q.answer IS NULL AND q.canceled=0 ORDER BY q.id",
            ),
            (
                "requests",
                "SELECT * FROM requests WHERE state='open' ORDER BY id",
            ),
            ("jobs", "SELECT * FROM schedules ORDER BY id"),
            (
                "projectJobs",
                "SELECT c.id,c.bot,b.agent,b.project AS root FROM chats c JOIN bots b ON b.id=c.bot WHERE c.bot LIKE 'project:%' AND c.kind='chat'",
            ),
            (
                "streams",
                "SELECT s.* FROM streams s JOIN messages m ON m.id=s.message WHERE m.delivery='running'",
            ),
            ("approvals", "SELECT * FROM approvals WHERE state='open'"),
            (
                "runs",
                "SELECT r.*, EXISTS(SELECT 1 FROM settings s WHERE s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id) AS selected FROM runs r ORDER BY id DESC",
            ),
            ("gates", "SELECT * FROM gates WHERE answer IS NULL"),
            ("deps", "SELECT * FROM deps"),
            (
                "dispatches",
                "SELECT id,item,worker,parent,origin,created,ended,state,start_issue,ready,deadline,EXISTS(SELECT 1 FROM worker_rest w WHERE w.dispatch=dispatches.id) AS idle,exit_reason,progress_note,branch,parent_workspace,repository,worktree,placement,pull_request,substr(summary,1,120) AS summary,settled,acknowledged,kept,release_at FROM dispatches ORDER BY id DESC LIMIT 200",
            ),
            (
                "suggestions",
                "SELECT * FROM visible_suggestions ORDER BY id DESC",
            ),
            (
                "lookPolicies",
                "SELECT l.*,s.enabled FROM look_policy l LEFT JOIN schedules s ON s.id=l.job",
            ),
            (
                "executions",
                "SELECT e.id,e.job,e.chat,e.message,e.slot,e.created,e.prompt,e.status,e.scheduled_for,m.delivery,m.error,m.purpose,CASE WHEN EXISTS (SELECT 1 FROM chats c WHERE c.id=e.chat AND c.bot LIKE 'project:%') THEN (SELECT substr(a.body,1,4000) FROM messages a WHERE a.chat=e.chat AND a.reply_to=e.message AND a.role='agent' ORDER BY a.id DESC LIMIT 1) END AS project_reply FROM executions e JOIN messages m ON m.id=e.message ORDER BY e.id DESC LIMIT 100",
            ),
            ("pending", PENDING_ROWS),
        ] {
            out[k] = if p.yes("rail")
                && matches!(
                    k,
                    "streams"
                        | "runs"
                        | "gates"
                        | "deps"
                        | "dispatches"
                        | "suggestions"
                        | "executions"
                        | "pending"
                ) {
                json!([])
            } else {
                V::Array(self.rows(sql, [])?)
            }
        }
        if !p.yes("rail") {
            let github = self.features()?.github;
            for row in out["executions"].as_array_mut().unwrap() {
                if row["delivery"] == "failed" {
                    row["runCard"] =
                        json!(schedule::run_card(self, row.s("chat"), row.n("message"))?);
                }
            }
            for row in out["dispatches"].as_array_mut().unwrap() {
                if !github {
                    row["pull_request"] = V::Null
                }
                if !row.s("branch").is_empty() {
                    row["workspace_gone"] = json!(workers::gone(self, row.s("worktree")));
                }
            }
            out["projects"] = projects::list(self)?;
            out["setups"]=json!(self.rows("SELECT chat,receipt,started,finished FROM workspace_setup WHERE chat IN (SELECT worker FROM dispatches WHERE worker IS NOT NULL)",[])?);
        }
        for g in out["gates"].as_array_mut().unwrap() {
            g["options"] = serde_json::from_str(g.s("options"))?;
        }
        for q in out["questions"].as_array_mut().unwrap() {
            q["options"] = serde_json::from_str(q.s("options"))?;
            q["details"] = serde_json::from_str(q.s("details"))?;
            q["label"] = json!(
                q.s("prompt")
                    .lines()
                    .map(task_text::heading)
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        }
        out["folderStyles"] = json!(self.rows(
            "SELECT name,icon,color FROM folders ORDER BY position,rowid",
            []
        )?);
        out["sidebarLoose"] = json!(sidebar::loose(self)?);
        out["folders"] = V::Array(
            out["folderStyles"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["name"].clone())
                .collect(),
        );
        if let Some(id) = p["chat"].as_str()
            && out["chats"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == id)
        {
            let c = self.chat(id)?;
            if p["book"].is_object() {
                out["book"] = queries::book(self, &c, &p["book"])?;
            }
            out["messages"] = self.transcript(&c, p)?;
            if p.yes("persona")
                && matches!(c.s("kind"), "home" | "chat")
                && out["messages"].as_array().is_some_and(Vec::is_empty)
            {
                let file = files::browse(self, &json!({"bot":c["bot"],"parts":["SOUL.md"]}))
                    .unwrap_or_default();
                if let Some(summary) = homes::description(file.s("text")) {
                    out["persona"] = json!({"chat":id,"text":cut(&summary,320)});
                }
            }
        }
        peer::roster::annotate(self, &mut out["rooms"])?;
        out["servers"] = json!(servers::listed(self)?);
        out["workDefaults"] = catalog::defaults(self)?;
        out["queueFollow"] = json!(self.has(
            "SELECT 1 FROM settings WHERE name='follow.queue' AND value='1'",
            []
        )?);
        out["environmentId"] = json!(servers::identity(self)?);
        out["peerWorkers"] = json!(peer::worker_rows(self)?);
        if p.yes("editor") {
            out["choices"] = queries::agents(self)?;
        }
        if let Some(id) = p["item"].as_i64() {
            out["events"] =
                V::Array(self.rows("SELECT * FROM events WHERE item=? ORDER BY id", [id])?);
            out["links"] = V::Array(self.rows("SELECT * FROM links WHERE item=?", [id])?);
        }
        if p["activity"].is_object() {
            out["activity"] = queries::activity(self, &p["activity"])?;
        }
        Ok(out)
    }
    pub fn call(&self, op: &str, p: &V) -> Result<V> {
        match op {
            "project.list" => return self.tx(false, || projects::list(self)),
            "lan.status" => return self.tx(false, || lan::status(self)),
            "lan.available" => return lan::available(p),
            "lan.history" => return self.tx(false, || lan::history(self, p)),
            "lan.sync" => return lan::sync(self, p),
            _ => {}
        }
        if op.starts_with("servers.") || matches!(op, "peer.identity" | "peer.roster") {
            return servers::call(self, op, p);
        }
        if op == "peer.status" {
            return peer::status(self, p);
        }
        let prepared;
        let p = if matches!(op, "room.create" | "room.update") && !p["remoteBots"].is_null() {
            prepared = peer::roster::prepare(self, p)?;
            &prepared
        } else {
            p
        };
        if op == "tick" {
            github::background(self);
        }
        if let Some(name) = op.strip_prefix("bots.github.") {
            return github::call(self, name, p);
        }
        if let Some(result) = local::route(self, op, p) {
            return result;
        }
        if matches!(
            op,
            "orchestration.reset" | "bots.delete" | "bots.groups.delete"
        ) {
            return cleanup::apply(self, op, p);
        }
        match op {
            "worker.result" => {
                let mut d = dock::result(self, p)?;
                d["dispatchId"] = d["id"].clone();
                d["outcome"] = json!(match d.s("state") {
                    "reported" => "succeeded",
                    "failed" | "quota" => "failed",
                    x => x,
                });
                d["body"] = d["summary"].clone();
                d["at"] = d["ended"].clone();
                d["report"] = json!(d["state"] == "reported");
                d["settlement"] = json!(d.n("settled").to_string());
                return Ok(d);
            }
            "workspace.setup" => return self.tx(true, || setup::settings(self, p)),
            "focus.claim" => return chats::claim_open(self, p),
            "tools.check" | "tools.cancel" => return mcp::check(self, p, op == "tools.cancel"),
            "portrait" => return files::portrait(p),
            "models.list" => return models::list(self, p.field("agent", 80)?),
            "skills" => return files::skills(self, p, None),
            "home.browse" => return files::browse(self, p),
            "memory.draft" => return memory::draft(self, p),
            "template.parts" => {
                let packages: V = serde_json::from_str(include_str!("../templates/packages.json"))?;
                let key = p.field("id", 128)?;
                let mut parts = packages
                    .get(key)
                    .cloned()
                    .context("テンプレートが見つかりません")?;
                parts["role"] = json!(catalog::template_role(key)?);
                return Ok(parts);
            }
            "doctor" => return runtime::doctor(self),
            "recover" => return runtime::recover(self),
            "snapshot" => return self.tx(false, || self.snapshot(p)),
            "bots.connectors.inventory" => return self.tx(false, || connectors::inventory(self)),
            "bots.connectors.list" => return self.tx(false, || connectors::list(self, p)),
            "timer.set" => return schedule::set_timer(self, p.yes("enabled")),
            "profile" => {
                let mut profile = self.profile(self.bot(p.s("bot"))?)?;
                if p.yes("editor") {
                    profile["choices"] = queries::agents(self)?;
                    profile["folders"] = V::Array(
                        self.rows("SELECT name FROM folders ORDER BY position,rowid", [])?
                            .into_iter()
                            .map(|r| r["name"].clone())
                            .collect(),
                    );
                }
                profile["sharedNames"] = json!(
                    mcp::shared(self, &profile)?
                        .as_object()
                        .unwrap()
                        .keys()
                        .collect::<Vec<_>>()
                );
                if p.yes("toolSummary") {
                    profile["toolState"] = mcp::info(self, p, "bots.tools.list")?;
                    profile["maintenance"] = tidy::view(self, p.s("bot"))?;
                    let topics = files::browse(self, &json!({"bot":p["bot"],"parts":["memory"]}))
                        .unwrap_or_default();
                    profile["topicFiles"] = json!(
                        topics["entries"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|e| !e.yes("directory") && e.s("name").ends_with(".md"))
                            .map(|e| e.s("name"))
                            .collect::<Vec<_>>()
                    );
                    profile.as_object_mut().unwrap().remove("tools");
                }
                return Ok(profile);
            }
            "history" => {
                return self.one(
                    "SELECT * FROM revisions WHERE id=? AND bot=?",
                    params![p["id"], p["bot"]],
                );
            }
            "import.sources" => return local::sources(self),
            "import.preview" => {
                let mut data = package::source(Path::new(p.s("folder")), p.yes("shared"))?;
                if p.yes("review") {
                    package::review(self, p, &mut data)?;
                }
                return Ok(data);
            }
            "share.prepare" | "share.export" => {
                return package::prepare(self, p, op == "share.export");
            }
            "search" => return queries::search(self, p),
            _ => {}
        }
        if let Some(res) = local::read(self, op, p) {
            return res;
        }
        if op == "local.again" {
            schedule::claim_again(self, p)?;
        }
        if op == "message.retry" {
            ensure!(
                !self.has("SELECT 1 FROM executions WHERE message=?", params![p["id"]])?,
                "実行カードから再送してください"
            );
        }
        // Finish an in-flight sync before acknowledging an execution switch.
        // Always acquire this lock before the SQLite write transaction.
        let switch = matches!(op, "mods.setEnabled" | "connection.set")
            .then(|| runtime::lock(self, "github"))
            .transpose()?;
        let mut fx = Effects::default();
        let before = self.conn.total_changes();
        let mut result = self.tx(true, || {
            let mut out = self.change(op, p, &mut fx)?;
            if self.conn.total_changes() != before {
                mail::requests::reconcile(self, &mut fx)?;
            }
            // Record the committed mutation together with the change, before any worker is woken.
            if op != "local.check" || !mail::waiting(p, &out) {
                mail::commit(self, p, &mut out)?;
            }
            Ok(out)
        })?;
        drop(switch);
        if self.conn.total_changes() != before {
            let changed_room = match op {
                "room.post" => p["room"].as_str().map(str::to_owned),
                "chat.seen" | "chat.unseen" => self
                    .chat(p.s("chat"))
                    .ok()
                    .and_then(|c| c["room"].as_str().map(str::to_owned)),
                _ => None,
            };
            self.signal_room(changed_room.as_deref())?;
            self.journal()?;
        }
        // The post and all its turns are durable by now. The desktop runtime
        // can deliver after acceptance, even if the posting view closes.
        if op == "room.post"
            && let Some(delivery) = &self.group_delivery
        {
            fx.wake.retain(|id| !delivery.enqueue(id));
        }
        let mut errors = if op == "room.post" {
            runtime::flush_room(self, fx)
        } else {
            runtime::flush(self, fx)
        };
        if (matches!(op, "local.run" | "run.resume" | "run.start")
            || (op == "mods.setEnabled" && p["feature"] == "bots" && p.yes("enabled")))
            && let Err(e) = coordinator::ensure_running(self)
        {
            errors.push(e.to_string());
        }
        if (op == "local.worker" || op == "worker.start")
            && result["dispatchId"].is_i64()
            && errors.is_empty()
        {
            workers::readiness(self, &mut result)?;
        }
        if op == "chat.take" && !p.s("space").is_empty() {
            workspace::settle(self, &result, errors.is_empty())?;
            if !errors.is_empty()
                && result["handoff"].is_number()
                && !self.has(
                    "SELECT 1 FROM workspaces WHERE handoff=?",
                    [result.n("handoff")],
                )?
            {
                bail!("引き継ぎを取り消しました　{}", errors.join(" / "));
            }
        }
        if self.group_delivery.is_none()
            && (matches!(op, "peer.delegate" | "peer.stopWorker" | "peer.respond")
                || op == "room.post" && result["remoteAsks"].is_array())
            && let Err(e) = rpc::start(self)
        {
            errors.push(e.to_string());
        }
        if !errors.is_empty() {
            result["errors"] = json!(errors)
        }
        Ok(result)
    }
    fn change(&self, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
        match op {
            _ if op.starts_with("lan.") => return lan::change(self, op, p, fx),
            _ if op.starts_with("peer.") => return peer::change(self, op, p, fx),
            "offer.answer" => return catalog::answer(self, p, fx),
            "offer.create" => {
                let chat = arguments::chat(self, p.field("callerSessionId", 300)?)?;
                let c = self.chat(chat.as_str().context("会話を確認してください")?)?;
                self.ready(&c)?;
                ensure!(!self.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy')",[c.s("id")])?,"見回り中です");
                return catalog::propose(self, &c, p);
            }
            "project.task" => return projects::task(self, p),
            "project.save" | "project.remove" => return projects::change(self, op, p),
            "mods.follow" => {
                let queue = p["queue"].as_bool().context("送信方法を選んでください")?;
                self.exec(
                    "INSERT OR REPLACE INTO settings(name,value) VALUES('follow.queue',?)",
                    [if queue { "1" } else { "0" }],
                )?;
                return Ok(json!({"queue":queue}));
            }
            "mods.workDefaults" => return catalog::set_defaults(self, p),
            "connection.set" => return github::connection(self, p),
            "mods.setEnabled" => return features::set(self, p, fx),
            "note.save" => return memory::save_note(self, p),
            "memory.edit" | "memory.forget" | "memory.undo" | "tidy.undo" => {
                return memory::change(self, op, p);
            }
            _ if op.starts_with("local.") => return local::change(self, op, p, fx),
            "worker.abandon" | "worker.keep" | "worker.release" | "worker.ack" => {
                return dock::change(self, op, p, fx);
            }
            "skill.link" => return files::skills(self, p, Some(p.yes("link"))),
            "bot.controls" => {
                // Don't submit unrelated text, tool or project drafts with a switch.
                let id = p.field("bot", 128)?;
                let mut updates = p["updates"].clone();
                let values = updates.as_object_mut().context("設定の項目がありません")?;
                ensure!(
                    !values.is_empty()
                        && values.keys().all(|key| matches!(
                            key.as_str(),
                            "agent"
                                | "launch"
                                | "projectId"
                                | "skillProjects"
                                | "permission"
                                | "muted"
                                | "paused"
                                | "notifications"
                                | "itemsStale"
                                | "lookAround"
                                | "tidyUp"
                        )),
                    "設定の項目を確認してください"
                );
                if let Some(project) = values.get("projectId") {
                    ensure!(
                        project.is_string() || project.is_null(),
                        "プロジェクトを確認してください"
                    );
                    values.insert("projectSecretGrants".to_owned(), json!([]));
                }
                let permission = values.remove("permission");
                if let Some(level) = &permission {
                    ensure!(
                        matches!(
                            level.as_str(),
                            Some(
                                "standard"
                                    | "ask"
                                    | "read"
                                    | "auto"
                                    | "accept-edits"
                                    | "full-access"
                            )
                        ),
                        "権限設定を確認してください"
                    );
                    values.insert(
                        "permissionMode".to_string(),
                        if level != "standard" && level != "read" {
                            level.clone()
                        } else {
                            V::Null
                        },
                    );
                }
                let mut edit =
                    catalog::input(self, "bots.update", json!({"bot":id,"updates":updates}))?;
                ensure!(
                    edit["revision"] == p["revision"],
                    "ほかの画面で設定が更新されました。開き直してください"
                );
                if let Some(level) = permission {
                    edit["permission"] = level;
                }
                if let Some(tier) = p["updates"]["launch"]["options"].get("serviceTier") {
                    edit["serviceTier"] = tier.clone();
                }
                let info = self.save_bot(&edit)?;
                catalog::apply(self, &edit, &info, fx)?;
                let row = self.bot(id)?;
                return Ok(
                    json!({"bot":id,"revision":row["revision"],"project":row["project"],"delegate":row.yes("delegate")}),
                );
            }
            "bot.save" => {
                catalog::validate_choices(p)?;
                if let Some(existing) = catalog::claimed(self, p)? {
                    return Ok(existing);
                }
                // Keep the profile revision, file hashes and the owner's schedule
                // choices in one transaction. Only the edited rows are applied.
                let edit;
                let p = if let Some(changes) = p.get("editorUpdates") {
                    ensure!(
                        p["bot"].is_string()
                            && changes
                                .as_object()
                                .is_some_and(|m| m.keys().all(|k| matches!(
                                    k.as_str(),
                                    "paused"
                                        | "muted"
                                        | "itemsStale"
                                        | "lookAround"
                                        | "tidyUp"
                                        | "notifications"
                                ))),
                        "ボット設定の項目を確認してください"
                    );
                    let options = catalog::input(
                        self,
                        "bots.update",
                        json!({"bot":p["bot"],"updates":changes}),
                    )?;
                    let mut merged = p.clone();
                    merged["newPreferences"] = options["newPreferences"].clone();
                    merged["changedFields"] = changes.clone();
                    edit = merged;
                    &edit
                } else {
                    p
                };
                let requested;
                let p = if !p["handOff"].is_null() {
                    let mut normalized = p.clone();
                    normalized["handOff"] = catalog::hand_off(&p["handOff"])?;
                    requested = normalized;
                    &requested
                } else {
                    p
                };
                let info = self.save_bot(p)?;
                catalog::apply(self, p, &info, fx)?;
                if p["bot"].is_null()
                    && p.s("importFolder").is_empty()
                    && p["fromShare"].is_null()
                    && matches!(self.bot(info.s("bot"))?.s("agent"), "claude" | "codex")
                    && !self.has("SELECT 1 FROM look_policy WHERE bot=?", [info.s("bot")])?
                {
                    schedule::local_change(
                        self,
                        "local.policy",
                        &json!({"bot":info["bot"],"on":true}),
                        fx,
                    )?;
                }
                if p["newPreferences"].is_null() || p.get("editorUpdates").is_some() {
                    let mut patch = json!({});
                    for k in ["codeWork", "questions"] {
                        if let Some(v) = p.get(k) {
                            patch[k] = v.clone();
                        }
                    }
                    if patch != json!({}) {
                        self.exec("UPDATE bots SET preferences=json_patch(coalesce(preferences,'{}'),?) WHERE id=?",params![patch,info["bot"]])?;
                    }
                }
                if !p.s("importFolder").is_empty() && p["bot"].is_null() {
                    local::import(self, &info, p)?;
                }
                if p.yes("greet") && !p["bot"].is_string() {
                    let cid = info.s("chat");
                    self.add(
                        cid,
                        "setup",
                        &catalog::kickoff(p),
                        true,
                        &json!({"purpose":"greeting"}),
                    )?;
                    fx.wake.push(cid.into());
                }
                return Ok(info);
            }
            "bot.toggle" => {
                let k = p.s("field");
                ensure!(
                    matches!(k, "paused" | "archived" | "muted"),
                    "不正な設定です"
                );
                let b = p.s("bot");
                if k == "archived" && !self.bot(b)?.yes("archived") {
                    ensure!(!self.has("SELECT 1 FROM items WHERE bot=? AND state NOT IN ('done','canceled') AND personal=0", [b])?, "未完了の仕事を先に引き継いでください");
                    ensure!(!self.has("SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id WHERE c.bot=? AND delivery IN ('queued','running')", [b])?, "未処理の依頼があります");
                }
                self.exec(
                    &format!("UPDATE bots SET {k}=1-{k},revision=revision+1 WHERE id=?"),
                    [b],
                )?;
                let bot = self.bot(b)?;
                manifest(&bot)?;
                if k == "archived" && bot.yes(k) {
                    fx.stop.extend(self.rows(
                        "SELECT * FROM chats WHERE bot=? AND address IS NOT NULL",
                        [b],
                    )?);
                }
                if k == "paused" && !bot.yes(k) {
                    for c in self.rows("SELECT DISTINCT c.id FROM chats c JOIN messages m ON c.id=m.chat WHERE c.bot=? AND m.delivery='queued' AND c.closed=0", [b])? {
                        fx.wake.push(c.s("id").into());
                    }
                }
            }
            "bot.folder" => {
                let name = p.s("folder").trim();
                if !name.is_empty() {
                    self.exec(
                        "INSERT OR IGNORE INTO folders(name) VALUES(?)",
                        [text(name, 150)?],
                    )?;
                }
                self.exec(
                    "UPDATE bots SET folder=?,revision=revision+1 WHERE id=?",
                    params![name, p["bot"]],
                )?;
                manifest(&self.bot(p.s("bot"))?)?;
            }
            "limit.schedule" | "limit.cancel" => return limit::schedule(self, op, p),
            "folder.save" => return sidebar::folder(self, p),
            "sidebar.apply" => return sidebar::apply(self, p, fx),
            "approval.answer" => {
                let row = self.one(
                    "SELECT * FROM approvals WHERE id=? AND state='open'",
                    [p.s("id")],
                )?;
                if p["chat"].is_string() && p["dispatch"].is_number() {
                    ensure!(
                        self.has(
                            "SELECT 1 FROM dispatches WHERE id=? AND parent=?",
                            params![p["dispatch"], p["chat"]]
                        )?,
                        "別の親の承認要求です"
                    );
                }
                if !p["reason"].is_null() {
                    self.exec(
                        "UPDATE approvals SET reason=? WHERE id=?",
                        params![p.field("reason", 4000)?, p["id"]],
                    )?;
                }
                if p.yes("forSession") {
                    ensure!(
                        row.yes("session_option") && row["questions"].is_null() && p.yes("allow"),
                        "この要求ではセッション中の許可を選べません"
                    );
                }
                if !p["dispatch"].is_null() {
                    ensure!(
                        self.has(
                            "SELECT 1 FROM dispatches WHERE id=? AND worker=? AND state='running'",
                            params![p["dispatch"], row["chat"]]
                        )?,
                        "別の Worker の要求です"
                    );
                }
                if !row["questions"].is_null() && p.yes("allow") {
                    let q: V = serde_json::from_str(row.s("questions"))?;
                    let answers = p["answers"]
                        .as_array()
                        .context("全ての質問に回答してください")?;
                    ensure!(
                        q.as_array().is_some_and(|rows| rows.len() == answers.len())
                            && answers
                                .iter()
                                .all(|a| a.as_str().is_some_and(|v| text(v, 6000).is_ok())),
                        "全ての質問に回答してください"
                    );
                    self.exec(
                        "UPDATE approvals SET response=? WHERE id=?",
                        params![answers, p["id"]],
                    )?;
                }
                ensure!(
                    self.exec(
                        "UPDATE approvals SET state=?,for_session=?,answered_by=? WHERE id=? AND state='open'",
                        params![
                            if p.yes("allow") { "allowed" } else { "denied" },
                            p.yes("forSession"),
                            if p["chat"].is_string() && p["dispatch"].is_number(){"coordinator"}else{"person"},
                            p["id"]
                        ]
                    )? > 0,
                    "確認は終了しました"
                );
                let dispatch=self.rows("SELECT id,parent,worker FROM dispatches WHERE worker=?1 AND (?2 IS NULL OR id=?2) ORDER BY id DESC LIMIT 1",params![row["chat"],p["dispatch"]])?.pop().unwrap_or_default();
                let mut reason_id = None;
                if !p["alternative"].is_null() {
                    ensure!(
                        !p.yes("allow")
                            && row["questions"].is_null()
                            && p["dispatch"].is_null()
                            && p["chat"] == row["chat"]
                            && self.chat(row.s("chat"))?["room"].is_null(),
                        "個別の会話で拒否するときだけ、別の指示を送れます"
                    );
                    // Queue it in this transaction. A stale decision cannot send a second turn.
                    rooms::change(
                        self,
                        "chat.send",
                        &json!({"chat":row["chat"],"body":p.field("alternative",32000)?}),
                        fx,
                    )?;
                }
                if p["chat"].is_string()
                    && p["chat"] == dispatch["parent"]
                    && p["reason"].is_string()
                {
                    let msg = self.add(
                        row.s("chat"),
                        "peer",
                        p.s("reason"),
                        true,
                        &json!({"purpose":"status","source":p["chat"]}),
                    )?;
                    self.exec(
                        "UPDATE messages SET mail_subject=? WHERE id=?",
                        params![
                            format!(
                                "{}: {}",
                                if p.yes("allow") { "Allowed" } else { "Denied" },
                                row.s("description")
                            ),
                            msg
                        ],
                    )?;
                    fx.wake.push(row.s("chat").into());
                    reason_id = Some(msg.to_string());
                }
                let (decision, option) = if p.yes("forSession") {
                    ("allowForSession", "Allow for session")
                } else if p.yes("allow") {
                    ("allow", "Allow")
                } else {
                    ("deny", "Deny")
                };
                return Ok(
                    json!({"approvalId":row["id"],"dispatchId":dispatch["id"].as_i64().map(|i|i.to_string()).unwrap_or_else(||row.s("chat").to_string()),"decision":decision,"option":option,"reasonMessageId":reason_id}),
                );
            }
            "tick" => schedule::tick(self, fx)?,
            "connector.link" | "connector.remove" | "connector.emit" => {
                return connectors::change(self, op, p, fx);
            }
            "host.tools" => return mcp::host_update(self, p),
            _ if op == "event.emit" || op.starts_with("job.") || op.starts_with("suggestion.") => {
                return schedule::change(self, op, p, fx);
            }
            _ if op.starts_with("item.")
                || op.starts_with("worker.")
                || op.starts_with("run.")
                || op.starts_with("gate.") =>
            {
                return work::change(self, op, p, None, fx);
            }
            _ => return rooms::change(self, op, p, fx),
        }
        Ok(json!({}))
    }
    pub fn runtime_profile(&self, mut b: V) -> Result<V> {
        let dir = PathBuf::from(b.s("home"));
        b.as_object_mut()
            .unwrap()
            .extend(notes(&dir, false)?.as_object().unwrap().clone());
        let mut skills = vec![];
        for file in fs::read_dir(dir.join("skills"))? {
            let f = file?;
            if f.path().join("SKILL.md").is_file() {
                skills.push(f.file_name().to_string_lossy().into_owned())
            }
        }
        skills.sort();
        b["skills"] = json!(skills);
        Ok(b)
    }
    pub fn profile(&self, b: V) -> Result<V> {
        let mut b = self.runtime_profile(b)?;
        let prefs: V = serde_json::from_str(b.s("preferences")).unwrap_or_default();
        b["skillProjects"] = prefs["skillProjects"].clone();
        for k in ["codeWork", "questions"] {
            b[k] = prefs[k].clone();
        }
        b["workDefaults"] = catalog::defaults(self)?;
        b["facts"] = json!(memory::facts(b.s("memory")));
        b["source"] = self
            .rows(
                "SELECT folder,created FROM imports WHERE bot=?",
                [b.s("id")],
            )?
            .pop()
            .unwrap_or_default();
        b["history"] = V::Array(self.rows(
            "SELECT id,file,created,after_hash FROM revisions WHERE bot=? ORDER BY id DESC",
            [b.s("id")],
        )?);
        Ok(b)
    }
    pub fn update_note(&self, b: &V, file: &str, s: &str) -> Result<()> {
        let path = Path::new(b.s("home")).join(file);
        ensure!(
            !path.is_symlink() && s.len() <= if file == "MEMORY.md" { 48000 } else { 32000 },
            "記憶または役割の長さと保存先を確認してください"
        );
        let prev = fs::read_to_string(&path)?;
        if s != prev {
            self.exec(
                "INSERT INTO revisions(bot,file,body,created,after_hash) VALUES(?,?,?,?,?)",
                params![b["id"], file, prev, now(), hash(s)],
            )?;
            if file == "MEMORY.md" {
                memorylog::record(self, self.last(), &prev, s, &json!({"kind":"owner"}))?;
            }
            atomic(&path, s)?;
        }
        Ok(())
    }
    fn save_bot(&self, p: &V) -> Result<V> {
        let mut fresh = "New bot".to_string();
        let name = if p["bot"].is_null() && p.s("name").trim().is_empty() {
            let mut n = 2;
            while self.has("SELECT 1 FROM bots WHERE name=?", [&fresh])? {
                fresh = format!("New bot {n}");
                n += 1;
            }
            &fresh
        } else {
            p.field("name", 150)?.trim()
        };
        ensure!(
            !name.contains(char::is_control),
            "名前に制御文字は使えません"
        );
        ensure!(files::valid_portrait(p.s("portrait")), "画像名が不正です");
        let a = p["agent"].as_str().unwrap_or("codex");
        provider::validate(a)?;
        let face = p["face"].as_str().unwrap_or("A1");
        let outfit = p.s("outfit");
        let color = p["color"].as_str().unwrap_or("#b3dbf4");
        for (dir, id) in [("faces", face), ("outfits", outfit)] {
            if !id.is_empty() {
                ensure!(
                    id.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                        && assets(false).join(format!("{dir}/{id}.webp")).is_file(),
                    "画像を確認してください"
                );
            }
        }
        ensure!(
            color.len() == 7
                && color.starts_with('#')
                && color[1..].bytes().all(|b| b.is_ascii_hexdigit()),
            "色を確認してください"
        );
        let folder = p.s("folder").trim();
        if !folder.is_empty() {
            self.exec(
                "INSERT OR IGNORE INTO folders(name) VALUES(?)",
                [text(folder, 150)?],
            )?;
        }
        let mut project = p.s("project").trim().to_owned();
        if !project.is_empty() {
            let path = Path::new(&project);
            ensure!(
                path.is_absolute() && path.is_dir(),
                "実行環境にあるプロジェクトを指定してください"
            );
            project = path.resolved()?.to_string_lossy().into_owned();
        }
        let model = p.s("model");
        ensure!(
            !model.starts_with('-') && model.len() <= 160,
            "モデル名を確認してください"
        );
        let (role, memory) = (p.s("role"), p.s("memory"));
        ensure!(
            role.len() <= 32000 && memory.len() <= 48000,
            "役割または記憶が長すぎます"
        );
        let e = p.s("effort");
        ensure!(models::valid_effort(a, e), "推論量を確認してください");
        let perm = p["permission"].as_str().unwrap_or("standard");
        ensure!(provider::permits(a, perm), "権限設定を確認してください");
        if perm == "read" {
            ensure!(
                agents::readable(a),
                "この Agent は読み取り専用で起動できません"
            );
        }
        let idle = p["idle"].as_i64().unwrap_or(30);
        ensure!((0..=1440).contains(&idle), "待機時間を確認してください");
        // Editing the Bot itself must not echo or replace MCP credentials.
        let saved = if p["bot"].is_string() && p["tools"].is_null() {
            self.bot(p.s("bot"))?["tools"].take()
        } else {
            V::Null
        };
        let tools = p["tools"]
            .as_str()
            .or_else(|| saved.as_str())
            .unwrap_or("{}");
        let config: V =
            serde_json::from_str(tools).context("MCP 設定の JSON を確認してください")?;
        ensure!(
            config
                .as_object()
                .is_some_and(|t| t.values().all(V::is_object))
                && tools.len() <= 8192,
            "MCP の設定が不正です"
        );
        if let Some(key) = p["template"].as_str().filter(|v| !v.is_empty()) {
            let catalog: V = serde_json::from_str(include_str!("../templates/packages.json"))?;
            ensure!(catalog.get(key).is_some(), "テンプレートが見つかりません");
        }
        let mut delegate = p.yes("delegate") && !project.is_empty();
        let bid = if let Some(id) = p["bot"].as_str() {
            let old = self.profile(self.bot(id)?)?;
            catalog::check_picture(&old, p)?;
            if ["face", "outfit", "color", "portrait", "emoji"]
                .iter()
                .any(|k| !p[*k].is_null() && p[*k] != old[*k])
            {
                self.exec("UPDATE bots SET avatar_revision=avatar_revision+1,avatar_png=CASE WHEN portrait=coalesce(?,portrait) THEN avatar_png END WHERE id=?",params![p["portrait"],id])?;
            }
            ensure!(
                ["revision", "memoryHash", "roleHash"]
                    .iter()
                    .all(|k| old[*k] == p[*k]),
                "設定または記憶が更新されています。開き直してください"
            );
            if old.s("project") != project && !old.s("project").is_empty() {
                ensure!(
                    !files::skills(self, &json!({"bot":id}), None)?["skills"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v.yes("linked")),
                    "先に元のプロジェクトのスキルを解除してください"
                );
                delegate = false;
            }
            if old.s("agent") != a || old.s("model") != model {
                ensure!(!self.has("SELECT 1 FROM messages m JOIN chats c ON c.id=m.chat WHERE c.kind='home' AND c.bot=? AND m.delivery IN ('queued','running')", [id])?, "ホームの作業中です");
                self.exec(
                    "UPDATE chats SET retry_at=NULL,retry_message=NULL WHERE bot=? AND kind='home'",
                    [id],
                )?;
                self.exec(
                    "UPDATE chats SET agent=?,model=?,session=NULL WHERE bot=? AND kind='home'",
                    params![a, model, id],
                )?;
            }
            chats::sync_launch(self, &old, a, model, e, p.get("serviceTier"))?;
            if (old.s("agent") != a || old.s("model") != model) && p.get("serviceTier").is_none() {
                chats::set_tier(self, &format!("bot.speed/{id}"), a, model, &V::Null)?;
            }
            // A change on the bot page replaces the Home and group choices.
            // An unrelated profile edit must leave that choice intact.
            if old.s("permission") != perm || old.s("agent") != a || p.yes("syncHomePermission") {
                self.exec("DELETE FROM settings WHERE name IN (SELECT 'chat.permission/'||id FROM chats WHERE bot=? AND kind IN ('home','group'))",[id])?;
            }
            self.exec("UPDATE bots SET name=?,face=?,color=?,folder=?,project=?,agent=?,model=?,delegate=?,revision=revision+1 WHERE id=?", params![name, face, color, folder, project, a, model, delegate, id])?;
            self.update_note(&old, "SOUL.md", role)?;
            self.update_note(&old, "MEMORY.md", memory)?;
            id.to_owned()
        } else {
            let id = uid();
            let home = homes::reserve(self, p["templateFolder"].as_str().unwrap_or(name), false)?;
            if !self.conn.is_autocommit() {
                self.reserved.borrow_mut().push(home.clone());
            }
            self.exec("INSERT INTO bots(id,name,home,face,color,folder,project,agent,model,delegate,created,auto_tidy,stale_days,first_run) VALUES(?,?,?,?,?,?,?,?,?,?,?,1,5,1)", params![id, name, home.to_string_lossy(), face, color, folder, project, a, model, delegate, now()])?;
            fs::create_dir_all(home.join("memory"))?;
            fs::create_dir(home.join("skills"))?;
            for d in [".agents", ".claude"] {
                fs::create_dir(home.join(d))?;
                platform::symlink(Path::new("..").join("skills"), home.join(d).join("skills"))?;
            }
            // A new blank home starts with directions. Never seed an existing file on edit.
            let starter = homes::starter(name);
            atomic(
                &home.join("SOUL.md"),
                if role.is_empty() { &starter } else { role },
            )?;
            atomic(
                &home.join("MEMORY.md"),
                if memory.is_empty() {
                    memory::SEED
                } else {
                    memory
                },
            )?;
            let cid = self.new_chat(&self.bot(&id)?, "ホームチャット", "home", &V::Null)?;
            if let Some(key) = p["template"].as_str().filter(|s| !s.is_empty()) {
                let catalog: V = serde_json::from_str(include_str!("../templates/packages.json"))?;
                let pkg = &catalog[key];
                ensure!(pkg.is_object(), "テンプレートが見つかりません");
                let src = assets(true);
                for skill in pkg["skills"].as_array().unwrap() {
                    let k = skill.as_str().unwrap();
                    if let Some(keys) = p["fromTemplate"]["skills"].as_array()
                        && !keys.iter().any(|v| v == k)
                    {
                        continue;
                    }
                    let target = home.join("skills").join(k);
                    fs::create_dir(&target)?;
                    fs::copy(src.join(format!("{k}.md")), target.join("SKILL.md"))?;
                    fs::copy(src.join("LICENSE"), home.join("skills/LICENSE"))?;
                }
                package::write_setup(&home, &pkg["setup"])?;
                for (i, j) in pkg["jobs"].as_array().unwrap().iter().enumerate() {
                    let mut job = j.clone();
                    job["chat"] = json!(cid);
                    job["title"] = pkg["setup"]["schedulesOff"][i].clone();
                    schedule::save(self, &job)?;
                }
            }
            id
        };
        self.exec(
            "UPDATE bots SET portrait=coalesce(?,portrait),outfit=coalesce(?,outfit),effort=?,permission=?,idle=?,follow=?,tool_epoch=tool_epoch+(tools<>?),tools=? WHERE id=?",
            params![p["portrait"], p["outfit"], e, perm, idle, match p.s("follow"){"queue"=>"queue","steer"=>"steer",_=>"inherit"}, tools, tools, bid],
        )?;
        if p["host_mcp"].is_boolean() {
            self.exec(
                "UPDATE bots SET host_mcp=?1,tool_epoch=tool_epoch+(host_mcp<>?1) WHERE id=?2",
                params![p["host_mcp"], bid],
            )?;
        }
        if let Some(tier) = p.get("serviceTier") {
            chats::set_tier(self, &format!("bot.speed/{bid}"), a, model, tier)?;
        }
        let bot = self.bot(&bid)?;
        manifest(&bot)?;
        let home = self.one("SELECT id FROM chats WHERE kind='home' AND bot=?", [&bid])?;
        Ok(json!({"bot":bid,"chat":home["id"]}))
    }
    pub fn journal(&self) -> Result<()> {
        items::journal::pending(self)
    }
}
pub fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
pub fn notes(path: &Path, preview: bool) -> Result<V> {
    ensure!(
        path.is_absolute() && path.is_dir() && !path.is_symlink(),
        "ホームの絶対パスを指定してください"
    );
    let mut out = json!({});
    for (k, name, n) in [("role", "SOUL.md", 32000), ("memory", "MEMORY.md", 48000)] {
        let src = path.join(name);
        ensure!(!src.is_symlink(), "リンクは読み込めません");
        if preview && !src.exists() {
            continue;
        }
        ensure!(
            src.is_file() && src.metadata()?.len() <= n,
            "{name} がないか大きすぎます"
        );
        let s = fs::read_to_string(src)?;
        if !preview {
            out[format!("{k}Hash")] = json!(hash(&s));
        }
        out[k] = json!(s);
    }
    ensure!(
        !out.as_object().unwrap().is_empty(),
        "役割・記憶が見つかりません"
    );
    Ok(out)
}
pub fn manifest(b: &V) -> Result<()> {
    let home = Path::new(b.s("home"));
    homes::check(b)?;
    let public = catalog::home_metadata(b);
    atomic(
        &home.join("bot.json"),
        &format!("{}\n", serde_json::to_string_pretty(&public)?),
    )?;
    atomic(
        &home.join("AGENTS.md"),
        &format!(
            "# {}\nボット専用のホームです。SOUL.md は役割、MEMORY.md は長期記憶、memory/ は詳細です。秘密情報や一時的な作業状態は保存しないでください。仕事の記録を更新してください。人の指示を優先します。このファイルと CLAUDE.md、bot.json は自動生成されます。\n",
            b.s("name")
        ),
    )?;
    atomic(&home.join("CLAUDE.md"), "@AGENTS.md\n")
}
