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
// Never keep session links in suggestions or replay them in later prompts.
fn credential_name(name: &str) -> bool {
    static PARAM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)token|secret|passw|api[_-]?key|access[_-]?key|signature|^sig$|auth|credential|session").unwrap()
    });
    let bytes = name.as_bytes();
    let mut decoded = Vec::with_capacity(name.len());
    let mut pos = 0;
    while pos < bytes.len() {
        if bytes[pos] == b'%'
            && let Some(h) = name.get(pos + 1..pos + 3)
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            decoded.push(v);
            pos += 3;
        } else {
            decoded.push(bytes[pos]);
            pos += 1;
        }
    }
    PARAM.is_match(&String::from_utf8_lossy(&decoded))
}
fn credential_link(link: &str) -> bool {
    sensitive(link)
        || link
            .split_once("://")
            .is_some_and(|(_, s)| s.split(['/', '?', '#']).next().unwrap_or("").contains('@'))
        || link.split(['?', '#']).skip(1).any(|params| {
            params
                .split('&')
                .any(|part| credential_name(part.split('=').next().unwrap_or("")))
        })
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
            && !credential_link(link),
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
pub(super) const INSTRUCTIONS: &str = "担当者が次に判断できる具体的な仕事を探す。対象の指定がなければ、レビューの依頼、テストの失敗、質問、約束した作業を確認する。候補は最大5件のJSON配列だけを返す。titleは題名80字以内、whyは今行う理由を1文400字以内、askは本人が送る言葉で2000字以内。linkは該当のスレッド等がある場合だけ付ける。openの候補は現在も必要な場合だけ同じ題名とリンクで挙げ直す。startedとdismissedは言い換えて提案しない。idleの仕事は番号と担当の会話を明記し、仕事一覧から本人が元の会話を開く手順をaskに書く。ホームで作業を引き継がない。";

// The look has its own short-lived session. Never include raw owner messages,
// private questions, the contents of proposals or an entire work description.
pub(super) fn facts(db: &Store, b: &V, chat: &V, at: i64) -> Result<V> {
    let id = b.s("id");
    let mut history = json!({"open":[],"started":[],"dismissed":[]});
    for s in db.rows(
        "SELECT title,link,state FROM suggestions WHERE bot=?1 AND kind='look' AND
      ((state='open' AND created>=?2) OR (state='accepted' AND coalesce(resolved,created)>=?3)
       OR (state='dismissed' AND coalesce(resolved,created)>=?4)) ORDER BY id",
        params![id, at - 3 * DAY, at - 14 * DAY, at - 30 * DAY],
    )? {
        let bucket = if s["state"] == "accepted" {
            "started"
        } else {
            s.s("state")
        };
        let mut label = json!({"title":context::inline(s.s("title"),80)});
        if !s.s("link").is_empty() && !credential_link(s.s("link")) {
            label["link"] = json!(context::inline(s.s("link"), 2048))
        }
        history[bucket].as_array_mut().unwrap().push(label);
    }
    let mut idle = vec![];
    for r in db.rows("WITH candidates AS (
        SELECT i.id,i.title,i.state,c.kind,c.title AS chat,c.closed,
          max(i.last_active,coalesce(i.snoozed,0)) AS activity, i.stale_days
        FROM item_activity_rows i JOIN chats c ON c.id=i.chat
        WHERE i.bot=?1 AND i.personal=0 AND c.kind IN ('home','chat') AND c.room IS NULL
        AND i.state IN ('working','waiting','planned') AND coalesce(i.snoozed,0)<=?2 AND NOT i.open_work
      ), age AS (
        SELECT *, CASE WHEN stale_days IS NOT NULL AND activity<=?2-stale_days*86400000
          AND NOT EXISTS(SELECT 1 FROM links WHERE item=candidates.id AND kind='pr' AND lower(state) IN ('open','draft'))
          THEN max(1,(?2-activity)/86400000) END AS stale FROM candidates
      ) SELECT * FROM age WHERE state='working' OR stale IS NOT NULL
      ORDER BY CASE state WHEN 'working' THEN 0 WHEN 'waiting' THEN 1 ELSE 2 END,
      CASE WHEN state='working' THEN -activity ELSE activity END,id LIMIT 12", params![id,at])?{
        if r.yes("closed"){continue;}
        let label=if r["kind"]=="home"{"ホーム"}else if r.s("chat").is_empty(){"会話"}else{r.s("chat")};
        idle.push(json!({"number":r["id"],"title":context::inline(r.s("title"),60),"status":r["state"],
            "chat":context::inline(label,60),"staleDays":r["stale"]}));
    }
    let scope = json!({"bot":id,"id":"","agent":chat["agent"]});
    let recent = context::recent(db, &scope)?
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>();
    let memory = b
        .s("memory")
        .lines()
        .take(200)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(
        json!({"role":b["role"],"memory":memory,"work":context::active_at(db,&scope,false,at)?.lines,
        "idle":idle,"recent":recent,"suggestions":history}),
    )
}

// Commit on a successful end, including an empty look. A failed look leaves
// the previous list and any proposals already delivered by its own tool.
pub(super) fn complete(db: &Store, bot: &str, source: i64) -> Result<()> {
    db.exec(
        "UPDATE suggestions SET state='replaced',resolved=? WHERE bot=? AND kind='look'
              AND state='open' AND source IS NOT ?",
        params![now(), bot, source],
    )?;
    Ok(())
}

pub fn propose(db: &Store, bot: &str, source: i64, p: &V) -> Result<V> {
    let title = p.s("title").trim();
    text(title, 320)?;
    ensure!(
        title.encode_utf16().count() <= 80,
        "題名を80文字以内にしてください"
    );
    let ask = p.s("ask").trim();
    text(ask, 8000)?;
    ensure!(
        ask.encode_utf16().count() <= 2000,
        "依頼を2000文字以内にしてください"
    );
    let why = p.s("why").trim();
    text(why, 1600)?;
    let link = p.s("link").trim();
    ensure!(
        why.encode_utf16().count() <= 400
            && link.encode_utf16().count() <= 2048
            && (p.get("link").is_none()
                || link
                    .get(..8)
                    .is_some_and(|h| h.eq_ignore_ascii_case("https://"))
                || link
                    .get(..7)
                    .is_some_and(|h| h.eq_ignore_ascii_case("http://"))),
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
// The provider channel belongs to one ephemeral look or tidy-up. Its usage
// limit must not overwrite a continuation in a regular owner conversation.
#[test]
fn background_clock() {
    let mut timer = Background::start();
    timer.wall -= 10_500;
    assert!(timer.slept(now()));
    assert!(timer.check().is_ok());
    assert!(!timer.slept(timer.wall + 10_000));
}

pub(crate) struct Background {
    wall: i64,
    start: Instant,
    #[cfg(windows)]
    awake: Option<u64>,
}
#[cfg(windows)]
fn unbiased_ms() -> Option<u64> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryUnbiasedInterruptTime(time: *mut u64) -> i32;
    }
    let mut ticks = 0;
    // SAFETY: the OS writes a u64 count of active time in 100 ns units.
    (unsafe { QueryUnbiasedInterruptTime(&mut ticks) } != 0).then_some(ticks / 10_000)
}
impl Background {
    pub fn start() -> Self {
        Self {
            wall: now(),
            start: Instant::now(),
            #[cfg(windows)]
            awake: unbiased_ms(),
        }
    }
    fn awake_ms(&self) -> i64 {
        #[cfg(windows)]
        if let (Some(start), Some(end)) = (self.awake, unbiased_ms()) {
            return end.saturating_sub(start) as i64;
        }
        self.start.elapsed().as_millis() as i64
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            self.awake_ms() < 600_000,
            "バックグラウンドの確認が10分を超えました"
        );
        Ok(())
    }
    fn slept(&self, end: i64) -> bool {
        end - self.wall - self.awake_ms() > 10_000
    }
    pub fn pause(&self, db: &Store, message: i64, error: &str, limit: Option<i64>) -> Result<()> {
        let end = now();
        let (why, until) = if self.slept(end) {
            ("sleep", None)
        } else if limit.is_some() || limit::is_limit(error) {
            (
                "limit",
                Some(limit.filter(|n| *n > 0).unwrap_or(end + 3_600_000)),
            )
        } else {
            return Ok(());
        };
        db.exec("INSERT INTO timings(message,background_pause,limited_until) VALUES(?,?,?)
          ON CONFLICT(message) DO UPDATE SET background_pause=excluded.background_pause,limited_until=excluded.limited_until",params![message,why,until])?;
        Ok(())
    }
}
pub(super) fn limited_until(db: &Store, bot: &str) -> Result<i64> {
    let row=db.rows("WITH recent AS (
        SELECT m.delivery,t.limited_until,m.id FROM messages m JOIN chats c ON c.id=m.chat
        LEFT JOIN timings t ON t.message=m.id WHERE c.bot=? AND m.purpose='look'
        ORDER BY m.id DESC LIMIT 50)
        SELECT limited_until FROM recent WHERE delivery='sent' OR (delivery='failed' AND limited_until IS NOT NULL)
        ORDER BY id DESC LIMIT 1",[bot])?;
    Ok(row.first().map_or(0, |r| r.n("limited_until")))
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
    let info=db.one("SELECT min(CASE WHEN m.role='owner' THEN m.created END) first,max(CASE WHEN m.purpose='look' THEN m.created END) last FROM chats c JOIN messages m ON m.chat=c.id WHERE c.bot=?",[bot])?;
    let Some(armed) = info["first"].as_i64() else {
        return Ok(None);
    };
    if limited_until(db, bot)? > ms {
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
