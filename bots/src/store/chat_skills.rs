//! Explicit owner picks. Text never grants access to a file. Only names still
//! present in this post survive, and the receiving host resolves its own paths.
use super::*;
use std::collections::HashSet;

fn token(name: &str) -> bool {
    !name.is_empty()
        && name.encode_utf16().count() <= 200
        && !name.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\u{feff}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
}

pub(crate) fn choices(db: &Store, c: &V, agent: &str) -> Result<V> {
    ensure!(
        matches!(c.s("kind"), "home" | "chat") && c["room"].is_null(),
        "個別の会話を選び直してください"
    );
    provider::validate(agent)?;
    let bot = db.bot(c.s("bot"))?;
    homes::check(&bot)?;
    let home = Path::new(bot.s("home"));
    ensure!(
        !bot.yes("archived") && home.is_absolute(),
        "スキルの保存先を確認してください"
    );
    let rows =
        context::skill_entries(db, &bot, c, home, true).context("スキルの候補を取得できません")?;
    let mut entries = vec![];
    for skill in rows {
        let path = Path::new(skill.s("path"));
        if !path.is_absolute()
            || path.resolved().as_deref().ok() != Some(path)
            || !path.symlink_metadata().is_ok_and(|m| m.is_file())
            || skill.s("path").encode_utf16().count() > 4096
            || skill.s("path").contains(char::is_control)
        {
            continue;
        }
        let declared = skill.s("name");
        let base = if agent == "opencode2" || !token(declared) {
            path.parent()
                .and_then(Path::file_name)
                .and_then(|s| s.to_str())
                .unwrap_or_default()
        } else {
            declared
        };
        let name = if matches!(agent, "pi" | "omp" | "aug") {
            format!("skill:{base}")
        } else {
            base.to_owned()
        };
        if token(base) && token(&name) {
            entries.push(json!({"name":name,"path":path}));
        }
    }
    entries.sort_by(|a, b| a.s("name").cmp(b.s("name")));
    Ok(json!({"chat":c["id"],"bot":c["bot"],"agent":agent,
        "prefix":if agent=="codex"{"$"}else{"/"},"entries":entries}))
}

fn names(text: &str, prefix: &str, name: &str) -> bool {
    let token = format!("{prefix}{name}");
    text.match_indices(&token).any(|(i, _)| {
        (prefix != "/"
            || text[..i]
                .chars()
                .next_back()
                .is_none_or(|c| c == '\u{feff}' || c != '\u{85}' && c.is_whitespace()))
            && text[i + token.len()..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && !matches!(c, '_' | ':' | '-'))
    })
}

// Queue edits can remove picks, but typing a name cannot add a pick.
pub(crate) fn retained(text: &str, rows: &V, sigils: &[&str]) -> Result<V> {
    let mut seen = HashSet::new();
    let mut out = vec![];
    for skill in rows.as_array().context("スキルを選び直してください")? {
        let name = skill.s("name");
        let path = skill.s("path");
        ensure!(
            skill.as_object().is_some_and(|m| m.len() == 2)
                && token(name)
                && !path.is_empty()
                && path.encode_utf16().count() <= 4096
                && !path.contains(char::is_control),
            "スキルを選び直してください"
        );
        if sigils.iter().any(|prefix| names(text, prefix, name)) && seen.insert(path) {
            out.push(skill.clone());
            ensure!(out.len() <= 16, "スキルは16件までです");
        }
    }
    Ok(V::Array(out))
}

pub(crate) fn picked(options: &V, text: &str, rows: &V) -> Result<V> {
    ensure!(
        matches!(options.s("prefix"), "$" | "/"),
        "スキルを選び直してください"
    );
    let picks = retained(text, rows, &[options.s("prefix")])?;
    for skill in picks.as_array().unwrap() {
        ensure!(
            options["entries"]
                .as_array()
                .is_some_and(|a| a.contains(skill)),
            "スキルを確認できません。選び直してください"
        );
    }
    Ok(picks)
}

pub(crate) fn saved(m: &V) -> V {
    context::input::fields(m)["skills"].take()
}

pub(crate) fn save(db: &Store, chat: &str, id: i64, rows: &V) -> Result<()> {
    if rows.as_array().is_some_and(|a| !a.is_empty()) {
        context::input::save(db, chat, id, &json!({"skills":rows}))?;
    }
    Ok(())
}

// A list error/unsupported method leaves resolution unknown. A successful
// report, even an empty one, excludes paths the child did not load.
pub(crate) fn codex_input(body: &str, rows: &V, report: Option<&V>, cwd: &str) -> Result<Vec<V>> {
    let loaded = report.map(|value| {
        let entries = value["data"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        entries
            .iter()
            .find(|v| v["cwd"] == cwd)
            .or_else(|| entries.first())
            .and_then(|e| e["skills"].as_array())
            .into_iter()
            .flatten()
            .filter(|r| !r.s("name").is_empty() && r["enabled"] != false)
            .map(|r| r.s("path"))
            .collect::<HashSet<_>>()
    });
    Ok(retained(body, rows, &["$"])?
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| {
            loaded
                .as_ref()
                .is_none_or(|paths| paths.contains(s.s("path")))
        })
        .map(|s| json!({"type":"skill","name":s["name"],"path":s["path"]}))
        .collect())
}

#[test]
fn codex_skill_report() -> Result<()> {
    let a = json!({"name":"x","path":"/a/SKILL.md"});
    let b = json!({"name":"x","path":"/b/SKILL.md"});
    let picks = json!([a, b, a]);
    let report = json!({"data":[{"cwd":"/other","skills":[a]},
        {"cwd":"/work","skills":[{"name":"x","path":a["path"],"enabled":false},b]}]});
    assert_eq!(codex_input("$x", &picks, None, "/work")?.len(), 2);
    assert_eq!(
        codex_input("$x", &picks, Some(&report), "/work")?,
        vec![json!({"type":"skill","name":"x","path":b["path"]})]
    );
    assert!(codex_input("$x", &picks, Some(&json!({"data":[]})), "/work")?.is_empty());
    assert!(codex_input("/x $x:more", &picks, None, "/work")?.is_empty());
    Ok(())
}
