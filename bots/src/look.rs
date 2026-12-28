//! Up next stores decisions separately from when an owner last saw the card.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
const DAY: i64 = 86_400_000;
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:\b(?:access[_-]?token|password|secret|api[_-]?key|client_secret|authorization|token|signature|auth)\s*[:=]\s*\S+|Bearer\s+\S{8,}|-----BEGIN [A-Z ]*PRIVATE KEY|(?:gh[pousr]_|github_pat_|sk-|xox[baprs]-)[a-z0-9_-]{12,})").unwrap()
});
pub fn sensitive(s: &str) -> bool {
    SECRET.is_match(s)
}
fn key(link: &str, title: &str) -> Result<String> {
    if link.is_empty() {
        return Ok(format!("title:{title}"));
    }
    let addr = link
        .split_once("://")
        .context("リンクを確認してください")?
        .1
        .split(['?', '#'])
        .next()
        .unwrap()
        .to_lowercase();
    let mut parts = addr.split('/');
    let host = parts.next().unwrap().trim_start_matches("www.");
    ensure!(
        !host.is_empty()
            && !host.contains('@')
            && !link.contains(char::is_whitespace)
            && !sensitive(link),
        "認証情報を含まないリンクを指定してください"
    );
    let all = parts.filter(|p| !p.is_empty()).collect::<Vec<_>>();
    let end = all
        .windows(2)
        .position(|s| {
            s[0] == "issue"
                || (matches!(s[0], "issues" | "pull") && s[1].bytes().all(|c| c.is_ascii_digit()))
        })
        .map_or(all.len(), |i| i + 2);
    Ok(format!("link:{host}/{}", all[..end].join("/")))
}
pub fn propose(db: &Store, bot: &str, source: i64, p: &V) -> Result<V> {
    let title = p.field("title", 320)?;
    ensure!(
        title.chars().count() <= 80,
        "題名を80文字以内にしてください"
    );
    let ask = p.field("ask", 8000)?;
    ensure!(
        ask.chars().count() <= 2000,
        "依頼を2000文字以内にしてください"
    );
    let why = p.s("why");
    let link = p.s("link");
    ensure!(
        why.chars().count() <= 400
            && link.len() <= 2048
            && (link.is_empty() || link.starts_with("https://") || link.starts_with("http://")),
        "理由またはリンクを確認してください"
    );
    ensure!(
        !sensitive(&format!("{title}\n{why}\n{ask}")),
        "認証情報を含む提案は保存できません"
    );
    let tk = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let k = key(link, &tk)?;
    let at = now();
    db.exec("UPDATE suggestions SET state='replaced',resolved=? WHERE bot=? AND state='open' AND kind='look' AND created<?",params![at,bot,at-3*DAY])?;
    ensure!(
        !db.has(
            "SELECT 1 FROM suggestions WHERE bot=? AND source=? AND match_key=?",
            params![bot, source, k]
        )?,
        "同じ提案がこの回にあります"
    );
    ensure!(
        !db.has(
            "SELECT 1 FROM suggestions WHERE source=? LIMIT 1 OFFSET 4",
            [source]
        )?,
        "1回で提案できるのは5件までです"
    );
    ensure!(!db.has("SELECT 1 FROM suggestions WHERE bot=?1 AND kind='look' AND (match_key=?2 OR title_key=?3) AND ((state='dismissed' AND coalesce(resolved,created)>=?4) OR (state='accepted' AND coalesce(resolved,created)>=?5))",params![bot,k,tk,at-30*DAY,at-14*DAY])?,"最近見送ったか、着手した内容です");
    let id = if let Some(old) = db
        .rows(
            "SELECT id FROM suggestions WHERE bot=? AND match_key=? AND state='open'",
            params![bot, k],
        )?
        .pop()
    {
        db.exec(
            "UPDATE suggestions SET title=?,body=?,why=?,link=?,source=?,title_key=? WHERE id=?",
            params![title, ask, why, link, source, tk, old["id"]],
        )?;
        old.n("id")
    } else {
        db.exec("INSERT INTO suggestions(bot,title,body,why,link,source,kind,created,match_key,title_key) VALUES(?,?,?,?,?,?,'look',?,?,?)",params![bot,title,ask,why,link,source,at,k,tk])?;
        db.last()
    };
    let row = db.one(
        "SELECT *,body AS ask,created AS createdAt,CAST(id AS TEXT) AS id FROM suggestions WHERE id=?",
        [id],
    )?;
    Ok(json!({"id":id,"suggestion":row}))
}
pub fn unseen(db: &Store, p: &V) -> Result<V> {
    let rows=db.rows("SELECT s.bot,count(*) AS unseen,max(s.id) AS latest FROM visible_suggestions s JOIN bots b ON b.id=s.bot WHERE b.archived=0 AND s.kind='look' AND s.seen=0 AND (?1 IS NULL OR s.bot=?1) GROUP BY s.bot",params![p["bot"]])?;
    let mut obj = json!({});
    for row in &rows {
        if db.has(
            "SELECT 1 FROM look_policy WHERE bot=? AND json_extract(policy,'$.on')=1",
            [row.s("bot")],
        )? {
            obj[row.s("bot")] = row["unseen"].clone();
        }
    }
    Ok(json!({"bots":rows,"unseen":obj}))
}
fn spread(id: &str) -> i64 {
    schedule::bucket(id, 20) * 60_000
}
pub fn due(db: &Store, j: &V, ms: i64) -> Result<Option<String>> {
    let Some(s) = db
        .rows("SELECT * FROM look_policy WHERE job=?", [j.n("id")])?
        .pop()
    else {
        return schedule::slot(j, ms);
    };
    let policy: V = serde_json::from_str(s.s("policy"))?;
    let bot = s.s("bot");
    let info=db.one("SELECT min(CASE WHEN m.role='owner' THEN m.created END) first,max(CASE WHEN m.purpose='look' THEN m.created END) last,max(c.retry_at) retry FROM chats c JOIN messages m ON m.chat=c.id WHERE c.bot=?",[bot])?;
    let Some(armed) = info["first"].as_i64() else {
        return Ok(None);
    };
    if info.n("retry") > ms {
        return Ok(None);
    }
    let gap = match policy.s("every") {
        "every-2h" => 2,
        "twice-daily" => 5,
        "mornings" => 24,
        _ => 4,
    };
    let clock = schedule::local(ms, "")?;
    let midnight = ms / 60000 * 60000 - i64::from(clock.tm_hour * 60 + clock.tm_min) * 60000;
    let mut at = ms / 60000 * 60000 - spread(bot);
    let first = midnight
        .max(armed + gap * 3600000)
        .max(s.n("enabled_at") - spread(bot))
        .max(info.n("last") + 3600000);
    while at >= first {
        let t = schedule::local(at, "")?;
        if t.tm_min == 0
            && let Some(label) = schedule::slot(
                &json!({"days":"cron","at":j["at"],"last_run":j["last_run"]}),
                at,
            )?
        {
            return Ok(Some(label));
        }
        at -= i64::from(t.tm_min.max(1)) * 60000;
    }
    Ok(None)
}
