//! Keep decisions out of the pilot's status move and out of subsequent ops.
//! Freeze the selection with the draft so a profile change or a month boundary
//! between prompting and applying cannot change which lines a reference names.
use super::*;
use regex::Regex;
use std::sync::{LazyLock, OnceLock};

static NAMES: OnceLock<Vec<String>> = OnceLock::new();
fn read_name(program: &str, args: &[&str]) -> Option<String> {
    let mut process = platform::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match process.try_wait() {
            Ok(Some(s)) if s.success() => {
                let out = process.wait_with_output().ok()?;
                return String::from_utf8(out.stdout).ok();
            }
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(5) => {
                thread::sleep(Duration::from_millis(15))
            }
            _ => {
                let _ = process.kill();
                let _ = process.wait();
                return None;
            }
        }
    }
}
fn names(text: &str) -> Vec<String> {
    const EXCLUDED: &str =
        "owner user admin root bot claude codex orca the test team dev administrator staff";
    static VALID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\p{L}[\p{L}'’-]{2,}$").unwrap());
    text.to_lowercase()
        .replace('’', "'")
        .split_whitespace()
        .filter(|n| VALID.is_match(n) && !EXCLUDED.split_ascii_whitespace().any(|v| v == *n))
        .map(str::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn host_names() -> &'static [String] {
    if let Some(names) = NAMES.get() {
        return names;
    }
    let input = read_name("git", &["config", "--global", "user.name"]).unwrap_or_default();
    #[cfg(target_os = "macos")]
    let input = format!(
        "{input} {}",
        read_name("/usr/bin/id", &["-F"]).unwrap_or_default()
    );
    let words = names(&input);
    if !words.is_empty() {
        let _ = NAMES.set(words);
    }
    NAMES.get().map_or(&[], Vec::as_slice)
}

static TYPED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(rule|prefers|decided|lesson|fact)(?:\s*[(（][^()（）]{1,40}[)）])?\s*[:：]")
        .unwrap()
});
static OPENING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|[:;.!?,(：；。．！？，、（–—]\s*|\s-\s+)[*_]{0,2}(?:please[*_]{0,2}\s+[*_]{0,2})?(?:always|never|don'?t|do not|must|only|stop|from now on)(?:[^a-z0-9]|$)").unwrap()
});
static RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:owner rule|from now on|going forward|for all future|instead of|use\b[^.;]*\binstead|owner (?:said|says|wants|prefers|decided))\b").unwrap()
});
static STANDING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:always|never|from now on|don'?t|do not|stop|must|only|instead of|use \S+ instead)\b",
    )
    .unwrap()
});
const VERBS: &str = r"picks?|picked|decides?|decided|chose|chosen|chooses?|prefers?|preferred|approves?|approved|okayed|ok'd|rejects?|rejected|declines?|declined|agrees?|agreed|confirms?|confirmed|rules|ruled|wants?|wanted|said|says|told|tells?|asks?|asked|signs? off|signed off|go(?:es)? with|went with";
static AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?:^|[^\p{{L}}\p{{N}}_-])(?:{VERBS})(?:$|[^\p{{L}}\p{{N}}_-])"
    ))
    .unwrap()
});
static BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r"(?:^|[^\p{{L}}\p{{N}}_-])(?:(?:{VERBS}|go-ahead|ok|sign-off)\s+(?:by|from)|per)\s+(?:the\s+)?$")).unwrap()
});
static POSSESSIVE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^'s\s+(?:call|decision|pick|choice|rule|preference)").unwrap());
static OWNER_RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bowner rule\s*[:：]").unwrap());
fn edge(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}
fn decision(text: &str, names: &[String]) -> bool {
    if OWNER_RULE.is_match(text) {
        return true;
    }
    for who in std::iter::once("owner").chain(names.iter().map(String::as_str)) {
        for (at, _) in text.match_indices(who) {
            let left = &text[..at];
            let right = &text[at + who.len()..];
            if left.chars().next_back().is_some_and(edge) || right.chars().next().is_some_and(edge)
            {
                continue;
            }
            let named = who != "owner";
            if let Some(value) = right.trim_start().strip_prefix([':', '：']) {
                let value = value.trim_start();
                if named && !value.is_empty()
                    || !left.ends_with("code ")
                        && value.starts_with(['"', '\'', '‘', '“', '「', '『'])
                {
                    return true;
                }
            }
            if left.ends_with("code ") {
                continue;
            }
            if BEFORE.is_match(left) || POSSESSIVE.is_match(right) {
                return true;
            }
            let clause = right
                .split(['.', ';', ',', ':', '|', '\n'])
                .next()
                .unwrap_or_default();
            if let Some(hit) = AFTER.find(clause) {
                // The regex includes the word's left boundary.
                if clause[..hit.start()].chars().count() < 20 {
                    return true;
                }
            }
        }
    }
    false
}

fn protected(text: &str, names: &[String]) -> (bool, bool) {
    let normalized = text.to_lowercase().replace('’', "'");
    let s = normalized.as_str();
    let kind = TYPED.captures(s);
    let owner_kind = kind
        .as_ref()
        .is_some_and(|k| matches!(&k[1], "rule" | "prefers" | "decided"));
    let fixed = owner_kind || RULE.is_match(s) || OPENING.is_match(s) || decision(s, names);
    (
        fixed || kind.is_some(),
        fixed || kind.is_none() && STANDING.is_match(s),
    )
}

pub(super) fn start(memory: &str, month: String) -> (V, V) {
    plan(memory, month, host_names())
}
fn plan(memory: &str, month: String, names: &[String]) -> (V, V) {
    let facts = memory::facts(memory);
    let mut frequency = BTreeMap::new();
    for f in &facts {
        *frequency.entry(memorylog::key(f.s("text"))).or_insert(0) += 1;
    }
    let mut last_private = false;
    let private = memory
        .lines()
        .map(|raw| {
            let this = look::sensitive(raw);
            let skip = this || last_private;
            if !raw.trim().is_empty() {
                last_private = this;
            }
            skip
        })
        .collect::<Vec<_>>();
    let mut keep = BTreeSet::new();
    let mut moves = vec![];
    for f in &facts {
        let i = f.n("line") as usize;
        let text = f.s("text");
        let (stay, guard) = protected(text, names);
        let fixed = f["date"].is_null()
            || private[i]
            || frequency[&memorylog::key(text)] != 1
            || matches!(f.s("source"), "owner" | "user" | "human")
            || ["必ず", "禁止", "決定", "好み", "方針", "希望"]
                .iter()
                .any(|w| text.contains(w));
        if fixed || guard {
            keep.insert(i);
        }
        if !fixed && !stay && pilot::status(text) {
            moves.push((f.s("date"), i));
        }
    }
    moves.sort_unstable();
    let moved = moves
        .into_iter()
        .take(1000)
        .map(|(_, i)| i)
        .collect::<Vec<_>>();
    let skip = moved.iter().copied().collect::<BTreeSet<_>>();
    let shown = without(memory, &skip);
    let mut view = snapshot(&shown);
    let mut marked = vec![];
    let mut exempt = vec![];
    for (row, f) in view.as_array_mut().unwrap().iter_mut().zip(
        facts
            .iter()
            .filter(|f| !skip.contains(&(f.n("line") as usize))),
    ) {
        if keep.contains(&(f.n("line") as usize)) {
            row["keep"] = json!(true);
        }
        if decision(&f.s("text").to_lowercase().replace('’', "'"), names) {
            row["decision"] = json!(true);
            exempt.push(row["ref"].clone());
        }
        if row.yes("keep") {
            marked.push(row["ref"].clone());
        }
    }
    (
        view,
        json!({"month":month,"moved":moved,"keep":marked,"decisions":exempt}),
    )
}
fn without(memory: &str, skip: &BTreeSet<usize>) -> String {
    memory
        .split_inclusive('\n')
        .enumerate()
        .filter(|(i, _)| !skip.contains(i))
        .map(|(_, raw)| raw)
        .collect()
}
pub(super) fn materialize<'a>(memory: &'a str, plan: &V) -> Result<(String, V, Vec<&'a str>)> {
    let month = plan.s("month");
    ensure!(
        month.len() == 7
            && month.as_bytes().get(4) == Some(&b'-')
            && month
                .bytes()
                .enumerate()
                .all(|(i, b)| i == 4 || b.is_ascii_digit()),
        "日誌の月が不明です"
    );
    let lines = memory.lines().collect::<Vec<_>>();
    let mut skip = BTreeSet::new();
    let mut moved = vec![];
    for n in plan["moved"].as_array().context("整理予定の行が不明です")? {
        let i = n.as_u64().context("移動先を確認してください")? as usize;
        ensure!(
            skip.insert(i) && i < lines.len(),
            "移動する行を確認してください"
        );
        moved.push(lines[i].trim_end());
    }
    let shown = without(memory, &skip);
    let mut view = snapshot(&shown);
    let keep = plan["keep"]
        .as_array()
        .context("保護する行が不明です")?
        .iter()
        .filter_map(V::as_str)
        .collect::<BTreeSet<_>>();
    let exempt = plan["decisions"]
        .as_array()
        .context("本人が決めた行が不明です")?
        .iter()
        .filter_map(V::as_str)
        .collect::<BTreeSet<_>>();
    for row in view.as_array_mut().unwrap() {
        if exempt.contains(row.s("ref")) {
            row["decision"] = json!(true);
        }
        if keep.contains(row.s("ref")) {
            row["keep"] = json!(true);
        }
    }
    Ok((shown, view, moved))
}

// Index only removals actually recorded in History. Manually added journal
// entries cannot become candidates. Existing state survives repeat moves.
pub(super) fn record(db: &Store, bot: &str, rev: i64, month: &str, lines: &[&str]) -> Result<()> {
    let row = db.one(
        "SELECT changes FROM revisions WHERE bot=? AND id=? AND file='MEMORY.md'",
        params![bot, rev],
    )?;
    let changes: V = serde_json::from_str(row.s("changes"))?;
    let removed = changes["removed"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| e.s("line").trim_end())
        .collect::<BTreeSet<_>>();
    let at = now();
    for line in lines {
        let line = line.trim_end();
        if removed.contains(line) {
            let key = hash(&format!("{month}\n{line}"));
            db.exec("INSERT OR IGNORE INTO memory_moves(bot,source,month,revision,moved_at) VALUES(?,?,?,?,?)", params![bot,key,month,rev,at])?;
        }
    }
    Ok(())
}

#[test]
fn decisions() -> Result<()> {
    let names = names("Dana Guest O’Brien root user Admin A B2");
    assert_eq!(names, ["dana", "guest", "o'brien"]);
    for (words, expected) in [
        ("owner approved", true),
        ("owner asked", true),
        ("PR picked by the owner", true),
        ("owner: dashboard", false),
        ("owner: 「use csv」", true),
        ("Dana: CSV first", true),
        ("owner's choice", true),
        ("per the owner", true),
        ("co-owner approved", false),
        ("code owner approved", false),
        ("O’Brien rejected", true),
        ("decided yesterday", false),
        ("asked Dana, reviewer picked", false),
        ("no owner rule yet", false),
        ("Dana strongly prefers", true),
        ("Dana was notified of change and agreed", false),
    ] {
        assert_eq!(
            decision(&words.to_lowercase().replace('’', "'"), &names),
            expected,
            "{words}"
        );
    }
    let memory = "- 2026-09-02 PR #202 pending\n- 2026-03-01 PR #203 pending Dana picked csv\n- 2026-01-01 PR #204 pending\n- 2026-02-01 Fact(Tool): PR #205 pending\n- 2026-03-04 PR #206 pending: please **don't** merge\n- 2026-07-02 PR #207 pending\n- 2026-07-04 PR #207 pending\n- undated PR #208 pending\n- 2026-01-01 Lesson: review changes\n";
    let (view, selection) = plan(memory, "2026-12".into(), &names);
    assert_eq!(selection["moved"], json!([2, 0]));
    let (shown, again, moved) = materialize(memory, &selection)?;
    assert_eq!(view, again);
    assert_eq!(
        moved,
        [
            "- 2026-01-01 PR #204 pending",
            "- 2026-09-02 PR #202 pending"
        ]
    );
    assert!(shown.contains("Dana picked") && view[0].yes("keep") && view[0].yes("decision"));
    assert!(
        !view[1].yes("keep") && view[2].yes("keep") && view[3].yes("keep") && view[4].yes("keep")
    );
    let view = plan(
        "- 2026-01-12 password=EXAMPLE_ONLY\n\n- 2026-01-12 PR #310 pending\n",
        "2026-12".into(),
        &names,
    );
    assert_eq!(view.1["moved"], json!([]));
    assert!(view.0[1].yes("keep"));
    Ok(())
}

// Choosing a proposal and parsing a reply are deliberately side-effect free.
// A number can refer only to a candidate actually displayed in that proposal.
#[allow(dead_code)]
fn candidates(rows: &[V]) -> Vec<String> {
    let mut waiting: Vec<_> = rows
        .iter()
        .filter(|r| r["state"] == "candidate" || r["state"] == "expired" && r.n("expiries") < 2)
        .collect();
    waiting.sort_by_cached_key(|r| {
        let date = memory::facts(r.s("line"))
            .first()
            .and_then(|f| f["date"].as_str().map(str::to_owned))
            .unwrap_or_else(|| r.s("month").to_owned());
        (r.n("expiries") == 0, date)
    });
    waiting
        .into_iter()
        .take(20)
        .map(|r| r.s("source").to_owned())
        .collect()
}

#[allow(dead_code)]
fn answer(text: &str, count: usize) -> Option<Vec<usize>> {
    static VALID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[0-9]+(?:(?: *, *| and | )[0-9]+)*$").unwrap());
    let value = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    match value.as_str() {
        "all" | "keep all" => Some((1..=count).collect()),
        "none" | "keep none" => Some(vec![]),
        _ if VALID.is_match(&value) => {
            let mut yes = BTreeSet::new();
            for token in value
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
            {
                let index = token.parse::<usize>().ok()?;
                if !(1..=count).contains(&index) {
                    return None;
                }
                yes.insert(index);
            }
            Some(yes.into_iter().collect())
        }
        _ => None,
    }
}

#[test]
fn unanswered_first_and_bounded_reply() {
    let mut rows = (0..23)
        .map(|n| json!({"state":"candidate","source":n.to_string(),"month":"2026-01"}))
        .collect::<Vec<_>>();
    rows.push(json!({"state":"expired","expiries":1,"source":"retry","month":"2026-10"}));
    rows.push(json!({"state":"expired","expiries":2,"source":"settled","month":"2025-10"}));
    rows.push(json!({"state":"restored","source":"kept","month":"2025-01"}));
    let proposal = candidates(&rows);
    assert_eq!(proposal.len(), 20);
    assert_eq!(&proposal[..2], ["retry", "0"]);
    assert_eq!(answer(" Keep All ", 3), Some(vec![1, 2, 3]));
    assert_eq!(answer("none", 3), Some(vec![]));
    assert_eq!(answer("3, 1 and 3", 3), Some(vec![1, 3]));
    for bad in ["0", "4", "1..2", "keep 1", "2 or 3"] {
        assert_eq!(answer(bad, 3), None);
    }
}
