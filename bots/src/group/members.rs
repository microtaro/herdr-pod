//! H023. bot-group-member-sessions.ts startMembers / closeSessions.
//! A background conversation is created at rest, without starting a CLI.
use super::*;

fn settled<I: Send, O: Send>(
    items: Vec<I>,
    task: impl Fn(I) -> Result<O> + Sync,
) -> Vec<Result<O>> {
    thread::scope(|scope| {
        let handles = items
            .into_iter()
            .map(|item| {
                let task = &task;
                thread::Builder::new().spawn_scoped(scope, move || task(item))
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| {
                handle?
                    .join()
                    .map_err(|_| anyhow!("グループ会話の準備中に処理が終了しました"))?
            })
            .collect()
    })
}

pub(super) fn session_id() -> String {
    format!("bot-group-member-{}", Uuid::new_v4())
}

pub(crate) fn create<B: Send, S: Send, R>(
    bots: Vec<B>,
    start: impl Fn(B, String) -> Result<S> + Sync,
    publish: impl FnOnce(&[S]) -> Result<R>,
    close: impl Fn(S) -> Result<()> + Sync,
) -> Result<R> {
    let mut ready = Vec::with_capacity(bots.len());
    let mut first = None;
    for outcome in settled(bots, |b| start(b, session_id())) {
        match outcome {
            Ok(seat) => ready.push(seat),
            Err(error) if first.is_none() => first = Some(error),
            Err(_) => {}
        }
    }
    let result = match first {
        Some(error) => Err(error),
        None => publish(&ready),
    };
    if result.is_err() {
        let _ = settled(ready, close);
    }
    result
}

#[test]
fn background_sessions_settle_before_publication() -> Result<()> {
    use std::sync::{Barrier, Mutex};
    let closed = Mutex::new(Vec::new());
    let start = Barrier::new(4);
    let stop = Barrier::new(2);
    let failed = create(
        vec![0, 1, 2, 3],
        |bot, _| {
            start.wait();
            match bot {
                1 => {
                    thread::sleep(Duration::from_millis(20));
                    bail!("first")
                }
                3 => bail!("second"),
                _ => Ok(bot),
            }
        },
        |_| -> Result<()> { panic!("partial group") },
        |seat| {
            stop.wait();
            closed.lock().unwrap().push(seat);
            ensure!(seat != 0, "close failed");
            Ok(())
        },
    );
    assert_eq!(failed.unwrap_err().to_string(), "first");
    let mut closed = closed.into_inner().unwrap();
    closed.sort();
    assert_eq!(closed, [0, 2]);

    let opened = create(
        vec!["B", "A"],
        |bot, id| Ok((bot, id)),
        |seats| Ok(seats.to_vec()),
        |_| panic!(),
    )?;
    assert_eq!(opened[0].0, "B");
    assert_eq!(opened[1].0, "A");
    assert_ne!(opened[0].1, opened[1].1);
    for (_, id) in opened {
        Uuid::parse_str(id.strip_prefix("bot-group-member-").unwrap())?;
    }
    let closed = Mutex::new(0);
    let error = create(
        vec![0, 1],
        |b, _| Ok(b),
        |_| -> Result<()> { bail!("save failed") },
        |_| {
            *closed.lock().unwrap() += 1;
            bail!("close failed")
        },
    );
    assert_eq!(error.unwrap_err().to_string(), "save failed");
    assert_eq!(closed.into_inner().unwrap(), 2);
    Ok(())
}

/// No tab or process is owned by a background session. Its only state before
/// the publish transaction succeeds is the prepared conversation itself.
pub(crate) struct Session {
    pub id: String,
    pub bot: V,
    pub permission: String,
}

pub(crate) fn prepare(
    db: &Store,
    ids: &[V],
    publish: impl FnOnce(&[Session]) -> Result<V>,
) -> Result<V> {
    let defaults = store::home_permissions::defaults(db)?;
    let bots = ids
        .iter()
        .map(|id| {
            db.one(
                "SELECT * FROM bots WHERE id=? AND archived=0",
                [id.as_str().unwrap_or("")],
            )
        })
        .collect::<Result<Vec<_>>>()?;
    create(
        bots,
        |bot, id| {
            homes::check(&bot)?;
            let agent = bot.s("agent");
            provider::validate(agent)?;
            let permission = store::home_permissions::starting(&bot, &defaults);
            ensure!(
                provider::permits(agent, &permission),
                "指定した Agent に権限を引き継げません"
            );
            Ok(Session {
                id,
                bot,
                permission,
            })
        },
        publish,
        |seat| {
            // Committed records belong to the surrounding transaction. On
            // failure the caller rolls it back and discards its reserved home.
            drop(seat);
            Ok(())
        },
    )
}
