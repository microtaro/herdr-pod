//! Offline peers. Only the disposable hc session sees this executable on PATH.
use super::*;
use std::{
    io::{self, Write},
    process::Command,
    thread,
    time::Duration,
};

fn send(msg: V) {
    let mut out = io::stdout().lock();
    writeln!(out, "{msg}").unwrap();
    out.flush().unwrap();
}

fn read() -> Option<V> {
    let mut line = String::new();
    if io::stdin().read_line(&mut line).unwrap() == 0 {
        return None;
    }
    let frame: V = serde_json::from_str(&line).unwrap();
    if let Some(method @ ("turn/start" | "turn/steer")) = frame["method"].as_str()
        && Path::new(".group-requests").is_file()
    {
        let mut log = fs::OpenOptions::new().append(true).open(".group-requests").unwrap();
        writeln!(log, "{method}").unwrap();
    }
    Some(frame)
}

pub fn mcp(stall: bool) {
    if stall {
        thread::sleep(Duration::from_secs(25));
        return;
    }
    let init = read().unwrap();
    assert_eq!(init["method"], "initialize");
    send(
        json!({"id":init["id"],"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}}),
    );
    assert_eq!(read().unwrap()["method"], "notifications/initialized");
    let req = read().unwrap();
    assert_eq!(req["method"], "tools/list");
    send(json!({"id":req["id"],"result":{"tools":[{"name":"sample"}]}}));
}

fn ask(agent: &str) {
    let qs = json!([
        {"id":"which","question":"どちら？","header":"選択","options":[{"label":"甲","description":"一"},{"label":"乙","description":"二"}]},
        {"id":"why","question":"理由は？","header":"理由"}
    ]);
    if agent == "claude" {
        send(
            json!({"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":qs}}}),
        );
        assert_eq!(
            read().unwrap()["response"]["response"]["updatedInput"]["answers"],
            json!({"どちら？":"乙","理由は？":"軽いから"})
        );
    } else {
        send(json!({"id":92,"method":"item/tool/requestUserInput","params":{"questions":qs}}));
        assert_eq!(
            read().unwrap()["result"]["answers"],
            json!({"which":{"answers":["乙"]},"why":{"answers":["軽いから"]}})
        );
    }
}

fn approve(agent: &str) -> bool {
    match agent {
        "claude" => {
            send(
                json!({"type":"control_request","request_id":"test","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"test.txt"}}}),
            );
            read().unwrap()["response"]["response"]["behavior"] == "allow"
        }
        "agy" => {
            send(
                json!({"id":91,"method":"session/request_permission","params":{"toolCall":{"title":"Read test.txt"},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]}}),
            );
            read().unwrap()["result"]["outcome"]["optionId"] == "yes"
        }
        _ => {
            send(
                json!({"id":91,"method":"item/commandExecution/requestApproval","params":{"command":"cat test.txt"}}),
            );
            read().unwrap()["result"]["decision"] == "accept"
        }
    }
}

fn request_command(agent: &str, id: u64, command: &str) {
    send(match agent {
        "claude" => json!({"type":"control_request","request_id":id.to_string(),"request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":command}}}),
        "agy" => json!({"id":id,"method":"session/request_permission","params":{"toolCall":{"title":command},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]}}),
        _ => json!({"id":id,"method":"item/commandExecution/requestApproval","params":{"command":command}}),
    });
}
fn command_allowed(agent: &str, id: u64) -> bool {
    let reply = read().unwrap();
    if agent == "claude" {
        assert_eq!(reply["response"]["request_id"], id.to_string(), "{reply}");
        return reply["response"]["response"]["behavior"] == "allow";
    }
    assert_eq!(reply["id"], id, "{reply}");
    reply["result"]["decision"] == "accept" || reply["result"]["outcome"]["optionId"] == "yes"
}

fn words(agent: &str, text: &str) {
    match agent {
        "claude" => {
            for part in text.split_inclusive('、') {
                send(json!({"type":"stream_event","session_id":"claude-session","event":{"delta":{"text":part}}}));
            }
            send(json!({"type":"assistant","session_id":"claude-session","message":{"content":[{"type":"text","text":text}]}}));
        }
        "agy" => for part in text.split_inclusive('、') {
            send(json!({"method":"session/update","params":{"sessionId":"agy-session","update":{"sessionUpdate":"agent_message_chunk","content":{"text":part}}}}));
        },
        _ => {
            send(json!({"method":"item/started","params":{"threadId":"codex-session","item":{"type":"agentMessage","text":""}}}));
            send(json!({"method":"item/agentMessage/delta","params":{"threadId":"codex-session","delta":text}}));
            send(json!({"method":"item/completed","params":{"threadId":"codex-session","item":{"type":"agentMessage","text":text}}}));
        }
    }
}
fn tool(agent: &str, name: &str) {
    send(match agent {
        "claude" => json!({"type":"assistant","session_id":"claude-session","message":{"content":[{"type":"tool_use","id":name,"name":name}]}}),
        "agy" => json!({"method":"session/update","params":{"sessionId":"agy-session","update":{"sessionUpdate":"tool_call","title":name}}}),
        _ => json!({"method":"item/started","params":{"threadId":"codex-session","item":{"type":"commandExecution","command":name}}}),
    });
}

fn permission_for_readonly() -> bool {
    send(
        json!({"id":92,"method":"session/request_permission","params":{"toolCall":{"title":"write X"},"options":[{"kind":"allow_once","optionId":"yes"},{"kind":"reject_once","optionId":"no"}]}}),
    );
    read().unwrap()["result"]["outcome"]["optionId"] == "yes"
}

fn submit_using(prompt: &str, data: V) -> std::process::Output {
    #[cfg(unix)]
    let binary = Path::new(CLI).canonicalize().unwrap();
    #[cfg(unix)]
    let cli = binary.to_str().unwrap();
    // In a staged Windows test the original Cargo directory has already
    // been removed. Trust only the sibling fixture binary, never the prompt.
    #[cfg(windows)]
    let staged = env::current_exe().unwrap().with_file_name("herdr-bots.exe");
    #[cfg(windows)]
    let cli = if Path::new(CLI).is_file() {
        CLI
    } else {
        staged.to_str().unwrap()
    };
    // A remote installation has a different absolute path. Only recognize
    // the verified duplicate in the test home. Still run the original CLI.
    let installed = env::var_os("HERDR_BOTS_TEST_INSTALL_ROOT").map(|root| {
        let slots = fs::read_dir(root)
            .unwrap()
            .map(|s| s.unwrap().path())
            .filter(|p| !p.is_symlink() && p.is_dir())
            .collect::<Vec<_>>();
        assert_eq!(slots.len(), 1);
        let binary = slots[0].join(if cfg!(windows) {
            "herdr-bots.exe"
        } else {
            "herdr-bots"
        });
        assert!(!binary.is_symlink());
        assert!(fs::read(&binary).unwrap() == fs::read(cli).unwrap());
        binary.to_string_lossy().into_owned()
    });
    if !prompt.contains(" act '") {
        return Command::new(cli)
            .args(["act", "current", &data.to_string()])
            .output()
            .unwrap();
    }
    let expected = installed
        .as_deref()
        .filter(|path| prompt.contains(path))
        .unwrap_or(cli);
    #[cfg(unix)]
    let path = prompt
        .lines()
        .find_map(|s| s.strip_prefix(&format!("'{}' act '", expected.replace('\'', "'\"'\"'"))))
        .unwrap()
        .split_once("' '")
        .unwrap()
        .0;
    #[cfg(windows)]
    let path = prompt
        .lines()
        .find_map(|s| s.strip_prefix("PowerShell: "))
        .unwrap()
        .split_once(&format!("| & '{}' act '", expected.replace('\'', "''")))
        .unwrap()
        .1
        .strip_suffix("' -")
        .unwrap();
    assert_eq!(path, "current");
    Command::new(cli)
        .args(["act", path, &data.to_string()])
        .output()
        .unwrap()
}
fn process(agent: &str, prompt: &str, rid: &V, resumed: bool) -> String {
    let result = respond(agent, prompt, rid, resumed);
    let ctx = prompt
        .split_once("今回の状態 ")
        .and_then(|p| p.1.lines().next())
        .and_then(|v| serde_json::from_str::<V>(v).ok())
        .unwrap_or_default();
    if ctx["種類"] == "worker" {
        let body = prompt
            .rsplit_once("今回の発言者 ")
            .unwrap()
            .1
            .split_once('\n')
            .unwrap()
            .1;
        if let Some(rest)=body.strip_prefix("報告後の停止を確認\n") {
            let (id,path)=rest.split_once('\n').unwrap();
            let item=id.parse::<i64>().unwrap();
            let path=Path::new(path);
            assert!(path.ends_with("pending-follow-up"));
            let start=std::time::Instant::now();
            let wait=|| {
                assert!(start.elapsed().as_secs()<20 && path.parent().unwrap().is_dir());
                thread::sleep(Duration::from_millis(20));
            };
            fs::write(path,"").unwrap();
            while !path.with_extension("next").is_file() { wait(); }
            let denied=submit_using(prompt,json!({"op":"item.ask","item":item,"questions":[{"prompt":"確認しますか"}]}));
            assert!(!denied.status.success());
            assert!(String::from_utf8_lossy(&denied.stdout).contains("委任は終了"));
            fs::write(path.with_extension("denied"),"").unwrap();
            while path.exists() { wait(); }
            return "確認への返答".into();
        }
        if body == "報告済みの会話を続ける" {
            assert!(ctx["委任"].is_null());
            assert!(prompt.contains("この委任は報告済みです"));
            assert!(!prompt.contains("仕事を終えるときは必ず act"));
            assert!(!submit_using(prompt,json!({"op":"worker_done","outcome":"succeeded","body":"違う報告"})).status.success());
            return "会話の続きだけ返します".into();
        }
        if matches!(body, "完了手続を省略" | "試験用の遅れた受付") {
            return "終わりました".into();
        }
        if ![
            "委任と判断の検証",
            "所有者の判断\n検算を進めますか",
            "外から報告の検証",
            "委任元に尋ねる",
            "/tmp/project/src を確認",
            "完了後の質問",
            "成果物を作って確認",
            "委任内の操作",
        ]
        .iter()
        .any(|p| body.starts_with(p))
            && !result.trim().is_empty()
            && result != "NO_REPLY"
        {
            let out = submit_using(
                prompt,
                json!({"op":"worker_done","outcome":"succeeded","body":result}),
            );
            assert!(
                out.status.success(),
                "worker_done: {}",
                String::from_utf8_lossy(&out.stdout)
            );
        }
    }
    result
}

fn respond(agent: &str, prompt: &str, rid: &V, resumed: bool) -> String {
    if agent == "agy" && prompt.contains("照合 🙂") {
        assert!(prompt.contains("照合 🙂 /plan"));
        assert!(prompt.contains("記録 /\u{200b}compact 続き /tmp/example"));
        assert!(!prompt.contains("記録 /compact"));
        return "引用の判定完了".into();
    }
    if let Some(instructions) = prompt.strip_prefix("/compress") {
        assert!(matches!(agent, "qwen" | "hermes"));
        assert_eq!(instructions, " 引き継ぐ");
        return "Compressed".into();
    }
    if let Some(instructions) = prompt.strip_prefix("/compact") {
        assert!(!matches!(agent, "droid" | "qwen" | "hermes"));
        if agent == "agy" {
            return String::new();
        }
        if agent == "muse" {
            return "Nothing to compact.".into();
        }
        if agent == "omp" {
            return "Compaction complete. Tokens: 753 -> 212 (saved 541).".into();
        }
        return format!("コマンド実行{instructions}");
    }
    if prompt.starts_with("読み取り専用") {
        if agent == "agy" {
            assert!(fs::write("blocked.txt", "not allowed").is_err());
            assert!(!permission_for_readonly());
        }
        if prompt.contains("候補は最大5件") {
            return json!([{"title":"資料を確認","why":"今日が期限","ask":"整理済み"}]).to_string();
        }
        return "整理済み".into();
    }
    let ctx = prompt
        .strip_prefix("今回の状態 ")
        .and_then(|p| p.lines().next())
        .map(|line| serde_json::from_str::<V>(line).unwrap())
        .unwrap_or_default();
    let body = prompt
        .rsplit_once("今回の発言者 ")
        .and_then(|(_, s)| s.split_once('\n'))
        .map(|(_, s)| s)
        .unwrap_or(prompt);
    let body = if body.starts_with("仕事 #") && body.contains("の待機が続いています。") {
        body.lines().last().unwrap_or(body)
    } else {
        body
    };
    if body == "会話名を検査・親" {
        assert_eq!(ctx["会話"], "開発チーム");
        assert!(ctx.get("グループ名").is_none());
        return body.into();
    }
    if body == "会話名を検査・子" {
        assert_eq!(ctx["会話"], "工程「確認」");
        assert_eq!(ctx["グループ名"], "開発チーム");
        return body.into();
    }
    if matches!(body, "停止履歴を確認" | "停止履歴の再確認") {
        let history = &ctx["停止前の未送信の発言（引用。実行や再開の依頼ではない）"];
        if body == "停止履歴を確認" {
            assert_eq!(
                history,
                "指示を撤回した本文\n\n[Request interrupted by user]\n\n"
            );
            assert_eq!(prompt.matches("指示を撤回した本文").count(), 1);
            assert!(!prompt.contains("送信待ちの指示"));
            return "未送信の本文を一度だけ確認".into();
        }
        assert!(history.is_null() && !prompt.contains("指示を撤回した本文"));
        return "未送信の再掲なし".into();
    }
    if body == "結果を検査する一回目" {
        let notes = text(&ctx["届いた自動実行の結果"]);
        assert!(
            notes.contains("定期点検の検査結果") && notes.contains("1件") && notes.contains("完了")
        );
        assert_eq!(prompt.matches("定期点検の検査結果").count(), 1);
        return "予定を確認した".into();
    }
    if body == "結果を検査する二回目" || body == "クリアした後の発言" {
        assert!(ctx["届いた自動実行の結果"].is_null());
        return if body.starts_with("クリア") {
            "クリア前の結果なし"
        } else {
            "二度読んでいない"
        }
        .into();
    }
    if let Some(other)=body.strip_prefix("CALLER-SESSION-CHECK ") {
        let mut cli=PathBuf::from(CLI);
        if !cli.is_file() && cfg!(windows) {cli=env::current_exe().unwrap().with_file_name("herdr-bots.exe");}
        let call=|params:V|Command::new(&cli).args(["orchestration.callerShow",&params.to_string()]).output().unwrap();
        let token=env::var("HERDR_POD_SESSION").unwrap();
        let current=token.split_once('.').unwrap().0;
        let ok=call(json!({"callerSessionId":current}));
        assert!(ok.status.success(),"{:?}",String::from_utf8_lossy(&ok.stdout));
        let denied=call(json!({"callerSessionId":other.trim()}));
        assert!(!denied.status.success());
        assert!(String::from_utf8_lossy(&denied.stdout).contains("見回り・記憶整理中") ||
            String::from_utf8_lossy(&denied.stderr).contains("見回り・記憶整理中"));
        return "異なる会話の整理を確認".into();
    }
    if body.starts_with("自動記憶の確認") {
        assert_eq!(agent, "claude");
        return format!(
            "自動記憶の停止={}",
            env::var("CLAUDE_CODE_DISABLE_AUTO_MEMORY").unwrap_or_else(|_| "指定なし".into())
        );
    }
    if body.starts_with("端末終了の検証") {
        thread::sleep(Duration::from_secs(45));
        panic!("worker terminal was never stopped");
    }
    if body.starts_with("先行甲") {
        thread::sleep(Duration::from_millis(1300));
        return "甲の結果 391".into();
    }
    if body.starts_with("先行乙") {
        return "乙の結果 643".into();
    }
    if body.starts_with("MEMORY-FILE-WRITER") {
        fs::write("MEMORY.md", "- 新しい値 · from: hidden\n").unwrap();
        return "書き込み試験".into();
    }
    if body == "MEMORY-CHECK-RESTORED" {
        assert!(prompt.contains("失ってはいけない値") && prompt.contains("新しい値"));
        return "復元された事実を受信".into();
    }
    if body == "MEMORY-OVERSIZE-WRITER" {
        fs::write("MEMORY.md", format!("- Fact {} · from: fake1 · from: fake2\n", "b".repeat(2000))).unwrap();
        return "長い記憶の更新を確認".into();
    }
    if body.contains("GITHUB-DRAFT-CASE") {
        let mut cli=PathBuf::from(CLI);
        if !cli.is_file() && cfg!(windows) {cli=env::current_exe().unwrap().with_file_name("herdr-bots.exe");}
        let call=|args:&[&str]|Command::new(&cli).args(args).output().unwrap();
        assert!(!call(&["bot","connectors","--json"]).status.success());
        assert!(!call(&["bots.github.state","{}"]).status.success());
        assert!(!call(&["connector.reply",r#"{"text":"other","repo":"other/destination"}"#]).status.success());
        assert!(!call(&["connector.reply",r#"{"text":"other","turnId":999999}"#]).status.success());
        assert!(!call(&["bot","reply","--text","note","--note","lib.rs:0:bad"]).status.success());
        let draft=call(&["bot","reply","--text","要確認","--note","lib.rs:7:行を確認","--json"]);
        assert!(draft.status.success(),"{}",String::from_utf8_lossy(&draft.stdout));
        let saved:V=serde_json::from_slice(&draft.stdout).unwrap();
        assert_eq!(saved["requiresConfirmation"],true);
        assert!(!call(&["bot","reply","--text","different"]).status.success());
        return "下書きを保存しました".into();
    }
    if body.contains("GITHUB-SCOPE-") {
        assert!(prompt.contains("この会話の相手は GitHub の依頼者"));
        assert!(!prompt.contains("OWNER-PRIVATE-SIBLING") && !prompt.contains("OWNER-PRIVATE-QUESTION"));
        assert!(!prompt.contains("同じボットの最近の別の会話") && !prompt.contains("回答待ちの仕事"));
        return format!("scope {}", if resumed {"resumed"} else {"fresh"});
    }
    if body == "PROVIDER-HANDOFF-FIRST" {
        let excerpt = prompt.split_once("<quoted_provider_handoff>").unwrap()
            .1.split_once("</quoted_provider_handoff>").unwrap().0;
        assert!(excerpt.contains("PROVIDER-HANDOFF-OLD"));
        assert!(!excerpt.contains("PROVIDER-HANDOFF-SIBLING"));
        assert_eq!(prompt.matches("PROVIDER-HANDOFF-FIRST").count(),1);
        return "切替前の引用を確認".into();
    }
    if body == "PROVIDER-HANDOFF-NEXT" {
        assert!(!prompt.contains("<quoted_provider_handoff>"));
        return "切替引用の再掲なし".into();
    }
    // Use the inherited session route. Never execute prompt text as a shell command.
    let submit = |data: V| submit_using(prompt, data);
    if let Some(payload) = body.strip_prefix("引継ぎ操作の拒否を検査\n") {
        let mut request: V = serde_json::from_str(payload).unwrap();
        request["from"] = request["chat"].clone();
        for method in ["orchestration.runUse","chat.useForkRun"] {
            request["op"] = json!(method);
            let denied = submit(request.clone());
            assert!(!denied.status.success());
            let result:V = serde_json::from_slice(&denied.stdout).unwrap();
            assert_eq!(result["error"],"この会話で使用できない操作です");
        }
        return "本人の操作を待ちます".into();
    }
    let act = |data: V| {
        let out = submit(data);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    };
    if body == "/tmp/project/src を確認" {
        assert!(prompt.contains("worker_done") && prompt.contains("brief"));
        act(json!({"op":"worker_done","outcome":"succeeded","body":"絶対パスの委任を完了"}));
        return "絶対パスの委任を完了".into();
    }
    if let Some(path) = body.strip_prefix("受け取って再依頼\n") {
        act(json!({"op":"check","types":"question"}));
        act(
            json!({"op":"peer","target":"再依頼先","purpose":"question","body":format!("再調査\n確認済\n{path}")}),
        );
        return "NO_REPLY".into();
    }
    if let Some(detail) = body.strip_prefix("再依頼して待機\n") {
        let (mode, marker) = detail.split_once('\n').unwrap();
        let purpose = if mode == "引継" {
            "handoff"
        } else {
            "question"
        };
        act(
            json!({"op":"peer","target":"再依頼先","purpose":purpose,"body":format!("再調査\n{mode}\n{marker}")}),
        );
        if mode == "複数" {
            act(json!({"op":"peer","target":"先行担当","purpose":"question","body":"集計東"}));
        }
        return "NO_REPLY".into();
    }
    if let Some(detail) = body.strip_prefix("再調査\n") {
        let (mode, path) = detail.split_once('\n').unwrap();
        if mode == "確認" {
            act(json!({"op":"item.add","title":"再調査の方針"}));
            act(
                json!({"op":"item.ask","item":"new","questions":[{"prompt":"確認を続けますか","options":["続行","中止"],"recommended":1}]}),
            );
            return "NO_REPLY".into();
        }
        let marker = Path::new(path);
        assert!(marker.ends_with("complete-child"));
        while !marker.exists() {
            assert!(marker.parent().unwrap().is_dir());
            thread::sleep(Duration::from_millis(20));
        }
        return format!("再調査の結果 {mode}");
    }
    if body.contains("確認を続けますか") && body.contains("回答　続行") {
        let id = &ctx["受領済みの依頼"][0]["id"];
        assert!(id.is_number());
        act(json!({"op":"reply","message":id,"body":"再調査の結果 確認"}));
        return "確認済み".into();
    }
    if body.starts_with("再調査の結果 ") || ctx["引き受けた元の依頼"].is_object() {
        assert_eq!(ctx["名前"], "中継係");
        assert!(text(&ctx["引き受けた元の依頼"]["本文"]).starts_with("再依頼して待機"));
        return if body.ends_with("無回答") || ctx["依頼種別"] == "awaiting_owner" {
            "NO_REPLY"
        } else {
            "集約結果を返します"
        }
        .into();
    }
    if ctx["種類"] == "worker" && body.starts_with("委任と判断の検証") {
        act(json!({"op":"heartbeat","body":"準備中"}));
        act(
            json!({"op":"decision_gate","question":"検算を進めますか","options":["進める",12,{"項目":"延期"}]}),
        );
        return "所有者の判断を待っています".into();
    }
    if ctx["種類"] == "worker" && body.starts_with("所有者の判断\n検算を進めますか")
    {
        assert!(body.contains("回答\n進める"));
        act(
            json!({"op":"worker_done","outcome":"succeeded","body":"検算は合格","filesModified":["a.md"]}),
        );
        return "遅れて届いた出力".into();
    }
    if ctx["種類"] == "worker"
        && (body.starts_with("外から報告の検証") || body.contains("ホーム移行後に完了報告"))
    {
        // One case settles outside the worker. The handover case must submit
        // worker_done itself, after the parent has changed.
        let marker = Path::new(
            body.lines()
                .find(|line| line.ends_with("release-reply"))
                .unwrap(),
        );
        assert!(marker.ends_with("release-reply"));
        while !marker.exists() {
            assert!(marker.parent().unwrap().is_dir(), "test home was closed");
            thread::sleep(Duration::from_millis(20));
        }
        return "さらに遅れて届いた出力".into();
    }
    if body == "接続断" && !Path::new(".disconnected").exists() {
        fs::write(".disconnected", "").unwrap();
        // Drop both pipes after accepting a request but before completing it.
        std::process::exit(2);
    }
    if body.starts_with("利用枠が続く") {
        fs::write(".quota-always", "").unwrap();
    }
    if body.starts_with("利用枠試験") && !Path::new(".quota-once").exists() || Path::new(".quota-always").exists() {
        fs::write(".quota-once", "").unwrap();
        if agent == "claude" {
            send(
                json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","retryAfter":if body.contains("短時間"){60}else{600}}}),
            );
            send(json!({"type":"result","is_error":true,"result":"枠がありません"}));
        } else {
            send(
                json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":{"id":rid.to_string(),"status":"failed","error":{"message":"usageLimit","codexErrorInfo":"usageLimitExceeded","retryAfter":600}}}}),
            );
        }
        std::process::exit(1);
    }
    if (body == "一度失敗" || ctx["依頼種別"] == "greeting") && !Path::new(".once").exists()
    {
        fs::write(".once", "").unwrap();
        send(
            json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":{"id":rid.to_string(),"status":"failed","error":{"message":"試験用の失敗"}}}}),
        );
        std::process::exit(1);
    }
    match body {
        "連携カードを検査" => {
            let mut cli=PathBuf::from(CLI);
            if !cli.is_file() && cfg!(windows) {cli=env::current_exe().unwrap().with_file_name("herdr-bots.exe");}
            let call=|args:&[&str]|Command::new(&cli).args(args).output().unwrap();
            let status=call(&["bot","connectors","--json"]);
            assert!(status.status.success(),"{}",String::from_utf8_lossy(&status.stdout));
            let view:V=serde_json::from_slice(&status.stdout).unwrap();
            assert_eq!(view["services"][0]["source"],"github");
            assert!(!call(&["bot","connectors","--workspace","org"]).status.success());
            assert!(!call(&["bot","connectors","--offer","other"]).status.success());
            assert!(!call(&["bots.connection.set","{}"]).status.success());
            assert!(!call(&["bot","reply","--text","対象外"]).status.success());
            for name in ["One_Org","-invalid"] {
                let out=call(&["bot","connectors","--offer","github","--workspace",name]);
                assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stdout));
            }
            return "連携カードの検査完了".into();
        }
        "取込カードを検査" => {
            let mut cli = PathBuf::from(CLI);
            if !cli.is_file() && cfg!(windows) {
                cli = env::current_exe().unwrap().with_file_name("herdr-bots.exe");
            }
            let call = |kind:&str, payload:&V| {
                fs::write("card.json",payload.to_string()).unwrap();
                Command::new(&cli).args(["bot","import",kind,"--file","card.json"]).output().unwrap()
            };
            let mut plan=json!({"app":"OpenClaw","name":"旧版","items":[{"group":"comes","what":"役割","why":"現在の担当"},
                {"group":"changed","what":"予定","to":"休止","why":"二重起動を防ぐ"}]});
            let answer=call("plan",&plan);
            assert!(answer.status.success(),"{}",String::from_utf8_lossy(&answer.stdout));
            let saved:V=serde_json::from_slice(&answer.stdout).unwrap();
            assert_eq!(saved["card"]["presentation"],"bot-import-plan");
            plan["items"][1]["to"]=json!("x".repeat(81));
            assert!(!call("plan",&plan).status.success());
            let answer=call("done",&json!({"app":"OpenClaw","name":"旧版","created":[{"kind":"soul","what":"役割"}],"stayed":["ログ"],"paused":2}));
            assert!(answer.status.success(),"{}",String::from_utf8_lossy(&answer.stdout));
            let saved:V=serde_json::from_slice(&answer.stdout).unwrap();
            assert!(text(&saved["card"]["text"]).contains("2 件"));
            return "取込カードの検査完了".into();
        }
        "引き継ぎ元の唯一の本文" => {
            let ctx_lines = prompt
                .split_once("<quoted_room_history>\n")
                .unwrap()
                .1
                .split_once("\n</quoted_room_history>")
                .unwrap()
                .0;
            let history: V = serde_json::from_str(ctx_lines).unwrap();
            assert!(ctx_lines.encode_utf16().count() <= 24000);
            let step = if ctx["依頼種別"] == "mention" {
                let named = rows(&history)
                    .iter()
                    .rev()
                    .find_map(|v| {
                        text(&v["text"])
                            .split_once("引継番号=")
                            .map(|(_, after)| after)
                    })
                    .expect("missing naming context");
                named
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            } else {
                0
            };
            assert_eq!(ctx["名前"], if step % 2 == 0 { "東部" } else { "西部" });
            if step == 6 {
                return "往復終了".into();
            }
            let dest = if step % 2 == 0 { "西部" } else { "東部" };
            return format!(
                "{} @{} 引継番号={} {}",
                "🐋".repeat(5000),
                dest,
                step + 1,
                "末".repeat(17000)
            );
        }
        "完了後の質問" if ctx["種類"] == "worker" => {
            act(json!({"op":"worker_done","outcome":"succeeded","body":"作業を完了"}));
            let mut cli = PathBuf::from(CLI);
            if !cli.is_file() && cfg!(windows) {
                cli = env::current_exe().unwrap().with_file_name("herdr-bots.exe");
            }
            assert!(env::var_os("HERDR_POD_SESSION").is_some());
            assert!(env::var_os("HERDR_BOTS_HOME").is_some());
            let call = |op: &str, data: V| {
                Command::new(&cli)
                    .arg(op)
                    .arg(data.to_string())
                    .output()
                    .unwrap()
            };
            let check = call("orchestration.check", json!({"peek":true}));
            if !check.status.success() {
                return format!("受信不可 {}", String::from_utf8_lossy(&check.stdout));
            }
            let question = call(
                "orchestration.ask",
                json!({"question":"完了後の相談","wait":false,"manual":true}),
            );
            if !question.status.success() {
                return format!("質問不可 {}", String::from_utf8_lossy(&question.stdout));
            }
            let result: V = serde_json::from_slice(&question.stdout).unwrap();
            assert!(result["messageId"].is_string());
            return "完了後に質問を送信".into();
        }
        "委任元に尋ねる" if ctx["種類"] == "worker" => {
            let ask = json!({"op":"ask","question":"どちらを計算しますか","options":"23+19,15+3","target":"偽の宛先"});
            act(ask.clone());
            act(ask);
            return "委任元の回答待ち".into();
        }
        "どちらを計算しますか\n選択肢　23+19 / 15+3" => {
            assert_eq!(ctx["依頼種別"], "question");
            return "23+19".into();
        }
        "23+19" if ctx["種類"] == "worker" && ctx["依頼種別"] == "reply" => {
            return "指定された式の答えは42".into();
        }
        "前の担当への追記" => {
            let w = rows(&ctx["宛先"])
                .iter()
                .find(|r| r["kind"] == "worker")
                .unwrap();
            assert!(
                prompt.contains("この仕事の続きは同じ担当に送る")
                    && prompt.contains(&format!("target に {}", w["id"]))
            );
            act(
                json!({"op":"peer","purpose":"handoff","target":w["id"],"body":"同じ仕事を追加確認"}),
            );
            return "NO_REPLY".into();
        }
        "本人作業に変更後の案内" => {
            assert!(
                prompt.contains("本人が再委任を求めた場合を除き")
                    && !prompt.contains("同じ担当に送る。")
            );
            return "担当の終了を考慮".into();
        }
        "以後の質問方法を変更" => {
            if resumed {
                assert!(
                    ctx.get("仕事の設定").is_none(),
                    "unchanged settings repeated"
                );
            } else {
                assert_eq!(ctx["仕事の設定"]["questions"], "needs-you");
            }
            assert!(
                !submit(json!({"op":"bot.set","questions":"chat","agent":"pi"}))
                    .status
                    .success()
            );
            act(json!({"op":"bot.set","questions":"chat","codeWork":"self"}));
            return "設定を保存しました".into();
        }
        "質問方法の適用確認" => {
            assert_eq!(
                ctx["仕事の設定"],
                json!({"questions":"chat","codeWork":"self"})
            );
            assert!(prompt.contains("推奨案から順に") && prompt.contains("自分で行う"));
            return "次回に適用済み".into();
        }
        "質問方法を既定に戻す" => {
            act(json!({"op":"bot.set","questions":"default","codeWork":"default"}));
            return "既定に戻しました".into();
        }
        "既定の質問方法を確認" => {
            assert_eq!(
                ctx["仕事の設定"],
                json!({"questions":"needs-you","codeWork":"workers"})
            );
            assert!(prompt.contains("Worker に任せる") && prompt.contains("仕事の needs_you"));
            return "既定の方法に戻りました".into();
        }
        "受信した質問に返信" => {
            let data = submit(json!({"op":"check","types":"question"}));
            assert!(data.status.success());
            let batch: V = serde_json::from_slice(&data.stdout).unwrap();
            assert_eq!(batch["count"], 1);
            let id = batch["messages"][0]["id"].clone();
            assert!(
                !submit(json!({"op":"reply","message":999999,"body":"保留"}))
                    .status
                    .success()
            );
            act(json!({"op":"reply","message":id,"body":"受領した質問への返信"}));
            return "確認した連絡に返信しました".into();
        }
        "集計東" | "集計西" => {
            assert!(ctx.get("回答をまとめる依頼").is_none());
            return if body == "集計東" { "14" } else { "8" }.into();
        }
        "14" | "8" if ctx["依頼種別"] == "reply" => {
            assert_eq!(ctx["回答をまとめる依頼"], "東西");
            let mut pairs = rows(&ctx["同じ依頼の報告"])
                .iter()
                .map(|v| (text(&v["question"]), text(&v["body"])))
                .collect::<Vec<_>>();
            pairs.sort_unstable();
            assert_eq!(pairs, [("集計東", "14"), ("集計西", "8")]);
            return "両拠点22件".into();
        }
        "別々の依頼" | "進行中の依頼" => {
            let planned = body == "別々の依頼";
            let titles = if planned { ["調査Ａ", "調査Ｂ"] } else { ["検証Ａ", "検証Ｂ"] };
            for name in titles {
                let mut add = json!({"op":"item.add","title":name});
                if planned {
                    add["state"] = json!("planned");
                }
                act(add);
                for _ in 0..2 {
                    act(json!({"op":"item.set","item":"new","state":"working"}));
                }
            }
            return if planned { "二件追加" } else { "二件検証" }.into();
        }
        "成果物を作って確認" => {
            assert_eq!(ctx["種類"], "worker");
            let artifact = env::current_dir().unwrap().join("worker-evidence.txt");
            fs::write(&artifact, "作業結果\n").unwrap();
            act(
                json!({"op":"item.link","item":ctx["仕事番号"],"name":"作業結果","target":artifact}),
            );
            act(
                json!({"op":"item.ask","item":ctx["仕事番号"],"questions":[{"prompt":"この結果を採用しますか？","options":["採用","再検討"],"recommended":1}]}),
            );
        }
        "定期化" => act(
            json!({"op":"job.add","title":"定期実行","at":"10:00","days":"daily","prompt":"日次報告"}),
        ),
        "応答待ち" => thread::sleep(Duration::from_secs(2)),
        "途中の説明" => {
            words(agent, "まず、設定を読みます。");
            tool(agent, "読む");
            words(agent, "次に、原因を調べます。");
            tool(agent, "調べる");
            return "直しました。".into();
        }
        "最後に道具" => {
            words(agent, "確認、しました。");
            tool(agent, "片付け");
            return if agent == "agy" { String::new() } else { "確認、しました。".into() };
        }
        "途中で落ちる" => {
            words(agent, "ここまで、分かりました。");
            tool(agent, "調べる");
            words(agent, "原因は、");
            thread::sleep(Duration::from_millis(400));
            std::process::exit(3);
        }
        "途中で止める" => {
            words(agent, "長い、作業を始めます。");
            thread::sleep(Duration::from_secs(20));
        }
        "許可の取り下げ" => {
            request_command(agent, 301, "first.txt");
            thread::sleep(Duration::from_millis(900));
            send(match agent {
                "claude" => json!({"type":"control_cancel_request","request_id":"301"}),
                "agy" => json!({"method":"$/cancel_request","params":{"requestId":301}}),
                _ => json!({"method":"serverRequest/resolved","params":{"threadId":"thread","requestId":301}}),
            });
            if agent == "agy" {
                let reply = read().unwrap();
                assert_eq!(reply["id"], 301);
                assert_eq!(reply["result"]["outcome"]["outcome"], "cancelled");
            }
            // Only the second request may be answered.
            request_command(agent, 302, "second.txt");
            return if command_allowed(agent, 302) { "取り下げ後の許可" } else { "取り下げ後の拒否" }.into();
        }
        "長い許可" => {
            for (id, size) in [(311, 20_000), (312, 200_000)] {
                request_command(agent, id, &"長".repeat(size / 3));
                assert!(command_allowed(agent, id));
            }
            return "長い許可を確認".into();
        }
        "許可待ちで終了" => {
            request_command(agent, 321, "never.txt");
            thread::sleep(Duration::from_millis(900));
            std::process::exit(0);
        }
        "見送り試験" => {
            let qs = json!([{"id":"which","question":"どちら？","header":"選択"}]);
            if agent == "claude" {
                send(json!({"type":"control_request","request_id":"skip","request":{"subtype":"can_use_tool",
                    "tool_name":"AskUserQuestion","input":{"questions":qs}}}));
                assert_eq!(read().unwrap()["response"]["response"]["behavior"], "deny");
            } else {
                send(json!({"id":93,"method":"item/tool/requestUserInput","params":{"questions":qs}}));
                assert_eq!(read().unwrap()["result"]["answers"],json!({}));
            }
            return "見送り成功".into();
        }
        "対話試験" => {
            ask(agent);
            return "対話成功".into();
        }
        "セッション許可" => {
            if agent == "claude" {
                send(
                    json!({"type":"control_request","request_id":"scoped","request":{"subtype":"can_use_tool","tool_name":"Read","input":{"file_path":"test.txt"},"permission_suggestions":[{"type":"addRules","behavior":"allow","destination":"userSettings","rules":[{"toolName":"Read","ruleContent":"test.txt"}]}]}}),
                );
                let reply = read().unwrap();
                assert_eq!(
                    reply["response"]["response"]["updatedPermissions"][0]["destination"],
                    "session"
                );
            } else {
                send(
                    json!({"method":"item/commandExecution/requestApproval","id":88,"params":{"command":"cat test.txt","availableDecisions":["accept","acceptForSession","decline"]}}),
                );
                assert_eq!(read().unwrap()["result"]["decision"], "acceptForSession");
            }
            return "セッション許可確認".into();
        }
        "許可の種別" => {
            for method in [
                "item/fileChange/requestApproval",
                "item/permissions/requestApproval",
                "execCommandApproval",
                "applyPatchApproval",
            ] {
                send(
                    json!({"method":method,"id":89,"params":{"path":"test.txt","permissions":{"fileSystem":{"read":["test.txt"]}}}}),
                );
                let res = read().unwrap()["result"].take();
                match method {
                    "item/permissions/requestApproval" => assert_eq!(res["scope"], "turn"),
                    "item/fileChange/requestApproval" => assert_eq!(res["decision"], "accept"),
                    _ => assert_eq!(res["decision"], "approved"),
                }
            }
            return "すべて許可".into();
        }
        "許可試験" => {
            return if approve(agent) {
                "今回だけ許可"
            } else {
                "拒否を確認"
            }
            .into();
        }
        "有効な依頼の直後に無効な宛先" => {
            act(json!({"op":"peer","target":"宛先甲","body":"正しい依頼"}));
            let out = submit(json!({"op":"peer","target":"存在しない宛先","body":"無効な依頼"}));
            assert!(!out.status.success());
            assert!(serde_json::from_slice::<V>(&out.stdout).unwrap()["error"].is_string());
            return "2件目だけ不成立".into();
        }
        "重複試験" => {
            for _ in 0..2 {
                act(json!({"op":"item.add","title":"冪等性"}));
            }
        }
        "質問を作る" => {
            act(json!({"op":"item.add","title":"番号","goal":"一致する"}));
            act(
                json!({"op":"item.ask","item":"new","questions":[{"prompt":"どちら？","options":["A","B"],"recommended":2}]}),
            );
        }
        "委任内の操作" => {
            let d = &ctx["委任"];
            assert_eq!(d["depth"], 1);
            let response = |p: V| -> V {
                let out = submit(p);
                assert!(
                    out.status.success(),
                    "{}",
                    String::from_utf8_lossy(&out.stdout)
                );
                serde_json::from_slice(&out.stdout).unwrap()
            };
            let brief = response(json!({"op":"brief"}));
            assert_eq!(brief["dispatchId"], d["id"]);
            assert!(
                text(&brief["preamble"])
                    .contains(&format!("orca_session_id:{}", text(&d["parent"])))
            );
            assert!(
                !submit(json!({"op":"brief","dispatch":999999}))
                    .status
                    .success()
            );
            assert!(
                !submit(json!({"op":"progress","item":999999,"note":"別の仕事"}))
                    .status
                    .success()
            );
            assert_eq!(
                response(json!({"op":"check","peek":true,"chat":d["parent"]}))["count"],
                0
            );
            assert_eq!(
                response(json!({"op":"progress","note":"依頼書を確認"}))["dispatchId"],
                d["id"]
            );
            let proposal = response(
                json!({"op":"worker.start","item":d["item"],"title":"再確認","body":"追加調査の報告","worktree":"current"}),
            );
            assert_eq!(proposal["auto"], false);
        }
        "Workerを提案" => {
            if !resumed {
                assert_eq!(ctx["仕事の設定"]["questions"], "needs-you");
            }
            act(json!({"op":"item.add","title":"変更の調査","goal":"影響範囲と根拠を示す"}));
            act(
                json!({"op":"worker.start","item":"new","title":"差分の調査","body":"リポジトリの差分を確認し、親に報告してください。"}),
            );
        }
        "仕事を完了" => act(
            json!({"op":"item.set","item":ctx["仕事"][0]["id"],"state":"done","note":"テスト完了"}),
        ),
        "連携して" => {
            let dest = rows(&ctx["宛先"])
                .iter()
                .find(|m| m["title"] != "ホームチャット")
                .unwrap();
            act(json!({"op":"peer","target":dest["id"],"body":"連携メッセージ"}));
        }
        "引き継ぎ" => act(json!({"op":"memory","body":"確認は日本語で"})),
        _ => {}
    }
    format!("{} {body}", if resumed { "再開" } else { "新規" })
}

// Frames that the real Codex 0.180.0 sent on 2027-01-02, without its IDs.
fn note(method: &str, turn: &V, more: V) {
    let mut params = json!({"threadId":"codex-session","turnId":turn});
    params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    send(json!({"method":method,"params":params}));
}
fn said(turn: &V, phase: &str, text: &str) {
    for method in ["item/started", "item/completed"] {
        note(method, turn, json!({"item":{"type":"agentMessage","id":text,"phase":phase,"delivery":null,
            "text":if method == "item/started" { "" } else { text }}}));
    }
}
fn turn_state(turn: &V, state: &str) {
    let method = if state == "inProgress" { "turn/started" } else { "turn/completed" };
    send(json!({"method":method,"params":{"threadId":"codex-session","turn":{"id":turn,"status":state}}}));
}
/// The goal outlives the process, as it does in Codex.
const GOAL: &str = ".goal-state";
fn goal(status: &str) -> V {
    json!({"threadId":"codex-session","objective":"順に数える","status":status,
        "tokenBudget":null,"tokensUsed":1,"timeUsedSeconds":1,"createdAt":1,"updatedAt":1})
}
fn goal_state(turn: &V, status: &str) {
    fs::write(GOAL, status).unwrap();
    note("thread/goal/updated", turn, json!({"goal":goal(status)}));
}
/// The notification of a change follows its receipt.
fn set_goal(req: &V) {
    let status = text(&req["params"]["status"]);
    assert_eq!(req["params"], json!({"threadId":"codex-session","status":status,"origin":"user"}));
    send(json!({"id":req["id"],"result":{"goal":goal(status)}}));
    goal_state(&V::Null, status);
}
fn paused_by_owner() {
    let pause = read().expect("the goal goes on");
    assert_eq!(pause["method"], "thread/goal/set", "{pause}");
    assert_eq!(pause["params"]["status"], "paused");
    set_goal(&pause);
}
/// True when the turn is complete.
fn codex_signals(prompt: &str, turn: &V) -> bool {
    let plan = |text: &str| {
        note("item/started", turn, json!({"item":{"type":"plan","id":"p","text":""}}));
        for part in ["# 計", "画の下書き"] {
            note("item/plan/delta", turn, json!({"itemId":"p","delta":part}));
        }
        note("item/completed", turn, json!({"item":{"type":"plan","id":"p","text":text}}));
    };
    let elicit = |id: u64, meta: V, fields: V| {
        send(json!({"id":id,"method":"mcpServer/elicitation/request","params":{"threadId":"codex-session","turnId":turn,
            "serverName":"sigtest","mode":"form","_meta":meta,"message":"Allow the sigtest MCP server to run tool \"write_note\"?",
            "requestedSchema":{"type":"object","properties":fields}}}));
        let reply = read().unwrap();
        assert_eq!(reply["id"], id, "{reply}");
        reply["result"].clone()
    };
    let call = json!({"codex_approval_kind":"mcp_tool_call","persist":["session","always"],"tool_name":"write_note","tool_params":{"text":"first"}});
    match prompt.lines().last().unwrap_or_default() {
        "計画だけ返す" => plan("# 計画\n1. 書く\n"),
        "計画に一言添える" => {
            plan("# 計画\n1. 書く");
            said(turn, "final_answer", "進めてよいですか");
        }
        "待たずに質問" => {
            said(turn, "commentary", "色を聞いておきます。");
            for method in ["item/started", "item/completed"] {
                note(method, turn, json!({"item":{"type":"agentMessage","id":"ask","phase":"final_answer","delivery":"async",
                    "text":"好きな色は？\n- 赤\n- 青","questions":[{"title":"好きな色は？","options":["赤","青"]}]}}));
            }
            tool("codex", "計算");
            said(turn, "final_answer", "2 + 3 = 5");
        }
        "MCPの許可" => {
            let replies: Vec<String> = (0..3).map(|id| elicit(id, call.clone(), json!({})).to_string()).collect();
            said(turn, "final_answer", &format!("MCP {}", replies.join(" ")));
        }
        "MCPの入力欄" => {
            let reply = elicit(0, V::Null, json!({"color":{"type":"string","title":"色","enum":["red","blue"]},"count":{"type":"integer","minimum":1}}));
            said(turn, "final_answer", &format!("入力 {reply}"));
        }
        "目標を続ける" => {
            goal_state(turn, "active");
            said(turn, "final_answer", "一");
            turn_state(turn, "completed");
            let own = |id: &str| {
                let id = json!(id);
                turn_state(&id, "inProgress");
                id
            };
            // Nobody writes anything for these turns.
            let b = own("goal-b");
            said(&b, "final_answer", "二");
            turn_state(&b, "completed");
            let c = own("goal-c");
            said(&c, "commentary", "待機します。");
            let at = std::time::Instant::now();
            while !Path::new(".goal-go").exists() {
                assert!(at.elapsed().as_secs() < 15);
                thread::sleep(Duration::from_millis(20));
            }
            said(&c, "final_answer", "三");
            turn_state(&c, "completed");
            // The queued input joins the turn that is already open.
            let d = own("goal-d");
            said(&d, "commentary", "四を数えます。");
            let input = read().expect("the queued input");
            assert_eq!(input["method"], "turn/start", "{input}");
            assert!(text(&input["params"]["input"][0]["text"]).ends_with("途中の質問"));
            send(json!({"id":input["id"],"result":{"turn":{"id":d,"status":"inProgress"}}}));
            said(&d, "final_answer", "七");
            turn_state(&d, "completed");
            let e = own("goal-e");
            let steer = read().expect("the follow-up");
            assert_eq!(steer["method"], "turn/steer", "{steer}");
            assert_eq!(steer["params"]["expectedTurnId"], e);
            send(json!({"id":steer["id"],"result":{"turnId":e}}));
            said(&e, "final_answer", "追記を反映");
            turn_state(&e, "completed");
            let f = own("goal-f");
            said(&f, "commentary", "六を数えます。");
            paused_by_owner();
            let stop = read().expect("missing interrupt");
            assert_eq!(stop["method"], "turn/interrupt", "{stop}");
            assert_eq!(stop["params"]["turnId"], f);
            send(json!({"id":stop["id"],"result":{}}));
            goal_state(&f, "paused");
            turn_state(&f, "interrupted");
            return true;
        }
        "目標の途中で止める" => {
            goal_state(turn, "active");
            said(turn, "final_answer", "目標を始めました");
            turn_state(turn, "completed");
            turn_state(&json!("goal-z"), "inProgress");
            while read().is_some() {}
            std::process::exit(0);
        }
        "最初の番で止める" => {
            goal_state(turn, "active");
            said(turn, "commentary", "目標の作業中です");
            while read().is_some() {}
            std::process::exit(0);
        }
        "目標中の計画" => {
            goal_state(turn, "active");
            said(turn, "commentary", "計画の前です");
            let at = std::time::Instant::now();
            while !Path::new(".goal-go").exists() {
                assert!(at.elapsed().as_secs() < 15);
                thread::sleep(Duration::from_millis(20));
            }
            said(turn, "final_answer", "目標を始めました");
            turn_state(turn, "completed");
            turn_state(&json!("goal-p"), "inProgress");
            return true;
        }
        "計画の途中で失敗" => {
            note("turn/completed", turn, json!({"turn":{"id":turn,"status":"failed","error":{"message":"計画の試験用の失敗"}}}));
            return true;
        }
        "計画の途中で完了" => {
            goal_state(turn, "complete");
            said(turn, "final_answer", "計画の間に目標も完了");
        }
        "計画の途中で終了" => std::process::exit(0),
        "止めた後の依頼" => said(turn, "final_answer", "止めた後に返事"),
        _ => return false,
    }
    turn_state(turn, "completed");
    true
}

pub const PROVIDERS: &[&str] = &[
    "codex",
    "claude",
    "agy",
    "grok",
    "opencode",
    "omp",
    "pi",
    "cursor-agent",
    "hermes",
    "copilot",
    "opencode2",
    "kimi",
    "kiro-cli",
    "auggie",
    "goose",
    "kilo",
    "mimo",
    "gemini",
    "droid",
    "qwen",
    "cline",
    "devin",
    "codebuddy",
    "muse",
    "dsh",
    "qoderclicn",
];

// The isolated serve test counts provider calls outside SQLite so its own
// writer lock cannot hide a second launch or a duplicate user prompt.
fn group_probe(stage: &str) {
    let Some(file) = env::var_os("POD_TEST_GROUP_PROBE") else { return };
    let file = PathBuf::from(file);
    let mut output = fs::OpenOptions::new().create(true).append(true).open(&file).unwrap();
    writeln!(output, "{stage}").unwrap();
    let start = std::time::Instant::now();
    while file.with_extension(stage).exists() {
        assert!(start.elapsed().as_secs() < 15);
        thread::sleep(Duration::from_millis(15));
    }
}

pub fn agent(name: &str) {
    if name == "codex" && env::args().nth(1).as_deref() == Some("app-server") {
        group_probe("launch");
    }
    if name=="claude" && Path::new(".test-managed").is_file() {
        let args=env::args().collect::<Vec<_>>();
        let report=Path::new(".test-starts");
        if args.iter().any(|a|a=="--mcp-config"){
            assert!(!report.exists(),"unexpected replay");
            std::fs::write(report,"refused").unwrap();
            eprintln!("Error: --mcp-config is disabled by your organization's managed settings (disableSideloadFlags)");
            std::process::exit(1);
        }
        assert_eq!(std::fs::read_to_string(report).unwrap(),"refused");
        let rules=args.windows(2).find(|v|v[0]=="--append-system-prompt-file").unwrap();
        let rules=std::fs::read_to_string(&rules[1]).unwrap();
        assert!(rules.contains("Managed tools") && rules.contains("disabled this bot's dedicated MCP tools"));
        std::fs::write(report,"refused,omitted").unwrap();
    }
    if name == "claude" && Path::new(".fail-claude-open").is_file() {
        return;
    }
    if name == "droid" && env::args().any(|a| a == "stream-jsonrpc") {
        let a = env::args().skip(1).collect::<Vec<_>>();
        assert_eq!(
            &a[0..6],
            [
                "exec",
                "--input-format",
                "stream-jsonrpc",
                "--output-format",
                "stream-jsonrpc",
                "--cwd"
            ]
        );
        assert_eq!(
            Path::new(&a[6]).canonicalize().unwrap(),
            env::current_dir().unwrap().canonicalize().unwrap()
        );
        let load = read().unwrap();
        assert_eq!(load["method"], "droid.load_session");
        assert_eq!(load["params"]["sessionId"], "agy-session");
        assert_eq!(load["factoryApiVersion"], "1.0.0");
        assert_eq!(load["factoryProtocolVersion"], "1.365.0");
        send(json!({"type":"response","id":"compact","error":"too early"}));
        send(json!({"type":"notification","params":{"update":"extra"}}));
        println!(
            r#"{{"type":"response","id":"load","result":{{"session":"{}"}}}}"#,
            "X".repeat(300000)
        );
        io::stdout().flush().unwrap();
        let compact = read().unwrap();
        assert_eq!(compact["method"], "droid.compact_session");
        send(
            json!({"type":"response","id":compact["id"],"result":{"newSessionId":"agy-session","removedCount":12}}),
        );
        return;
    }
    let mut resumed = env::args().any(|arg| arg == "--resume");
    let mut launch_instructions = String::new();
    let mut mode = String::from("default");
    let mut refused_plan=false;
    let mut forms=false;
    let mut joined=None;
    while let Some(req) = read() {
        let id = &req["id"];
        let params = &req["params"];
        match req["method"].as_str().unwrap_or_default() {
            _ if name=="claude" && req["type"]=="control_request" => {
                assert_eq!(req["request"]["subtype"],"set_permission_mode");
                for subtype in ["hook_started","hook_progress","hook_response"] {
                    send(json!({"type":"system","subtype":subtype,"hook_name":"SessionStart"}));
                }
                let refused=Path::new(".deny-plan").is_file();
                if !refused { mode=text(&req["request"]["mode"]).to_owned(); }
                else {
                    assert_eq!(req["request"]["mode"],"plan");
                    refused_plan=true;
                    fs::write(".plan-observed","denied").unwrap();
                }
                send(json!({"type":"control_response","response":{
                    "request_id":req["request_id"],"subtype":if refused {"error"}else{"success"},
                    "error":if refused {json!("not available")}else{V::Null}
                }}));
            }
            "initialize" if name == "codex" => {
                // Listing models opens no thread and asks for no extra capability.
                if params["clientInfo"]["title"].is_string() {
                    assert_eq!(params["capabilities"]["experimentalApi"], true);
                }
                let result = match fs::read_to_string(".pod-soul-context") {
                    Ok(version) => json!({"userAgent":format!("herdr_bots/{version} (mock)")}),
                    Err(_) => json!({}),
                };
                send(json!({"id":id,"result":result}));
            }
            "thread/goal/get" => {
                let status = fs::read_to_string(GOAL);
                send(json!({"id":id,"result":{"goal":status.ok().map(|s| goal(&s))}}));
            }
            "thread/goal/set" => set_goal(&req),
            "turn/interrupt" if text(&params["turnId"]).starts_with("goal-") => {
                joined = None;
                send(json!({"id":id,"result":{}}));
                turn_state(&params["turnId"], "interrupted");
            }
            "initialize" | "session/set_model" => {
                if req["method"] == "initialize" {
                    forms = params["clientCapabilities"] == json!({"elicitation":{"form":{}}});
                }
                send(json!({"id":id,"result":{}}))
            }
            "config/read" => send(json!({"id":id,"result":{"config":{},"origins":{}}})),
            "model/list" => {
                let models = if Path::new(".pod-launch-controls").is_file() {
                    // The selected turn model and the model reported by thread/start differ.
                    json!([{"model":"observed-test-model","supportedReasoningEfforts":["xhigh"],
                        "defaultReasoningEffort":"xhigh","serviceTiers":["priority"]},
                        {"model":"test-dispatch","supportedReasoningEfforts":["low","medium"],
                        "defaultReasoningEffort":"medium","serviceTiers":[]}])
                } else {
                    json!([])
                };
                send(json!({"id":id,"result":{"data":models}}));
            }
            "thread/start" | "thread/resume" => {
                group_probe("open");
                resumed = req["method"] == "thread/resume";
                launch_instructions = params["developerInstructions"].as_str().unwrap_or_default().to_owned();
                let hold = Path::new(".hold-thread");
                if hold.is_file() {
                    fs::write(hold.with_extension("waiting"), "").unwrap();
                    let at = std::time::Instant::now();
                    while hold.exists() {
                        assert!(at.elapsed().as_secs() < 12);
                        thread::sleep(Duration::from_millis(20));
                    }
                }
                send(
                    json!({"id":id,"result":{"thread":{"id":"codex-session"},"model":"observed-test-model"}}),
                );
                // Codex goes on with an active goal at once.
                if resumed && fs::read_to_string(GOAL).is_ok_and(|s| s == "active") {
                    goal_state(&V::Null, "active");
                    turn_state(&json!("goal-r"), "inProgress");
                    joined = Some("goal-r");
                    fs::write(".goal-went-on", "").unwrap();
                }
            }
            "session/new" | "session/load" => {
                resumed = req["method"] == "session/load";
                send(json!({"id":id,"result":{"sessionId":"agy-session"}}));
            }
            // What agy 1.6.7 sends once the client can show forms.
            "session/prompt" if name == "agy" && text(&params["prompt"][0]["text"]).ends_with("入力欄で質問") => {
                assert!(forms);
                send(json!({"id":"1","method":"elicitation/create","params":{"sessionId":"agy-session","toolCallId":"call","mode":"form",
                    "message":"The agent has 2 questions.","requestedSchema":{"type":"object","properties":{
                    "q1":{"type":"string","title":"飲み物は？","oneOf":[{"const":"1","title":"お茶"},{"const":"2","title":"水"}]},
                    "q1_other":{"type":"string","title":"Other"},
                    "q2":{"type":"array","title":"付け合わせは？","items":{"anyOf":[{"const":"1","title":"卵"},{"const":"2","title":"のり"}]}},
                    "q2_other":{"type":"string","title":"Other"}}}}}));
                let reply = read().unwrap();
                assert_eq!(reply["id"], "1");
                words(name, &format!("選択 {}", reply["result"]));
                send(json!({"id":id,"result":{"stopReason":"end_turn"}}));
                resumed = true;
            }
            "session/prompt" => {
                let answer = process(name, text(&params["prompt"][0]["text"]), id, resumed);
                send(
                    json!({"method":"session/update","params":{"sessionId":"agy-session","update":{"sessionUpdate":"agent_message_chunk","content":{"text":answer}}}}),
                );
                send(json!({"id":id,"result":{"stopReason":"end_turn"}}));
                resumed = true;
            }
            "thread/compact/start" => {
                assert_eq!(params["threadId"], "codex-session");
                let turn = json!({"id":"summarize","status":"completed"});
                // Test an acknowledgement arriving after the provider has already started.
                send(
                    json!({"method":"turn/started","params":{"threadId":"codex-session","turn":turn}}),
                );
                send(json!({"id":id,"result":{}}));
                send(
                    json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":turn}}),
                );
            }
            "turn/start" => {
                group_probe("send");
                let prompt = text(&params["input"][0]["text"]);
                if Path::new(".pod-soul-context").is_file() {
                    let wire = json!({"launch":launch_instructions, "body":prompt,
                        "context":params["additionalContext"]});
                    fs::write(".pod-soul-wire", wire.to_string()).unwrap();
                }
                if prompt.ends_with("/tmp/project/src を確認") {
                    for expected in ["WORKER-SCOPE-PROJECT-A", "WORKER-SCOPE-SKILL-A"] {
                        assert!(launch_instructions.contains(expected), "missing {expected} in {launch_instructions}");
                    }
                    for forbidden in ["WORKER-SCOPE-PROJECT-B", "WORKER-SCOPE-SKILL-B"] {
                        assert!(!launch_instructions.contains(forbidden), "unexpected {forbidden}");
                    }
                }
                if text(&params["input"][0]["text"]).contains("試験用の遅れた受付") {
                    assert!(prompt.contains("今回の発言者 coordinator\n試験用の遅れた受付"));
                    assert!(prompt.contains("受領確認の遅延"));
                    std::thread::sleep(std::time::Duration::from_millis(2550));
                }
                if text(&params["input"][0]["text"]).contains("試験用の受付前切断") {
                    std::process::exit(0)
                }
                if prompt.ends_with("推論を選んだ送信") {
                    assert_eq!(params["model"], "test-dispatch");
                    assert_eq!(params["effort"], "medium");
                    assert_eq!(params["serviceTierForTurn"], "default");
                } else if prompt.ends_with("推論を解除した送信") {
                    assert!(params.get("effort").is_none());
                    assert!(params.get("serviceTierForTurn").is_none());
                }
                if prompt.ends_with("自動実行の受領を保留") {
                    // The chat already owns the send. Hold the provider's
                    // acknowledgment until its run watch has been cancelled.
                    let path = Path::new(
                        prompt
                            .lines()
                            .find(|s| s.ends_with("release-automation"))
                            .unwrap(),
                    );
                    fs::write(path.with_extension("waiting"), "").unwrap();
                    let at = std::time::Instant::now();
                    while !path.exists() {
                        assert!(at.elapsed().as_secs() < 15 && path.parent().unwrap().is_dir());
                        thread::sleep(Duration::from_millis(20));
                    }
                }
                let once = prompt.ends_with("起動時に一度だけ拒否")
                    && fs::File::create_new(".refused-once").is_ok();
                if once || prompt.contains("試験用の起動受付拒否") {
                    send(json!({"id":id,"error":{"code":-32602,"message":"probe start refused"}}));
                    continue;
                }
                if text(&params["input"][0]["text"]).ends_with("引き継ぎ元の唯一の本文")
                {
                    assert_eq!(params["input"][1]["type"], "localImage");
                    let path = text(&params["input"][1]["path"]);
                    assert_eq!(
                        fs::read(path).unwrap(),
                        include_bytes!("../../mods/bots/faces/A1.webp")
                    );
                }
                // An input joins the turn that is already open.
                let joins = joined.take();
                let turn = json!({"id":joins.map_or(id.to_string(), str::to_owned),"status":"completed"});
                send(json!({"id":id,"result":{"turn":turn}}));
                if prompt.ends_with("審査通知を確認") {
                    for (thread,tid,key) in [("other",turn["id"].clone(),"a"),("codex-session",json!("old"),"b"),
                        ("codex-session",turn["id"].clone(),"c"),("codex-session",turn["id"].clone(),"c")] {
                        send(json!({"method":"item/autoApprovalReview/completed","params":{
                            "threadId":thread,"turnId":tid,"reviewId":key,"action":{"type":"command","command":"demo"},
                            "review":{"status":"denied","rationale":"テスト用の拒否"}}}));
                    }
                }
                if prompt.ends_with("応答だけの中断を待つ") || prompt.ends_with("割り込み待ち") {
                    let stop=read().expect("missing interrupt");
                    assert_eq!(stop["method"],"turn/interrupt");
                    assert_eq!(stop["params"]["threadId"],"codex-session");
                    assert_eq!(stop["params"]["turnId"],turn["id"]);
                    send(json!({"id":stop["id"],"result":{}}));
                    send(json!({"method":"turn/completed","params":{"threadId":"codex-session",
                        "turn":{"id":turn["id"],"status":"interrupted"}}}));
                    resumed=true;
                    continue;
                }
                if codex_signals(prompt, &turn["id"]) {
                    if prompt.ends_with("目標中の計画") {
                        joined = Some("goal-p");
                    }
                    resumed = true;
                    continue;
                }
                let answer = if let Some(label) = mode_probe(prompt) {
                    let collaboration = &params["collaborationMode"];
                    assert_eq!(collaboration["settings"]["model"], "test-dispatch");
                    // The open turn keeps the mode that it began with.
                    format!("{label} {}", if joins.is_some() { "default" } else { text(&collaboration["mode"]) })
                } else if prompt.ends_with("Codex 次の権限を確認") {
                    format!("新規ターンの権限 {}", text(&params["approvalsReviewer"]))
                } else if prompt.ends_with("追送設定の変更を待つ") {
                    fs::write(".group-ready", "").unwrap();
                    let at = std::time::Instant::now();
                    while !Path::new(".group-release").exists() {
                        assert!(at.elapsed().as_secs() < 12);
                        thread::sleep(Duration::from_millis(20));
                    }
                    "設定変更前の回答".to_owned()
                } else if prompt.ends_with("追送設定変更後の依頼") {
                    "待ち行列から一度だけ配信".to_owned()
                } else if prompt.ends_with("模擬追送の拒否を待つ") {
                    let req = read().expect("missing group follow-up");
                    assert_eq!(req["method"], "turn/steer");
                    assert_eq!(req["params"]["expectedTurnId"], turn["id"]);
                    let body = text(&req["params"]["input"][0]["text"]);
                    match body {
                        "模擬追送の再利用" | "模擬追送の別理由" | "模擬追送の別コード" => {
                            let reason = if body == "模擬追送の別理由" { "operationPending" } else { "operationIdReused" };
                            let code = if body == "模擬追送の別コード" { "other" } else { "agent_session_operation_conflict" };
                            send(json!({"id":req["id"],"error":{"code":code,
                                "message":"operationIdReused","details":{"reason":reason}}}));
                        }
                        "模擬追送の応答欠落" => {}
                        "模擬追送の別ターン" => send(json!({"id":req["id"],"result":{"turnId":"wrong"}})),
                        "模擬追送の矛盾" => send(json!({"id":req["id"],"result":{"turnId":turn["id"],"turn":{"id":"wrong"}}})),
                        "模擬追送の数値エラー" => send(json!({"id":req["id"],"error":{"code":-32602,"message":"operationIdReused"}})),
                        "模擬追送の入れ子" => {
                            send(json!({"method":"item/completed","params":{"threadId":"codex-session",
                                "turnId":turn["id"],"item":{"type":"agentMessage","text":"追送前の回答"}}}));
                            send(json!({"id":req["id"],"result":{"turn":{"id":turn["id"]}}}));
                        }
                        _ => panic!("unexpected follow-up: {body}"),
                    }
                    format!("完了 {body}")
                } else if text(&params["input"][0]["text"]).ends_with("追記を待つ依頼")
                {
                    send(
                        json!({"method":"item/completed","params":{"threadId":"codex-session","turnId":turn["id"],"item":{"type":"agentMessage","text":"前半の返答"}}}),
                    );
                    let steering = read().expect("missing turn/steer");
                    assert_eq!(steering["method"], "turn/steer");
                    assert_eq!(steering["params"]["expectedTurnId"], turn["id"]);
                    assert_eq!(steering["params"]["input"][0]["text"], "同じターンへの追記");
                    send(json!({"id":steering["id"],"result":{"turnId":turn["id"]}}));
                    "後半の返答. **NO_REPLY**".to_owned()
                } else {
                    let prompt = text(&params["input"][0]["text"]);
                    let response = process(name, prompt, id, resumed);
                    if prompt.ends_with("使用量の確認") {
                        for total in [90, 120, 120] {
                            send(
                                json!({"method":"thread/tokenUsage/updated","params":{"threadId":"codex-session","turnId":turn["id"],"tokenUsage":{"total":{"inputTokens":80,"cachedInputTokens":15,"outputTokens":total-80,"reasoningOutputTokens":4,"totalTokens":total}}}}),
                            );
                        }
                    }
                    if prompt.ends_with("MEMORY-FILE-WRITER") || prompt.ends_with("MEMORY-OVERSIZE-WRITER") {
                        send(
                            json!({"method":"item/completed","params":{"threadId":"codex-session","turnId":turn["id"],"item":{"type":"fileChange","status":"completed","changes":[{"path":"MEMORY.md"}]}}}),
                        );
                    }
                    response
                };
                send(
                    json!({"method":"item/completed","params":{"threadId":"codex-session","turnId":turn["id"],"item":{"type":"agentMessage","text":answer}}}),
                );
                send(
                    json!({"method":"turn/completed","params":{"threadId":"codex-session","turn":turn}}),
                );
                group_probe("reply");
                resumed = true;
            }
            _ if req["type"] == "compact" && name == "pi" => {
                assert_eq!(req["customInstructions"], "作業を保持");
                send(json!({"type":"response","id":id,"success":true,"command":"compact"}));
            }
            _ if req["type"] == "prompt" && name == "pi" => {
                let answer = process(name, text(&req["message"]), id, resumed);
                send(
                    json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":answer}]}}),
                );
                send(json!({"type":"agent_settled"}));
                resumed = true;
            }
            _ if req["type"] == "user" => {
                if refused_plan {fs::write(".plan-observed","denied but got input").unwrap();}
                assert!(env::args().any(|arg| arg == "-p"));
                let prompt = text(&req["message"]["content"][0]["text"]);
                if prompt.ends_with("計画中の権限変更") {
                    send(json!({"type":"system","subtype":"init","session_id":"claude-session","permissionMode":"plan"}));
                } else if !prompt.ends_with("Claude 権限の代替") {
                    send(json!({"type":"system","subtype":"init","session_id":"claude-session"}));
                }
                if prompt.ends_with("Claude 応答中の権限変更を待つ") {
                    send(json!({"type":"assistant","message":{"content":[{"type":"text","text":"処理中"}]}}));
                    let change = read().expect("missing live permission change");
                    assert_eq!(change["type"], "control_request");
                    assert_eq!(change["request"]["subtype"], "set_permission_mode");
                    assert_eq!(change["request"]["mode"], "acceptEdits");
                    mode = text(&change["request"]["mode"]).to_owned();
                    send(json!({"type":"control_response","response":{
                        "request_id":change["request_id"],"subtype":"success"}}));
                    send(json!({"type":"result","session_id":"claude-session",
                        "result":format!("実行中に {mode} を受理")}));
                    continue;
                }
                if prompt.ends_with("背景作業と後続応答") {
                    send(json!({"type":"assistant","session_id":"claude-session","message":{"content":[{"type":"tool_use","id":"mine","name":"Agent"}]}}));
                    send(json!({"type":"system","subtype":"task_started","session_id":"claude-session","task_id":"job","tool_use_id":"mine"}));
                    send(json!({"type":"result","uuid":"first","session_id":"claude-session","result":"開始しました"}));
                    thread::sleep(Duration::from_millis(450));
                    send(json!({"type":"system","subtype":"task_notification","session_id":"claude-session","task_id":"job","tool_use_id":"mine","status":"completed"}));
                    send(json!({"type":"result","uuid":"ended","session_id":"claude-session","subtype":"success","result":"背景作業を完了しました"}));
                    continue;
                }
                if let Some(kind)=["手渡し","通知だけ","許可","失敗","割込","止めた子","重なる","重なる中断","重なる先着","重なる二度","重なる旧版","重なる旧版先着","落ちる","計画","間に連絡"].into_iter()
                    .find(|kind|prompt.ends_with(&format!("裏の担当に頼む {kind}"))) {
                    late_reply(kind);
                    continue;
                }
                if prompt.ends_with("Claude 権限の代替") {
                    send(json!({"type":"system","subtype":"init","permissionMode":"default","session_id":"claude-session"}));
                    for expected in ["default","auto"] {
                        let req=read().unwrap();
                        assert_eq!(req["request"]["subtype"],"set_permission_mode");
                        assert_eq!(req["request"]["mode"],expected);
                        mode=expected.to_owned();
                        send(json!({"type":"control_response","response":{"request_id":req["request_id"],"subtype":"success"}}));
                    }
                    send(json!({"type":"assistant","message":{"content":[{"type":"text","text":"着手"}]}}));
                    send(json!({"type":"system","subtype":"status","permissionMode":"default"}));
                    for expected in ["default","auto"] {
                        let req=read().unwrap();
                        assert_eq!(req["request"]["mode"],expected);
                        mode=expected.to_owned();
                        send(json!({"type":"stream_event","event":{"delta":{"text":"処理中"}}}));
                        send(json!({"type":"control_response","response":{"request_id":req["request_id"],"subtype":"success"}}));
                    }
                    let follow=read().unwrap();
                    assert_eq!(follow["type"],"user");
                    assert_eq!(follow["message"]["content"][0]["text"],"代替の追記");
                    send(json!({"type":"user","uuid":follow["uuid"]}));
                    send(json!({"type":"result","session_id":"claude-session","result":format!("追記を {mode} で受理")}));
                    continue;
                }
                if prompt.ends_with("追記の後の許可") {
                    send(json!({"type":"system","subtype":"init","session_id":"claude-session"}));
                    send(json!({"type":"assistant","message":{"content":[{"type":"text","text":"着手"}]}}));
                    let follow = read().unwrap();
                    assert_eq!(follow["message"]["content"][0]["text"], "許可より前の追記");
                    send(json!({"type":"control_request","request_id":"card","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch late.txt"}}}));
                    assert_eq!(read().unwrap()["response"]["request_id"], "card");
                    send(json!({"type":"assistant","message":{"content":[{"type":"text","text":"許可の後"}]}}));
                    thread::sleep(Duration::from_millis(400));
                    send(json!({"type":"user","uuid":follow["uuid"]}));
                    send(json!({"type":"result","session_id":"claude-session","result":"追記も許可も確認"}));
                    continue;
                }
                if prompt.ends_with("Claude 実際は承認待ち") {
                    mode="default".to_string();
                    send(json!({"type":"system","subtype":"status","permissionMode":mode}));
                    send(json!({"type":"result","session_id":"claude-session","result":format!("報告 {mode}")}));
                    continue;
                }
                if prompt.ends_with("Claude 次の代替") {
                    send(json!({"type":"result","session_id":"claude-session","result":format!("再選択 {mode}")}));
                    continue;
                }
                if let Some(probe) = ["通常中断", "終端先着", "遅い終端", "拒否継続", "応答なし"]
                    .iter().find(|probe| prompt.ends_with(&format!("Claude 中断検査 {probe}"))) {
                    send(json!({"type":"assistant","message":{"content":[{"type":"text","text":"処理中"}]}}));
                    let control = read().unwrap();
                    assert_eq!(control["type"], "control_request");
                    assert_eq!(control["request"], json!({"subtype":"interrupt"}));
                    assert!(control["request_id"].is_string());
                    if *probe == "応答なし" {
                        thread::sleep(Duration::from_secs(7));
                        return;
                    }
                    let reject = *probe == "拒否継続";
                    let end = json!({"type":"result","session_id":"claude-session",
                        "is_error":!reject,"result":if reject {"拒否したので継続"} else {"interrupted"}});
                    if *probe == "終端先着" { send(end.clone()); }
                    send(json!({"type":"control_response","response":{"request_id":"foreign","subtype":"error"}}));
                    send(json!({"type":"control_response","response":{"request_id":control["request_id"],
                        "subtype":if reject {"error"} else {"success"},"error":if reject {"処理を続けています"} else {""}}}));
                    if *probe == "遅い終端" {thread::sleep(Duration::from_millis(3200));}
                    if *probe != "終端先着" { send(end); }
                    continue;
                }
                if let Some((label, choices)) = [
                    ("計画の拒否を検査", &["deny"][..]),
                    ("計画の許可を検査", &["allow"][..]),
                    ("計画中の権限変更", &["allow"][..]),
                    ("同じターンで再提案", &["deny", "allow"][..]),
                ].into_iter().find(|(label, _)| prompt.ends_with(*label)) {
                    for (i, choice) in choices.iter().enumerate() {
                        assert_eq!(mode, "plan");
                        let id = format!("owner-plan-{i}");
                        send(json!({"type":"control_request","request_id":id,
                            "request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode",
                                "input":{"plan":format!("会話の切替を確認する {i}")}}}));
                        let mut reply = read().unwrap();
                        if reply["type"] == "control_request" {
                            assert_eq!(reply["request"]["subtype"], "set_permission_mode");
                            mode = text(&reply["request"]["mode"]).to_owned();
                            send(json!({"type":"control_response","response":{
                                "request_id":reply["request_id"],"subtype":"success"}}));
                            reply = read().unwrap();
                        }
                        assert_eq!(reply["response"]["request_id"], id);
                        assert_eq!(reply["response"]["response"]["behavior"], *choice);
                    }
                    send(json!({"type":"result","session_id":"claude-session","result":format!("{label} {mode}")}));
                    continue;
                }
                if let Some(label) = mode_probe(prompt) {
                    send(json!({"type":"result","session_id":"claude-session","result":format!("{label} {mode}")}));
                    continue;
                }
                if prompt.contains("仮の計画を作る") || prompt.contains("通常モードに戻る") || prompt.contains("拒否時送信禁止") {
                    assert!(!prompt.contains("/plan"));
                    assert!(!prompt.contains("拒否時送信禁止"));
                    send(json!({"type":"result","session_id":"claude-session","result":format!("選択中 {mode}")}));
                    continue;
                }
                if prompt.ends_with("自動化の背景完了待ち") || prompt.ends_with("自動化の背景切断") {
                    let home=std::path::PathBuf::from(env::var_os("HERDR_BOTS_HOME").unwrap());
                    send(json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool1","name":"Agent"}]}}));
                    send(json!({"type":"system","subtype":"task_started","session_id":"claude-session","tool_use_id":"tool1","task_id":"child"}));
                    send(json!({"type":"result","session_id":"claude-session","result":"始めました"}));
                    if prompt.ends_with("自動化の背景切断") { return; }
                    send(json!({"type":"system","subtype":"task_notification","tool_use_id":"other","task_id":"child","status":"completed"}));
                    std::fs::write(home.join("foreground-ended"),b"").unwrap();
                    let start=std::time::Instant::now();
                    while !home.join("release-child").is_file() {
                        assert!(start.elapsed().as_secs()<15);
                        thread::sleep(Duration::from_millis(25));
                    }
                    send(json!({"type":"system","subtype":"task_notification","tool_use_id":"tool1","task_id":"child","status":"completed"}));
                    // Claude answers for the finished work by itself, and starts more.
                    let origin=json!({"kind":"task-notification"});
                    words("claude","一つ目、終わり");
                    send(json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"tool2","name":"Agent"}]}}));
                    send(json!({"type":"system","subtype":"task_started","session_id":"claude-session","tool_use_id":"tool2","task_id":"second"}));
                    send(json!({"type":"result","session_id":"claude-session","num_turns":1,"result":"一つ目、終わり","origin":origin}));
                    thread::sleep(Duration::from_millis(600));
                    send(json!({"type":"system","subtype":"task_notification","tool_use_id":"tool2","task_id":"second","status":"completed"}));
                    thread::sleep(Duration::from_millis(600));
                    words("claude","今回の自動化だけの返答");
                    send(json!({"type":"result","session_id":"claude-session","num_turns":1,"result":"今回の自動化だけの返答","origin":origin}));
                    continue;
                }
                let answer = if prompt.ends_with("一括の準備確認") {
                    let home=std::path::PathBuf::from(env::var_os("HERDR_BOTS_HOME").unwrap());
                    let start=std::time::Instant::now();
                    while !home.join("queue-ready").is_file() {
                        assert!(start.elapsed().as_secs()<15);
                        thread::sleep(Duration::from_millis(25));
                    }
                    send(json!({"type":"assistant","message":{"content":[{"type":"text","text":"準備完了"}]}}));
                    let mut next=read().expect("missing merged steer");
                    assert_eq!(next["message"]["content"][0]["text"],"Queued 1\n\n一\n\n---\n\nQueued 2\n\n二");
                    next["isReplay"]=json!(true);
                    send(next);
                    "一括を受理しました".to_owned()
                } else if prompt.ends_with("追記を待つ依頼") {
                    assert!(env::args().any(|a| a == "--replay-user-messages"));
                    send(
                        json!({"type":"assistant","message":{"content":[{"type":"text","text":"前半の返答"}]}}),
                    );
                    let mut next = read().expect("missing Claude follow up");
                    assert_eq!(next["message"]["content"][0]["text"], "同じターンへの追記");
                    assert!(next["uuid"].is_string());
                    next["isReplay"] = json!(true);
                    send(next);
                    "後半の返答.".to_owned()
                } else {
                    process(name, prompt, id, resumed)
                };
                send(
                    json!({"type":"assistant","message":{"content":[{"type":"text","text":answer}]}}),
                );
                if prompt.ends_with("使用量の確認") {
                    send(
                        json!({"type":"result","result":answer,"session_id":"claude-session","modelUsage":{"test":{}},"usage":{"input_tokens":24,"output_tokens":7,"cache_read_input_tokens":6,"cache_creation_input_tokens":5}}),
                    );
                } else {
                    send(json!({"type":"result","result":answer}));
                }
                resumed = true;
            }
            _ => {}
        }
    }
    if refused_plan {
        let mut file=fs::OpenOptions::new().append(true).open(".plan-observed").unwrap();
        file.write_all(b",closed").unwrap();
    }
}

// Frame order recorded from Claude Code on 2027-01-02. A subagent hand-back
// replays as a user frame, and an empty zero-turn result can follow the reply.
fn late_reply(kind: &str) {
    static ROUND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let round = ROUND.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id = |name: &str| format!("{name}-{round}");
    let root = |mut frame: V| {
        frame["session_id"] = json!("claude-session");
        send(frame);
    };
    let say = |text: &str| {
        root(json!({"type":"stream_event","parent_tool_use_id":null,"event":{"type":"message_start"}}));
        root(json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"text","text":text}]}}));
    };
    root(json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":id("late"),"name":"Agent"}]}}));
    root(json!({"type":"system","subtype":"task_started","task_id":id("helper"),"tool_use_id":id("late"),
        "task_type":"local_agent","is_backgrounded":true,"run_id":"run-1"}));
    root(json!({"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":id("late"),"content":"Async agent launched"}]}}));
    say("頼みました");
    root(json!({"type":"result","subtype":"success","uuid":id("first"),"is_error":false,"num_turns":2,"result":"頼みました"}));
    let home = std::path::PathBuf::from(env::var_os("HERDR_BOTS_HOME").unwrap());
    if kind == "計画" {
        // The child speaks between the request and its answer.
        let change = read().expect("missing mode change");
        assert_eq!(change["request"], json!({"subtype":"set_permission_mode","mode":"plan"}));
        root(json!({"type":"assistant","parent_tool_use_id":id("late"),"message":{"content":[{"type":"text","text":"子の途中経過"}]}}));
        root(json!({"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":id("helper")}]}));
        send(json!({"type":"control_response","response":{"request_id":change["request_id"],"subtype":"success"}}));
        return;
    }
    if kind == "間に連絡" {
        // Another agent's mail has a turn of its own while the helper works.
        let mut mail = read().expect("missing mail");
        if text(&mail["message"]["content"][0]["text"]).ends_with("返事の途中で落ちる連絡") {
            mail["isReplay"] = json!(true);
            root(mail);
            say("連絡を読んでいます");
            while read().is_some() {}
            std::process::exit(0);
        }
        mail["isReplay"] = json!(true);
        root(mail);
        say("連絡を受けました");
        root(json!({"type":"result","subtype":"success","uuid":id("mail"),"is_error":false,"num_turns":1,"result":"連絡を受けました"}));
    }
    let begin = std::time::Instant::now();
    while !home.join("release-helper").is_file() {
        let waited = begin.elapsed();
        assert!(waited.as_secs() < 90);
        // Child output keeps arriving while nobody is talking to the lead.
        root(json!({"type":"assistant","parent_tool_use_id":id("late"),"message":{"content":[{"type":"text","text":"子の途中経過"}]}}));
        thread::sleep(Duration::from_millis(if waited.as_secs() < 1 { 2 } else { 200 }));
    }
    fs::remove_file(home.join("release-helper")).unwrap();
    if kind == "落ちる" {
        std::process::exit(0);
    }
    // The next input is already waiting when the late answer begins.
    let waiting = kind.starts_with("重なる").then(|| read().expect("missing overlapping input"));
    let status = if kind == "止めた子" { "stopped" } else { "completed" };
    root(json!({"type":"system","subtype":"task_updated","task_id":id("helper"),"patch":{"status":status}}));
    root(json!({"type":"system","subtype":"task_notification","task_id":id("helper"),"tool_use_id":id("late"),"status":status,"run_id":"run-1"}));
    let old = kind.starts_with("重なる旧版");
    root(json!({"type":"system","subtype":"init","capabilities":if old {json!([])} else {json!(["interrupt_cancel_queued_v1"])}}));
    let origin = if kind == "手渡し" {
        root(json!({"type":"user","parent_tool_use_id":null,"isReplay":true,"origin":{"kind":"peer","senderTaskId":id("helper")},
            "message":{"content":[{"type":"text","text":"[Subagent hand-back] 3 files"}]}}));
        json!({"kind":"peer","senderTaskId":id("helper")})
    } else {
        json!({"kind":"task-notification","runId":"run-1"})
    };
    if kind == "失敗" {
        root(json!({"type":"result","subtype":"error_during_execution","uuid":id("late-end"),"is_error":true,
            "num_turns":1,"result":"裏の返答に失敗しました","origin":origin}));
        return;
    }
    if kind == "許可" {
        root(json!({"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"touch","name":"Bash","input":{"command":"touch done.flag"}}]}}));
        send(json!({"type":"control_request","request_id":"late-ask","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch done.flag"}}}));
        let answer = read().expect("missing late permission answer");
        assert_eq!(answer["type"], "control_response");
        assert_eq!(answer["response"]["request_id"], "late-ask");
        assert_eq!(answer["response"]["response"]["behavior"], "allow");
        root(json!({"type":"user","parent_tool_use_id":null,"message":{"content":[{"type":"tool_result","tool_use_id":"touch","content":"ok"}]}}));
    }
    say("結果は 3 件");
    // An older version answers the stopped input anyway. It is stopped twice.
    let stop_again = |next: &V, before: &dyn Fn()| {
        let stop = read().expect("missing overlapping interrupt");
        assert_eq!(stop["request"], json!({"subtype":"interrupt"}));
        send(json!({"type":"control_response","response":{"request_id":stop["request_id"],"subtype":"success",
            "response":{"still_queued":[next["uuid"]]}}}));
        before();
        root(json!({"type":"system","subtype":"init","user_message_uuids":[next["uuid"]]}));
        let mut echo = next.clone();
        echo["isReplay"] = json!(true);
        root(echo);
        say("止めた質問への答え");
        let stop = read().expect("missing second interrupt");
        assert_eq!(stop["request"], json!({"subtype":"interrupt"}));
        send(json!({"type":"control_response","response":{"request_id":stop["request_id"],"subtype":"success","response":{"still_queued":[]}}}));
        root(json!({"type":"result","subtype":"error_during_execution","uuid":id("own-end"),"is_error":true,"num_turns":1}));
    };
    if kind == "重なる旧版" {
        stop_again(waiting.as_ref().unwrap(), &|| root(json!({"type":"result","subtype":"error_during_execution",
            "uuid":id("late-end"),"is_error":true,"num_turns":1,"origin":origin})));
        return;
    }
    if kind == "重なる中断" {
        let stop = read().expect("missing overlapping interrupt");
        assert_eq!(stop["request"], json!({"subtype":"interrupt","cancel_queued":true}));
        send(json!({"type":"control_response","response":{"request_id":stop["request_id"],"subtype":"success",
            "response":{"still_queued":[],"cancelled":[waiting.unwrap()["uuid"]]}}}));
        root(json!({"type":"result","subtype":"error_during_execution","uuid":id("late-end"),"is_error":true,"num_turns":1,"origin":origin}));
        return;
    }
    if kind == "割込" {
        fs::write(home.join("late-open"), b"").unwrap();
        let stop = read().expect("missing late interrupt");
        // Nothing of the owner waits, so reports of other work must survive.
        assert_eq!(stop["request"], json!({"subtype":"interrupt"}));
        send(json!({"type":"control_response","response":{"request_id":stop["request_id"],"subtype":"success"}}));
        root(json!({"type":"result","subtype":"error_during_execution","uuid":id("late-end"),"is_error":true,"num_turns":1,"origin":origin}));
        return;
    }
    root(json!({"type":"result","subtype":"success","uuid":id("late-end"),"is_error":false,"num_turns":1,"result":"結果は 3 件","origin":origin}));
    if kind == "重なる旧版先着" {
        stop_again(waiting.as_ref().unwrap(), &|| ());
        return;
    }
    if kind == "重なる二度" {
        // Stop arrives during a second answer that nobody asked for.
        say("もう一つの結果");
        let stop = read().expect("missing interrupt of the second answer");
        send(json!({"type":"control_response","response":{"request_id":stop["request_id"],"subtype":"success",
            "response":{"still_queued":[],"cancelled":[waiting.unwrap()["uuid"]]}}}));
        thread::sleep(Duration::from_millis(300));
        root(json!({"type":"result","subtype":"error_during_execution","uuid":id("second-end"),"is_error":true,"num_turns":1,"origin":origin}));
        return;
    }
    if kind == "重なる先着" {
        // Stop arrives after the late answer and before the waiting input.
        let stop = read().expect("missing early interrupt");
        assert_eq!(stop["request"]["cancel_queued"], true);
        send(json!({"type":"control_response","response":{"request_id":stop["request_id"],"subtype":"success",
            "response":{"still_queued":[],"cancelled":[waiting.unwrap()["uuid"]]}}}));
        return;
    }
    if let Some(mut next) = waiting {
        next["isReplay"] = json!(true);
        root(next.clone());
        say("重なった質問への答え");
        root(json!({"type":"result","subtype":"success","uuid":id("own-end"),"is_error":false,"num_turns":1,
            "result":"重なった質問への答え","user_message_uuid":next["uuid"],"user_message_uuids":[next["uuid"]]}));
    }
    if kind == "手渡し" {
        root(json!({"type":"system","subtype":"init"}));
        root(json!({"type":"result","subtype":"success","uuid":id("late-empty"),"is_error":false,"num_turns":0,"result":"",
            "origin":{"kind":"task-notification","runId":"run-1"}}));
    }
    fs::write(home.join("late-sent"), b"").unwrap();
}

fn mode_probe(prompt: &str) -> Option<&'static str> {
    ["計画検査一", "計画検査二", "計画検査三", "計画検査四", "計画検査五", "計画検査六", "計画検査七"]
        .into_iter()
        .find(|label| prompt.ends_with(*label))
        .inspect(|label| assert!(!prompt.ends_with(&format!("/plan {label}"))))
}
