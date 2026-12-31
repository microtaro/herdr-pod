//! A display name can change. The initially reserved directory stays stable.
//! The folder shown in the sidebar is independent of the filesystem name.
use super::*;

fn fold(ch: char) -> &'static str {
    type Range = (u32, u32, &'static str);
    static TABLE: std::sync::OnceLock<Vec<Range>> = std::sync::OnceLock::new();
    let ranges = TABLE.get_or_init(|| {
        include_str!("../folder-map.csv")
            .lines()
            .map(|line| {
                let mut parts = line.split(',');
                (
                    parts.next().unwrap().parse().unwrap(),
                    parts.next().unwrap().parse().unwrap(),
                    parts.next().unwrap(),
                )
            })
            .collect()
    });
    let n = u32::from(ch);
    let index = ranges.partition_point(|&(_, end, _)| end < n);
    ranges
        .get(index)
        .filter(|&&(start, _, _)| start <= n)
        .map_or("-", |r| r.2)
}
pub fn slug(name: &str) -> String {
    let mut result = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            result.push(c.to_ascii_lowercase())
        } else {
            result.push_str(fold(c))
        }
    }
    let mut s = result
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    s.truncate(40);
    let s = s.trim_end_matches('-');
    if s.is_empty() {
        return "bot".into();
    }
    if matches!(s, "con" | "prn" | "aux" | "nul")
        || (s.len() == 4
            && (s.starts_with("com") || s.starts_with("lpt"))
            && s.as_bytes()[3].is_ascii_digit())
    {
        return format!("{s}-bot");
    }
    s.into()
}
pub fn reserve(db: &Store, name: &str, group: bool) -> Result<PathBuf> {
    let root = db.root.join("bots");
    fs::create_dir_all(&root)?;
    ensure!(
        root.resolved()? == root,
        "専用ホームの親フォルダーを確認してください"
    );
    let mut base = slug(name);
    if group {
        base = format!("group-{base}")
    }
    for index in 1_u64.. {
        let dir = root.join(if index == 1 {
            base.clone()
        } else {
            format!("{base}-{index}")
        });
        if db.has(
            "SELECT 1 FROM bots WHERE home=? UNION SELECT 1 FROM rooms WHERE home=?",
            params![dir, dir],
        )? {
            continue;
        }
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    unreachable!()
}
pub fn check(b: &V) -> Result<()> {
    let dir = Path::new(b.s("home"));
    ensure!(
        dir.is_dir() && dir.resolved()? == dir,
        "専用ホームの場所を確認してください"
    );
    let file = dir.join("bot.json");
    ensure!(!file.is_symlink(), "ホームの識別情報がリンクです");
    if file.try_exists()? {
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 1024 * 1024,
            "専用ホームの識別情報を確認してください"
        );
        if let Ok(record) = serde_json::from_slice::<V>(&fs::read(file)?)
            && let Some(id) = record["id"].as_str()
        {
            ensure!(b["id"] == id, "別の Bot のホームです");
        }
    }
    Ok(())
}

pub(super) fn seed(home: &Path, name: &str) -> Result<()> {
    let memory_dir = home.join("memory");
    ensure!(!memory_dir.is_symlink(), "記憶の保存先を確認してください");
    fs::create_dir_all(memory_dir)?;
    let soul = starter(name);
    for (file, text) in [("SOUL.md", soul.as_str()), ("MEMORY.md", memory::SEED)] {
        let path = home.join(file);
        let opened = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match opened {
            Ok(mut file) => file.write_all(text.as_bytes())?,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

const SETUP_LINE: &str = " の役割、話し方、してはいけないことをここに記入します。";

pub(super) fn starter(name: &str) -> String {
    format!("# {name}\n\n{name}{SETUP_LINE}\n")
}

pub(super) fn starter_line(line: &str) -> bool {
    !line.contains(['\n', '\r'])
        && (line.strip_suffix(SETUP_LINE).is_some_and(|n| !n.is_empty())
            || line
                .strip_prefix("Describe ")
                .and_then(|s| {
                    s.strip_suffix(
                        " here: what it is for, how it talks, and what it must never do.",
                    )
                })
                .is_some_and(|n| !n.is_empty()))
}

pub fn roster_description(file: &Path) -> Option<String> {
    if file.is_symlink() || !file.is_file() || file.metadata().ok()?.len() > 64 * 1024 {
        return None;
    }
    description(&fs::read_to_string(file).ok()?)
        .as_deref()
        .map(short_specialty)
}

pub(super) fn description(body: &str) -> Option<String> {
    // A heading breaks a paragraph even without a blank line, except in a code block.
    let mut paragraph = String::new();
    let mut fence = None;
    for raw in body.lines().chain(std::iter::once("")) {
        let line = raw.trim_start_matches(' ');
        let mut heading = false;
        if raw.len() - line.len() <= 3 {
            if let Some(marker @ ('~' | '`')) = line.chars().next() {
                let tail = line.trim_start_matches(marker);
                let count = line.len() - tail.len();
                if let Some((started, len)) = fence {
                    if marker == started
                        && count >= len
                        && tail
                            .trim_start_matches(['~', '`'])
                            .trim_matches(' ')
                            .is_empty()
                    {
                        fence = None;
                    }
                } else if count >= 3 && (marker != '`' || !tail.contains(marker)) {
                    fence = Some((marker, count));
                }
            } else if fence.is_none() {
                let rest = line.trim_start_matches('#');
                heading =
                    (1..=6).contains(&(line.len() - rest.len())) && rest.starts_with([' ', '\t']);
            }
        }
        let s = raw.trim();
        if heading || s.is_empty() {
            if !paragraph.is_empty() && !paragraph.starts_with('#') && !starter_line(&paragraph) {
                return Some(paragraph);
            }
            paragraph.clear();
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(s);
        }
    }
    None
}

fn short_specialty(p: &str) -> String {
    let p = p.replace(char::is_control, " ");
    if p.chars().count() <= 120 {
        return p;
    }
    let mut first = p.chars().take(119).collect::<String>();
    if let Some(at) = first.rfind(' ')
        && first[..at].encode_utf16().count() > 60
    {
        first.truncate(at)
    }
    format!("{}…", first.trim_end())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn specialty_of(text: &str) -> Option<String> {
        description(text).as_deref().map(short_specialty)
    }
    #[test]
    fn specialty() {
        let seed = starter("変更前");
        assert_eq!(specialty_of(&seed), None);
        assert_eq!(
            specialty_of(&(seed + "\n概要です。\n次の文\n## 制限\n省略")),
            Some("概要です。 次の文".into())
        );
        assert_eq!(
            specialty_of(
                "# New\r\n\r\nDescribe Old here: what it is for, how it talks, and what it must never do.\r\n\r\nJob"
            ),
            Some("Job".into())
        );
        assert_eq!(
            specialty_of(" # New\n## Role\nLine\tone\n# Section"),
            Some("Line one".into())
        );
        assert_eq!(
            specialty_of("~~~md\n## In code\n~~~\n## End"),
            Some("~~~md ## In code ~~~".into())
        );
        assert_eq!(
            specialty_of(&"🌱".repeat(121)),
            Some("🌱".repeat(119) + "…")
        );
        assert_eq!(
            specialty_of(&("🌱".repeat(31) + " " + &"a".repeat(100))),
            Some("🌱".repeat(31) + "…")
        );
        assert_eq!(specialty_of("# Blank\n\n## Empty\n"), None);
    }
    #[test]
    fn portable() {
        for (name, want) in [
            ("開発", "bot"),
            ("Sum A", "sum-a"),
            ("Café 東 １０", "cafe-10"),
            ("NUL", "nul-bot"),
            ("lpt0", "lpt0-bot"),
            ("Å Å ★ 🦀", "a-a"),
            ("e\u{301}st", "est"),
        ] {
            assert_eq!(slug(name), want);
        }
    }
}
