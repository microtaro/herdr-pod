//! Workspace initialization is an owner setting. A new checkout never
//! inherits consent from an arbitrary branch or a different repository.
use super::*;
use std::io::Read;

fn root(at: &Path) -> Result<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(at)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()?;
    ensure!(out.status.success(), "Git のプロジェクトを確認してください");
    let path = Path::new(std::str::from_utf8(&out.stdout)?.trim_end()).resolved()?;
    Ok(path
        .parent()
        .context("プロジェクトの場所が不明です")?
        .to_owned())
}

// Support scripts.setup as a scalar or literal block. Unsupported YAML
// is never guessed into an executable command. Local scripts remain usable.
fn yaml(dir: &Path) -> Result<V> {
    let f = dir.join("orca.yaml");
    if !f.try_exists()? {
        return Ok(json!({}));
    }
    let meta = f.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 262144,
        "orca.yaml の形式を確認してください"
    );
    let mut raw = String::new();
    platform::read_regular(&f, false)?
        .take(262145)
        .read_to_string(&mut raw)?;
    ensure!(raw.len() <= 262144, "orca.yaml が大きすぎます");
    if raw.starts_with('{') {
        let config: V = serde_json::from_str(&raw)?;
        return Ok(
            json!({"command":config["scripts"]["setup"],"policy":config["setupAgentStartupPolicy"]}),
        );
    }
    let mut result = json!({});
    let mut scripts = false;
    let mut indent = 0;
    let mut lines = raw.lines().peekable();
    while let Some(line) = lines.next() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let off = line.len() - line.trim_start().len();
        if off == 0 {
            scripts = s.split('#').next().unwrap_or("").trim() == "scripts:";
            indent = 0;
            if let Some(mode) = s.strip_prefix("setupAgentStartupPolicy:") {
                result["policy"] = json!(mode.trim().trim_matches(['\'', '"']));
            }
            continue;
        }
        if !scripts {
            continue;
        }
        if indent == 0 {
            indent = off;
        }
        if off != indent {
            continue;
        }
        let Some(value) = s.strip_prefix("setup:") else {
            continue;
        };
        ensure!(result["command"].is_null(), "初期化が重複しています");
        let value = value.trim();
        let cmd = if matches!(value, "|" | "|-" | "|+" | ">" | ">-" | ">+") {
            let mut block = Vec::new();
            let mut level = 0;
            while let Some(next) = lines.peek().copied() {
                if next.trim().is_empty() {
                    block.push("");
                    lines.next();
                    continue;
                }
                let n = next.len() - next.trim_start().len();
                if n <= off {
                    break;
                }
                if level == 0 {
                    level = n;
                }
                ensure!(n >= level, "初期化のインデントを確認してください");
                block.push(&next[level..]);
                lines.next();
            }
            block.join(if value.starts_with('>') { " " } else { "\n" })
        } else if value.starts_with('"') {
            serde_json::from_str(value)?
        } else if value.len() > 1 && value.starts_with('\'') && value.ends_with('\'') {
            value[1..value.len() - 1].replace("''", "'")
        } else {
            ensure!(
                !value.starts_with(['*', '&', '!', '[', '{', '|', '>', '\'']),
                "初期化は1行またはブロックで記述してください"
            );
            value.to_owned()
        };
        result["command"] = json!(cmd.trim());
    }
    Ok(result)
}
fn config(db: &Store, project: &Path) -> Result<(String, V)> {
    let key = format!("workspace.setup/{}", hash(&project.to_string_lossy()));
    let value = if let Some(row) = db
        .rows("SELECT value FROM settings WHERE name=?", [&key])?
        .first()
    {
        serde_json::from_str(row.s("value"))?
    } else {
        json!({})
    };
    Ok((key, value))
}
fn effective(shared: &V, local: &V) -> Result<(String, String)> {
    let saved = local.s("script").trim();
    let shared_cmd = shared.s("command").trim();
    let command = match local.s("source") {
        "" | "shared" => shared_cmd.to_owned(),
        "local-only" => saved.to_owned(),
        "run-both" => format!("{shared_cmd}\n{saved}").trim().to_owned(),
        _ => bail!("初期化スクリプトの選択を確認してください"),
    };
    ensure!(
        command.len() <= 32000 && !command.contains('\0'),
        "初期化の内容を確認してください"
    );
    let wait = shared["policy"] == "wait-for-setup" || local["startupPolicy"] == "wait-for-setup";
    Ok((
        command,
        if wait {
            "wait-for-setup"
        } else {
            "start-immediately"
        }
        .into(),
    ))
}
pub fn settings(db: &Store, p: &V) -> Result<V> {
    let b = db.bot(p.field("bot", 128)?)?;
    let mut source = b.s("project").to_owned();
    if let Some(cid) = p["chat"].as_str() {
        ensure!(db.chat(cid)?["bot"] == b["id"], "担当を確認してください");
        if let Some(row) = db
            .rows("SELECT folder FROM workspaces WHERE chat=?", [cid])?
            .pop()
        {
            source = row.s("folder").to_owned();
        }
    }
    ensure!(
        Path::new(&source).is_absolute(),
        "担当のプロジェクトを確認してください"
    );
    let project = root(Path::new(&source))?;
    let (key, prior) = config(db, &project)?;
    let shared = yaml(&project)?;
    let mut cfg = prior.clone();
    for k in ["script", "source", "startupPolicy", "runByDefault"] {
        if p.get(k).is_some() {
            cfg[k] = p[k].clone();
        }
    }
    ensure!(
        cfg["runByDefault"].is_null() || cfg["runByDefault"].is_boolean(),
        "既定の設定を確認してください"
    );
    ensure!(
        matches!(
            cfg.s("startupPolicy"),
            "" | "start-immediately" | "wait-for-setup"
        ),
        "初期化の順序を確認してください"
    );
    let (command, policy) = effective(&shared, &cfg)?;
    let digest = hash(&command);
    let check = hash(&json!([project, command, policy, cfg, prior]).to_string());
    if p["confirm"].is_null() {
        return Ok(
            json!({"confirm":check,"command":command,"hash":digest,"project":project,"approved":prior["approved"]==digest,"policy":policy,"config":cfg}),
        );
    }
    ensure!(
        p["confirm"] == check,
        "初期化の内容が変わりました。再度確認してください"
    );
    cfg["approved"] = if p.yes("revoke") {
        V::Null
    } else {
        json!(digest)
    };
    db.exec(
        "INSERT OR REPLACE INTO settings(name,value) VALUES(?,?)",
        params![key, cfg],
    )?;
    Ok(json!({"approved":!p.yes("revoke"),"hash":digest,"policy":policy}))
}

pub fn plan(db: &Store, cid: &str, cwd: &Path, requested: &V, expected: Option<&str>) -> Result<V> {
    let project = root(cwd)?;
    let (_, cfg) = config(db, &project)?;
    let shared = yaml(cwd).unwrap_or_else(|err| json!({"error":err.to_string()}));
    let (cmd, policy) = effective(&shared, &cfg)?;
    let digest = hash(&cmd);
    let req = requested.as_str().unwrap_or("inherit");
    let ask = req == "run" || req == "inherit" && cfg["runByDefault"] != false;
    let trusted = cfg["approved"] == digest && expected.is_none_or(|key| key == digest);
    let run = ask && trusted && !cmd.is_empty();
    let receipt = json!({"requested":req,"effective":if run{"run"}else{"skip"},"source":if requested.is_string(){"explicit_request"}else{"orchestration_default"},"hookFound":!cmd.is_empty(),"startupPolicy":policy,
        "state":if run{"running"}else if cmd.is_empty()&&shared["error"].is_null(){"not_configured"}else{"skipped"},
        "setupTrustMismatch":ask&&!cmd.is_empty()&&!trusted,"warning":shared["error"]});
    db.exec(
        "INSERT INTO workspace_setup(chat,root,script,receipt) VALUES(?,?,?,?)",
        params![cid, project, if run { &cmd } else { "" }, receipt],
    )?;
    Ok(receipt)
}
pub fn receipt(db: &Store, cid: &str) -> Result<V> {
    if let Some(r) = db
        .rows(
            "SELECT receipt,result FROM workspace_setup WHERE chat=?",
            [cid],
        )?
        .pop()
    {
        let mut data: V = serde_json::from_str(r.s("receipt"))?;
        if let Some(raw) = r["result"].as_str() {
            data["result"] = serde_json::from_str(raw)?;
        }
        return Ok(data);
    }
    Ok(
        json!({"requested":"not_applicable","effective":"not_applicable","source":"existing_worktree","state":"not_applicable","startupPolicy":"start-immediately","hookFound":false}),
    )
}

fn run(db: &Store, c: &V, mid: i64, row: &V, mut data: V) -> Result<()> {
    let output = jobs::script(
        db,
        c,
        mid,
        row.s("script"),
        Duration::from_secs(600),
        Some(row.s("root")),
    );
    let status = match &output {
        Ok(r) if r["exitCode"] == 0 && !r.yes("canceled") && !r.yes("timedOut") => "succeeded",
        Ok(_) => "failed",
        Err(_) => "spawn_failed",
    };
    let info = output.unwrap_or_else(|e| json!({"error":e.to_string()}));
    data["state"] = json!(status);
    db.tx(true, || {
        db.exec(
            "UPDATE workspace_setup SET script='',receipt=?,result=?,finished=? WHERE chat=?",
            params![data, info, now(), c["id"]],
        )?;
        if status != "succeeded" && c["kind"] == "worker" {
            db.exec(
                "UPDATE dispatches SET kept=1,release_at=NULL,start_facts=CASE WHEN kept=1 THEN start_facts ELSE
                    json_set(coalesce(start_facts,'{}'),'$.keepReason','setup_failed') END
                    WHERE worker=?1 AND id=(SELECT dispatch FROM worker_inputs WHERE message=?2)",
                params![c["id"],mid],
            )?;
            notify_failure(db,c.s("id"),mid)?;
        }
        Ok(())
    })?;
    db.signal()?;
    ensure!(
        status == "succeeded",
        "作業場所の初期化に失敗しました。実行結果を確認してください"
    );
    Ok(())
}
// Setup and provider acceptance can arrive in either order. The second
// writer publishes exactly one notice in the same transaction.
pub(super) fn notify_failure(db: &Store, cid: &str, mid: i64) -> Result<()> {
    if db.exec("UPDATE dispatches SET start_facts=json_set(coalesce(start_facts,'{}'),'$.setupFailureNotice',1)
        WHERE worker=?1 AND id=(SELECT dispatch FROM worker_inputs WHERE message=?2)
        AND ready IS NOT NULL AND json_extract(start_facts,'$.setupFailureNotice') IS NULL
        AND EXISTS(SELECT 1 FROM workspace_setup WHERE chat=?1
          AND json_extract(receipt,'$.state') IN ('failed','spawn_failed'))",
        params![cid,mid])? == 1 {
        let d=db.one("SELECT * FROM dispatches WHERE id=(SELECT dispatch FROM worker_inputs WHERE message=?)",[mid])?;
        let parent = mail::delivery::receiver(db,&d)?;
        db.add(&parent,"notice","Worker 起動後に作業場所の初期化に失敗しました。初期化の結果を確認してください。",
            false,&json!({"source":cid,"item":d["item"],"purpose":"status"}))?;
    }
    Ok(())
}

pub fn before_turn(db: &Store, c: &V, m: &V) -> Result<()> {
    let Some(row) = db
        .rows(
            "SELECT * FROM workspace_setup WHERE chat=? AND script<>''",
            params![c["id"]],
        )?
        .pop()
    else {
        return Ok(());
    };
    let data: V = serde_json::from_str(row.s("receipt"))?;
    if db.exec(
        "UPDATE workspace_setup SET started=? WHERE chat=? AND started IS NULL",
        params![now(), c["id"]],
    )? == 0
    {
        ensure!(
            data["startupPolicy"] != "wait-for-setup",
            "初期化が完了していません"
        );
        return Ok(());
    }
    let mid = m.n("id");
    if data["startupPolicy"] == "wait-for-setup" {
        return run(db, c, mid, &row, data);
    }
    let c = c.clone();
    let work = Store::open(&db.root)?;
    thread::spawn(move || {
        if let Err(err) = run(&work, &c, mid, &row, data) {
            eprintln!("{err}");
        }
    });
    Ok(())
}
