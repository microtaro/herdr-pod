//! An explicit local-owner sign-in. Codex owns the browser callback and its
//! token store. No password, authorization code or token is accepted by Pod.
use super::*;
use std::{
    collections::BTreeMap,
    sync::{LazyLock, Mutex},
};

struct Attempt {
    client: String,
    id: String,
    state: &'static str,
    expires: Instant,
}
static ATTEMPTS: LazyLock<Mutex<BTreeMap<String, Attempt>>> = LazyLock::new(Default::default);

fn key(db: &Store, p: &V) -> String {
    hash(&json!([db.database, db.root, p["bot"], p["name"]]).to_string())
}
pub(crate) fn disconnected(client: &str) {
    if let Ok(mut attempts) = ATTEMPTS.lock() {
        attempts.retain(|_, a| a.client != client);
    }
}
fn client(p: &V) -> Result<&str> {
    ensure!(
        p["caller"].is_null() && p["callerSessionId"].is_null() && p["_probeActor"].is_null(),
        "所有者の画面からサインインしてください"
    );
    p.field("_probeClient", 128)
}
pub(crate) fn status(db: &Store, p: &V, cancel: bool) -> Result<V> {
    let owner = client(p)?;
    let mut attempts = ATTEMPTS
        .lock()
        .map_err(|_| anyhow!("認証状態を確認できません"))?;
    let entry = attempts
        .get_mut(&key(db, p))
        .filter(|a| a.client == owner && p["attemptId"] == a.id && Instant::now() < a.expires)
        .context("この画面で開始したサインインがありません")?;
    if cancel && entry.state == "pending" {
        entry.state = "cancelled";
        entry.expires = Instant::now() + Duration::from_secs(60);
    }
    Ok(json!({"bot":p["bot"],"attemptId":entry.id,"status":entry.state}))
}
pub(crate) fn supported(server: &V, agent: &str) -> bool {
    agent == "codex"
        && server["enabled"] != false
        && server["credential"].is_null()
        && server.s("url").starts_with("https://")
        && server["headers"].as_object().is_none_or(|h| h.is_empty())
}

struct Login {
    conn: Connection,
    db: PathBuf,
    identity: (u64, u64),
    key: String,
    id: String,
    bot: V,
    deadline: Instant,
    next: Instant,
}
impl Login {
    fn current(&mut self) -> Result<()> {
        ensure!(
            Instant::now() < self.deadline && platform::file_identity(&self.db)? == self.identity,
            "サインインは終了しました"
        );
        let active = ATTEMPTS
            .lock()
            .map_err(|_| anyhow!("認証状態を確認できません"))?
            .get(&self.key)
            .is_some_and(|row| row.id == self.id && row.state == "pending");
        ensure!(active, "サインインは終了しました");
        if Instant::now() >= self.next {
            let current:bool=self.conn.query_row("SELECT EXISTS(SELECT 1 FROM bots WHERE id=? AND home=? AND agent='codex'
                AND tool_epoch=? AND archived=0 AND tools=? AND NOT EXISTS(SELECT 1 FROM settings WHERE name='mods/off/bots'))",
                params![self.bot["id"],self.bot["home"],self.bot["tool_epoch"],self.bot["tools"]],|r|r.get(0))?;
            ensure!(current, "サインイン中に設定が変わりました");
            self.next = Instant::now() + Duration::from_millis(250);
        }
        Ok(())
    }

    fn run(&mut self, name: &str, server: &V, ready: &mpsc::SyncSender<String>) -> Result<()> {
        self.current()?;
        let config = json!({"agent":"codex","permission":"standard","cwd":self.bot["home"],"loginServer":name,
            "ownTools":[name],"tools":json!({(name):{"url":server["url"]}}).to_string(),"quiet":true});
        let mut session = provider::Live::open(config, "", 1, self, None)?;
        let opened = session.call(
            "mcpServer/oauth/login",
            json!({"name":name,"threadId":session.session}),
            self,
        )?;
        let page = opened.field("authorizationUrl", 8192)?;
        valid_page(page)?;
        self.current()?;
        ready.send(page.to_owned())?;
        self.deadline = Instant::now() + Duration::from_secs(600);
        while self.current().is_ok() {
            let state = session.call(
                "mcpServerStatus/list",
                json!({"threadId":session.session,"serverName":name,"detail":"toolsAndAuthOnly"}),
                self,
            )?;
            if connected(&state, name) {
                return self.current();
            }
            thread::sleep(Duration::from_millis(500));
        }
        bail!("サインインは終了しました")
    }
    fn finish(&self, ok: bool) {
        if let Ok(mut all) = ATTEMPTS.lock()
            && let Some(row) = all
                .get_mut(&self.key)
                .filter(|row| row.id == self.id && row.state == "pending")
        {
            let confirmed=ok && platform::file_identity(&self.db).ok()==Some(self.identity)
                && self.conn.execute("UPDATE bots SET tool_epoch=tool_epoch+1 WHERE id=? AND tool_epoch=? AND home=? AND agent='codex'
                    AND archived=0 AND tools=? AND NOT EXISTS(SELECT 1 FROM settings WHERE name='mods/off/bots')",
                    params![self.bot["id"],self.bot["tool_epoch"],self.bot["home"],self.bot["tools"]]).ok()==Some(1);
            row.state = if confirmed { "done" } else { "failed" };
            row.expires = Instant::now() + Duration::from_secs(60);
        }
    }
}

impl provider::Sink for Login {
    fn before_start(&mut self) -> Result<()> {
        self.current()
    }
    fn tick(&mut self) -> Result<()> {
        self.current()
    }
    fn event(&mut self, _: &str, _: &str) -> Result<()> {
        Ok(())
    }
    fn approve(&mut self, _: &str) -> Result<bool> {
        Ok(false)
    }
    fn follow(&mut self) -> Result<Option<(i64, String)>> {
        Ok(None)
    }
    fn steered(&mut self, _: i64, _: bool, _: &str) -> Result<bool> {
        Ok(false)
    }
}

fn valid_page(url: &str) -> Result<()> {
    ensure!(
        url.starts_with("https://")
            && !url.contains(['\\', '\0', '#'])
            && !url.contains(char::is_control)
            && !url.contains(char::is_whitespace)
            && !url.contains("access_token=")
            && !url.contains("refresh_token="),
        "サインイン先の URL を確認できません"
    );
    let site = url.split(['?', '#']).next().unwrap();
    tool_url(&json!({"url":site}))?;
    let authority = site[8..].split('/').next().unwrap_or_default();
    ensure!(
        authority
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c)),
        "サインイン先のホストを確認できません"
    );
    Ok(())
}
fn connected(state: &V, name: &str) -> bool {
    state["data"].as_array().is_some_and(|servers| {
        servers
            .iter()
            .any(|row| row["name"] == name && row["runtimeStatus"] == "connected")
    })
}

pub(crate) fn start(db: &Store, p: &V) -> Result<V> {
    let owner = client(p)?;
    let b = db.bot(p.field("bot", 128)?)?;
    ensure!(
        !b.yes("archived") && b["revision"] == p["revision"] && db.features()?.bots,
        "設定を開き直してください"
    );
    homes::check(&b)?;
    let name = p.field("name", 64)?.to_owned();
    validation::name(&name)?;
    let cfg = parse_owned(db, b.s("tools"))?;
    let server = cfg[&name].clone();
    ensure!(
        supported(&server, b.s("agent")),
        "この接続では Codex のサインインを使えません"
    );
    let path = db.root.join("bots.sqlite");
    let identity = db.database.context("保存先を確認してください")?;
    ensure!(
        platform::file_identity(&path)? == identity,
        "保存先が変わりました"
    );
    let conn = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    conn.busy_timeout(Duration::from_millis(300))?;
    let k = key(db, p);
    let id = uid();
    let now = Instant::now();
    {
        let mut attempts = ATTEMPTS
            .lock()
            .map_err(|_| anyhow!("認証状態を確認できません"))?;
        attempts.retain(|_, a| now < a.expires);
        ensure!(
            attempts.len() < 64 || attempts.contains_key(&k),
            "実行中のサインインが多すぎます"
        );
        attempts.insert(
            k.clone(),
            Attempt {
                client: owner.into(),
                id: id.clone(),
                state: "pending",
                expires: now + Duration::from_secs(630),
            },
        );
    }
    let mut login = Login {
        conn,
        db: path,
        identity,
        key: k,
        id: id.clone(),
        bot: b,
        deadline: now + Duration::from_secs(30),
        next: now,
    };
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new().spawn(move || {
        let ok = login.run(&name, &server, &tx).is_ok();
        login.finish(ok);
    })?;
    let url = rx
        .recv_timeout(Duration::from_secs(31))
        .context("認可ページを取得できません。Codex の設定と同名のサーバーを確認してください")?;
    Ok(
        json!({"attemptId":id,"bot":p["bot"],"revision":p["revision"],"status":"pending","authorizationUrl":url}),
    )
}

#[test]
fn login_is_bound_to_client_and_current_attempt() -> Result<()> {
    let root = env::temp_dir().join(format!("herdr-test-{}", uid()));
    let db = Store::open(&root)?;
    let mut p = json!({"bot":"a","name":"n","attemptId":"id","_probeClient":"local"});
    let k = key(&db, &p);
    ATTEMPTS.lock().unwrap().insert(
        k.clone(),
        Attempt {
            client: "local".into(),
            id: "id".into(),
            state: "pending",
            expires: Instant::now() + Duration::from_secs(60),
        },
    );
    assert_eq!(status(&db, &p, false)?["status"], "pending");
    p["callerSessionId"] = json!("bot");
    assert!(status(&db, &p, false).is_err());
    p["callerSessionId"] = V::Null;
    p["_probeClient"] = json!("other");
    assert!(status(&db, &p, true).is_err());
    p["_probeClient"] = json!("local");
    p["attemptId"] = json!("prior");
    assert!(status(&db, &p, true).is_err());
    p["attemptId"] = json!("id");
    assert_eq!(status(&db, &p, true)?["status"], "cancelled");
    ATTEMPTS.lock().unwrap().remove(&k);
    assert!(valid_page("https://accounts.example.invalid/authorize?state=sample").is_ok());
    for bad in [
        "file:///path",
        "https://u:pass@example.invalid",
        "http://example.invalid",
        "https://a/\r\nfoo",
        "https://a/?access_token=secret",
    ] {
        assert!(valid_page(bad).is_err());
    }
    assert!(!supported(
        &json!({"url":"https://a","credential":"id"}),
        "codex"
    ));
    assert!(!connected(
        &json!({"data":[{"name":"b","runtimeStatus":"connected"}]}),
        "a"
    ));
    assert!(connected(
        &json!({"data":[{"name":"a","runtimeStatus":"connected"}]}),
        "a"
    ));
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
