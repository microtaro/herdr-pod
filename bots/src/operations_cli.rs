//! The subcommands and the existing JSON API share the same dispatch path.
//! Do not accept arbitrary RPC fields or an operator identity from a flag.
use super::*;

fn command(verb: &str) -> Result<(&'static str, &'static str, &'static str)> {
    Ok(match verb {
        "run-create" => ("runCreate", "objective", "from"),
        "run-use" => ("runUse", "id", "from takeover-legacy"),
        "run-current" => ("runCurrent", "", "from"),
        "run-list" => ("runList", "", "limit cursor"),
        "run-show" => ("runShow", "id", "removed cursor"),
        "task-create" => (
            "taskCreate",
            "",
            "spec spec-file task-title display-name deps parent run from",
        ),
        "task-list" => ("taskList", "", "status ready brief run from"),
        "task-update" => ("taskUpdate", "", "id status result note note-file run from"),
        "gate-create" => ("gateCreate", "task question", "options from"),
        "gate-list" => ("gateList", "", "task status run from"),
        "gate-resolve" => ("gateResolve", "id resolution", "from"),
        "dispatch" => (
            "dispatch",
            "task",
            "to from run inject dry-run return-preamble",
        ),
        "dispatch-show" => ("dispatchShow", "task", "preamble from"),
        "request-show" => ("requestShow", "request", "from on"),
        "brief" => ("brief", "dispatch", ""),
        "worker-list" => (
            "workerList",
            "",
            "run terminal-state include-remote on cursor limit",
        ),
        "worker-show" => ("workerShow", "dispatch", ""),
        "worker-read" => ("workerRead", "dispatch", "source cursor limit"),
        "worker-stop" => ("workerStop", "dispatch", ""),
        "worker-abandon" => ("workerAbandon", "dispatch", ""),
        "worker-release" => ("workerRelease", "dispatch", ""),
        "worker-retain" | "worker-keep-open" => ("workerRetain", "dispatch", ""),
        "approve" | "deny" => ("approvalAnswer", "dispatch prompt reason", "from"),
        _ => bail!("未対応の委任操作です　{verb}。skills get orchestration を確認してください"),
    })
}
fn key(name: &str) -> &str {
    match name {
        "task-title" => "taskTitle",
        "display-name" => "displayName",
        "spec-file" => "specFile",
        "note-file" => "noteFile",
        "terminal-state" => "terminalState",
        "include-remote" => "includeRemote",
        "takeover-legacy" => "takeoverLegacy",
        "dry-run" => "dryRun",
        "return-preamble" => "returnPreamble",
        "retry-request" => "retryRequest",
        "request-id" => "requestId",
        k => k,
    }
}
fn parse(args: &[String], session: bool) -> Result<(String, V)> {
    let verb = args.first().context("委任操作を指定してください")?.as_str();
    let (method, required, optional) = command(verb)?;
    let mut p = json!({});
    let mut it = args[1..].iter();
    let mut seen = std::collections::HashSet::new();
    let mutating = matches!(
        verb,
        "run-create"
            | "run-use"
            | "task-create"
            | "task-update"
            | "gate-create"
            | "gate-resolve"
            | "dispatch"
            | "worker-stop"
            | "worker-abandon"
            | "worker-release"
            | "worker-retain"
            | "worker-keep-open"
            | "approve"
            | "deny"
    );
    while let Some(word) = it.next() {
        let raw = word
            .strip_prefix("--")
            .context("オプションを指定してください")?;
        let (flag, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        ensure!(seen.insert(flag), "--{flag} が重複しています");
        ensure!(
            flag == "json"
                || required
                    .split_whitespace()
                    .chain(optional.split_whitespace())
                    .any(|k| k == flag)
                || mutating && matches!(flag, "request-id" | "retry-request"),
            "{verb} では指定できません　--{flag}"
        );
        if matches!(
            flag,
            "json"
                | "ready"
                | "brief"
                | "removed"
                | "takeover-legacy"
                | "inject"
                | "dry-run"
                | "return-preamble"
                | "preamble"
                | "include-remote"
        ) {
            ensure!(inline.is_none(), "--{flag} に値は指定できません");
            if flag != "json" {
                p[key(flag)] = json!(true)
            }
            continue;
        }
        let value = inline
            .or_else(|| it.next().map(String::as_str))
            .context("値を指定してください")?;
        ensure!(
            !value.trim().is_empty() && !value.starts_with("--"),
            "--{flag} の値を指定してください"
        );
        p[key(flag)] = match flag {
            "run" => {
                let n = value.parse::<i64>().context("計画番号を確認してください")?;
                ensure!(n > 0, "計画番号を確認してください");
                json!(n)
            }
            "limit" => {
                let n = value.parse::<i64>()?;
                ensure!(
                    n > 0 && (verb == "worker-read" || n <= 100),
                    "取得件数を確認してください"
                );
                json!(n)
            }
            "source" => {
                ensure!(
                    matches!(value, "auto" | "terminal" | "transcript"),
                    "出力元を確認してください"
                );
                json!(value)
            }
            "terminal-state" => {
                ensure!(
                    matches!(
                        value,
                        "active"
                            | "reclaimable"
                            | "retained"
                            | "release_pending"
                            | "release_unknown"
                            | "released"
                    ),
                    "端末の状態を確認してください"
                );
                json!(value)
            }
            _ => json!(value),
        };
    }
    for field in required.split_whitespace() {
        ensure!(p[key(field)].is_string(), "--{field} が必要です")
    }
    ensure!(
        p["requestId"].is_null() || p["retryRequest"].is_null(),
        "受付番号の指定が重複しています"
    );
    if verb == "dispatch" {
        if p.yes("dryRun") {
            ensure!(
                p["requestId"].is_null() && p["retryRequest"].is_null(),
                "下見に受付番号は不要です"
            );
        } else {
            ensure!(p["to"].is_string(), "--to が必要です");
        }
    }
    if matches!(verb, "approve" | "deny") {
        p["decision"] = json!(if verb == "approve" { "allow" } else { "deny" });
    }
    if verb == "task-create" {
        ensure!(
            p["spec"].is_string() != p["specFile"].is_string(),
            "--spec または --spec-file の一方を指定してください"
        );
    }
    if verb == "task-update" {
        ensure!(
            p["status"].is_null() || p["id"].is_string(),
            "状態変更には --id が必要です"
        );
        ensure!(
            p["status"].is_string() || session || p["from"].is_string(),
            "進捗を送る担当を指定してください"
        );
        let note = p["note"].is_string() || p["noteFile"].is_string();
        ensure!(
            note != p["status"].is_string()
                && (!note || p["result"].is_null())
                && (p["note"].is_null() || p["noteFile"].is_null()),
            "状態と進捗のどちらか一方を指定してください"
        );
    }
    for (path, target) in [("specFile", "spec"), ("noteFile", "note")] {
        if let Some(file) = p[path].as_str() {
            ensure!(
                !session || file == "-",
                "会話からは標準入力を使ってください"
            );
            p[target] = json!(worker_cli::read_spec(file)?);
            p.as_object_mut().unwrap().remove(path);
        }
    }
    Ok((format!("orchestration.{method}"), p))
}

fn bind_caller(db: &Store, verb: &str, p: &mut V, claim: &str) -> Result<()> {
    let id = claim.split_once('.').context("会話を確認してください")?.0;
    ensure!(
        p["from"].is_null() || arguments::chat(db, p.s("from"))? == id,
        "別の会話からは操作できません"
    );
    p["from"] = json!(id);
    // Mutations and individual Worker reads authenticate in worker_cli::authorize.
    // The list RPCs also serve the owner and therefore need a caller here.
    if matches!(
        verb,
        "task-list"
            | "gate-list"
            | "run-current"
            | "run-list"
            | "run-show"
            | "worker-list"
            | "dispatch-show"
            | "brief"
    ) {
        let c = db.chat(id)?;
        ensure!(
            arguments::session_claim(&c).as_deref() == Some(claim)
                && c.n("pid") > 0
                && runtime::terminal(&c)?,
            "実行中の会話から操作してください"
        );
        db.ready(&c)?;
        p["chat"] = json!(id);
        if verb == "run-show" {
            ensure!(
                db.has(
                    "SELECT 1 FROM runs WHERE id=? AND chat=?",
                    params![p["id"], id]
                )?,
                "この会話の計画を選んでください"
            );
        }
        if !p["task"].is_null() {
            ensure!(
                db.has(
                    "SELECT 1 FROM items WHERE id=? AND chat=? AND personal=0",
                    params![p["task"], id]
                )?,
                "別の会話の仕事です"
            );
        }
        if verb == "brief" {
            ensure!(db.has("SELECT 1 FROM dispatches WHERE id=?1 AND (worker=?2 OR parent=?2 OR recipient=?2)",params![p["dispatch"],id])?,"別の会話の委任です");
        }
    }
    Ok(())
}

fn bound_run(db: &Store, chat: &str) -> Result<Option<i64>> {
    Ok(db.rows("SELECT r.id FROM runs r JOIN settings s ON s.name='run/'||r.chat AND CAST(s.value AS INTEGER)=r.id WHERE r.chat=?", [chat])?.pop().map(|r|r.n("id")))
}

// The same chat can coordinate multiple runs. Ownership alone doesn't make
// a stale task or gate the current one.
fn coordinator(db: &Store, verb: &str, p: &mut V) -> Result<()> {
    if !matches!(
        verb,
        "task-create" | "task-update" | "dispatch" | "gate-create" | "gate-resolve"
    ) || p["note"].is_string()
    {
        return Ok(());
    }
    let explicit = p["run"].as_i64();
    let target = match verb {
        "task-create" => explicit,
        "gate-resolve" => Some(
            db.one("SELECT run FROM gates WHERE id=?", params![p["id"]])?
                .n("run"),
        ),
        _ => Some(
            db.one(
                "SELECT run FROM items WHERE personal=0 AND id=?",
                params![if verb == "task-update" {
                    &p["id"]
                } else {
                    &p["task"]
                }],
            )?
            .n("run"),
        ),
    };
    let mut caller = p.clone();
    mail::address(db, &mut caller, "from")?;
    let chat = if let Some(id) = caller["chat"].as_str() {
        id.to_owned()
    } else {
        let id = target.context("担当の --from または --run を指定してください")?;
        db.one("SELECT chat FROM runs WHERE id=?", [id])?
            .s("chat")
            .to_owned()
    };
    let current = bound_run(db, &chat)?.context("先に run-use で計画を選んでください")?;
    ensure!(
        target.is_none_or(|n| n == current) && caller["run"].as_i64().is_none_or(|n| n == current),
        "現在の計画の仕事を指定してください"
    );
    p["run"] = json!(current);
    Ok(())
}

pub(super) fn failed(verb: &str, out: &V) -> bool {
    match verb {
        "worker-release" => out["state"] == "release_unknown",
        "worker-stop" => {
            out["state"] == "stop_unknown"
                || out["children"]
                    .as_array()
                    .is_some_and(|rows| rows.iter().any(|c| c["state"] == "stop_unknown"))
        }
        _ => false,
    }
}

pub(super) fn run(db: &Store, args: &[String], claim: Option<&str>) -> Result<V> {
    ensure!(
        claim.is_some() || env::var_os(arguments::SESSION_ENV).is_none(),
        "会話を確認してください"
    );
    let (op, mut p) = parse(args, claim.is_some())?;
    if let Some(token) = claim {
        bind_caller(db, &args[0], &mut p, token)?;
    }
    coordinator(db, &args[0], &mut p)?;
    let list = args[0] == "worker-list";
    let scope = if list {
        p["paginate"] = json!(true);
        if p["run"].is_number() {
            json!({"run":p["run"].to_string(),"source":"flag"})
        } else if let Some(chat) = p["chat"].as_str()
            && let Some(id) = bound_run(db, chat)?
        {
            p["run"] = json!(id);
            json!({"run":id.to_string(),"source":"bound"})
        } else {
            json!({"source":"all"})
        }
    } else {
        V::Null
    };
    let remote = p.yes("includeRemote");
    let mut out = if p["on"].is_string() {
        ensure!(
            claim.is_none() && p["from"].is_null(),
            "別の実行先の一覧は所有者が確認してください"
        );
        ensure!(!remote, "別の実行先からさらに別の実行先は照会できません");
        let target = peer::messages::select(db, &p)?;
        p.as_object_mut().unwrap().remove("on");
        servers::send(&target, &op, p)?
    } else {
        call_local(db, &op, p, claim)?
    };
    if list {
        out["scope"] = scope;
        if remote {
            peer::observe_workers(db, &mut out)?;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn run_task_gate_cli() -> Result<()> {
        let root = env::temp_dir().join(uid());
        let db = Store::open(&root)?;
        let bot = db.call("bot.save", &json!({"name":"受付"}))?;
        let invoke = |input: &str| {
            run(
                &db,
                &input
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>(),
                None,
            )
        };
        let from = bot.s("chat");
        let run = invoke(&format!("run-create --objective 調査 --from {from} --json"))?;
        let rid = run["run"]["localId"].to_string();
        let add = format!(
            "task-create --spec 調査 --task-title 課題 --run {rid} --from {from} --request-id my-req"
        );
        let id = invoke(&add)?.n("item");
        assert!(id > 0);
        assert_eq!(invoke(&add)?.n("item"), id);
        assert_eq!(
            invoke(&format!("task-list --from {from} --brief"))?["tasks"][0]["title"],
            "課題"
        );
        let preview = invoke(&format!("dispatch --task {id} --from {from} --dry-run"))?;
        assert!(preview.yes("dryRun") && preview["mutation"].is_null());
        assert!(invoke("task-list --run 1e0").is_err());
        assert!(invoke("task-update --status ready").is_err());
        assert!(invoke("task-update --id 1 --note text").is_err());
        assert_eq!(command("worker-keep-open")?, command("worker-retain")?);
        assert!(failed(
            "worker-stop",
            &json!({"children":[{"state":"stop_unknown"}]})
        ));
        let gate = invoke(&format!(
            "gate-create --task {id} --question 続行 --options [\"はい\",\"いいえ\"] --from {from}"
        ))?
        .n("gateId");
        assert!(gate > 0);
        assert_eq!(
            invoke(&format!("gate-list --run {rid}"))?["gates"][0]["status"],
            "pending"
        );
        invoke(&format!(
            "gate-resolve --id {gate} --resolution はい --from {from}"
        ))?;
        assert!(invoke(&format!("task-list --run {rid} --on 他の機械")).is_err());
        assert!(invoke("worker-stop --dispatch 1 --from abc").is_err());
        assert!(invoke("task-update --status done --note text").is_err());
        assert!(invoke("worker-list --include-remote --limit 10")?["workers"].is_array());
        invoke(&format!("run-create --objective 次 --from {from}"))?;
        assert!(
            invoke(&format!(
                "task-update --id {id} --status ready --from {from}"
            ))
            .is_err()
        );
        assert!(
            invoke(&format!(
                "gate-create --task {id} --question 追加 --from {from}"
            ))
            .is_err()
        );
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
