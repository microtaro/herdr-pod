//! Resolve the selected references against the assigned bot, never the desktop.
use super::*;

pub(crate) fn choices(db: &Store, id: i64) -> Result<V> {
    let Some(bot) = db
        .rows(
            "SELECT b.id,b.home,b.agent FROM bots b JOIN items i ON i.bot=b.id
        WHERE i.id=? AND b.archived=0 AND i.personal=0",
            [id],
        )?
        .pop()
    else {
        return Ok(V::Null);
    };
    let chat = db.one(
        "SELECT id FROM chats WHERE bot=? AND kind='home'",
        [bot.s("id")],
    )?;
    let mut result = chat_skills::choices(db, &db.chat(chat.s("id"))?, bot.s("agent"))?;
    // Comments are scoped to the assigned Bot folder, even when its Home
    // chat also has access to unlinked project skills.
    let files: HashSet<_> = fs::read_dir(Path::new(bot.s("home")).join("skills"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| e.path().resolved().ok())
        .map(|dir| dir.join("SKILL.md"))
        .collect();
    if let Some(rows) = result["entries"].as_array_mut() {
        rows.retain(|r| files.contains(Path::new(r.s("path"))));
    }
    result["item"] = json!(id);
    Ok(result)
}

pub(super) use chat_skills::picked;

pub(super) fn note(rows: &V) -> String {
    if !rows.as_array().is_some_and(|a| !a.is_empty()) {
        return String::new();
    }
    format!(
        "\n本人が指定したスキルを各ファイルから読み込み、その指示に従ってください。\n{}",
        context::fence(&rows.to_string())
    )
}

#[test]
fn skill_refs_follow_the_text() -> Result<()> {
    let row = json!({"name":"review","path":"/home/skills/review/SKILL.md"});
    let mut opts = json!({"prefix":"$","entries":[row]});
    assert_eq!(
        picked(&opts, "a$review,", &json!([row, row]))?,
        json!([row])
    );
    assert_eq!(
        picked(&opts, "$review-x $review:foo /review", &json!([row]))?,
        json!([])
    );
    opts["prefix"] = json!("/");
    assert_eq!(picked(&opts, "a/review", &json!([row]))?, json!([]));
    assert_eq!(
        picked(&opts, "やる /review。", &json!([row]))?,
        json!([row])
    );
    assert!(picked(&opts, "/review", &json!([{"name":"review","path":"bad"}])).is_err());
    let skills: Vec<_> = (0..17)
        .map(|i| json!({"name":format!("s{i}"),"path":format!("p{i}")}))
        .collect();
    opts["entries"] = json!(skills);
    let body = (0..17).map(|i| format!(" /s{i}")).collect::<String>();
    assert!(picked(&opts, &body, &opts["entries"]).is_err());
    Ok(())
}
