//! Per-host links for desktop connector mods. The provider retains credentials.
//! Only the owner API handles registration. A list never launches a provider.
use super::*;

fn prefix(bot: &str) -> String {
    format!("connector/{bot}/")
}

pub fn forget(db: &Store, bot: &str) -> Result<()> {
    db.exec(
        "DELETE FROM settings WHERE substr(name,1,length(?1))=?1",
        [prefix(bot)],
    )?;
    Ok(())
}

fn links(db: &Store, bot: &str) -> Result<Vec<V>> {
    db.rows(
        "SELECT value FROM settings WHERE substr(name,1,length(?1))=?1 ORDER BY rowid",
        [prefix(bot)],
    )?
    .into_iter()
    .map(|r| Ok(serde_json::from_str(r.s("value"))?))
    .collect()
}

pub fn list(db: &Store, p: &V) -> Result<V> {
    let bot = p.field("bot", 128)?;
    db.bot(bot)?;
    // GitHub routes remain the single source of truth for the built-in connector.
    let mut rows = db.rows(
        "SELECT 'github' AS mod, r.id AS route, r.owner AS userId, a.login,
                r.repo AS label, r.handle, r.error, r.bot AS botId,r.repo_id AS installationId,r.enabled
         FROM github_routes r JOIN github_accounts a ON a.user_id=r.owner
         WHERE r.bot=? ORDER BY r.id",
        [bot],
    )?;
    rows.extend(links(db, bot)?);
    Ok(json!({"links":rows}))
}

// Settings > Bots reads once per execution host. Keep accounts even when
// their last repository has been removed. Only counts cross into the summary.
pub fn inventory(db: &Store) -> Result<V> {
    let accounts = github::accounts(db)?;
    let bots = db.rows(
        "SELECT id,name,agent,paused,face,outfit,color,portrait,emoji,
          (SELECT c.id FROM chats c WHERE c.bot=bots.id AND c.kind='home' AND c.closed=0) AS homeSession
         FROM bots WHERE archived=0 ORDER BY position,created,rowid",
        [],
    )?;
    let links = db.rows(
        "SELECT 'github' AS mod, r.owner AS userId, r.bot AS botId, count(*) AS total,
                sum(r.error!='') AS errors
           FROM github_routes r JOIN bots b ON b.id=r.bot AND b.archived=0 AND r.enabled=1
          GROUP BY r.owner,r.bot
         UNION ALL
         SELECT json_extract(s.value,'$.mod'), NULL, b.id, count(*), 0
           FROM settings s JOIN bots b ON b.id=json_extract(s.value,'$.botId') AND b.archived=0
          WHERE s.name GLOB 'connector/*' AND json_valid(s.value)
          GROUP BY b.id,json_extract(s.value,'$.mod')",
        [],
    )?;
    let mut info = json!({"accounts":accounts,"bots":bots,"links":links,"features":db.features()?.json(),"servers":servers::listed(db)?,"environmentId":servers::identity(db)?});
    info["workDefaults"] = catalog::defaults(db)?;
    info["schedules"] = V::Array(db.rows(
        "SELECT s.id,s.title,s.at,s.enabled,s.days,b.name AS botName FROM schedules s
        JOIN chats c ON c.id=s.chat JOIN bots b ON b.id=c.bot ORDER BY s.id",
        [],
    )?);
    Ok(info)
}

fn slug(s: &str) -> bool {
    s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_".contains(&c))
}

// Called in Store's write transaction. Removal and delivery cannot race each other.
pub fn change(db: &Store, op: &str, p: &V, fx: &mut Effects) -> Result<V> {
    let bot = p.field("bot", 128)?;
    let b = db.bot(bot)?;
    let name = p.field("mod", 64)?;
    ensure!(
        slug(name) && !matches!(name, "github" | "bots" | "pod-side"),
        "連携 mod の名前を確認してください"
    );
    if op == "connector.link" {
        ensure!(!b.yes("archived"), "有効なボットを選んでください");
        let external = p.field("externalId", 160)?;
        let label = p.field("label", 200)?.trim();
        ensure!(
            external
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.:@".contains(&c))
                && !label.chars().any(char::is_control),
            "接続先の識別子と表示名を確認してください"
        );
        let entries = links(db, bot)?;
        if let Some(old) = entries
            .iter()
            .find(|x| x["mod"] == name && x["externalId"] == external)
        {
            return Ok(json!({"link":old,"existing":true}));
        }
        ensure!(entries.len() < 128, "ボットの接続先は128件までです");
        let id = uid();
        let link = json!({"id":id,"mod":name,"botId":bot,"externalId":external,"label":label});
        db.exec(
            "INSERT INTO settings(name,value) VALUES(?,?)",
            params![format!("{}{id}", prefix(bot)), link.to_string()],
        )?;
        return Ok(json!({"link":link}));
    }
    let id = p.field("id", 32)?;
    ensure!(
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()),
        "接続番号を確認してください"
    );
    let key = format!("{}{id}", prefix(bot));
    let value = db.one("SELECT value FROM settings WHERE name=?", [&key])?;
    let link: V = serde_json::from_str(value.s("value"))?;
    ensure!(
        link["mod"] == name && link["botId"] == bot,
        "接続先が一致しません"
    );
    if op == "connector.remove" {
        db.exec("DELETE FROM settings WHERE name=?", [&key])?;
        return Ok(json!({"removed":true}));
    }
    ensure!(op == "connector.emit", "未対応の連携操作です");
    ensure!(!b.yes("archived") && !b.yes("paused"), "ボットは停止中です");
    let event = p.field("event", 100)?;
    ensure!(slug(event), "イベント名を確認してください");
    let msg = json!({
        "event":format!("{name}.{event}"), "_eventBot":bot,
        "key":format!("{id}/{}",p.field("key",460)?), "body":p.field("body",12000)?
    });
    schedule::change(db, "event.emit", &msg, fx)
}
