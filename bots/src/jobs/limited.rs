//! The scheduler observes terminal deliveries from independent chat processes.
//! Only a limit observed in this runtime can be superseded by a later success.
use super::*;
use std::collections::VecDeque;

struct Failure {
    chat: String,
    bot: String,
    at: i64,
    message: i64,
}

#[derive(Default)]
pub(crate) struct Tracker {
    cursor: Option<i64>,
    jobs: VecDeque<(i64, VecDeque<Failure>)>,
}
impl Tracker {
    fn insert(&mut self, job: i64, failed: Failure) {
        if !self.jobs.iter().any(|(id, _)| *id == job) {
            if self.jobs.len() >= 512 {
                self.jobs.pop_front();
            }
            self.jobs.push_back((job, VecDeque::new()));
        }
        let rows = &mut self.jobs.iter_mut().find(|(id, _)| *id == job).unwrap().1;
        if let Some(old) = rows.iter_mut().find(|old| old.chat == failed.chat) {
            *old = failed;
            return;
        }
        if rows.len() >= 32 {
            rows.pop_front();
        }
        rows.push_back(failed);
    }

    pub(crate) fn observe(&mut self, db: &Store, ms: i64, fx: &mut Effects) -> Result<()> {
        let Some(previous) = self.cursor else {
            self.cursor = Some(ms);
            return Ok(());
        };
        if previous >= ms {
            return Ok(());
        }
        for e in db.rows(
            "SELECT e.job,e.chat,e.message,e.rerun_of,coalesce(e.scheduled_for,e.created) at_ms,
            m.delivery,c.bot,c.retry_message,c.seen,
            EXISTS(SELECT 1 FROM settings WHERE name='chat.background/'||c.id) bg
            FROM executions e JOIN messages m ON e.message=m.id AND m.chat=e.chat
            JOIN chats c ON c.id=e.chat JOIN schedules s ON s.id=e.job
            JOIN chats h ON h.id=s.chat AND h.bot=c.bot
            WHERE m.finished>=? AND m.finished<? AND c.kind='auto' AND c.room IS NULL AND c.closed=0
            AND m.delivery IN ('failed','sent') AND m.role='automation' AND m.purpose='normal'
            AND (e.status IS NULL OR e.status IN ('dispatch_failed','completed'))
            AND (m.delivery='failed' OR e.status IS NOT 'dispatch_failed')
            AND json_valid(e.spec) AND json_type(e.spec,'$.event') IS NOT 'object'
            AND json_extract(e.spec,'$.days') IS NOT 'event'
            AND json_extract(e.spec,'$.dispatch.bot')=c.bot
            AND json_extract(json_extract(e.spec,'$.definition'),'$.bot.runsIn')='new'
            AND json_extract(json_extract(e.spec,'$.definition'),'$.bot.resultsTo') IS NOT 'thread'
            AND json_extract(s.definition,'$.bot.botId')=c.bot
            ORDER BY m.finished,e.id",
            params![previous, ms],
        )? {
            let job = e.n("job");
            let at = e.n("at_ms");
            if e["delivery"] == "failed" {
                // retry_message is written only when the provider reports a limit.
                if e["message"] == e["retry_message"] && e.yes("bg") && e.n("seen") == 0 {
                    self.insert(
                        job,
                        Failure {
                            chat: e.s("chat").into(),
                            bot: e.s("bot").into(),
                            at,
                            message: e.n("message"),
                        },
                    );
                }
                continue;
            }
            let Some((_, failed)) = self.jobs.iter_mut().find(|(id, _)| *id == job) else {
                continue;
            };
            let mut keep = VecDeque::new();
            while let Some(old) = failed.pop_front() {
                if old.chat == e.s("chat") || old.bot != e.s("bot") {
                    continue;
                }
                if old.at > at || (old.at == at && e["rerun_of"].is_null()) {
                    keep.push_back(old);
                    continue;
                }
                if !db.has("SELECT 1 FROM chats c JOIN messages m ON m.chat=c.id AND m.id=c.retry_message
                    WHERE c.id=?1 AND c.bot=?2 AND c.retry_message=?3 AND c.kind='auto'
                    AND c.closed=0 AND c.seen=0 AND c.room IS NULL AND c.parent IS NULL AND c.pid IS NULL
                    AND m.role='automation' AND m.delivery='failed' AND m.manual_stop=0
                    AND EXISTS(SELECT 1 FROM settings WHERE name='chat.background/'||?1)
                    AND NOT EXISTS(SELECT 1 FROM messages WHERE chat=?1 AND id!=?3
                        AND (role IN ('owner','automation','peer','agent') OR delivery IN ('queued','held','running')))
                    AND NOT EXISTS(SELECT 1 FROM approvals WHERE chat=?1 AND state='open')
                    AND NOT EXISTS(SELECT 1 FROM continuations WHERE chat=?1)
                    AND NOT EXISTS(SELECT 1 FROM github_inbox WHERE chat=?1)",
                    params![old.chat,old.bot,old.message])?{continue}
                // Closing is reversible. If another work item owns the chat,
                // keep the guard in the normal owner close path authoritative.
                db.conn.execute_batch("SAVEPOINT close_limited_chat")?;
                let mut effects = Effects::default();
                match rooms::change(
                    db,
                    "chat.close",
                    &json!({"chat":old.chat,"bot":old.bot}),
                    &mut effects,
                ) {
                    Ok(_) => {
                        db.conn.execute_batch("RELEASE close_limited_chat")?;
                        fx.stop.append(&mut effects.stop);
                    }
                    Err(_) => db.conn.execute_batch(
                        "ROLLBACK TO close_limited_chat; RELEASE close_limited_chat",
                    )?,
                }
            }
            *failed = keep;
            self.jobs.retain(|(_, rows)| !rows.is_empty());
        }
        self.cursor = Some(ms);
        Ok(())
    }
}

type Runtime = (PathBuf, Option<(u64, u64)>, Tracker);
thread_local! {
    static TRACKER:std::cell::RefCell<Option<Runtime>>=const { std::cell::RefCell::new(None) };
}
pub(crate) fn observe(db: &Store, ms: i64, fx: &mut Effects) -> Result<()> {
    TRACKER.with(|state| {
        let mut state = state.borrow_mut();
        if state
            .as_ref()
            .is_none_or(|(root, id, _)| root != &db.root || *id != db.database)
        {
            *state = Some((db.root.clone(), db.database, Tracker::default()));
        }
        state.as_mut().unwrap().2.observe(db, ms, fx)
    })
}

#[test]
fn bounded_limit_tracker() {
    let mut t = Tracker::default();
    let failure = |id: i64| Failure {
        chat: id.to_string(),
        bot: "A".into(),
        at: 0,
        message: id,
    };
    for id in 0..513 {
        t.insert(id, failure(0));
    }
    assert_eq!(t.jobs.len(), 512);
    assert_eq!(t.jobs.front().unwrap().0, 1);
    for id in 1..33 {
        t.insert(1, failure(id));
    }
    let runs = &t.jobs.front().unwrap().1;
    assert_eq!(runs.len(), 32);
    assert_eq!(runs.front().unwrap().message, 1);
}
