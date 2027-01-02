use super::*;
pub(super) mod changes;
pub(crate) mod composer;
pub(crate) mod chat_skills;
pub(crate) mod interaction;
pub(crate) mod chat_goal;
pub(crate) mod home_permissions;
pub(crate) mod offers;
const CHAT_ROWS:&str="SELECT c.*, (SELECT placement FROM dispatches WHERE worker=c.id ORDER BY id DESC LIMIT 1) AS workerPlacement, (SELECT due FROM continuations WHERE chat=c.id) AS resume_at, (SELECT MAX(id) FROM messages WHERE chat=c.id) AS latest,
 (SELECT value FROM settings WHERE name='chat.permission/'||c.id) AS permission_choice,
 CASE WHEN c.kind IN ('home','group') THEN
     (SELECT j.value FROM settings s JOIN json_each(CASE WHEN json_valid(s.value) THEN s.value END,'$.entries') j
       WHERE s.name='permission.follow/'||c.bot AND j.key=c.id) END AS permission_follow,
 (SELECT value FROM settings WHERE name='chat.target/'||c.id) AS staged_target,
 (SELECT value FROM settings WHERE name='chat.speed/'||c.id) AS service_tier,
 CASE WHEN c.kind='home' AND EXISTS(SELECT 1 FROM settings WHERE name IN ('chat.switch/'||c.id,'chat.blockedSwitch/'||c.id))
      THEN (SELECT agent FROM bots WHERE id=c.bot) END AS pending_agent,
 (SELECT json_extract(value,'$.permission') FROM settings
    WHERE name IN ('chat.switch/'||c.id,'chat.blockedSwitch/'||c.id) AND json_valid(value)) AS switch_permission,
 (SELECT created FROM messages WHERE chat=c.id ORDER BY id DESC LIMIT 1) AS latest_at,
 CASE WHEN c.room IS NULL
      THEN EXISTS(SELECT 1 FROM dispatches d WHERE d.parent=c.id AND d.state IN ('running','waiting')
         AND d.worker IS NOT NULL AND NOT EXISTS(SELECT 1 FROM worker_rest w WHERE w.dispatch=d.id)) END AS sidebarWorkerLive,
 CASE WHEN c.room IS NULL
      THEN EXISTS(SELECT 1 FROM dispatches d WHERE d.parent=c.id AND d.state IN ('running','waiting')) END AS sidebarWorkerPending,
 CASE WHEN c.room IS NULL AND c.kind='chat'
      THEN (SELECT MAX(finished) FROM messages m WHERE m.chat=c.id AND m.delivery IN ('sent','failed')) END AS sidebarTurnEnded,
 CASE WHEN c.room IS NULL AND c.kind='chat' THEN
     (SELECT CASE WHEN COUNT(*)=0 THEN -1 WHEN COUNT(d.ended)<COUNT(*) THEN 0 ELSE MAX(d.ended) END
      FROM dispatches d WHERE d.parent=c.id AND d.state NOT IN ('running','waiting')) END AS sidebarWorkerEnded,
 (SELECT delivery='failed' AND manual_stop=0 AND (lower(error) LIKE '%login%' OR lower(error) LIKE '%sign in%' OR error LIKE '%ログイン%' OR error LIKE '%サインイン%')
      FROM messages WHERE chat=c.id AND delivery!='saved' ORDER BY id DESC LIMIT 1) AS loginRequired,
 (SELECT CASE WHEN manual_stop=1 AND delivery='failed' THEN 'stopped' ELSE delivery END FROM messages WHERE chat=c.id AND delivery!='saved' ORDER BY id DESC LIMIT 1) AS last_delivery,
 (SELECT CASE WHEN m.delivery IN ('sent','failed') AND m.manual_stop=0 AND m.purpose NOT IN ('look','tidy','checkback','remote','question')
             AND (m.delivery='failed' OR (
                m.role!='report' AND (c.kind!='worker' OR NOT EXISTS(
                    SELECT 1 FROM dispatches d WHERE d.worker=c.id AND d.state IN ('running','waiting')))))
             AND (m.delivery='failed' OR coalesce(m.error,'')='')
             THEN m.id || ':' || CASE WHEN m.role='automation' THEN 'automation' ELSE c.kind END END
   FROM messages m WHERE m.chat=c.id AND m.delivery!='saved' ORDER BY m.id DESC LIMIT 1) AS result_key,
 (SELECT COUNT(*) FROM chat_messages WHERE chat=c.id AND id>c.seen AND role IN ('agent','peer','report','answer','failure')) + (SELECT count(*) FROM peer_questions q JOIN messages pm ON pm.id=q.post JOIN chats sender ON sender.id=pm.chat
    WHERE (q.unread=1 OR EXISTS(SELECT 1 FROM peer_room_answers ans WHERE ans.request=q.request AND ans.unread=1)) AND ((c.room IS NULL AND sender.id=c.id) OR
        (sender.room=c.room AND c.id=(SELECT id FROM chats visible WHERE visible.room=c.room
            AND visible.closed=0 ORDER BY visible.seat,visible.rowid LIMIT 1)))) AS unread,
 (SELECT COUNT(*) FROM messages WHERE chat=c.id AND delivery='running') AS running,
 (SELECT COUNT(*) FROM messages WHERE chat=c.id AND delivery='queued') AS queued,
 CASE WHEN c.kind='group' THEN (SELECT id FROM messages m WHERE m.chat=c.id AND m.operation IS NOT NULL
    AND m.delivery IN ('queued','running') AND m.manual_stop=0 AND m.root>c.stopped ORDER BY m.delivery,m.id LIMIT 1) END AS resumeMessage FROM chats c";
const PENDING_ROWS: &str = "SELECT id,chat,source,root,item,body,purpose,created,delivery FROM chat_messages WHERE role='peer' AND outcome='' AND delivery IN ('running','queued','sent','saved') ORDER BY id DESC LIMIT 100";
use sha2::{Digest, Sha256};
pub struct Store {
    pub conn: Connection,
    pub(super) database: Option<(u64, u64)>,
    // Only directories newly reserved by this write transaction are disposable.
    reserved: std::cell::RefCell<Vec<PathBuf>>,
    // Newly created group images are provisional until their post commits.
    pub(super) restore: std::cell::RefCell<Option<checkpoint::Restore>>,
    pub(super) uploaded_documents: std::cell::RefCell<Vec<(PathBuf,String)>>,
    pub(super) group_files: std::cell::RefCell<Vec<PathBuf>>,
    // Link mutations outside SQLite must be reversed on any later failure.
    pub(super) skill_edits: std::cell::RefCell<Vec<(PathBuf, PathBuf, bool)>>,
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
    pub closing: Vec<V>,
    pub close_locks: Vec<std::fs::File>,
    pub launch: Vec<i64>,
    pub mail_interrupt: Option<(i64,i64)>,
    pub link_dispatch: Option<i64>,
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
        include_str!("../v65.sql"),
        include_str!("../v66.sql"),
        include_str!("../v67.sql"),
        include_str!("../v68.sql"),
        include_str!("../v69.sql"),
        include_str!("../v70.sql"),
        include_str!("../v71.sql"),
        include_str!("../v72.sql"),
        include_str!("../v73.sql"),
        include_str!("../v74.sql"),
        include_str!("../v75.sql"),
        include_str!("../v76.sql"),
        include_str!("../v77.sql"),
        include_str!("../v78.sql"),
    ];
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_checked(path, None)
    }
    pub(super) fn open_owned(path: &Path, writes: &runtime::GroupWrites) -> Result<Self> {
        Self::open_checked(path, Some(writes))
    }
    fn open_checked(path: &Path, writes: Option<&runtime::GroupWrites>) -> Result<Self> {
        ensure!(writes.is_none_or(runtime::GroupWrites::owns_database), "保存先が閉じられました");
        fs::create_dir_all(path.join("updates"))?;
        let root = path.resolved()?;
        let path = root.join("bots.sqlite");
        if path.is_symlink() {
            ensure!(fs::metadata(&path).is_ok_and(|entry| entry.is_file()),
                "保存先のリンク先がありません。元のデータベースを復元してください");
        }
        let before = platform::file_identity(&path).ok();
        let conn = if let Some(writes) = writes {
            ensure!(writes.matches(before), "保存先が変更されました");
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?
        } else {
            Connection::open(&path)?
        };
        let database = platform::file_identity(&path).ok();
        ensure!(before.is_none() || before == database, "保存先が変更されました");
        ensure!(writes.is_none_or(|w| w.matches(database)), "保存先が変更されました");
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
        let db = Self {
            conn,
            database,
            root,
            group_delivery: None,
            mail_wake: None,
            reserved: Default::default(),
            restore: Default::default(),
            uploaded_documents: Default::default(), group_files: Default::default(),
            skill_edits: Default::default(),
            pending_mail: Default::default(),
        };
        projects::upgrade_ids(&db)?;
        // Assign identities to legacy folders and to indirect creations
        // (bot, group, import). Never derive identity from a reusable name.
        if db.has("SELECT 1 FROM folders f WHERE NOT EXISTS
            (SELECT 1 FROM settings WHERE name='folder.id/'||f.name)",[])? {
            db.exec("INSERT OR IGNORE INTO settings(name,value)
                SELECT 'folder.id/'||name,lower(hex(randomblob(16))) FROM folders",[])?;
        }
        db.conn.execute_batch("CREATE TEMP TRIGGER folder_identity AFTER INSERT ON main.folders
            BEGIN INSERT OR REPLACE INTO settings(name,value) VALUES('folder.id/'||NEW.name,lower(hex(randomblob(16)))); END;")?;
        Ok(db)
    }

    pub fn tx<T>(&self, write: bool, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.conn
            .execute_batch(if write { "BEGIN IMMEDIATE" } else { "BEGIN" })?;
        self.finish_transaction(f)
    }
    // A provider result or an in-memory session may be consumed exactly once.
    // Wait for the SQLite writer slot before entering such a transaction.
    pub(super) fn delivery_tx<T>(&self, writes: Option<&runtime::GroupWrites>, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let Some(writes) = writes else { return self.tx(true, f) };
        writes.begin_turn(self)?;
        self.finish_transaction(|| {
            ensure!(writes.owns_database(), "保存先が閉じられました");
            f()
        })
    }
    fn finish_transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let value = f();
        let mail = self.pending_mail.take();
        let mut restore=self.restore.take();
        let result = value.and_then(|v| {
            if let Some(first) = mail {
                self.record_mail_run(first)?;
            }
            if let Some(files)=restore.as_ref() {files.holds()?;}
            self.conn.execute_batch("COMMIT")?;
            Ok(v)
        });
        let reserved = self.reserved.take();
        let links = self.skill_edits.take();
        let group_files = self.group_files.take();
        let documents=self.uploaded_documents.take();
        if let Err(e) = result {
            let rollback=restore.as_mut().map(|files|files.rollback()).transpose();
            if !self.conn.is_autocommit() {
                // Keep the writer lock until the private files are removed. Never
                // remove a pre-existing image or a path replaced during the write.
                for (path,digest) in documents {
                    if let Err(error)=files::item_upload::rollback_document(self,&path,&digest){
                        eprintln!("転送を取り消したファイルの削除に失敗しました。{error:#}");
                    }
                }
                for path in group_files {
                    if let Err(error) = files::verify_group(self, &path)
                        .and_then(|_| Ok(fs::remove_file(&path)?)) {
                        eprintln!("投稿を取り消した画像の削除に失敗しました。{error:#}");
                    }
                }
                self.conn.execute_batch("ROLLBACK")?;
            }
            rollback.context(format!("作業先と会話の復元に失敗しました {e:#}"))?;
            let mut failures = Vec::new();
            for (dst, source, added) in links.into_iter().rev() {
                let restored = (|| -> Result<()> {
                    ensure!(dst.parent().is_some_and(|dir| dir.is_dir() && !dir.is_symlink()),
                        "スキルの保存先が変わりました");
                    if added {
                        ensure!(platform::link_target(&dst)? == source,"登録中のリンクが変更されました");
                        platform::unlink_dir(&dst)?;
                    } else {
                        platform::symlink(&source, &dst)?;
                    }
                    Ok(())
                })();
                if let Err(error)=restored { failures.push(format!("{} {error:#}",dst.display())); }
            }
            for home in reserved {
                if let Err(cleanup) = self.discard_reservation(&home) {
                    return Err(e.context(format!(
                        "作成途中のホームを削除できませんでした ({}): {cleanup}",
                        home.display()
                    )));
                }
            }
            if !failures.is_empty() {
                return Err(e.context(format!("スキルを復元できませんでした。{}", failures.join("、"))));
            }
            return Err(e);
        }
        if let Some(files)=restore {files.commit();}
        result
    }
    pub(crate) fn context_reader(root: PathBuf, budget: Duration) -> Result<Self> {
        let conn = Connection::open_with_flags(root.join("bots.sqlite"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(budget)?;
        Ok(Self {
            conn, root, database: None, group_delivery: None, mail_wake: None,
            reserved: Default::default(), restore: Default::default(), uploaded_documents: Default::default(), group_files: Default::default(), skill_edits: Default::default(), pending_mail: Default::default(),
        })
    }
    pub(super) fn reserve_group_home(&self, name: &str) -> Result<PathBuf> {
        let home = homes::reserve(self, name, true)?;
        if !self.conn.is_autocommit() {
            self.reserved.borrow_mut().push(home.clone());
        }
        Ok(home)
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
        let b = self.one("SELECT *, (SELECT value FROM settings WHERE name='bot.speed/'||bots.id) AS service_tier,
            (SELECT value FROM settings WHERE name='bot.project/'||bots.id) AS project_id FROM bots WHERE id=?", [k])?;
        homes::check(&b)?;
        Ok(b)
    }
    pub fn chat(&self, k: &str) -> Result<V> {
        self.one("SELECT c.*, (SELECT value FROM settings WHERE name='chat.permission/'||c.id) AS permission_choice,
          (SELECT value FROM settings WHERE name='chat.speed/'||c.id) AS service_tier,
          (SELECT json_extract(value,'$.permission') FROM settings WHERE name IN ('chat.switch/'||c.id,'chat.blockedSwitch/'||c.id) AND json_valid(value)) AS switch_permission
          FROM chats c WHERE c.id=?", [k])
    }
    pub fn ready(&self, c: &V) -> Result<()> {
        if c["kind"]=="worker" {
            ensure!(!dock::closing::pending(self,c.s("id"))?,"停止または解放を再確認してください");
        }
        ensure!(self.features()?.bots, "この実行先の Bots はオフです");
        let b = self.bot(c.s("bot"))?;
        ensure!(
            (!b.yes("paused") || c["kind"]=="worker") && !b.yes("archived") && !c.yes("closed"),
            "この会話は停止中です"
        );
        Ok(())
    }
    pub fn new_chat(&self, b: &V, title: &str, kind: &str, p: &V) -> Result<String> {
        let id = if kind == "group" {
            format!("bot-group-member-{}", Uuid::new_v4())
        } else { uid() };
        self.insert_chat(id,b,title,kind,p)
    }
    pub(crate) fn insert_chat(&self, id:String, b:&V, title:&str, kind:&str, p:&V) -> Result<String> {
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
        ensure!(p["model"].is_null() || p["model"].is_string() && models::valid_model(model), "モデル名を確認してください");
        let effort = p["effort"].as_str();
        ensure!(
            p["effort"].is_null() || effort.is_some_and(|e| models::valid_effort(a, e) && (a != "agy" || e.is_empty())),
            "推論量を確認してください"
        );
        let cwd = p["cwd"].as_str().unwrap_or(b.s("home"));
        if kind == "chat" && (p["model"].is_string() || effort.is_some()) {
            models::require_catalog_choice(
                Path::new(cwd), a, model, p["model"].is_string(), effort.unwrap_or(""), &V::Null,
            )?;
        }
        self.exec(
            "INSERT INTO chats(id,bot,title,kind,parent,room,item,cwd,agent,model,agent_effort,created) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, b["id"], text(title, 400)?, kind, p["parent"], p["room"], p["item"], cwd, a, model, effort, now()],
        )?;
        if kind == "chat" {
            projects::remember_chat(self,b,&id,cwd)?;
        }
        if kind == "chat" && p.yes("inheritLaunch") && a == b["agent"] && model == b["model"]
            && let Some(tier) = b.get("service_tier").filter(|v| v.is_string())
        {
            chats::set_tier(self, &format!("chat.speed/{id}"), a, tier)?;
        }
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
        if send && !p.yes("group") && self.has("SELECT 1 FROM chats WHERE id=? AND kind IN ('chat','home') AND room IS NULL",[c])? {
            queue::capacity(self,c,role=="owner" && p["source"].is_null() && p.s("purpose").is_empty(),0,body,&serde_json::from_str(&attachments)?,&p["skills"])?;
        }
        self.exec(
            "INSERT INTO messages(chat,role,body,created,delivery,item,question,source,reply_to,nonce,depth,root,purpose,attachments,steer)
 VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![c, role, if body.is_empty() && attachments!="[]"{body}else{text(body, if send && role=="owner" && p["purpose"]=="worker" { worker_cli::SPEC_LIMIT } else if !send || p.yes("group") { 400000 } else if p.yes("batch") { 256 * 1024 } else { 48000 })?}, now(), if send { "queued" } else { "saved" }, p["item"], p["question"], p["source"], p["reply_to"], p["nonce"], p.n("depth"), root, p.s("purpose"), attachments, p.yes("steer")],
        )?;
        let id = self.last();
        if send {
            let origin = match (role, p.s("purpose")) {
                ("setup", "greeting" | "greeting-retry") => Some("bot-created"),
                ("notice", "offer-answer") => Some("card-answer"),
                ("owner", "takeover") => Some("took-over"),
                _ => None,
            };
            if let Some(origin) = origin {
                context::input::save(self, c, id, &json!({"origin":origin}))?;
            }
        }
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
    fn transcript(&self, c: &V, p: &V, out: &mut V) -> Result<()> {
        let id = c.s("id");
        let room_page = p.yes("roomPage") && c["room"].is_string();
        if room_page && (c.yes("closed") || !rooms::active_group_room(self, c.s("room"))?) {
            out["messages"] = json!([]);
            return Ok(());
        }
        let mut ms = if room_page {
            let (rows, next) = group::pages::desktop(self, c, p)?;
            if !next.is_null() { out["roomReplyNext"] = next; }
            rows
        } else {
            self.rows(
                "SELECT m.*, CASE WHEN m.delivery='failed' THEN
                    (SELECT dispatch_failure FROM timings WHERE message=m.id) END AS dispatchFailure
                 FROM chat_messages m JOIN chats c ON m.chat=c.id
 WHERE (c.id=? OR c.room=?) AND m.role!='copy' AND (m.role!='woken' OR c.room IS NOT NULL OR m.delivery='failed') AND m.id<? ORDER BY m.id DESC LIMIT ?",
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
        let can_display_visuals = offers::owner(p).is_ok()
            && ms.iter().any(|m|m["role"]=="agent" && m.s("body").contains("::orca-visual{"))
            && !context::github_chat(self,id)?;
        for m in &mut ms {
            if can_display_visuals && m["role"] == "agent" {
                visuals::annotate(c, m);
            }
            if m["role"] == "tool" && m["purpose"] == "automation-result" {
                jobs::notes::display(self, c, m)?;
            }
            if m["role"] == "automation" {
                m["runCard"] = json!(schedule::run_card(self, m.s("chat"), m.n("id"))?);
            }
            if let Some(s) = m["at_turn"].as_str() {
                m["at_turn"] = serde_json::from_str(s)?;
            }
            if let Some(s) = m["card"].as_str() {
                m["card"] = serde_json::from_str(s)?;
                if m["role"]=="owner" && c["room"].is_null() && offers::owner(p).is_ok()
                    && m["card"]["hostInput"]["skills"].is_array() {
                    m["skills"]=chat_skills::saved(m);
                }
                context::input::for_output(m)?;
                if m["role"] == "system" && m["purpose"] == "tool-added" && m["chat"] == c["id"]
                    && m["card"]["toolAdded"]["bot"] == c["bot"] && let Ok(b) = self.bot(c.s("bot"))
                    && let Ok(own) = mcp::parse_owned(self, b.s("tools")) {
                    let card = &mut m["card"]["toolAdded"];
                    let server = own.get(card.s("name"));
                    card["installed"] = json!(server.is_some());
                    card["codexLogin"] = json!(server.is_some_and(|s| mcp::codex_login::supported(s,b.s("agent"))));
                    card["revision"] = b["revision"].clone();
                }
                if m["card"]["botRequest"].is_object() { mail::cards::read(self,m)?; }
                if m["card"]["botOffer"].is_object() {
                    let row=self.rows("SELECT o.choice,o.target,c.id AS chat FROM bot_offer_choices o LEFT JOIN chats c ON c.bot=o.target AND c.kind='home' WHERE o.source=? AND o.offer=?",params![c["bot"],m["card"]["botOffer"]["offerId"]])?.pop();
                    if row.as_ref().is_some_and(|r|r["choice"]=="reserved") {
                        m["card"]["botOffer"]["remote"]=offers::source(self,&m["card"]["botOffer"])?;
                    }
                    if row.as_ref().is_some_and(|r|r["choice"]=="dismissed"){
                        m["card"]["botOffer"]["dismissed"]=json!(true);
                    }else{
                        m["card"]["botOffer"]["answer"] = json!(row);
                    }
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
            memorylog::receipts::annotate(self,c,p,&mut ms,&page)?;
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
        if let Some(room)=c["room"].as_str() && !c.yes("closed") && !p.yes("shareViewer") && p["viewerChat"].is_null() {
            out["groupQuestions"]=json!(group::questions::waiting(self,room)?);
        }
        if c["room"].is_null() && matches!(c.s("kind"),"home"|"chat") && !p.yes("shareViewer") {
            out["askedQuestions"]=json!(asked::open(self,c.s("id"))?);
        }
        out["messages"] = V::Array(ms);
        Ok(())
    }
    fn snapshot(&self, p: &V) -> Result<V> {
        let changes = changes::Changes::read(&self.root.join("updates"));
        let revision = changes.revision();
        if p.yes("roomEarlier") || p["roomReplyPage"].is_object() {
            let seat = self.chat(p.field("chat", 128)?)?;
            let room = p.field("room", 128)?;
            ensure!((p["roomReplyPage"].is_object() || p["before"].as_i64().is_some_and(|n| n < 0))
                && seat["room"] == room && !seat.yes("closed") && rooms::active_group_room(self, room)?,
                "現在のグループ会話を選択してください");
            let mut rooms = json!(self.rows("SELECT * FROM rooms WHERE id=?", [room])?);
            peer::roster::annotate(self, &mut rooms)?;
            let mut out = json!({"root":self.root,"environmentId":servers::identity(self)?,"revision":revision,
                "rooms":rooms,"chats":self.rows("SELECT id,room,closed FROM chats WHERE room=? AND closed=0", [room])?,
                "before": p["before"]});
            self.transcript(&seat, &json!({"before":p["before"],"roomPage":true,"roomReplyPage":p["roomReplyPage"]}), &mut out)?;
            return Ok(out);
        }
        if let Some(rooms) = p["since"].as_str().and_then(|r| changes.rooms_after(r)) {
            return self.room_delta(p, &revision, &rooms);
        }
        let mut out = json!({"unseenSuggestions":self.one("SELECT count(*) AS n FROM active_suggestions WHERE seen=0",[])?.n("n"),"revision":revision,"root":self.root,"timer":schedule::state(self)});
        out["workerSettings"] = workers::preferences(self)?;
        out["resumeWorkOnRestart"]=json!(restart::enabled(self)?);
        out["continueAfterUsageLimit"]=json!(limit::onward::enabled(self)?);
        if !p.yes("rail") && offers::owner(p).is_ok() {
            out["restart"]=restart::snapshot(self)?;
        }
        out["workerHostNow"] = json!(now());
        out["jobsReadAt"] = out["workerHostNow"].clone();
        out["createProtocol"] = json!(1);
        out["offerProtocol"] = json!(1);
        out["offerRuntime"] = rpc::offer_runtime();
        out["offerRoot"] = json!(hash(&self.root.to_string_lossy()));
        out["offerBindings"] = proposals::bindings(self)?;
        out["switchProtocol"] = json!(1);
        out["wslHost"] = json!(servers::wsl());
        out["groupUploads"]=json!(true);
        out["chatUploads"]=json!(1);
        out["chatSkills"]=json!(1);
        out["mixedPaste"]=json!(cfg!(windows));
        out["rewindFiles"]=json!(1);
        out["groupCompact"]=json!(true);
        out["chatDeleteSupported"] = json!(true);
        out["itemCapabilities"] = json!(["bots.item-waiting.v1","items.wait-ended.v1","bots.item-reassign.v1","comment-id","skip","item-uploads","skills"]);
        out["scheduleChatSupported"] = json!(true);
        out["github"] = github::summary(self)?;
        out["features"] = self.features()?.json();
        out["lan"] = lan::summary(self)?;
        if let Some(req)=self.rows("SELECT value FROM settings WHERE name='ui.open' AND json_extract(value,'$.expires')>?",[now()])?.first(){
            out["open"]=serde_json::from_str(req.s("value"))?;
        }
        for (k, sql) in [
            (
                "bots",
                "SELECT id,name,home,face,outfit,color,folder,project,CASE WHEN json_valid(preferences) THEN json_array_length(preferences,'$.projectSecretGrants') END AS projectGrantCount,agent,model,paused,muted,archived,created,revision,delegate,effort,permission,idle,follow,position,portrait,emoji,avatar_revision,auto_tidy,stale_days,(SELECT CAST(value AS INTEGER) FROM settings WHERE name='sidebar.rank/bot/'||bots.id) AS sidebarRank,(SELECT value FROM settings WHERE name='bot.speed/'||bots.id) AS service_tier,CASE WHEN json_valid(preferences) THEN json_extract(preferences,'$.notifications') END AS notification_prefs FROM bots WHERE id NOT LIKE 'project:%' ORDER BY position,created,rowid",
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
                "SELECT rooms.*,rowid AS threadOrder,(SELECT CAST(value AS INTEGER) FROM settings WHERE name='sidebar.rank/room/'||rooms.id) AS sidebarRank FROM rooms WHERE archived=0 ORDER BY position,created,rowid",
            ),
            (
                "items",
                "SELECT a.*,m.id AS question_move,CASE WHEN m.id IS NOT NULL THEN
                    m.actor='owner' OR NOT (m.kind='ask' OR (m.kind='state' AND m.body='needs_you'))
                  END AS superseded FROM item_activity_rows a
                  LEFT JOIN events m ON m.id=CASE WHEN a.state='needs_you' THEN (
                    SELECT max(e.id) FROM events e WHERE e.item=a.id AND e.kind IN ('state','ask','answer'))
                  END WHERE a.retired_bot IS NULL ORDER BY updated DESC,id DESC",
            ),
            (
                "questions",
                "SELECT q.*,(SELECT count(*) FROM questions original WHERE original.item=q.item AND original.event_id=q.event_id) AS groupSize,
                  json_extract(e.detail,'$.ask.context') AS context FROM questions q LEFT JOIN events e ON e.id=q.event_id WHERE q.answer IS NULL AND q.canceled=0 ORDER BY q.id",
            ),
            (
                "requests",
                "SELECT * FROM requests WHERE state='open' ORDER BY id",
            ),
            ("jobs", "SELECT s.*,c.bot AS ownerBot,e.id AS latestId,coalesce(e.status,m.delivery) AS latestStatus,
                coalesce(m.finished,e.ack_at,e.created) AS latestAt,
                EXISTS(SELECT 1 FROM executions a JOIN messages b ON b.id=a.message
                    JOIN chats origin ON origin.id=a.chat
                    WHERE a.job=s.id AND origin.bot=c.bot AND a.status IS NULL AND b.delivery IN ('queued','held','running')) AS running
                FROM schedules s JOIN chats c ON c.id=s.chat
                LEFT JOIN executions e ON e.id=(SELECT max(x.id) FROM executions x JOIN chats src ON src.id=x.chat WHERE x.job=s.id AND src.bot=c.bot)
                LEFT JOIN messages m ON m.id=e.message ORDER BY s.id"),
            (
                "projectJobs",
                "SELECT c.id,c.bot,b.agent,b.project AS root FROM chats c JOIN bots b ON b.id=c.bot WHERE c.bot LIKE 'project:%' AND c.kind='chat'",
            ),
            (
                "streams",
                "SELECT s.* FROM streams s JOIN messages m ON m.id=s.message WHERE m.delivery='running'",
            ),
            ("approvals", "SELECT a.*, c.kind='worker' AS isWorker FROM approvals a JOIN chats c ON c.id=a.chat WHERE a.state='open' ORDER BY a.created DESC,a.id DESC"),
            (
                "runs",
                "SELECT r.*, EXISTS(SELECT 1 FROM settings s WHERE s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id) AS selected FROM runs r ORDER BY id DESC",
            ),
            ("gates", "SELECT * FROM gates WHERE answer IS NULL"),
            ("deps", "SELECT * FROM deps"),
            (
                "dispatches",
                "SELECT id,item,worker,parent,origin,created,ended,state,start_issue,ready,deadline,EXISTS(SELECT 1 FROM worker_rest w WHERE w.dispatch=dispatches.id) AS idle,exit_reason,progress_note,progress_updated,branch,parent_workspace,repository,worktree,placement,pull_request,substr(summary,1,120) AS summary,settled,acknowledged,kept,release_at,CASE WHEN json_valid(report_data) THEN json_extract(report_data,'$.messageId') END AS acceptedReport,CASE WHEN json_valid(start_facts) THEN json_extract(start_facts,'$.keepReason') END AS keepReason FROM dispatches WHERE id IN (SELECT id FROM dispatches ORDER BY id DESC LIMIT 200)
                 OR id=(SELECT max(id) FROM dispatches WHERE worker=?1)
                 OR (parent=?1 AND ended IS NULL AND worker IS NOT NULL) ORDER BY id DESC",
            ),
            (
                "suggestions",
                "SELECT * FROM active_suggestions ORDER BY id DESC",
            ),
            (
                "lookPolicies",
                "SELECT l.*,s.enabled,EXISTS(SELECT 1 FROM current_looks r WHERE r.bot=l.bot AND r.delivery IN ('queued','held','running')) AS activeLook FROM look_policy l LEFT JOIN schedules s ON s.id=l.job",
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
            } else if k=="dispatches" {
                V::Array(self.rows(sql,params![p["chat"]])?)
            } else {
                V::Array(self.rows(sql, [])?)
            }
        }
        if !p.yes("rail") {
            let selected=out["chats"].as_array().and_then(|rows|rows.iter().find(|c|c["id"]==p["chat"])).map(|c|c["bot"].clone());
            for row in out["lookPolicies"].as_array_mut().into_iter().flatten(){
                row["policy"]=json!(look::policy(row).to_string());
                if selected.as_ref()==Some(&row["bot"]) || row.yes("activeLook"){row["state"]=look::state(self,row,now())?;}
            }
        }
        let waits=out["jobs"].as_array_mut().unwrap();
        for j in waits.iter_mut().filter(|j|j.s("definition").contains("\"on\"")){
            if let Ok(d)=serde_json::from_str::<V>(j.s("definition")) && d["bot"]["botId"]==j["ownerBot"]
                && let Some(w)=jobs::filters::warning(self,&d,j.s("ownerBot"))?{ j["wontFire"]=w; }
        }
        if waits.iter().any(|j|j["deadline"].is_number()){
            let claimed=schedule::claimed_waits(self)?;
            for j in waits.iter_mut().filter(|j|j["deadline"].is_number()){
                j["claimed"]=json!(claimed.contains(&j.n("id")));
            }
        }
        for approval in out["approvals"].as_array_mut().into_iter().flatten() {
            if approval.yes("isWorker") { queries::approvals::sanitize(approval); }
        }
        if !p.yes("rail") {
            let github = self.features()?.github;
            for row in out["executions"].as_array_mut().unwrap() {
                if row["delivery"] == "failed" {
                    row["runCard"] =
                        json!(schedule::run_card(self, row.s("chat"), row.n("message"))?);
                }
            }
            if let Some(source) = p["chat"].as_str() {
                out["workerElsewhere"] = dock::elsewhere(self,source,now(),&mut None)?;
            }
            for row in out["dispatches"].as_array_mut().unwrap() {
                row["settlement"] = dock::settlement(row)?;
                row["changedAt"] = row["ended"].as_i64().or(row["progress_updated"].as_i64()).or(row["ready"].as_i64()).map_or_else(||row["created"].clone(),|n|json!(n));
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
            "SELECT f.name,f.icon,f.color,(SELECT value FROM settings WHERE name='folder.id/'||f.name) AS folderId FROM folders f ORDER BY f.position,f.rowid",
            []
        )?);
        out["sidebarLoose"] = json!(sidebar::loose(self)?);
        out["sidebarMembers"] = sidebar::member_orders(self)?;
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
            if matches!(c.s("kind"), "home" | "chat") && c["room"].is_null() {
                let allowed=!context::github_chat(self,id)?;
                if !c.yes("closed") && !p.yes("shareViewer") && p["viewerChat"].is_null(){
                    out["queue"]=queue::snapshot(self,&c)?;
                    if offers::owner(p).is_err() {
                        for card in out["queue"]["cards"].as_array_mut().into_iter().flatten() {
                            if let Some(fields) = card.as_object_mut() { fields.remove("skills"); }
                        }
                    } else if let Some(mode) = interaction::snapshot(self, &c)? {
                        out["composerMode"] = mode;
                    }
                }
                if allowed {
                    out["composerGoal"] = chat_goal::read(self, &c).unwrap_or_default();
                }
                out["forkAvailability"] = json!({
                    "chat":id,
                    "workingDirectory":Path::new(c.s("cwd")).is_dir(),
                    "allowed":allowed,
                });
                if allowed && !c.yes("closed") && offers::owner(p).is_ok() {
                    out["forkAvailability"]["source"] = rooms::side_source(self, &c)?;
                }
            }
            if p["book"].is_object() {
                out["book"] = queries::book(self, &c, &p["book"])?;
            }
            if c["kind"]=="worker" {
                out["workerTurn"] = workers::running_turn(self,&c)?;
            }
            self.transcript(&c, p, &mut out)?;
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
        out["permissionDefaults"] = home_permissions::defaults(self)?;
        out["queueFollow"] = json!(self.has(
            "SELECT 1 FROM settings WHERE name='follow.queue' AND value='1'",
            []
        )?);
        out["environmentId"] = json!(servers::identity(self)?);
        out["personalMentions"] = mentions::routes::menu(&out,p.s("chat"));
        out["groupBindingProtocol"] = json!(1);
        out["forkSourceProtocol"] = json!(1);
        out["peerWorkers"] = json!(peer::worker_rows(self)?);
        out["sidebarPeerEnds"] = json!(self.rows(
            "SELECT i.chat,MAX(q.finished) AS at FROM peer_questions q
            JOIN items i ON i.id=q.item JOIN chats c ON c.id=i.chat
            WHERE q.finished IS NOT NULL AND c.room IS NULL AND c.kind='chat' AND c.closed=0
            GROUP BY i.chat",
            [],
        )?);
        if p.yes("editor") {
            out["choices"] = queries::agents(self)?;
        }
        if let Some(rows)=out["items"].as_array_mut() {
            let active=items::pr::active(self,None)?;
            for row in rows.iter_mut().filter(|row|active.contains(&row.n("id"))) {row["open_work"]=json!(1);}
        }
        if let Some(id) = p["item"].as_i64() {
            if offers::owner(p).is_ok() {
                // A disconnected skill source must not hide the item or its history.
                out["itemSkills"]=items::skills::choices(self,id).unwrap_or_default();
            }
            if let Some(n) = p["itemHistoryLimit"].as_i64() {
                let limit = n.clamp(1, 10000);
                let mut rows = self.rows("SELECT * FROM events WHERE item=? ORDER BY id DESC LIMIT ?", params![id, limit + 1])?;
                out["earlierItemEvents"] = json!(rows.len() > limit as usize);
                rows.truncate(limit as usize);
                rows.reverse();
                out["events"] = V::Array(rows);
            } else {
                out["events"] = V::Array(self.rows("SELECT * FROM events WHERE item=? ORDER BY id", [id])?);
            }
            out["links"] = V::Array(self.rows("SELECT * FROM item_link_activity WHERE item=? ORDER BY id", [id])?);
        }
        if p["activity"].is_object() {
            out["activity"] = queries::activity(self, &p["activity"])?;
        }
        Ok(out)
    }
    pub fn call(&self, op: &str, p: &V) -> Result<V> {
        if restart::method(op){return restart::call(self,op,p);}
        if prompts::method(op){return prompts::call(self,op,p);}
        if offers::restricted(op){return offers::call(self,op,p);}
        if op=="offer.create"{return proposals::publish(self,p,None);}
        if op == rooms::write_answers::LOOKUP {
            return rooms::write_answers::answer(self, p);
        }
        // Untracked bots.create enters call again as bot.save via local::route.
        // Join the attempt only once, at the actual write operation.
        let tracked=rooms::write_answers::tracks(op,p);
        let flight=if (op=="bot.save" || op=="bots.create" && tracked) && !p["fromOffer"].is_null(){
            Some(offers::flight(self,p)?)
        }else{None};
        if tracked {
            return rooms::write_answers::create(self, op, p, |receipt| {
                let operation = if matches!(op, "bot.save" | "bots.create") { "bot.save" } else { "room.create" };
                let write=||self.call_impl(operation,p,Some(receipt));
                if let Some(shared)=flight {
                    shared.run(write,|result|receipt.finish(self,result))
                }else{write()}
            });
        }
        if let Some(shared)=flight{
            return shared.run(||self.call_impl(op,p,None),|_|Ok(()));
        }
        let mut out = self.call_impl(op, p, None)?;
        if op == "bots.list" || matches!(op, "snapshot" | "bots.connectors.inventory") && out["workDefaults"].is_object() {
            work_intro::list(self, p, &mut out);
        }
        Ok(out)
    }
    fn call_impl(&self, op: &str, p: &V, receipt: Option<&rooms::write_answers::Receipt<'_>>) -> Result<V> {
        if op.starts_with("bots.items.") || op.starts_with("item.") || op=="local.items" {
            rooms::verify_origin(self,p)?;
            if !matches!(op,"item.file"|"bots.items.chatOpenTarget"|"bots.items.list"|"bots.items.show"|"bots.items.owner.list"|"bots.items.owner.show") {
                ensure!(!self.conn.is_readonly(rusqlite::MAIN_DB)? && self.one("PRAGMA query_only",[])?.n("query_only")==0,
                    "items_read_only: 仕事の保存先は読み取り専用です");
            }
            ensure!(self.features()?.bots,"この実行先の Bots はオフです");
        }
        if op.starts_with("bots.chat") || matches!(op, "bots.session.start" | "local.session"
            | "local.adopt" | "local.reset" | "chat.tab" | "chat.delete" | "chat.rename"
            | "chat.close" | "chat.reopen" | "chat.batch-close" | "chat.batch-seen") {
            rooms::verify_origin(self, p)?;
            ensure!(self.features()?.bots, "この実行先の Bots はオフです");
        }
        if op.starts_with("project.") {
            if op=="project.task" { offers::owner_fields(p)?; } else { offers::owner(p)?; }
            rooms::verify_origin(self,p)?;
        } else if op=="bots.list" {
            rooms::verify_origin(self,p)?;
        }
        if look::owner_action(op){
            offers::owner(p)?;
            rooms::verify_origin(self,p)?;
            ensure!(self.features()?.bots,"この実行先の Bots はオフです");
        }
        if local::notes_request(op) {
            rooms::verify_origin(self,p)?;
            ensure!(self.features()?.bots, "この実行先の Bots はオフです");
            if let Some(id) = p["callerSessionId"].as_str() {
                let chat = self.chat(arguments::chat(self,id)?.as_str().unwrap_or(""))?;
                ensure!(chat["bot"]==p["bot"] && !chat.yes("closed") && chat["kind"]!="worker", "本人の会話を確認してください");
                ensure!(!self.has("SELECT 1 FROM messages WHERE chat=? AND delivery='running' AND purpose IN ('look','tidy')",[chat.s("id")])?,"確認中は読み取り専用です");
            }
        }
        if op == "note.read" { return memory_files::document(self,p); }
        match op {
            "project.list" if p["kind"]=="standalone" => return self.tx(false, ||projects::standalone(self,op,p)),
            "project.create" if p["kind"]!="standalone" => return projects::admission::create(self,p),
            "project.addFolder" => return projects::batch::step(self,p),
            "project.inspect" => return projects::admission::inspect(self,p),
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
        if op=="chat.uploadAttachment" {
            return self.tx(true,||files::chat_upload::receive(self,p));
        }
        if matches!(op,"room.upload"|"room.releaseImages"){
            return self.tx(true,||files::group_upload::receive(self,op,p));
        }
        if op == "peer.status" {
            return peer::status(self, p);
        }
        let prepared;
        let p = if matches!(op, "room.create" | "room.update") && !p["remoteBots"].is_null() {
            rooms::group_input(self, op, p)?;
            prepared = peer::roster::prepare_for(self, p, op == "room.update")?;
            &prepared
        } else {
            p
        };
        if matches!(op,"tick"|"timer.set") {rooms::verify_origin(self,p)?;}
        if op == "tick" {
            github::background(self);
        }
        if let Some(name) = op.strip_prefix("bots.github.") {
            if name == "send" {
                rooms::verify_origin(self, p)?;
            }
            return github::call(self, name, p);
        }
        if matches!(op, "bots.import.sources"|"bots.skillProjects.scan"|"home.browse"|"skills"|"bots.work.forget"|"local.forget"|"bots.work.list"|"local.home"|"bots.chat.open"|"import.selection") {
            rooms::verify_origin(self,p)?;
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
            "portrait" => {
                rooms::verify_origin(self, p)?;
                return files::portrait(p);
            }
            "models.list" => return models::list(self, p),
            "skills" => return files::skills(self, p, None),
            "home.browse" => return files::browse(self, p),
            "item.refreshPrs" => return items::pr::refresh(self,p),
            "item.file" => return self.tx(false, ||items::open_file(self,p)),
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
            "snapshot" => return self.tx(false, || {
                rooms::verify_origin(self, p)?;
                let hit = queries::verify_search_hit(self, p)?;
                let mut snapshot = self.snapshot(p)?;
                if let Some(observer)=p.get("roomObserver") {
                    offers::owner(p)?;
                    let news=peer::room_mail::arrivals(self,observer)?;
                    if !news.is_null() { snapshot["roomArrivals"]=news; }
                }
                if let Some(id) = hit {
                    snapshot["verifiedSearchHit"] = json!(id);
                }
                Ok(snapshot)
            }),
            "chat.index" | "chat.skills" | "chat.visual" | "chat.earlier" | "chat.rewindCheck" | "chat.rewindResult" | "chat.completions" | "chat.prepareAttachment" =>
                return self.tx(false, || composer::read(self, op, p)),
            "chat.replyTarget" => return self.tx(false, || rooms::reply_target(self, p)),
            "chat.sideStatus" => return self.tx(false, || rooms::side_status(self, p)),
            "bots.connectors.inventory" => return self.tx(false, || connectors::inventory(self)),
            "bots.connectors.list" => return self.tx(false, || connectors::list(self, p)),
            "timer.set" => return schedule::set_timer(self, p.yes("enabled")),
            "profile" => {
                rooms::verify_origin(self, p)?;
                let bot = self.bot(p.s("bot"))?;
                let mut profile = if p.yes("toolSummary") {
                    self.profile_fields(self.read_profile(bot, true)?)?
                } else {
                    self.profile(bot)?
                };
                if p.yes("editor") {
                    profile["choices"] = queries::agents(self)?;
                    profile["projects"] = projects::list(self)?;
                    profile["folders"] = V::Array(
                        self.rows("SELECT name FROM folders ORDER BY position,rowid", [])?
                            .into_iter()
                            .map(|r| r["name"].clone())
                            .collect(),
                    );
                }
                profile["sharedNames"] = json!(
                    mcp::shared(self, &profile).unwrap_or_else(|_|json!({}))
                        .as_object()
                        .unwrap()
                        .keys()
                        .collect::<Vec<_>>()
                );
                if p.yes("requesterRoutes") && self.features()?.github {
                    profile["requesterRoutes"]=json!(github::requester_routes(self,p.s("bot"))?);
                }
                if p.yes("toolSummary") {
                    match mcp::info(self, p, "bots.tools.list") {
                        Ok(tools) => profile["toolState"] = tools,
                        Err(e) => profile["toolError"] = json!(e.to_string()),
                    }
                    profile["maintenance"] = tidy::public_view(self, p.s("bot"))?;
                    memory_files::topics(self, &mut profile, false);
                    profile.as_object_mut().unwrap().remove("tools");
                }
                return Ok(profile);
            }
            "history" => {
                let mut row = self.one(
                    "SELECT * FROM revisions WHERE id=? AND bot=?",
                    params![p["id"], p["bot"]],
                )?;
                if row["file"]=="MEMORY.md" { memorylog::protect(&mut row)?; }
                return Ok(row);
            }
            "import.selection" => {
                ensure!(self.features()?.bots, "この実行先の Bots はオフです");
                let mut source = json!({"app":"export","path":p["path"],"files":p["files"]});
                profile_cli::import_selection(&mut source)?;
                return Ok(source);
            }
            "import.sources" => {
                rooms::verify_origin(self, p)?;
                return local::sources(self);
            }
            "import.preview" => {
                rooms::verify_origin(self, p)?;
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
        let _resend=if op=="local.again"{Some(runtime::lock(self,&format!("automation-resend-{}",p.n("execution")))?)}else{None};
        if op == "local.again" {
            schedule::claim_again(self, p)?;
        }
        if op == "message.retry" {
            ensure!(
                !self.has("SELECT 1 FROM messages WHERE id=?1 AND role='automation' UNION ALL SELECT 1 FROM executions WHERE message=?1 UNION ALL SELECT 1 FROM restart_attempts WHERE message=?1", params![p["id"]])?,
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
        let mut pending_task = None;
        let mut adopted = false;
        let transaction = self.tx(true, || {
            let mut out = if let Some(saved)=dock::closing::restore(self,op,p,&mut fx)? {
                saved
            } else if op == "project.task" {
                rooms::verify_origin(self,p)?;
                projects::task(self, p, &mut pending_task)?
            } else {
                self.change(op, p, &mut fx)?
            };
            adopted = op == "local.adopt" && out["adopted"] == true;
            if self.conn.total_changes() != before {
                mail::requests::reconcile(self, &mut fx)?;
            }
            // Record the committed mutation together with the change, before any worker is woken.
            if !fx.closing.is_empty() {
                dock::closing::save(self,op,p,&fx,&out)?;
            } else if op != "local.check" || !mail::waiting(p, &out) {
                mail::commit(self, p, &mut out)?;
            }
            if let Some(receipt) = receipt {
                receipt.accept(self, &out)?;
            }
            Ok(out)
        });
        if adopted && transaction.is_err() {
            // The new Agent may already be in bot.json. Re-read the committed
            // owner under the writer lock before repairing the generated files.
            if let Err(error) = self.tx(true, || {
                let old = self.chat(p.s("chat"))?;
                manifest(&self.bot(old.s("bot"))?)
            }) {
                eprintln!("ホーム設定を復旧できませんでした: {error}");
            }
        }
        let mut result = transaction?;
        if op=="local.mail" {
            mail::after_send(self,p,&mut result,&mut fx);
        }
        let closing=!fx.closing.is_empty();
        if closing {
            dock::closing::complete(self,op,p,&mut result,&mut fx,runtime::hc)?;
        }
        if let Some(task) = pending_task {
            task.commit();
        }
        drop(switch);
        if op=="wake" && p["room"].is_string(){runtime::resume_room(self,p,&mut fx)?;}
        let close_effects = match op {
            "room.delete"=>Some(runtime::flush(self,std::mem::take(&mut fx))),
            "room.stop"=>Some(runtime::flush_stop(self,std::mem::take(&mut fx),&mut result)),
            _=>None,
        };
        let mut publication_errors = vec![];
        if self.conn.total_changes() != before {
            let changed_room = match op {
                "room.post" => p["room"].as_str().map(str::to_owned),
                "chat.seen" | "chat.unseen" => self
                    .chat(p.s("chat"))
                    .ok()
                    .and_then(|c| c["room"].as_str().map(str::to_owned)),
                _ => None,
            };
            let publication = self.signal_room(changed_room.as_deref()).and_then(|_| self.journal());
            if let Err(error) = publication {
                // A pause has already revoked the old terminal. A failed
                // notification must not skip the matching stop or resume.
                let pause = (op == "bot.toggle" && p["field"] == "paused")
                    || (op == "sidebar.apply" && matches!(p.s("action"), "pause" | "resume"));
                if !closing && !pause && !matches!(op, "bot.save" | "bot.controls" | "room.create" | "room.update" | "room.thread" | "local.rename" | "room.post" | "room.delete" | "room.stop" | "local.reset" | "local.adopt" | "local.home" | "chat.queue" | "stop" | "chat.sendChecked" | "chat.sendReferenced" | "chat.setInteractionMode")
                    && !(op == "chat.fork" && p["question"].is_string())
                {
                    return Err(error);
                }
                publication_errors.push(format!("保存済みですが、更新を通知できませんでした。{error:#}"));
            }
        }
        // The post and all its turns are durable by now. The desktop runtime
        // can deliver after acceptance, even if the posting view closes.
        if op == "room.post"
            && let Some(delivery) = &self.group_delivery
        {
            fx.wake.retain(|id| !delivery.enqueue(id));
        }
        let mut errors = close_effects.unwrap_or_else(|| {
            if op == "room.post" { runtime::flush_room(self, fx) } else { runtime::flush(self, fx) }
        });
        if closing {
            publication_errors.append(&mut errors);
        }
        if !publication_errors.is_empty() {
            if closing || matches!(op, "room.delete" | "bot.save" | "bot.controls") {
                result["warnings"] = json!(publication_errors);
            } else {
                errors.append(&mut publication_errors);
            }
        }
        if (matches!(op, "local.run" | "run.resume" | "run.start")
            || (op == "mods.setEnabled" && p["feature"] == "bots" && p.yes("enabled")))
            && let Err(e) = coordinator::ensure_running(self)
        {
            errors.push(e.to_string());
        }
        if (op == "local.worker" || op == "worker.start")
            && result["dispatchId"].is_i64()
            && (errors.is_empty() || workers::launch_unknown(self,result.s("chat"))?)
        {
            workers::readiness(self, &mut result)?;
        }
        if op == "local.open" && errors.is_empty() {
            result = mail::location(self,p)?;
        }
        if op == "chat.take" && !p.s("space").is_empty() {
            workspace::settle(self, &result, errors.is_empty())
                .context("引き継ぎの確定または復元に失敗しました。担当を確認してください")?;
            if !errors.is_empty()
                && result["handoff"].is_number()
                && !self.has(
                    "SELECT 1 FROM workspaces WHERE handoff=?",
                    [result.n("handoff")],
                )?
            {
                let current=self.rows("SELECT chat,created FROM workspaces WHERE space=? OR folder=?",
                    params![p["space"], p["folder"]])?.pop();
                let status=match current {
                    Some(w) if w["chat"]==p["from"] && w["created"]==p["fromStamp"] =>
                        "引き継ぎを取り消し、元の担当に戻しました",
                    Some(_) => "担当が再度変わったため復元しませんでした",
                    None if !p.s("from").is_empty() => "引き継ぎを取り消しましたが元の担当に戻せませんでした",
                    None => "引き継ぎを取り消しました",
                };
                bail!("{status}　{}", errors.join(" / "));
            }
        }
        if self.group_delivery.is_none()
            && (matches!(op, "peer.delegate" | "peer.stopWorker" | "peer.respond")
                || matches!(op,"worker.start"|"local.worker") && result.s("dispatchId").starts_with("peer:")
                || op == "room.post" && result["remoteAsks"].is_array())
            && let Err(e) = rpc::start(self)
        {
            errors.push(e.to_string());
        }
        if !errors.is_empty() {
            if op=="local.look" && self.has("SELECT 1 FROM current_looks WHERE message=? AND sent IS NULL AND delivery='failed'",params![result["message"]])? {
                result["started"]=json!(false);
            }
            result["errors"] = json!(errors);
        }
        if let Some(receipt) = receipt
            && let Err(error) = receipt.finish(self, &result)
        {
            eprintln!("グループの作成結果を受付記録に確定できませんでした。{error:#}");
        }
        Ok(result)
    }
    #[cfg(test)]
    pub(super) fn test_approval(&self,p:&V)->Result<V>{
        // Exercise the write transaction without dispatching a provider wake.
        self.tx(true,||self.change("approval.answer",p,&mut Effects::default()))
    }
    fn change(&self, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
        if matches!(op, "project.task" | "worker.start" | "local.worker" | "local.reset" | "bot.save" | "bot.controls" | "local.avatar" | "local.kickoff" | "bot.toggle" | "skill.link"
            | "mods.workDefaults" | "mods.workIntro" | "mods.follow" | "mods.permissionDefaults" | "mods.setEnabled") {
            rooms::verify_origin(self, p)?;
        }
        match op {
            _ if op.starts_with("lan.") => return lan::change(self, op, p, fx),
            _ if op.starts_with("peer.") => return peer::change(self, op, p, fx),
            "offer.answer" => return catalog::answer(self, p, fx),
            "project.create" | "project.remove" if p["kind"]=="standalone" => return projects::standalone(self,op,p),
            "project.register" => return projects::admission::register(self,p),
            "project.environment" => return projects::environment::operate(self,p),
            "project.host" => return projects::host::update(self,p),
            "project.mcp" => return mcp::project_servers(self,p),
            "project.save" | "project.remove" => return projects::change(self, op, p),
            "mods.permissionDefaults" => return home_permissions::change(self, p),
            "mods.follow" => {
                let queue = p["queue"].as_bool().context("送信方法を選んでください")?;
                self.exec(
                    "INSERT OR REPLACE INTO settings(name,value) VALUES('follow.queue',?)",
                    [if queue { "1" } else { "0" }],
                )?;
                return Ok(json!({"queue":queue}));
            }
            "mods.workDefaults" => return catalog::set_defaults(self, p),
            "mods.workIntro" => return work_intro::update(self, p),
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
                                | "name"
                                | "addMembers"
                                | "removeMembers"
                                | "removeMember"
                                | "face"
                                | "emoji"
                                | "color"
                                | "outfit"
                                | "portrait"
                                | "launch"
                                | "projectId"
                                | "projectSecretGrants"
                                | "skillProjects"
                                | "permission"
                                | "codeWork"
                                | "questions"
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
                    ensure!(values.get("projectSecretGrants").is_none(),
                        "担当先を変更してから秘密情報の許可を設定してください");
                }
                if let Some(name) = values.get("name") {
                    ensure!(name.as_str().is_some_and(|s| !s.trim().is_empty()), "名前を入力してください");
                }
                let permission = values.remove("permission");
                if let Some(level) = &permission {
                    ensure!(
                        level.is_null() || matches!(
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
                    catalog::input(self, "bots.update", {
                        let mut args = p.clone();
                        args["updates"] = updates;
                        args
                    })?;
                ensure!(
                    edit["revision"] == p["revision"],
                    "ほかの画面で設定が更新されました。開き直してください"
                );
                if let Some(level) = permission {
                    edit["permission"] = if level.is_null() { json!("standard") } else { level };
                }
                let mut row = self.bot(id)?;
                if p["updates"].get("permission").is_some() || !catalog::same_launch_edit(&edit, &row) {
                    let info = self.save_bot(&edit)?;
                    catalog::apply(self, &edit, &info, fx)?;
                    row = self.bot(id)?;
                }
                let look = if p["updates"].get("agent").is_some() && matches!(row.s("agent"), "claude" | "codex") {
                    Some(look::summary(self, id)?)
                } else {
                    None
                };
                return Ok(
                    json!({"bot":id,"revision":row["revision"],"project":row["project"],"delegate":row.yes("delegate"),"look":look,
                        "agent":row["agent"],"model":row["model"],"effort":row["effort"],
                        "permission":row["permission"],"serviceTier":row["service_tier"],
                        "projectSecretGrants":serde_json::from_str::<V>(row.s("preferences")).unwrap_or_default()["projectSecretGrants"],
                        "name":row["name"],"avatarRevision":row["avatar_revision"],
                        "members":serde_json::from_str::<V>(row.s("preferences")).unwrap_or_default()["members"]}),
                );
            }
            "bot.save" => {
                let created;
                let p = if p["bot"].is_null() {
                    ensure!(self.features()?.bots, "この実行先の Bots はオフです");
                    if p.yes("profileCreate") {
                        ensure!(!p.s("name").trim().is_empty(), "名前を入力してください");
                        let mut args = p.clone();
                        if args.s("importFolder").is_empty() {
                            args.as_object_mut().unwrap().remove("importFolder");
                        }
                        created = catalog::input(self, "bots.create", args)?;
                        &created
                    } else {
                        p
                    }
                } else {
                    p
                };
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
                    if p.s("project").trim()!=self.bot(p.s("bot"))?.s("project") {
                        merged["newPreferences"]["projectSecretGrants"]=json!([]);
                    }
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
                if let Some(id) = p["bot"].as_str().filter(|_| p["changedFields"].is_object())
                    && catalog::same_launch_edit(p, &self.bot(id)?)
                {
                    let home = self.one("SELECT id FROM chats WHERE kind='home' AND bot=?", [id])?;
                    return Ok(json!({"bot":id,"chat":home["id"]}));
                }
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
                    let kickoff = catalog::kickoff(p);
                    self.exec(
                        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
                        params![format!("bot.kickoff/{cid}"), hash(&json!([cid, kickoff]).to_string())],
                    )?;
                    self.add(
                        cid,
                        "setup",
                        &kickoff,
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
                if k == "paused" {
                    mail::requests::pause_changed(self,b,bot.yes(k),fx)?;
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
            "limit.schedule" | "limit.cancel" => {
                let booked = limit::schedule(self, op, p)?;
                // Mail may have waited for what was called off.
                if op == "limit.cancel" && self.has("SELECT 1 FROM messages WHERE chat=? AND delivery='queued'", [p.s("chat")])? {
                    fx.wake.push(p.s("chat").into());
                }
                return Ok(booked);
            }
            "folder.save" => return sidebar::folder(self, p),
            "sidebar.apply" => return sidebar::apply(self, p, fx),
            "sidebar.saveView" => return sidebar::save_view(self,p),
            "approval.answer" => {
                rooms::verify_origin(self,p)?;
                if !p.yes("_coordinatorAgent") {offers::owner(p)?;}
                let mut row = self.one("SELECT * FROM approvals WHERE id=?", [p.s("id")]).context("promptGone")?;
                if let Some(receipt)=prompts::validate(self,p,&row)?{return Ok(receipt);}
                ensure!(p.get("expectedChat").is_none_or(|chat| *chat==row["chat"]) &&
                    p.get("expectedMessage").is_none_or(|id| *id==row["message"]) &&
                    p.get("expectedCreated").is_none_or(|created| *created==row["created"]),
                    "確認先が変わりました。もう一度回答してください");
                if let Some(scope)=p.get("groupApproval") {
                    ensure!(p["expectedEnvironment"].is_string() && p["expectedRoot"].is_string()
                        && scope["chat"]==row["chat"] && scope["message"]==row["message"]
                        && scope["created"]==row["created"] && row["questions"].is_null()
                        && rooms::active_group_room(self,scope.s("room"))?
                        && self.has("SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id JOIN rooms r ON c.room=r.id
                            WHERE c.closed=0 AND c.id=? AND c.room=? AND r.revision=? AND m.id=? AND m.delivery='running'",
                            params![row["chat"],scope["room"],scope["revision"],row["message"]])?,
                        "承認の対象が変わりました。もう一度確認してください");
                }
                if self.has("SELECT 1 FROM chats WHERE id=? AND kind='worker'",[row.s("chat")])? {
                    queries::approvals::sanitize(&mut row);
                    ensure!((p["expectedMessage"].is_null() || p["expectedMessage"]==row["message"])
                        && (p["expectedChat"].is_null() || p["expectedChat"]==row["chat"])
                        && (p["expectedCreated"].is_null() || p["expectedCreated"]==row["created"]),
                        "approval_refused: 承認要求が変更または終了しました");
                    ensure!(!p.yes("allow") || !row.yes("personOnly"),
                        "承認の詳細を安全に表示できません。拒否して依頼を見直してください");
                    ensure!(self.has("SELECT 1 FROM dispatches d JOIN chats c ON d.worker=c.id
                        JOIN messages m ON m.chat=c.id WHERE d.worker=?1 AND d.item=c.item AND d.parent=c.parent
                        AND c.closed=0 AND d.ended IS NULL AND d.state='running' AND d.created<=?2
                        AND json_extract(d.start_facts,'$.closing') IS NULL
                        AND m.id=?3 AND m.delivery='running' AND (?4 IS NULL OR d.id=?4)
                        AND (?5 IS NULL OR d.parent=?5)",params![row["chat"],row["created"],row["message"],p["dispatch"],p["expectedParent"]])?,
                        "dispatch_inactive: Worker の委任が終了しています");
                }
                // A legacy caller has no groupAnswer. Classify the question
                // by its stored seat so that omitting the scope cannot turn
                // an expired group question into an ordinary approval.
                let scope = &p["groupAnswer"];
                let seat = if row["questions"].is_string() {
                    self.one("SELECT kind,room FROM chats WHERE id=?", [row.s("chat")])?
                } else {
                    V::Null
                };
                let group_answer = if seat["kind"] == "group" {
                    rooms::verify_origin(self, p)?;
                    let room = seat.field("room", 128)?;
                    if !scope.is_null() {
                        ensure!(p["expectedRoot"].is_string() && p["expectedEnvironment"].is_string()
                            && scope["room"] == room && scope["chat"] == row["chat"]
                            && scope["message"].is_i64() && scope["message"] == row["message"],
                            "対象の質問はすでに終了しました");
                    }
                    ensure!(rooms::active_group_room(self, room)?, "対象の質問はすでに終了しました");
                    // Scheduled jobs have executions. A waiting-item checkback
                    // instead belongs to the same seat's current wait period.
                    let current = self.one("SELECT coalesce(nullif(m.operation,''),'execution:'||e.id,
                            CASE WHEN i.id IS NOT NULL THEN 'checkback:'||m.id END) AS operationId
                        FROM messages m JOIN chats c ON c.id=m.chat JOIN bots b ON b.id=c.bot
                        LEFT JOIN executions e ON m.role='automation' AND m.root=m.id
                          AND e.message=m.id AND e.chat=m.chat AND e.status IS NULL
                        LEFT JOIN items i ON m.role='automation' AND m.purpose='checkback'
                          AND m.root=m.id AND m.source IS NULL AND m.reply_to IS NULL
                          AND i.id=m.item AND i.chat=m.chat AND i.bot=c.bot AND i.personal=0
                          AND i.state='waiting' AND i.checked>0 AND i.checked<=m.created
                          AND NOT EXISTS(SELECT 1 FROM executions x WHERE x.message=m.id)
                        WHERE m.id=? AND m.chat=? AND c.room=? AND c.closed=0 AND b.archived=0
                        AND m.delivery='running' AND coalesce(m.error,'')=''
                        AND (nullif(m.operation,'') IS NOT NULL OR e.id IS NOT NULL OR i.id IS NOT NULL)",
                        params![row["message"], row["chat"], room])?;
                    json!({"chat":row["chat"],"message":row["message"],"operationId":current["operationId"]})
                } else {
                    ensure!(scope.is_null(), "対象の質問はすでに終了しました");
                    V::Null
                };
                if p.yes("_coordinatorAgent") {
                    ensure!(row["questions"].is_null() && !row.yes("personOnly") && !p.yes("forSession")
                        && p["dispatch"].is_number() && p["chat"].is_string()
                        && (!p.yes("allow") || workers::preferences(self)?.yes(workers::APPROVALS))
                        && self.has("SELECT 1 FROM dispatches d JOIN chats c ON c.id=d.worker
                            JOIN chats parent ON parent.id=d.parent WHERE d.id=? AND d.worker=? AND d.parent=?
                            AND c.kind='worker' AND parent.bot=c.bot AND parent.closed=0 AND parent.kind IN ('home','chat')
                            AND d.state='running' AND d.ended IS NULL",params![p["dispatch"],row["chat"],p["chat"]])?,
                        "approval_refused: この操作は本人の確認が必要です");
                    p.field("reason",4000)?;
                }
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
                if !p["feedback"].is_null(){
                    self.exec("UPDATE approvals SET response=? WHERE id=?",params![p["feedback"],p["id"]])?;
                }
                if !row["questions"].is_null() && p.yes("allow") {
                    let q: V = serde_json::from_str(row.s("questions"))?;
                    let answers = prompts::answers(&q,p)?;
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
                            if p.yes("_coordinatorAgent") {"coordinator"} else {"person"},
                            p["id"]
                        ]
                    )? > 0,
                    "確認は終了しました"
                );
                if row["plan_version"].is_i64() {
                    interaction::answer(self,&row,p)?;
                }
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
                    let (method, input) = interaction::alternative(self,&row,p)?;
                    rooms::change(self,method,&input,fx)?;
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
                        "UPDATE messages SET mail_subject=?,mail_type='status',mail_dispatch=? WHERE id=?",
                        params![
                            format!(
                                "{}: {}",
                                if p.yes("allow") { "Allowed" } else { "Denied" },
                                row.s("description")
                            ),
                            dispatch["id"],msg
                        ],
                    )?;
                    fx.wake.push(row.s("chat").into());
                    self.exec("INSERT INTO approval_reasons(approval,message) VALUES(?,?)",params![row["id"],msg])?;
                    reason_id = Some(msg.to_string());
                }
                let (decision, option) = if p.yes("forSession") {
                    ("allowForSession", "Allow for session")
                } else if p.yes("allow") {
                    ("allow", "Allow")
                } else {
                    ("deny", "Deny")
                };
                let mut result = json!({"approvalId":row["id"],"dispatchId":dispatch["id"].as_i64().map(|i|i.to_string()).unwrap_or_else(||row.s("chat").to_string()),"decision":decision,"option":option,"reasonMessageId":reason_id});
                if !group_answer.is_null() {
                    result["groupAnswer"] = group_answer;
                }
                if p.get("expectedRevision").is_some() {
                    result["itemId"]=row["id"].clone();
                    result["revision"]=json!(2);
                }
                prompts::save(self,p,&result)?;
                return Ok(result);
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
    pub fn runtime_profile(&self, b: V) -> Result<V> {
        self.read_profile(b, false)
    }
    fn read_profile(&self, mut b: V, settings: bool) -> Result<V> {
        let dir = PathBuf::from(b.s("home"));
        if settings {
            // Keep the healthy document usable if the other one is unreadable.
            // No hash is returned on failure, so it cannot be overwritten.
            for (key, name) in [("role", "SOUL.md"), ("memory", "MEMORY.md")] {
                match memory_files::read(&dir.join(name)) {
                    Ok(value) => {
                        let body = value.unwrap_or_default();
                        b[format!("{key}Hash")] = json!(hash(&body));
                        b[key] = json!(body);
                    }
                    Err(e) => b["noteErrors"][key] = json!(e.to_string()),
                }
            }
        } else {
            b.as_object_mut()
                .unwrap()
                .extend(notes(&dir, false)?.as_object().unwrap().clone());
        }
        let mut skills = files::own_skill_folders(&dir).iter()
            .filter_map(|d|d.file_name().and_then(|name|name.to_str()).map(str::to_owned))
            .collect::<Vec<_>>();
        skills.sort();
        b["skills"] = json!(skills);
        Ok(b)
    }
    pub fn profile(&self, b: V) -> Result<V> {
        self.profile_fields(self.runtime_profile(b)?)
    }
    fn profile_fields(&self, mut b: V) -> Result<V> {
        let prefs: V = serde_json::from_str(b.s("preferences")).unwrap_or_default();
        b["skillProjects"] = prefs["skillProjects"].clone();
        b["projectSecretGrants"] = prefs["projectSecretGrants"].clone();
        b["members"] = prefs["members"].as_array().map_or_else(|| json!([]), |m| json!(m));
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
        homes::check(b)?;
        let version = match file {
            "SOUL.md" => "roleHash",
            "MEMORY.md" => "memoryHash",
            _ => bail!("ボットの文書を選択してください"),
        };
        let path = Path::new(b.s("home")).join(file);
        let original = memory_files::read(&path)?;
        let prev = original.as_deref().unwrap_or_default();
        ensure!(b[version].is_null() || b[version] == hash(prev), memory_files::Changed);
        let max = if file == "MEMORY.md" { 48000 } else { 32000 };
        ensure!(s.len() <= max.max(prev.len()), "記憶または役割の長さを確認してください");
        if s != prev {
            let snapshot = if file == "MEMORY.md" { memorylog::snapshot(prev) } else { prev };
            self.exec(
                "INSERT INTO revisions(bot,file,body,created,after_hash) VALUES(?,?,?,?,?)",
                params![b["id"], file, snapshot, now(), hash(s)],
            )?;
            if file == "MEMORY.md" {
                memorylog::record(self, self.last(), prev, s, &json!({"kind":"owner"}))?;
            }
            memory_files::replace(&path, original.as_deref(), s)?;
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
            p.field("name", 256)?.trim()
        };
        let current_name = p["bot"].as_str().map(|id| self.bot(id)).transpose()?;
        if current_name.as_ref().is_none_or(|b| b["name"] != name) {
            // Native clients before the profile editor used a 150-byte field.
            let legacy = !p.yes("profileCreate") && p["changedFields"].is_null();
            ensure!(if legacy { name.len() <= 150 } else { name.encode_utf16().count() <= 64 },
                "名前は64文字以内で入力してください");
            let folded = name.to_lowercase();
            ensure!(
                !self.rows("SELECT id,name FROM bots", [])?.iter().any(|other|
                    other["id"] != p["bot"] && other.s("name").trim().to_lowercase() == folded),
                "bot_name_taken この名前はすでに使われています"
            );
        }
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
        ensure!(!project.is_empty() || p.get("expectedProject").is_none(), "プロジェクトを選び直してください");
        if !project.is_empty() {
            let path = Path::new(&project);
            ensure!(
                path.is_absolute() && path.is_dir(),
                "実行環境にあるプロジェクトを指定してください"
            );
            project = path.resolved()?.to_string_lossy().into_owned();
            if let Some(expected)=p.get("expectedProject") {
                ensure!(expected.is_string() && &projects::get(self,&project)?["id"]==expected,
                    "選択したプロジェクトが変わりました");
            }
        }
        if let Some(revision) = p.get("grantProjectRevision") {
            let spec = projects::get(self, &project)?;
            let grants = &p["newPreferences"]["projectSecretGrants"];
            ensure!(revision == &spec["revision"] && projects::environment::grants(&spec, grants)? == *grants,
                "秘密情報の設定が変わりました。登録を読み直してください");
        }
        let model = p.s("model");
        let (role, memory) = (p.s("role"), p.s("memory"));
        ensure!(
            p["bot"].is_string() || (role.len() <= 32000 && memory.len() <= 48000),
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
        ensure!(tools.len() <= 4 * 1024 * 1024, "MCP の設定が大きすぎます");
        let config = mcp::parse_owned(self,tools)?;
        if p["tools"].is_string() {
            let mut scope = if let Some(id) = p["bot"].as_str() {self.bot(id)?} else {json!({})};
            let previous = if scope["tools"].is_string() {
                mcp::parse_owned(self,scope.s("tools"))?
            } else {json!({})};
            scope["agent"]=json!(a);
            mcp::check_owner_names(self,&scope,&config,&previous)?;
            for (name,server) in config.as_object().unwrap() {
                ensure!(server["headers"].as_object().is_none_or(|h|h.is_empty()) &&
                    (server["credential"].is_null() || previous[name]==*server),
                    "ヘッダーはボットのツール設定で保存してください");
            }
            for (name,server) in previous.as_object().unwrap() {
                ensure!(server["credential"].is_null() || config[name]==*server,
                    "資格情報付きの接続はツール設定で変更してください");
            }
        }
        if let Some(key) = p["template"].as_str().filter(|v| !v.is_empty()) {
            let catalog: V = serde_json::from_str(include_str!("../templates/packages.json"))?;
            ensure!(catalog.get(key).is_some(), "テンプレートが見つかりません");
        }
        let mut delegate = p.yes("delegate") && !project.is_empty();
        let mut sync_permission = true;
        let bid = if let Some(id) = p["bot"].as_str() {
            let old = self.profile(self.bot(id)?)?;
            let model_changed = old["agent"] != a || old["model"] != model;
            let effort_changed = old["agent"] != a || old["effort"] != e;
            ensure!(!model_changed || models::valid_model(model), "モデル名を確認してください");
            ensure!(a != "agy" || e.is_empty() || !effort_changed && !model_changed, "推論量を確認してください");
            let tier = p.get("serviceTier").filter(|tier| *tier != &old["service_tier"]).unwrap_or(&V::Null);
            if old["agent"] != a && !p["expectedEnvironment"].is_null() {
                ensure!(platform::program(agents::launch(a).0).is_some(),"切替先の Agent が見つかりません");
                for row in self.rows("SELECT id FROM chats WHERE bot=? AND kind='home' AND closed=0",[id])? {
                    let chat = self.chat(row.s("id"))?;
                    let mode = provider::settings(&chat, &old, &V::Null);
                    ensure!(provider::permits_switch(chat.s("agent"),a,mode.s("permission")),
                        "ホームの権限を引き継げないため、Agent を切り替えられません");
                }
            }
            let edit = &p["changedFields"]["setupEdit"];
            let switched = old["agent"] != a;
            let strict = !p["expectedEnvironment"].is_null() &&
                (switched && (!model.is_empty() || !e.is_empty() || !tier.is_null())
                 || model_changed && edit["model"].is_string()
                 || (effort_changed || model_changed) && edit["effort"].is_string());
            if strict {
                models::require_current(Path::new(old.s("home")), a, model,
                    if switched || edit["effort"].is_string() { e } else { "" }, tier)?;
            } else {
                models::require_catalog_choice(Path::new(old.s("home")), a, model, model_changed,
                    if effort_changed { e } else { "" }, tier)?;
            }
            catalog::check_picture(&old, p)?;
            if catalog::picture_choice(&p["changedFields"]) || ["face", "outfit", "color", "portrait", "emoji"]
                .iter()
                .any(|k| !p[*k].is_null() && p[*k] != old[*k])
            {
                self.exec("UPDATE bots SET avatar_revision=avatar_revision+1,avatar_png=CASE WHEN portrait=coalesce(?,portrait) THEN avatar_png END,preferences=json_remove(coalesce(preferences,'{}'),'$.generatedOverMascot') WHERE id=?",params![p["portrait"],id])?;
            }
            ensure!(
                ["revision", "memoryHash", "roleHash"]
                    .iter()
                    .all(|k| old[*k] == p[*k]),
                "設定または記憶が更新されています。開き直してください"
            );
            if old.s("project") != project {
                self.exec("UPDATE bots SET preferences=json_set(coalesce(preferences,'{}'),'$.projectSecretGrants',json('[]')),tool_epoch=tool_epoch+1 WHERE id=?", [id])?;
            }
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
            chats::sync_launch(self, &old, a, model, e, p.get("serviceTier"))?;
            if (old.s("agent") != a || old.s("model") != model) && p.get("serviceTier").is_none() {
                chats::set_tier(self, &format!("bot.speed/{id}"), a, &V::Null)?;
            }
            // A change on the bot page replaces the Home and group choices.
            // An unrelated profile edit must leave that choice intact.
            sync_permission = old.s("permission") != perm || p.yes("syncHomePermission");
            self.exec("UPDATE bots SET name=?,face=?,color=?,folder=?,project=?,agent=?,model=?,delegate=?,revision=revision+1 WHERE id=?", params![name, face, color, folder, project, a, model, delegate, id])?;
            if old.s("agent")!=a { jobs::follow_agent(self,id,a); look::on_switch(self,id,a)?; }
            self.update_note(&old, "SOUL.md", role)?;
            self.update_note(&old, "MEMORY.md", memory)?;
            id.to_owned()
        } else {
            ensure!(models::valid_model(model), "モデル名を確認してください");
            ensure!(a != "agy" || e.is_empty(), "推論量を確認してください");
            models::require_catalog_choice(&self.root, a, model, true, e, &p["serviceTier"])?;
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
                if cfg!(windows) && a=="agy" && d==".agents" {
                    fs::create_dir(home.join(d).join("skills"))?;
                    #[cfg(windows)]
                    files::managed_skills::remember_folder(&self.conn,&home,&id)?;
                } else {
                    platform::symlink(Path::new("..").join("skills"), home.join(d).join("skills"))?;
                    #[cfg(windows)]
                    if d==".agents" { files::managed_skills::remember_link(&self.conn,&home,&id)?; }
                }
            }
            // A new blank home starts with directions. Never seed an existing file on edit.
            let starter = homes::starter(name);
            for (file, body) in [
                ("SOUL.md", if role.is_empty() { starter.as_str() } else { role }),
                ("MEMORY.md", if memory.is_empty() { memory::SEED } else { memory }),
            ] {
                fs::OpenOptions::new().create_new(true).write(true)
                    .open(home.join(file))?.write_all(body.as_bytes())?;
            }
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
        if sync_permission && let Err(error) = home_permissions::reset(self,&bid) {
            eprintln!("ボット {bid} の権限を同期できませんでした。{error}");
        }
        if p["host_mcp"].is_boolean() {
            self.exec(
                "UPDATE bots SET host_mcp=?1,tool_epoch=tool_epoch+(host_mcp<>?1) WHERE id=?2",
                params![p["host_mcp"], bid],
            )?;
        }
        if let Some(tier) = p.get("serviceTier") {
            chats::set_tier(self, &format!("bot.speed/{bid}"), a, tier)?;
        }
        self.exec("DELETE FROM settings WHERE name='bot.project/'||?", [&bid])?;
        if !project.is_empty() {
            self.exec("INSERT INTO settings(name,value) SELECT 'bot.project/'||?,json_extract(data,'$.id')
                FROM pod_projects WHERE root=?",params![bid,project])?;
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
        if !preview && !src.try_exists()? {
            out[format!("{k}Hash")] = json!(hash(""));
            out[k] = json!("");
            continue;
        }
        if preview && !src.exists() {
            continue;
        }
        ensure!(
            src.is_file() && (!preview || src.metadata()?.len() <= n),
            "{name} がないか大きすぎます"
        );
        let s = memory_files::read(&src)?.context("文書を読み直してください")?;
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
    let guides = format!(
        "# {}\nボット専用のホームです。SOUL.md は役割、MEMORY.md は長期記憶、memory/ は詳細です。秘密情報や一時的な作業状態は保存しないでください。仕事の記録を更新してください。人の指示を優先します。このファイルと CLAUDE.md、bot.json は自動生成されます。\n",
        b.s("name")
    );
    let record = format!("{}\n", serde_json::to_string_pretty(&public)?);
    let generated = [("AGENTS.md", guides.as_str()), ("CLAUDE.md", "@AGENTS.md\n"), ("bot.json", record.as_str())];
    for (name, _) in generated {
        ensure!(!home.join(name).is_symlink(), "ホームの生成ファイルがリンクです");
    }
    homes::seed(home, b.s("name"))?;
    for (name, text) in generated {
        let path = home.join(name);
        if !fs::read_to_string(&path).is_ok_and(|saved| saved == text) {
            atomic(&path, text)?;
        }
    }
    Ok(())
}
