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
    let dir = Path::new(bot.s("home")).join("skills");
    let mut entries = vec![];
    if !dir.is_symlink() {
        for file in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Some(name) = file.file_name().to_str().map(String::from) else {
                continue;
            };
            let path = file.path().join("SKILL.md");
            if name.starts_with('.')
                || name.chars().any(char::is_control)
                || path.is_symlink()
                || !path.is_file()
            {
                continue;
            }
            entries.push(json!({"name":name,"path":path}));
        }
    }
    entries.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    Ok(
        json!({"item":id,"bot":bot["id"],"prefix":if bot["agent"]=="codex"{"$"}else{"/"},"entries":entries}),
    )
}

fn names(text: &str, prefix: &str, name: &str) -> bool {
    let token = format!("{prefix}{name}");
    text.match_indices(&token).any(|(i, _)| {
        (prefix != "/"
            || text[..i]
                .chars()
                .next_back()
                .is_none_or(|c|c=='\u{feff}' || c!='\u{85}' && c.is_whitespace()))
            && text[i + token.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && !matches!(c, '_' | ':' | '-'))
    })
}

pub(super) fn picked(options: &V, text: &str, rows: &V) -> Result<V> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for skill in rows.as_array().context("スキルを選び直してください")? {
        let name = skill.field("name", 256)?;
        let path = skill.field("path", 4096)?;
        if !names(text, options.s("prefix"), name) || !seen.insert(path) {
            continue;
        }
        let found = options["entries"]
            .as_array()
            .and_then(|a| a.iter().find(|r| r["name"] == name && r["path"] == path))
            .context("スキルを確認できません。選び直してください")?;
        out.push(found.clone());
        ensure!(out.len() <= 16, "スキルは16件までです");
    }
    Ok(json!(out))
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
