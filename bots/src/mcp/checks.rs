//! Running probes use one wait row per caller. SQLite serializes enrollment,
//! not the child process or its I/O. A closed client loses only its own waits.
use super::*;

fn prefix(bot: &V, p: &V) -> String {
    let client = p.s("_probeClient");
    let owner = hash(if client.is_empty() {
        p.s("_probeActor")
    } else {
        client
    });
    format!("mcp/{}/{owner}/", bot.s("id"))
}
pub(super) fn key(bot: &V, p: &V, request: &str) -> Result<String> {
    ensure!(
        !request.is_empty()
            && request.len() <= 64
            && request.bytes().all(|c| c.is_ascii_alphanumeric()),
        "診断番号が不正です"
    );
    Ok(format!("{}{request}", prefix(bot, p)))
}
pub(super) fn cancel(db: &Store, bot: &V, p: &V) -> Result<V> {
    let count = if p["request"].is_null() {
        ensure!(p["botId"].is_string(), "ボットを指定してください");
        db.exec(
            "DELETE FROM settings WHERE substr(name,1,length(?1))=?1",
            [prefix(bot, p)],
        )?
    } else {
        db.exec(
            "DELETE FROM settings WHERE name=?",
            [key(bot, p, p.field("request", 64)?)?],
        )?
    };
    Ok(json!({"canceled":true,"cancelled":true,"count":count}))
}
pub(super) fn active(db: &Store, key: &str) -> Result<bool> {
    if key.starts_with("run/") {
        db.has(
            "SELECT 1 FROM settings WHERE name LIKE 'mcp/%' AND value=?",
            [key],
        )
    } else {
        db.has("SELECT 1 FROM settings WHERE name=?", [key])
    }
}

pub(super) struct Wait {
    pub token: String,
    pub leader: bool,
    key: String,
}
impl Wait {
    pub fn begin(db: &Store, bot: &V, p: &V) -> Result<Self> {
        let key = key(
            bot,
            p,
            &p["request"].as_str().map_or_else(uid, String::from),
        )?;
        let scope = if p["scope"] == "remote" {
            "remote"
        } else {
            "all"
        };
        let group = hash(
            &json!([
                bot["id"],
                bot["agent"],
                scope,
                bot["revision"],
                bot["tool_epoch"]
            ])
            .to_string(),
        );
        db.tx(true,||{
            let prefix=format!("run/{group}/");
            // An abandoned host process cannot own a new generation forever.
            let existing=db.rows("SELECT value FROM settings WHERE name LIKE 'mcp/%' AND substr(value,1,length(?1))=?1 LIMIT 1",[&prefix])?
                .pop().and_then(|r|r["value"].as_str().map(String::from));
            let recent=existing.as_ref().is_some_and(|token|token.rsplit('/').next().and_then(|s|s.parse::<i64>().ok())
                .is_some_and(|at|(0..120000).contains(&(now()-at))));
            let token=if recent { existing.unwrap() }else{
                if let Some(old)=existing{
                    db.exec("DELETE FROM settings WHERE name LIKE 'mcp/%' AND value=?",[old])?;
                }
                format!("{prefix}{}/{}",uid(),now())
            };
            db.exec("INSERT INTO settings(name,value) VALUES(?,?)",params![key,token])?;
            Ok(Self{token,key,leader:!recent})
        })
    }
    pub fn follow(&self, db: &Store) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(120) {
            let state = db
                .rows("SELECT value FROM settings WHERE name=?", [&self.key])?
                .pop()
                .context("診断を取り消しました")?;
            if state["value"] == "complete" {
                return Ok(());
            }
            ensure!(
                state["value"] == self.token,
                "診断に失敗しました。設定を再確認してください"
            );
            thread::sleep(Duration::from_millis(75));
        }
        bail!("診断が時間内に完了しませんでした")
    }
    pub fn finish(&self, db: &Store, ok: bool) -> Result<()> {
        db.tx(true, || {
            if self.leader {
                db.exec(
                    "UPDATE settings SET value=? WHERE name LIKE 'mcp/%' AND value=?",
                    params![if ok { "complete" } else { "failed" }, self.token],
                )?;
            }
            Ok(db.exec("DELETE FROM settings WHERE name=?", [&self.key])?)
        })
        .and_then(|count| {
            ensure!(count == 1, "診断を取り消しました");
            Ok(())
        })
    }
}

#[cfg(test)]
#[test]
fn waiters_share_generation_and_cancel_separately() -> Result<()> {
    let path = env::temp_dir().join(uid());
    let db = Store::open(&path)?;
    let bot = json!({"id":"one","tool_epoch":4,"revision":1,"agent":"codex"});
    let params = |key: &str| json!({"botId":"one","_probeClient":key});
    let first = Wait::begin(&db, &bot, &params("first"))?;
    let second = Wait::begin(&db, &bot, &params("second"))?;
    assert!(first.leader && !second.leader);
    assert_eq!(first.token, second.token);
    assert_eq!(cancel(&db, &bot, &params("first"))?["count"], 1);
    assert!(active(&db, &second.token)?);
    assert!(first.finish(&db, true).is_err());
    second.follow(&db)?;
    second.finish(&db, true)?;
    assert!(!active(&db, &first.token)?);
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}
