//! Read commands share the same scoped arguments as the local RPC.
use super::*;
use std::io::Read;

pub(crate) fn body(path: &str) -> Result<String> {
    let mut value = String::new();
    if path == "-" {
        std::io::stdin().take(128_001).read_to_string(&mut value)?;
    } else {
        let file = fs::File::open(path)?;
        ensure!(
            file.metadata()?.is_file(),
            "通常のファイルを指定してください"
        );
        file.take(128_001).read_to_string(&mut value)?;
    }
    ensure!(
        value.len() <= 128_000 && value.encode_utf16().count() <= 32_000,
        "本文は32000文字までです"
    );
    Ok(value)
}

pub(crate) fn read(command: &str, args: &[String]) -> Result<(&'static str, V, bool)> {
    let mut p = json!({});
    let mut args = args.iter();
    let method = match command {
        "check" => "orchestration.check",
        "ask" => "orchestration.ask",
        _ => "orchestration.inbox",
    };
    while let Some(flag) = args.next() {
        let key = flag
            .strip_prefix("--")
            .context("オプションを指定してください")?;
        let field = match key {
            "json" | "full" => continue,
            "timeout-ms" if command != "inbox" => "timeoutMs",
            "wait" if command != "inbox" => key,
            "request-id" if command != "inbox" => "requestId",
            "retry-request" if command != "inbox" => "retryRequest",
            "run" => key,
            "terminal" if command != "ask" => key,
            "limit" if command == "inbox" => key,
            "pending-questions" if command == "inbox" => "pendingQuestions",
            "from" | "question" | "options" | "resume" | "to" if command == "ask" => key,
            "dispatch" | "ack" | "types" | "peek" | "all" | "unread" | "format" | "inject"
                if command == "check" =>
            {
                key
            }
            _ => bail!("この操作で使えないオプションです　{flag}"),
        };
        ensure!(p[field].is_null(), "オプションが重複しています　{flag}");
        if matches!(
            field,
            "wait" | "peek" | "all" | "format" | "inject" | "pendingQuestions" | "unread"
        ) {
            p[field] = json!(true);
            continue;
        }
        let value = args.next().context("オプションの値がありません")?;
        ensure!(
            !value.trim().is_empty() && !value.starts_with("--"),
            "オプションの値を指定してください"
        );
        if matches!(field, "limit" | "timeoutMs") {
            let n = value.parse::<i64>()?;
            ensure!(
                n > 0 && (field != "timeoutMs" || n <= 1_800_000),
                "件数または待ち時間を確認してください"
            );
            p[field] = json!(n);
        } else {
            p[field] = json!(value);
        }
    }
    if command == "ask" {
        ensure!(
            p["question"].is_null() != p["resume"].is_null()
                && (p["resume"].is_null() || p["options"].is_null()),
            "--question または --resume の片方を指定し、--options は新規の質問にだけ指定してください"
        );
        p["wait"] = json!(p.yes("wait") || !p["resume"].is_null());
    }
    if p.yes("peek") {
        ensure!(
            !p.yes("unread") && !p.yes("all"),
            "受領方法は1つだけ指定してください"
        );
        p["unread"] = json!(false);
    }
    Ok((method, p, false))
}
