//! Flush the durable close queue into the bot's monthly journal. Reopening an
//! item or discovering a new link later on the same day cannot duplicate it.
use super::*;

fn clean(s: &str) -> String {
    let line = s
        .replace(['[', ']', '`', '"'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    task_text::utf16_prefix(&line, 120).to_owned()
}

const UNKNOWN: &str = "asker unknown, not known to be your owner";
fn label(db: &Store, row: &V) -> Result<String> {
    if row["actor"] == "owner" {
        return Ok(String::new());
    }
    let actor = row.s("actor");
    let Some(m) = db
        .rows(
            "SELECT m.* FROM messages m JOIN timings t ON t.message=m.id WHERE m.chat=? AND m.delivery='running' AND t.started<=? ORDER BY m.id LIMIT 1",
            params![actor,row["created"]],
        )?
        .pop()
    else {
        return Ok(UNKNOWN.into());
    };
    if context::owner(&db.chat(actor)?, &m) && context::only_owner(db, m.n("id"))? {
        return Ok(String::new());
    }
    if m["purpose"] == "github"
        && let Some(author) = db
            .rows(
                "SELECT author FROM github_inbox WHERE message=?",
                [m.n("id")],
            )?
            .pop()
    {
        let who = clean(&author.s("author").replace('|', "/"));
        if !who.is_empty() {
            return Ok(format!("for {who} via GitHub, not your owner"));
        }
    }
    Ok(UNKNOWN.into())
}

fn lines(head: &str, row: &V, prs: &[String], who: &str) -> Vec<String> {
    let title = clean(row.s("title"));
    let suffix = if who.is_empty() {
        String::new()
    } else {
        format!(" | {who}")
    };
    let head = format!("{head} | {}", row.s("state"));
    if prs.is_empty() {
        return vec![format!("{head} | {title}{suffix}")];
    }
    let mut seen = HashSet::new();
    let refs = prs
        .iter()
        .map(|v| v.strip_prefix("pr:").unwrap_or(v))
        .filter(|key| seen.insert(*key))
        .collect::<Vec<_>>();
    let number = |s: &str| s.rsplit_once('#').and_then(|(_, n)| n.parse::<u64>().ok());
    let mut count = std::collections::HashMap::new();
    for key in &refs {
        *count.entry(number(key)).or_insert(0) += 1;
    }
    refs.iter()
        .map(|key| {
            let name = match number(key) {
                Some(n) if count[&Some(n)] == 1 => format!("#{n}"),
                _ => key.to_string(),
            };
            format!("{head} | PR {name} | {title}{suffix}")
        })
        .collect()
}

fn append(file: &Path, month: &str, head: &str, prior: &str, adding: &[String]) -> Result<()> {
    use std::io::ErrorKind;
    for _ in 0..3 {
        let before = match platform::read_regular(file, true) {
            Ok(mut f) => {
                use std::io::Read;
                let mut text = String::new();
                f.read_to_string(&mut text)?;
                Some(text)
            }
            Err(e)
                if e.downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == ErrorKind::NotFound) =>
            {
                None
            }
            Err(e) => return Err(e),
        };
        if let Some(text) = &before
            && (text.contains(prior)
                || text.lines().any(|s| {
                    s.strip_prefix(head)
                        .is_some_and(|tail| tail.is_empty() || tail.starts_with(" | "))
                }))
        {
            return Ok(());
        }
        let mut next = before
            .as_deref()
            .map_or_else(|| format!("# Journal {month}"), |s| s.trim_end().to_owned());
        for line in adding {
            next.push('\n');
            next.push_str(line);
        }
        next.push('\n');
        if let Some(text) = before {
            if file.is_symlink() || fs::read_to_string(file)? != text {
                continue;
            }
            atomic(file, &next)?;
        } else {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(file)
            {
                Ok(mut f) => f.write_all(next.as_bytes())?,
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        return Ok(());
    }
    bail!("日誌が書き換えられたため次の機会に再試行します")
}

fn write(db: &Store, r: &V) -> Result<()> {
    let b = db.bot(r.s("bot"))?;
    homes::check(&b)?;
    let mut dir = PathBuf::from(b.s("home"));
    for part in ["memory", "journal"] {
        dir.push(part);
        ensure!(!dir.is_symlink(), "日誌の保存先がリンクです");
        fs::create_dir_all(&dir)?;
        ensure!(dir.resolved()? == dir, "日誌の保存先を確認してください");
    }
    let d = schedule::local(r.n("created"), "")?;
    let month = format!("{:04}-{:02}", d.tm_year + 1900, d.tm_mon + 1);
    let file = dir.join(format!("{month}.md"));
    ensure!(!file.is_symlink(), "日誌がリンクです");
    let head = format!("- {month}-{:02} | item #{}", d.tm_mday, r.n("item"));
    let old = format!("<!-- bots-event:{} -->", r.n("event"));
    let links = db
        .rows(
            "SELECT target FROM links WHERE item=? AND kind='pr' ORDER BY id",
            [r.n("item")],
        )?
        .iter()
        .map(|row| row.s("target").to_owned())
        .collect::<Vec<_>>();
    append(
        &file,
        &month,
        &head,
        &old,
        &lines(&head, r, &links, &label(db, r)?),
    )?;
    db.exec("UPDATE journal SET written=1 WHERE event=?", [r.n("event")])?;
    Ok(())
}

pub(crate) fn pending(db: &Store) -> Result<()> {
    if !db.has("SELECT 1 FROM journal WHERE written=0", [])? {
        return Ok(());
    }
    let mut trouble = None;
    db.tx(true,||{
        let rows=db.rows("SELECT j.*,e.actor FROM journal j JOIN events e ON e.id=j.event WHERE j.written=0 ORDER BY j.created,j.event",[])?;
        for row in rows {
            if let Err(e)=write(db,&row){trouble=Some(e);}
        }
        Ok(())
    })?;
    if let Some(e) = trouble {
        return Err(e);
    }
    Ok(())
}
