//! The desktop chooses trusted hc aliases. A remote call cannot configure a third computer.
use super::*;
mod admission;
#[cfg(windows)]
pub(crate) use admission::list_wsl;
mod install;
pub(crate) mod roster;

pub fn identity(db: &Store) -> Result<String> {
    Ok(db
        .one("SELECT id FROM pod_identity", [])?
        .s("id")
        .to_owned())
}

pub fn listed(db: &Store) -> Result<Vec<V>> {
    db.rows("SELECT id AS environmentId,machine,core,name,cli,enabled FROM pod_servers ORDER BY created,rowid",[])
}

pub fn lookup(db: &Store, id: &str) -> Result<V> {
    db.one("SELECT id AS environmentId,machine,core,name,cli,enabled,created FROM pod_servers WHERE id=? AND enabled=1",[id])
        .context("サーバーが未接続です。Mods 設定のサーバーを確認してください")
}

pub fn verify_route(db: &Store, id: &str, p: &V) -> Result<String> {
    let target = lookup(db, id)?;
    ensure!(
        p["machine"] == target["machine"] && p["cli"] == target["cli"],
        "接続先が変更されました。もう一度開いてください"
    );
    Ok(target.s("core").to_owned())
}

pub fn send(target: &V, method: &str, params: V) -> Result<V> {
    rpc::machines::forward(
        &json!({"machine":target["machine"],"cli":target["cli"],"core":target["core"],
        "request":{"method":method,"params":params,"destination":target["environmentId"]}}),
    )
}

fn catalog() -> Result<V> {
    let result = runtime::hc(&["machine", "ls"])?;
    inventory(result["machines"].clone())
}

// Only the built-in direct transports are suitable for sharing. A custom
// --via command can itself call SSH. Keep every command off the wire.
fn direct_project_host(machine: &V) -> bool {
    if !machine.yes("via") {
        return false;
    }
    let target = machine.s("target");
    if admission::wsl_target(target).is_some() {
        return true;
    }
    #[cfg(target_os = "linux")]
    if let Ok(exe) = executable()
        && let Some(exe) = exe.to_str()
        && let Some(rest) = target.strip_prefix(&format!("'{}' windows-connect '", exe.replace('\'', "'\\''")))
        && let Some((core, session)) = rest.strip_suffix('\'').and_then(|s| s.split_once("' '"))
    {
        return !core.contains('\'') && windows_core(core).is_ok() && (session.is_empty() || valid_name(session));
    }
    false
}

pub(crate) fn project_routes() -> Result<Vec<V>> {
    let machines = runtime::hc(&["machine", "ls"])?;
    inventory(machines["machines"].clone())?;
    Ok(machines["machines"].as_array().unwrap().iter()
        .filter(|m| !m.yes("temporary") && m["state"]=="connected" && direct_project_host(m))
        .map(|m| json!({"core":m["id"],"machine":m["name"]})).collect())
}

// Resolve a manually configured alias without changing the paired server list.
pub(crate) fn manual_core(machine: &str) -> Result<String> {
    let machines = catalog()?;
    let row = machines.as_array().unwrap().iter()
        .find(|row| row["name"] == machine && row["state"] == "connected")
        .context("hc の接続先を確認できません。もう一度開いてください")?;
    Ok(row.field("id", 180)?.to_owned())
}

fn inventory(mut rows: V) -> Result<V> {
    let machines = rows.as_array_mut().context("hc の接続先を取得できません")?;
    machines.retain(|r| !r.yes("temporary"));
    let mut names = std::collections::HashSet::new();
    let mut ids = std::collections::HashSet::new();
    for row in machines.iter() {
        ensure!(
            valid_name(row.s("name"))
                && names.insert(row.s("name"))
                && ids.insert(row.field("id", 180)?),
            "hc の登録一覧が不正です"
        );
    }
    // A custom command can contain private arguments. Keep it off the wire.
    for row in rows.as_array_mut().context("hc の接続先を取得できません")? {
        row.as_object_mut().context("hc の接続情報を確認できません")?.remove("distro");
        if row.yes("via") && let Some(distro)=admission::wsl_target(row.s("target")) {
            row["distro"] = json!(distro);
        }
        row.as_object_mut()
            .context("hc の接続情報を確認してください")?
            .retain(|k, _| {
                matches!(
                    k.as_str(),
                    "name" | "state" | "host" | "via" | "version" | "id" | "temporary" | "distro"
                )
            });
    }
    Ok(rows)
}

// In hc 0.1.23 a rename only changes the alias. An offline machine is
// still listed. Never infer deletion from a transport error or partial data.
fn reconcile(db: &Store, machines: &V) -> Result<()> {
    let machines = machines.as_array().context("hc の接続先を取得できません")?;
    let records = db.rows("SELECT id,machine,core,name FROM pod_servers", [])?;
    let mut changes = Vec::new();
    for r in &records {
        let found = machines.iter().find(|m| m["id"] == r["core"]);
        if found.is_none_or(|m| m["name"] != r["machine"]) {
            changes.push((r, found));
        }
    }
    if changes.is_empty() {
        return Ok(());
    }
    db.tx(true,||{
        // Clear old aliases first, including two machines that have exchanged names.
        for (r,m) in &changes {
            if m.is_none() {
                roster::forget(db,r.s("id"))?;
                peer::messages::detach(db,r.s("id"))?;
                db.exec("DELETE FROM pod_servers WHERE id=? AND core=?",params![r["id"],r["core"]])?;
            } else {
                db.exec("UPDATE pod_servers SET machine='/'||id WHERE id=? AND core=?",params![r["id"],r["core"]])?;
            }
        }
        for (r,m) in &changes {
            if let Some(m)=m {
                let display=if r["name"]==r["machine"] {&m["name"]}else{&r["name"]};
                db.exec("UPDATE pod_servers SET machine=?,name=? WHERE id=? AND core=?",params![m["name"],display,r["id"],r["core"]])?;
                db.exec("UPDATE peer_seats SET member=json_set(member,'$.computer',?) WHERE json_extract(member,'$.environmentId')=?",params![display,r["id"]])?;
            }
        }
        Ok(())
    })?;
    db.signal()
}

fn synced_catalog(db: &Store) -> Result<V> {
    let _guard = runtime::lock(db, "server-list")?;
    let rows = catalog()?;
    reconcile(db, &rows)?;
    Ok(rows)
}

// Keep in step with hc's addr::check_name and terminals::id_shaped.
// WSL distribution names are not hc names and may include capitals.
pub(crate) fn valid_name(s: &str) -> bool {
    let id = s.strip_prefix('t').is_some_and(|tail| {
        tail.starts_with(|c: char| matches!(c, '1'..='9'))
            && tail
                .bytes()
                .all(|b| b"0123456789bcdfghjkmnpqrstvwxyz".contains(&b))
    });
    !id && s.len() <= 32
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}
const NAME_HELP: &str = "hc の登録名とセッション名は半角小文字・数字から始め、a-z、0-9、.、_、- で32文字以内にします。t7 など端末 ID は使えません";
fn distribution_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
pub(crate) fn wsl() -> bool {
    cfg!(target_os = "linux")
        && fs::read_to_string("/proc/sys/kernel/osrelease")
            .is_ok_and(|v| v.to_ascii_lowercase().contains("microsoft"))
}

#[cfg(target_os = "linux")]
fn windows_core(path: &str) -> Result<&str> {
    ensure!(
        wsl()
            && Path::new(path).is_absolute()
            && matches!(
                Path::new(path).file_name().and_then(|n| n.to_str()),
                Some("hc.exe" | "herdr-core.exe")
            )
            && !path.contains(char::is_control)
            && Path::new(path).is_file(),
        "Windows 版 hc.exe を WSL から読める絶対パスで指定してください"
    );
    Ok(path)
}

// hc appends one command to a --via target. Only support its fixed connect
// operation, never run the supplied shell line or forward a Windows password.
#[cfg(target_os = "linux")]
pub fn connect_windows(args: &[String]) -> Result<V> {
    use std::os::unix::process::CommandExt;
    ensure!(args.len() == 5, "Windows への接続設定を確認してください");
    let path = windows_core(&args[2])?;
    let session = &args[3];
    let line = &args[4];
    let mut cmd = Command::new(path);
    cmd.arg("connect");
    if !session.is_empty() {
        ensure!(
            valid_name(session) && line.contains(&format!("HC_SESSION={session} ")),
            "hc セッションが違います"
        );
        cmd.args(["--session", session]);
    }
    ensure!(
        line.starts_with("sh -c ") && line.ends_with("exec \"$p\" connect'"),
        "この経路では hc connect のみ使用できます"
    );
    Err(cmd.exec()).context("Windows 版 hc を開始できません")
}

fn add(p: &V) -> Result<V> {
    let name = p.field("machine", 32)?;
    ensure!(valid_name(name), "{NAME_HELP}");
    let target = p.field("target", 255)?.trim();
    let add = |base: &[&str]| {
        let mut args = base.to_vec();
        let session = p.s("session").trim();
        if !session.is_empty() {
            ensure!(valid_name(session), "{NAME_HELP}");
            args.extend(["--session", session]);
        }
        runtime::hc(&args)
    };
    match p.s("kind") {
        "ssh" => {
            let target = admission::ssh(target)?;
            add(&["machine", "add", &target, "--name", name])
        }
        #[cfg(target_os = "linux")]
        "windows" => {
            let core = windows_core(target)?;
            let quote = |s: &str| format!("'{}'", s.replace('\'', "'\"'\"'"));
            let via = format!(
                "{} windows-connect {} {}",
                quote(
                    executable()?
                        .to_str()
                        .context("Pod の場所を確認してください")?
                ),
                quote(core),
                quote(p.s("session").trim())
            );
            add(&["machine", "add", "--via", &via, "--name", name])
        }
        "wsl" => {
            ensure!(
                cfg!(windows),
                "WSL の直接追加は Windows の hc から使えます。既存の hc 接続も選べます"
            );
            ensure!(distribution_name(target), "WSL の名前を確認してください");
            let via = format!("wsl.exe -d {target} -e sh -c");
            add(&["machine", "add", "--via", &via, "--name", name])
        }
        _ => bail!("接続方法を確認してください"),
    }
}

fn select_machine(db: &Store, p: &V) -> Result<V> {
    let name = p.s("machine");
    ensure!(valid_name(name), "{NAME_HELP}");

    ensure!(matches!(p.s("kind"),""|"existing"|"ssh"|"windows"|"wsl"), "接続方法を確認してください");
    let _guard = runtime::lock(db, "server-list")?;
    let mut list = catalog()?;
    reconcile(db, &list)?;
    if p["kind"]=="wsl" {
        admission::admit(&admission::list_wsl()?, &list, p.field("target",255)?.trim(), p["startIfStopped"]==true)?;
    }
    if p["kind"]=="ssh" && !p["aliasRevision"].is_null() {admission::confirm_alias(p)?;}
    let selected = list
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["name"] == name);
    let created = matches!(p.s("kind"), "wsl" | "ssh" | "windows");
    let machine = if created {
        ensure!(
            selected.is_none(),
            "同名の接続があります。「登録済みの hc」から選んでください"
        );
        let added=add(p)?;
        ensure!(added["name"]==name, "hc の登録名が変わりました。「登録済みの hc」から選んでください");
        added
    } else {
        selected.context("hc にマシンが登録されていません")?.take()
    };

    if !p.s("core").is_empty() {
        ensure!(
            p["core"] == machine["id"],
            "hc の接続先が変わりました。もう一度選択してください"
        );
    }
    Ok(machine)
}

// A stale edit, reconnect, removal or installation plan must not revive
// a server someone else disabled, or overwrite a newer binding.
fn check_previous(db:&Store,p:&V)->Result<()> {
    let Some(expected)=p.get("expectedServer") else {return Ok(())};
    if expected.is_null(){
        ensure!(!db.has("SELECT 1 FROM pod_servers WHERE machine=? OR core=? OR id=?",params![p["machine"],p["core"],p["environmentId"]])?,
            "すでに登録されています。最新の一覧から編集してください");
    }else{
        ensure!(p["environmentId"].is_string() && listed(db)?.iter().any(|s|s["environmentId"]==p["environmentId"] && s==expected),
            "登録内容が変わりました。最新の一覧から選び直してください");
    }
    Ok(())
}

fn register(db: &Store, p: &V) -> Result<V> {
    rooms::verify_origin(db, p)?;
    let cli = p.field("cli", 2048)?.trim();
    let label = p.s("name").trim();
    ensure!(
        label.chars().count() <= 80 && !label.contains(char::is_control),
        "表示名を確認してください"
    );
    let name = p.s("machine");
    ensure!(valid_name(name), "{NAME_HELP}");
    rpc::machines::validate(&json!({"machine":name,"cli":cli}))?;
    check_previous(db, p)?;
    let machine = select_machine(db, p)?;
    let name = machine.field("name", 32)?;
    let core = machine.field("id", 180)?;
    let label = if label.is_empty() { name } else { label };
    let remote=send(&json!({"machine":name,"core":core,"cli":cli}),"peer.identity",json!({"withRoot": !p["remoteRoot"].is_null()}))
       .with_context(||format!("hc の {name} に登録済みです。接続状態と相手側の Pod のパスを確認して「登録済みの hc」から再試行してください"))?;
    let id = remote.field("environmentId", 64)?;
    ensure!(
        remote["protocol"] == 1 && id != identity(db)?,
        "同じ保存先または未対応の Pod です"
    );
    ensure!(
        p.s("environmentId").is_empty() || p["environmentId"] == id,
        "登録時と違うコンピューターです"
    );
    ensure!(p["remoteRoot"].is_null() || p["remoteRoot"] == remote["root"],
        "登録時の保存先が変わっています。接続先を確認してください");
    let _guard = runtime::lock(db, "server-list")?;
    ensure!(
        catalog()?
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == name && item["id"] == core),
        "hc の登録が変更されました。もう一度選択してください"
    );
    let updated = db.tx(true,||{
        check_previous(db,p)?;
        let updated=db.has("SELECT 1 FROM pod_servers WHERE id=?",[id])?;
        ensure!(p.get("expectedServer")!=Some(&V::Null) || !updated,"すでに登録されています。最新の一覧から編集してください");
        ensure!(!db.has("SELECT 1 FROM pod_servers WHERE machine=? AND id<>?",params![name,id])?,"同名の別の保存先が登録されています");
        ensure!(!db.has("SELECT 1 FROM pod_servers WHERE id=? AND machine<>? AND enabled=1",params![id,name])?,"同じ保存先を二重に表示できません。先に元の接続を外してください");
        if db.has("SELECT 1 FROM pod_servers WHERE id=? AND (core<>? OR cli<>?)",params![id,core,cli])? {
            roster::forget(db,id)?;
            peer::messages::detach(db,id)?;
        }
        db.exec("INSERT INTO pod_servers(id,machine,core,name,cli,created) VALUES(?,?,?,?,?,?)
           ON CONFLICT(id) DO UPDATE SET created=CASE WHEN enabled=0 THEN max(created+1,excluded.created) ELSE created END,enabled=1,machine=excluded.machine,core=excluded.core,name=excluded.name,cli=excluded.cli",
           params![id,name,core,label,cli,now()])?;
        // An unknown result only triggers a receipt check. Never replay a submission.
        db.exec("UPDATE peer_questions SET due=0 WHERE (finished IS NULL OR mail_ack>0) AND reachable=0 AND json_extract(member,'$.environmentId')=?",[id])?;
        db.exec("UPDATE peer_seats SET member=json_set(member,'$.computer',?) WHERE json_extract(member,'$.environmentId')=?",params![label,id])?;
        Ok(updated)
    }).context("接続は確認できましたが、登録内容を保存できませんでした")?;
    let mut registered = lookup(db, id)?;
    registered["binding"]=json!(store::hash(&registered.to_string()));
    registered["updated"] = json!(updated);
    if let Err(error) = db.signal() {
        registered["warnings"] = json!([format!("登録済みですが、更新を通知できませんでした。{error:#}")]);
    }
    Ok(registered)
}
pub fn call(db: &Store, op: &str, p: &V) -> Result<V> {
    rooms::verify_origin(db,p)?;
    match op {
        "servers.projectRoutes" => {
            offers::owner(p)?;
            p.field("expectedRoot",4096)?;
            p.field("expectedEnvironment",128)?;
            let routes=project_routes()?;
            Ok(json!(listed(db)?.into_iter().filter(|r|r.yes("enabled") &&
                routes.iter().any(|m|m["core"]==r["core"] && m["machine"]==r["machine"])).collect::<Vec<_>>()))
        }
        "servers.sshAliases" => admission::ssh_aliases(),
        "servers.sshImport" => admission::import_alias(db,p),
        "servers.wslList" => Ok(json!({"distros":admission::list_wsl()?})),
        "servers.list" => {
            let (machines, warning) = match synced_catalog(db) {
                Ok(rows) => (rows, V::Null),
                Err(e) => (json!([]), json!(e.to_string())),
            };
            let servers=listed(db)?;
            let mut bindings=json!({});
            for row in &servers {bindings[row.s("environmentId")]=json!(store::hash(&row.to_string()));}
            Ok(
                json!({"servers":servers,"bindings":bindings,"machines":machines,"warning":warning,"windows":cfg!(windows),"wsl":wsl()}),
            )
        }
        "servers.register" => register(db, p),
        "servers.installPlan" => install::plan(db, p),
        "servers.install" => install::apply(db, p),
        "servers.remove" | "servers.disable" => {
            let _guard = runtime::lock(db, "server-list")?;
            let id = p.field("environmentId", 64)?;
            check_previous(db,p)?;
            let sql = if op == "servers.remove" {
                "DELETE FROM pod_servers WHERE id=?"
            } else {
                "UPDATE pod_servers SET enabled=0 WHERE id=?"
            };
            db.tx(true,||{
                check_previous(db,p)?;
                ensure!(db.exec(sql, [id])? == 1, "登録が見つかりません");
                roster::forget(db,id)?;
                if op=="servers.remove" { peer::messages::detach(db,id)?; }
                Ok(())
            })?;
            db.signal()?;
            Ok(json!({"ok":true}))
        }
        "peer.identity" => {
            let mut result = json!({"protocol":1,"version":env!("CARGO_PKG_VERSION"),"environmentId":identity(db)?});
            if p.yes("withRoot") { result["root"] = json!(db.root); }
            if p.yes("offer"){result["createProtocol"]=json!(1);}
            if p["mailRecipient"].is_object(){
                result["mailProtocol"]=json!(1);
                result["itemUploads"]=json!(1);
                result["offerRuntime"]=rpc::active_offer_runtime(db);
                result["mailPull"]=json!(1);
                result["recipient"]=peer::messages::recipient(db,&p["mailRecipient"])?;
                result["types"]=peer::messages::capabilities();
            }
            Ok(result)
        }
        "peer.roster" => {
            if p["publicRoster"] == true { return roster::public(db); }
            let mut roster = json!({"workerPlacement":1,"questionProtocol":1,"botsEnabled":db.features()?.bots,"bots":db.rows("SELECT b.id AS botId,b.name,c.id AS chatSessionId,b.face AS avatar,b.agent,b.color AS avatarColor,b.outfit AS avatarOutfit FROM bots b LEFT JOIN chats c ON b.id=c.bot AND c.kind='home' AND c.closed=0 WHERE b.archived=0 AND b.id NOT LIKE 'project:%' AND (c.id IS NOT NULL OR ?1)",[p.yes("includeWithoutHome")])?});
            if p.yes("includeWithoutHome") {
                roster["root"] = json!(db.root);
                roster["environmentId"] = json!(identity(db)?);
            }
            Ok(roster)
        }
        _ => bail!("サーバー操作を確認してください"),
    }
}

#[test]
fn peer_hosts_name_rules() {
    for name in [
        "lab",
        "w_2.b",
        "1.2.3.4",
        "tmp",
        "tty",
        "t3po",
        "t0",
        &"a".repeat(32),
    ] {
        assert!(valid_name(name), "{name}");
    }
    for name in [
        "",
        "Rohan",
        "a b",
        "a/b",
        "-x",
        ".x",
        "_x",
        "t7",
        "t1b",
        "t9zzzzzzzzzz",
        "café",
        "$x",
        &"a".repeat(33),
    ] {
        assert!(!valid_name(name), "{name}");
    }
    assert!(distribution_name("Ubuntu-24.04"));
    assert!(!distribution_name("Ubuntu;exit"));
}

#[test]
fn peer_hosts_renames_and_removals() -> Result<()> {
    let path = env::temp_dir().join(format!("pod-servers-{}", uid()));
    let db = Store::open(&path)?;
    db.exec("INSERT INTO pod_servers(id,machine,core,name,cli,created,enabled) VALUES('A','east','abc','east','herdr-bots',0,1), ('B','west','def','西','herdr-bots',1,0)",[])?;
    for bad in [
        V::Null,
        json!([{}]),
        json!([{"id":"abc","name":"p"},{"id":"abc","name":"q"}]),
    ] {
        assert!(inventory(bad).is_err());
    }
    let rows = inventory(
        json!([{"id":"abc","name":"west","state":"unreachable","target":"private"},{"id":"def","name":"east"},{"id":"xyz","temporary":true,"name":"temp"}]),
    )?;
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(rows[0].get("target").is_none());
    reconcile(&db, &rows)?;
    let saved = listed(&db)?;
    assert_eq!(saved[0]["name"], "west");
    assert_eq!(saved[1]["name"], "西");
    assert_eq!(saved[1]["machine"], "east");
    assert_eq!(saved[1]["enabled"], 0);
    reconcile(
        &db,
        &inventory(
            json!([{"id":"another","name":"west"},{"id":"def","name":"east","temporary":true}]),
        )?,
    )?;
    assert!(listed(&db)?.is_empty());
    drop(db);
    fs::remove_dir_all(path)?;
    Ok(())
}

#[test]
fn project_routes_exclude_ssh_and_custom_commands() {
    assert!(direct_project_host(&json!({"via":true,"target":"wsl.exe -d Ubuntu -e sh -c"})));
    for row in [
        json!({"via":false,"target":"wsl.exe -d Ubuntu -e sh -c"}),
        json!({"via":true,"target":"ssh myhost"}),
        json!({"via":true,"target":"wsl.exe -d Ubuntu -e sh -c ; ssh myhost"}),
        json!({"via":true,"target":"wsl.exe -d Ubuntu;ssh -e sh -c"}),
    ] {
        assert!(!direct_project_host(&row));
    }
}

// A display name or a custom --via command is not proof that a folder
// belongs to a registered WSL machine on this computer.
#[cfg(any(windows,test))]
pub(crate) fn registered_wsl(db: &Store) -> Result<Vec<V>> {
    let registered=listed(db)?;
    if !registered.iter().any(|s|s.yes("enabled")) { return Ok(vec![]); }
    let rows=catalog()?;
    let mut out=Vec::new();
    for machine in rows.as_array().into_iter().flatten() {
        if !machine.yes("via") || !machine["distro"].is_string() { continue; }
        for server in &registered {
            if server.yes("enabled") && server["machine"]==machine["name"] && server["core"]==machine["id"] {
                let mut target=server.clone();
                target["distro"]=machine["distro"].clone();
                target["connected"]=json!(machine["state"]=="connected");
                out.push(target);
            }
        }
    }
    Ok(out)
}
