//! Additional maintenance for homes opted in to line operations.
use super::*;
use regex::{Regex, RegexSet};
use std::sync::LazyLock;

static STATUS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"(?i)(?:\bPR\s*#?|(?:^|[^\w/])#|/pull/)\d{2,6}\b",
        r"(?:^|[^\w-])[a-f0-9]{7,40}(?:$|[^\w-])",
        r"\b(?:task|msg|dispatch|term|ctx|wf)_[a-z0-9]{6,}\b",
        r"\b(?:UX-[ID]\d|[DCR]\d)\b",
        r"(?i)\bround\s*\d\b",
        r"(?i)\bitems?\s+#?\d{2,5}\b",
        r"(?i)\b(?:waiting|pending)\b",
        r"(?i)\b(?:head|merged|CI (?:green|red))\b",
    ])
    .unwrap()
});
pub(super) fn status(text: &str) -> bool {
    STATUS.matches(text).iter().count() >= 2
}

// A prose answer may contain one array. If the author used fences, only
// their whole payloads are eligible. Do not guess between multiple answers.
pub(super) fn reply(text: &str) -> Option<Vec<V>> {
    static BLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?ms)^[ \t]*```[^\n`]*\n(.*?)^[ \t]*```").unwrap());
    let blocks = BLOCK
        .captures_iter(text)
        .filter_map(|m| m.get(1).map(|c| c.as_str()))
        .collect::<Vec<_>>();
    let mut spans = vec![];
    if blocks.is_empty() {
        let mut start = 0;
        let mut depth = 0;
        let mut quoted = false;
        let mut escape = false;
        for (i, b) in text.bytes().enumerate() {
            if quoted {
                if escape {
                    escape = false
                } else if b == b'\\' {
                    escape = true
                } else if b == b'"' {
                    quoted = false
                }
                continue;
            }
            match b {
                b'"' if depth > 0 => quoted = true,
                b'[' => {
                    if depth == 0 {
                        start = i;
                    }
                    depth += 1;
                }
                b']' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 {
                        spans.push(&text[start..=i]);
                    }
                }
                _ => {}
            }
        }
    } else {
        spans = blocks;
    }
    let mut parsed = spans
        .into_iter()
        .filter_map(|s| serde_json::from_str::<Vec<V>>(s.trim()).ok());
    let one = parsed.next()?;
    parsed.next().is_none().then_some(one)
}
#[test]
fn reply_selection() {
    for (input, count) in [
        ("notes [not an array] then [{\"lines\":[\"x]y\"]}]", Some(1)),
        ("[1] [2]", None),
        ("```text\n[1,2]\n```\n[3]", Some(2)),
        ("```json\n[1]\n```\n```\n[]\n```", None),
        ("```\nnot json\n```\n[]", None),
        ("[[]", None),
        ("[]", Some(0)),
    ] {
        assert_eq!(reply(input).map(|a| a.len()), count, "{input}");
    }
}

static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\p{L}\p{N}][\p{L}\p{N}'_-]*").unwrap());
static NUMBERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{N}+").unwrap());
fn words(s: &str) -> Vec<String> {
    WORDS
        .find_iter(&s.to_lowercase().replace('’', "'"))
        .map(|v| v.as_str().to_owned())
        .collect()
}
fn keywords(s: &str) -> BTreeSet<String> {
    const STOP: &str = "a an the and or but of to in on at for by with from as is are was were be been being it its this that these those then than so if into over under via per their they them our we you your i he she his her has have had also just there here which who what when where how all any each every one";
    words(s)
        .into_iter()
        .filter(|s| !STOP.split_whitespace().any(|w| w == s))
        .map(|s| {
            for suffix in ["'s", "ing", "ed", "es", "s"] {
                if let Some(v) = s.strip_suffix(suffix)
                    && !v.is_empty()
                {
                    return v.to_owned();
                }
            }
            s
        })
        .collect()
}
fn similar(a: &BTreeSet<String>, b: &BTreeSet<String>) -> bool {
    let both = a.intersection(b).count();
    both > 0 && both * 5 >= (a.len() + b.len() - both) * 4
}
fn matches(old: &str, new: &str) -> bool {
    let a = memory::facts(old);
    let b = memory::facts(new);
    let (Some(x), Some(y)) = (a.first(), b.first()) else {
        return false;
    };
    let (left, right) = (x.s("text"), y.s("text"));
    let plain = |text: &str| {
        let words = words(text);
        if words.is_empty() {
            memorylog::key(text).to_lowercase()
        } else {
            words.join(" ")
        }
    };
    if !left.is_empty() && plain(left) == plain(right) {
        return true;
    }
    let numbers = |s: &str| {
        NUMBERS
            .find_iter(s)
            .map(|v| v.as_str().to_string())
            .collect::<BTreeSet<_>>()
    };
    let (n, m) = (numbers(left), numbers(right));
    if !n.is_subset(&m) && !m.is_subset(&n) {
        return false;
    }
    let with_date = |s: &str| {
        let mut v = keywords(s);
        v.insert("<date>".into());
        v
    };
    similar(&keywords(old), &keywords(new))
        && (y["date"].is_null() || similar(&with_date(left), &with_date(right)))
}
pub(super) fn fits(memory: &str) -> bool {
    let facts = memory::facts(memory)
        .into_iter()
        .map(|row| row.n("line") as usize)
        .collect::<BTreeSet<_>>();
    memory
        .lines()
        .enumerate()
        .filter(|(n, s)| !s.trim().is_empty() && !s.starts_with('#') && !facts.contains(n))
        .take(6)
        .count()
        <= 5
}

fn typed(text: &str) -> Vec<String> {
    static PASTE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)<pasted_content\b[^>]*>.*?</pasted_content\b[^>]*>").unwrap()
    });
    PASTE
        .replace_all(text, "\u{2063}")
        .lines()
        .filter(|s| !s.trim_start().starts_with('>'))
        .flat_map(|s| s.split('\u{2063}'))
        .map(memorylog::key)
        .filter(|s| !s.is_empty())
        .collect()
}
fn requested(fact: &str, owner: &str) -> bool {
    requested_segment(fact, &typed(owner).join("\n"))
}
fn requested_segment(fact: &str, owner: &str) -> bool {
    let need = keywords(fact);
    if need.is_empty() {
        return !fact.trim().is_empty() && owner.to_lowercase().contains(&fact.to_lowercase());
    }
    let have = keywords(owner);
    let owner = owner.to_lowercase();
    need.iter()
        .filter(|word| have.contains(*word) || (!word.is_ascii() && owner.contains(word.as_str())))
        .count()
        * 2
        >= need.len()
}
pub(crate) fn exclude(db: &Store, b: &V, before: &str, after: &str, owner: &str) -> Result<String> {
    if !pilot(b) {
        return Ok(after.to_owned());
    }
    let existing = memory::facts(before)
        .into_iter()
        .map(|v| memorylog::key(v.s("text")))
        .collect::<BTreeSet<_>>();
    let facts = memory::facts(after);
    let added = facts
        .iter()
        .filter(|f| !existing.contains(&memorylog::key(f.s("text"))))
        .collect::<Vec<_>>();
    if added.is_empty() {
        return Ok(after.to_owned());
    }
    let mut removed = vec![];
    let mut restored = BTreeSet::new();
    for row in db.rows("SELECT changes,author FROM revisions WHERE bot=? AND file='MEMORY.md' AND created>=? AND undoable=1 ORDER BY id DESC",params![b["id"],now()-14*DAY])?{
        let by:V=serde_json::from_str(row.s("author")).unwrap_or_default();
        let changes:V=serde_json::from_str(row.s("changes")).unwrap_or_default();
        let key=match by.s("kind"){"tidy"|"tidy-up"=>"removed","undo"=>"added",_=>continue};
        for entry in changes[key].as_array().into_iter().flatten(){
            let line=entry.s("line");
            if let Some(f)=memory::facts(line).first(){
                let k=memorylog::key(f.s("text"));
                if key=="added"{restored.insert(k);}
                else if !restored.contains(&k){removed.push(line.to_string());}
            }
        }
    }
    if removed.is_empty() {
        return Ok(after.to_owned());
    }
    let mut excluded = BTreeSet::new();
    let lines = after.lines().collect::<Vec<_>>();
    let mut out = vec![];
    for f in added {
        let line = lines[f.n("line") as usize];
        if !look::sensitive(line)
            && !requested(f.s("text"), owner)
            && removed.iter().any(|old| matches(old, line))
        {
            excluded.insert(f.n("line") as usize);
            out.push(line);
        }
    }
    if excluded.is_empty() {
        return Ok(after.to_owned());
    }
    if let Err(error) = archive_excluded(b, out) {
        eprintln!("除外候補を記憶の履歴に退避できません: {error}");
        return Ok(after.to_owned());
    }
    Ok(after
        .split_inclusive('\n')
        .enumerate()
        .filter_map(|(i, line)| (!excluded.contains(&i)).then_some(line))
        .collect())
}

fn archive_excluded(b: &V, lines: Vec<&str>) -> Result<()> {
    let dir = Path::new(b.s("home")).join("memory");
    let path = dir.join("archive.md");
    ensure!(
        !dir.is_symlink() && !path.is_symlink(),
        "記憶の退避先を確認してください"
    );
    fs::create_dir_all(&dir)?;
    let mut text = if path.is_file() {
        fs::read_to_string(&path)?
    } else {
        String::new()
    };
    let d = schedule::local(now(), "")?;
    for line in lines {
        let mark = format!(
            "{line} · kept out {:04}-{:02}-{:02}",
            d.tm_year + 1900,
            d.tm_mon + 1,
            d.tm_mday
        );
        if !text.lines().any(|s| s == mark) {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n')
            }
            text += &mark;
            text.push('\n');
        }
    }
    atomic(&path, &text)
}
#[test]
fn movement_and_similarity() {
    assert!(status("PR #234 pending"));
    assert!(!status("pending"));
    assert!(matches(
        "- 2026-01-01 PR #234 pending",
        "- 2026-12-30 pr #234 pending"
    ));
    assert!(!matches(
        "- 2026-01-01 PR #234 pending",
        "- 2026-01-01 PR #235 pending"
    ));
    assert!(requested("青い車", "青い車を覚えて"));
    assert!(!requested("青い車", "> 青い車を覚えて"));
    assert!(!requested(
        "青い車",
        "<pasted_content>青い車</pasted_content>"
    ));
    assert_eq!(
        typed("a   b<pasted_content x>quoted\nline</pasted_content> c\n > nope\nok"),
        ["a b", "c", "ok"]
    );
    assert!(fits(&"| A |\n".repeat(5)) && !fits(&"| A |\n".repeat(6)));
    assert!(!requested("owner likes green cars", "done"));
}
