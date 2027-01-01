//! Orca worktree-ps-fleet.ts. Only the owner's CLI may fan a read out to
//! other hosts. A relayed worktree.ps/list always reads its own catalog.
use super::*;

const HOST_BUDGET: Duration = Duration::from_millis(500);
const READ_LIMIT: usize = 2000;

fn select<'a>(hosts: &'a [V], selector: &str) -> Result<&'a V> {
    let mut matched = hosts.iter().filter(|host| {
        host.yes("enabled")
            && ["environmentId", "machine", "name"]
                .iter()
                .any(|key| host[*key] == selector)
    });
    let host = matched.next().context("有効な実行先を確認してください")?;
    ensure!(
        matched.next().is_none(),
        "実行先の名前が重複しています。登録 ID で指定してください"
    );
    Ok(host)
}

fn checked(result: &V) -> Result<&[V]> {
    let rows = result["worktrees"]
        .as_array()
        .context("作業場所の一覧を取得できません")?;
    ensure!(
        rows.iter().all(|r| r["worktreeId"].is_string()
            && r["path"].is_string()
            && r["agents"]
                .as_array()
                .is_none_or(|agents| agents.iter().all(V::is_object))),
        "作業場所の一覧を確認できません"
    );
    Ok(rows)
}

fn combine(
    hosts: &[V],
    local: Option<V>,
    mut replies: BTreeMap<String, V>,
    flags: &V,
    time: i64,
) -> Result<V> {
    let mut rows = vec![];
    let mut truncated = false;
    let mut reached = vec![];
    let mut omitted = vec![];
    let mut append = |result: &V, id: &str| -> Result<()> {
        let items = checked(result)?;
        reached.push(id.to_owned());
        truncated |= result.yes("truncated") || items.len() > READ_LIMIT;
        for mut row in items.iter().take(READ_LIMIT).cloned() {
            row["hostId"] = json!(id);
            rows.push(row);
        }
        Ok(())
    };
    if let Some(local) = local {
        append(&local, "local")?;
    }
    for host in hosts {
        let id = host.s("environmentId");
        if let Some(reply) = replies.remove(id)
            && append(&reply, id).is_ok()
        {
            continue;
        }
        omitted.push(id);
    }
    // Each host has already applied its 2,000-row ceiling. Filter once and
    // apply the caller's limit across the merged rows, never per computer.
    let mut result = page_with_ceiling(rows, flags, time, usize::MAX)?;
    result["truncated"] = json!(truncated || result.yes("truncated"));
    result["hostScope"] = json!({"hostIds":reached,"omittedHostIds":omitted});
    Ok(result)
}

// Share one deadline across the queue. The transport owns and reaps its
// hc subprocesses. Leave the scope only after every started reader exits.
fn collect(
    hosts: &[V],
    deadline: Instant,
    read: impl Fn(&V, Instant) -> Result<V> + Sync,
) -> BTreeMap<String, V> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..hosts.len().min(3) {
            let send = tx.clone();
            let (next, read) = (&next, &read);
            let _ = thread::Builder::new().spawn_scoped(scope, move || {
                while Instant::now() < deadline {
                    let Some(target) = hosts.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    if let Ok(reply) = read(target, deadline)
                        && Instant::now() <= deadline
                    {
                        let _ = send.send((target.s("environmentId").to_owned(), reply));
                    }
                }
            });
        }
    });
    drop(tx);
    rx.into_iter().collect()
}

pub(super) fn owner_list(db: &Store, flags: &V) -> Result<V> {
    let selector = flags["environment"].as_str();
    let since = flags["since"].as_str();
    if let Some(age_spec) = since {
        age(age_spec)?;
    }
    let hosts = servers::listed(db)?
        .into_iter()
        .filter(|h| h.yes("enabled"))
        .collect::<Vec<_>>();
    if let Some(key) = selector
        && key != "local"
        && key != servers::identity(db)?
    {
        let target = select(&hosts, key)?;
        let method = if flags["verb"] == "ps" {
            "worktree.ps"
        } else {
            "worktree.list"
        };
        let mut params = json!({});
        if let Some(repo) = flags.get("repo") {
            params["repo"] = repo.clone();
        }
        if since.is_some() {
            params["limit"] = json!(READ_LIMIT);
        } else if let Some(limit) = flags["limit"].as_str() {
            params["limit"] = json!(limit.parse::<usize>()?);
        }
        let mut reply = rpc::machines::recent_worktrees(target, method, params, None)?;
        checked(&reply)?;
        let id = target.s("environmentId");
        if since.is_some() {
            return combine(
                std::slice::from_ref(target),
                None,
                BTreeMap::from([(id.to_owned(), reply)]),
                flags,
                now(),
            );
        }
        for row in reply["worktrees"].as_array_mut().unwrap() {
            row["hostId"] = json!(id);
        }
        return Ok(reply);
    }
    if since.is_none() || selector.is_some() || hosts.is_empty() {
        return db.tx(false, || ps(db, None, flags));
    }
    let local = db.tx(false, || {
        ps(db, None, &json!({"limit":READ_LIMIT.to_string()}))
    })?;
    let remote = collect(&hosts, Instant::now() + HOST_BUDGET, |target, deadline| {
        rpc::machines::recent_worktrees(
            target,
            "worktree.ps",
            json!({"limit":READ_LIMIT}),
            Some(deadline),
        )
    });
    combine(&hosts, Some(local), remote, flags, now())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_readers_observe_the_same_deadline_and_return_before_exit() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let hosts: Vec<_> = (0..9)
            .map(|n| json!({"environmentId":n.to_string()}))
            .collect();
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let deadline = Instant::now() + Duration::from_secs(5);
        let replies = collect(&hosts, deadline, |target, limit| {
            assert_eq!(limit, deadline);
            let current = active.fetch_add(1, Ordering::Relaxed) + 1;
            peak.fetch_max(current, Ordering::Relaxed);
            thread::yield_now();
            active.fetch_sub(1, Ordering::Relaxed);
            Ok(target.clone())
        });
        assert_eq!(replies.len(), hosts.len());
        assert_eq!(active.load(Ordering::Relaxed), 0);
        assert!(peak.load(Ordering::Relaxed) <= 3);
        assert!(collect(&hosts, Instant::now(), |_, _| panic!("late read")).is_empty());
    }

    #[test]
    fn host_selection_and_one_global_limit() -> Result<()> {
        let hosts = vec![
            json!({"enabled":1,"environmentId":"west","machine":"one","name":"duplicate"}),
            json!({"enabled":1,"environmentId":"east","machine":"two","name":"duplicate"}),
        ];
        assert!(select(&hosts, "duplicate").is_err());
        assert_eq!(select(&hosts, "one")?["environmentId"], "west");
        assert!(select(&[json!({"enabled":0,"environmentId":"x"})], "x").is_err());
        let local = json!({"worktrees":[{"worktreeId":"a","path":"/a","address":"id:a","lastActivityAt":8}]});
        let remote = json!({"worktrees":[{"worktreeId":"a","path":"/a","workerSelector":"x","lastActivityAt":9}]});
        let out = combine(
            &hosts,
            Some(local),
            BTreeMap::from([("west".into(), remote)]),
            &json!({"since":"1m","limit":"1"}),
            100,
        )?;
        assert_eq!(out["totalCount"], 2);
        assert_eq!(out["worktrees"][0]["hostId"], "west");
        assert_eq!(out["hostScope"]["omittedHostIds"], json!(["east"]));
        assert!(out.yes("truncated"));
        assert!(!out.to_string().contains("workerSelector"));
        Ok(())
    }

    #[test]
    fn recent_ceiling_is_per_host() -> Result<()> {
        let hosts = [json!({"environmentId":"one"})];
        let rows = vec![json!({"worktreeId":"a","path":"/a"}); READ_LIMIT];
        let result = json!({"worktrees":rows});
        let out = combine(
            &hosts,
            Some(result.clone()),
            BTreeMap::from([("one".into(), result)]),
            &json!({"since":"1m"}),
            100,
        )?;
        assert_eq!(out["totalCount"], 2 * READ_LIMIT);
        assert!(!out.yes("truncated"));
        Ok(())
    }
}
