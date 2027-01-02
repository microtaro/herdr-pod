//! Go on by itself once a usage limit resets, as Orca does:
//! StructuredAgentSessionUsageLimitContinue and USAGE_LIMIT_CONTINUE_CHAIN_LIMIT.
//! The provider already has the request, so it is asked to continue. The same
//! request is never sent twice.
use super::*;

const CONTINUE: &str = "中断した所から続けてください。サブエージェントも含めて、これまでと同じモデルで再試行してください。";
/// Automatic continues in a row before the chat is left to its owner.
const CHAIN: i64 = 5;
/// Providers reopen a little after the time that they announced.
const GRACE_MS: i64 = 15_000;
/// An older cut stays manual.
const OVERDUE_MS: i64 = 24 * 60 * 60 * 1000;
/// Mail waits for the continue only this long. Nothing continues while no Pod
/// is open, and the mail of other agents must not wait for that.
const HOLD_MS: i64 = 5 * 60 * 1000;
const AUTO: &str = "auto/";

pub(crate) fn enabled(db: &Store) -> Result<bool> {
    Ok(!db.has(
        "SELECT 1 FROM settings WHERE name='continueAfterUsageLimit' AND value='0'",
        [],
    )?)
}
pub(crate) fn enable(db: &Store, on: bool) -> Result<()> {
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES('continueAfterUsageLimit',?)",
        [if on { "1" } else { "0" }],
    )?;
    if !on {
        db.exec(
            "DELETE FROM continuations WHERE chat IN (SELECT chat FROM queue_continuations WHERE guard LIKE 'auto/%')",
            [],
        )?;
    }
    Ok(())
}

/// How many automatic continues led to this message.
fn chain(m: &V) -> i64 {
    if m["purpose"] != "continuation" {
        return 0;
    }
    m.s("nonce")
        .strip_prefix("limit/")
        .and_then(|s| s.split_once('/'))
        .and_then(|(n, _)| n.parse().ok())
        .unwrap_or(0)
}
pub(crate) fn continues(m: &V) -> bool {
    chain(m) > 0
}
pub(super) fn automatic(row: &V) -> bool {
    row.s("guard").starts_with(AUTO)
}
pub(super) fn overdue(row: &V) -> bool {
    automatic(row) && now() - row.n("due") > OVERDUE_MS
}

/// When mail may go first, if a continue is still ahead of it, whether it was
/// booked by itself or by the owner.
pub(crate) fn mail_from(db: &Store, chat: &str) -> Result<Option<i64>> {
    Ok(db
        .rows(
            "SELECT r.due+?2 AS at FROM continuations r JOIN queue_continuations q ON q.chat=r.chat
             WHERE r.chat=?1 AND r.due+?2>?3",
            params![chat, HOLD_MS, now()],
        )?
        .pop()
        .map(|row| row.n("at")))
}

/// The conversation that hit the limit. Its owner may pick another model in
/// the meantime, but another agent or session has nothing to continue.
pub(super) fn guard(c: &V, m: &V) -> String {
    let key = json!([c["bot"],c["id"],c["agent"],c["session"],c["launch"],c["stopped"],c["retry_at"],m["id"],m["finished"]]);
    format!("{AUTO}{}", store::hash(&key.to_string()))
}

fn accepted(db: &Store, c: &V, id: i64) -> Result<bool> {
    Ok(!c.s("session").is_empty()
        && db.has(
            "SELECT 1 FROM provider_turns WHERE message=? AND chat=? AND accepted IS NOT NULL",
            params![id, c["id"]],
        )?)
}

/// Called in the transaction that settles the failed turn.
pub(crate) fn arm(db: &Store, chat: &str, id: i64) -> Result<()> {
    let c = db.chat(chat)?;
    let m = db.one("SELECT * FROM messages WHERE id=? AND chat=?", params![id, chat])?;
    if !matches!(c.s("kind"), "home" | "chat")
        || !c["room"].is_null()
        || c.yes("closed")
        || c.yes("githubScoped")
        || c["retry_message"] != id
        || c.n("retry_at") <= now()
        || m["role"] != "owner"
        || m["delivery"] != "failed"
        || m.yes("manual_stop")
        || m.n("root") <= c.n("stopped")
        || m.s("error").starts_with("cancelUnconfirmed")
        || m.s("error").to_ascii_lowercase().contains("model-unavailable")
        || store::chat_goal::guarded(&m)
        || chain(&m) >= CHAIN
        || !accepted(db, &c, id)?
        || newer(db, chat, id, true)?
        || !enabled(db)?
    {
        return Ok(());
    }
    db.exec(
        "INSERT OR REPLACE INTO continuations(chat,message,due,requested) VALUES(?,?,?,?)",
        params![chat, id, c.n("retry_at") + GRACE_MS, now()],
    )?;
    db.exec(
        "INSERT OR REPLACE INTO queue_continuations(chat,guard) VALUES(?,?)",
        params![chat, guard(&c, &m)],
    )?;
    Ok(())
}

/// False when the provider never took the request. It has to be sent again.
pub(super) fn send(db: &Store, c: &V, m: &V, automatic: bool, fx: &mut Effects) -> Result<bool> {
    let chat = c.s("id");
    if !accepted(db, c, m.n("id"))? {
        return Ok(false);
    }
    // One chat that cannot go on must not hold up the others. It stays manual.
    if c["plan_mode"] == "plan" && !store::interaction::snapshot(db, c)?.is_some_and(|s| s.yes("enabled")) {
        return Ok(true);
    }
    // When the owner asks for it, the count starts again.
    let led = if automatic { chain(m) } else { 0 };
    let added = db.add(
        chat,
        "owner",
        CONTINUE,
        true,
        &json!({"purpose":"continuation","nonce":format!("limit/{}/{}",led+1,m.n("id"))}),
    );
    let mid = match added {
        Ok(mid) => mid,
        Err(error) => {
            eprintln!("使用上限の解除後に続けられませんでした。{error:#}");
            return Ok(true);
        }
    };
    restart::keep_plan(db, c, mid, &m["id"])?;
    db.exec("UPDATE chats SET retry_message=NULL,retry_at=NULL WHERE id=?", [chat])?;
    fx.wake.push(chat.into());
    Ok(true)
}

#[test]
fn chains_count_only_automatic_continues() {
    let m = |purpose: &str, nonce: &str| json!({"purpose":purpose,"nonce":nonce});
    assert_eq!(chain(&m("continuation", "limit/3/91")), 3);
    assert!(continues(&m("continuation", "limit/1/91")));
    for other in [m("continuation", "continue/abc"), m("", "limit/3/91"), m("continuation", "limit/x/1")] {
        assert!(!continues(&other));
    }
}
