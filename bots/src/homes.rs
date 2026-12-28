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
pub fn roster_description(file: &Path) -> Option<String> {
    if file.is_symlink() || !file.is_file() || file.metadata().ok()?.len() > 64 * 1024 {
        return None;
    }
    let body = fs::read_to_string(file).ok()?;
    let mut parts = vec![];
    for line in body.lines().chain(std::iter::once("")) {
        let s = line.trim();
        if s.is_empty() {
            if parts.first().is_some_and(|p: &&str| !p.starts_with('#')) {
                break;
            }
            parts.clear();
        } else {
            parts.push(s)
        }
    }
    let p = parts.join(" ");
    if p.is_empty()
        || (p.starts_with("Describe ")
            && p.ends_with(" here: what it is for, how it talks, and what it must never do."))
    {
        return None;
    }
    let p = p.replace(char::is_control, " ");
    if p.chars().count() <= 120 {
        return Some(p);
    }
    let mut first = p.chars().take(119).collect::<String>();
    if let Some(at) = first.rfind(' ')
        && first[..at].chars().count() > 60
    {
        first.truncate(at)
    }
    Some(format!("{}…", first.trim_end()))
}
#[cfg(test)]
mod tests {
    use super::*;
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
