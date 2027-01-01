use super::*;

struct Home(PathBuf);
impl Home {
    fn new() -> Result<Self> {
        let root = std::env::temp_dir().join(format!("pod-read-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root)?;
        Ok(Self(root.canonicalize()?))
    }
    fn write(&self, name: &str, records: &[V]) -> Result<PathBuf> {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(
            &path,
            records
                .iter()
                .map(V::to_string)
                .collect::<Vec<_>>()
                .join("\n"),
        )?;
        Ok(path)
    }
    fn only(&self) -> Result<Session> {
        let (sources, issues) = discover(&self.0)?;
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(sources.len(), 1);
        read(&Connection::open_in_memory()?, &sources[0])?.context("missing session")
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn live_codex_replaces_archive_and_follows_the_first_thread() -> Result<()> {
    let home = Home::new()?;
    let records = [
        json!({"type":"session_meta","payload":{"id":"123","cwd":"/repo/app","git":{"branch":"main"}}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":"archived question"}}),
    ];
    home.write(".codex/archived_sessions/rollout-123.jsonl", &records)?;
    assert_eq!(home.only()?.title, "archived question");
    home.write(
        ".codex/session_index.jsonl",
        &[json!({"id":"123","thread_name":"名前"})],
    )?;
    home.write(".codex/sessions/2026/01/02/rollout-123.jsonl",&[
        records[0].clone(),
        json!({"type":"session_meta","payload":{"id":"parent","cwd":"/other"}}),
        json!({"type":"turn_context","payload":{"cwd":"/moved"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"developer","content":"hidden"}}),
        json!({"type":"response_item","payload":{"type":"message","role":"user","content":[
            {"type":"input_text","text":"# AGENTS.md instructions for /moved"},
            {"type":"input_text","text":"# IDE\n## My request for Codex:\n通常の本文"}]}}),
        json!({"type":"response_item","payload":{"type":"function_call_output","output":"hidden"}}),
        json!({"timestamp":"1970-01-01T09:00:01.123456+09:00","type":"response_item","payload":{"type":"message",
            "role":"assistant","content":[{"type":"output_text","text":"応答"}]}}),
    ])?;
    let s = home.only()?;
    assert_eq!(s.id, "123");
    assert_eq!(s.title, "名前");
    assert_eq!(s.cwd.as_deref(), Some("/moved"));
    assert_eq!(s.branch.as_deref(), Some("main"));
    assert_eq!(s.messages.len(), 2);
    assert_eq!(s.messages[0].text, "通常の本文");
    assert_eq!(s.messages[1].timestamp, Some(1123));
    assert_eq!(s.updated, 1123);
    Ok(())
}

#[test]
fn claude_text_only_and_pod_context_is_not_a_prompt() -> Result<()> {
    let home = Home::new()?;
    home.write(
        ".claude/projects/-repo/ref/subagents/agent-other.jsonl",
        &[json!({})],
    )?;
    home.write(".claude/projects/-repo/ref.jsonl",&[
        json!({"type":"user","cwd":"/other","message":{"content":[{"type":"tool_result","text":"hidden","content":"result"}]}}),
        json!({"type":"user","cwd":"/repo","sessionId":"unsafe;id","message":{"content":[
            {"type":"text","text":"今回の状態 {}\n内部指示\n今回の発言者 owner\n質問本文"}]}}),
        json!({"type":"user","isMeta":true,"message":{"content":"hidden"}}),
        json!({"type":"assistant","message":{"content":[{"type":"thinking","text":"hidden"},
            {"type":"tool_use","text":"hidden"},{"type":"text","text":"回答"}]}}),
        json!({"type":"custom-title","customTitle":"名前"}),
        json!({"type":"ai-title","aiTitle":"自動名"}),
    ])?;
    let s = home.only()?;
    assert_eq!(s.title, "名前");
    assert_eq!(s.cwd.as_deref(), Some("/repo"));
    assert_eq!(s.messages.len(), 2);
    assert_eq!(s.messages[0].text, "質問本文");
    assert_eq!(s.messages[1].text, "回答");
    assert!(s.resume.is_none());
    Ok(())
}

#[test]
fn agy_chunks_use_numeric_order_and_full_transcript_wins() -> Result<()> {
    let home = Home::new()?;
    let dir = ".gemini/antigravity-cli/brain/session/.system_generated/logs";
    let user = json!({"type":"REQUEST","source":"USER","content":"prefix<USER_REQUEST>こんにちは</USER_REQUEST>suffix","created_at":1740000000});
    let answer = json!({"type":"PLANNER_RESPONSE","source":"MODEL","content":"返答"});
    home.write(".gemini/antigravity-cli/history.jsonl",&[
        json!({"conversationId":"session","workspace":"/repo","timestamp":1740000000,"display":"hidden"})])?;
    home.write(
        &format!("{dir}/chunks/transcript/chunk_10.jsonl"),
        &[answer],
    )?;
    home.write(
        &format!("{dir}/chunks/transcript/chunk_2.jsonl"),
        std::slice::from_ref(&user),
    )?;
    let s = home.only()?;
    assert_eq!(s.cwd.as_deref(), Some("/repo"));
    assert_eq!(s.title, "こんにちは");
    assert_eq!(s.messages[1].text, "返答");
    assert_eq!(s.updated, 1740000000000);
    home.write(&format!("{dir}/transcript.jsonl"), &[json!({})])?;
    home.write(
        &format!("{dir}/transcript_full.jsonl"),
        &[
            user,
            json!({"source":"SYSTEM","type":"SYSTEM_MESSAGE","content":"hidden"}),
        ],
    )?;
    assert_eq!(home.only()?.messages.len(), 1);
    Ok(())
}

#[test]
fn invalid_or_changed_file_never_returns_partial_history() -> Result<()> {
    let home = Home::new()?;
    let path = home.write(
        ".claude/projects/-test/ref.jsonl",
        &[json!({"type":"user","message":{"content":"valid"}})],
    )?;
    let (files, _) = discover(&home.0)?;
    let db = Connection::open_in_memory()?;
    fs::write(
        &path,
        b"{\"type\":\"user\",\"message\":{\"content\":\"valid\"}}\n{",
    )?;
    assert!(read(&db, &files[0]).is_err());
    assert!(home.only().is_err());
    fs::File::create(&path)?.set_len(MAX_HISTORY + 1)?;
    assert!(home.only().is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlinks_and_parent_substitution_are_not_followed() -> Result<()> {
    use std::os::unix::fs::symlink;
    let home = Home::new()?;
    let outside = home.write(
        "elsewhere/file.jsonl",
        &[json!({"type":"user","message":{"content":"hidden"}})],
    )?;
    let bucket = home.0.join(".claude/projects/-repo");
    fs::create_dir_all(&bucket)?;
    symlink(&outside, bucket.join("alias.jsonl"))?;
    symlink(outside.parent().unwrap(), bucket.with_file_name("-other"))?;
    assert!(discover(&home.0)?.0.is_empty());
    fs::copy(&outside, bucket.join("file.jsonl"))?;
    let (files, _) = discover(&home.0)?;
    assert_eq!(files.len(), 1);
    fs::rename(&bucket, home.0.join("old"))?;
    symlink(outside.parent().unwrap(), &bucket)?;
    assert!(read(&Connection::open_in_memory()?, &files[0]).is_err());
    Ok(())
}
