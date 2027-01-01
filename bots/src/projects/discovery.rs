//! Search only the selected directory. Never follow directory links or scan
//! a repository's children as separate projects.
use super::*;
use regex::bytes::RegexSet;
use std::collections::VecDeque;
use std::io::Read;
use std::rc::Rc;

const DEPTH: usize = 3;
pub(super) const LIMIT: usize = 100;

struct Ignore {
    base: PathBuf,
    patterns: RegexSet,
    excluded: Vec<bool>,
}

fn literal(out: &mut String, b: u8) {
    use std::fmt::Write;
    let _ = write!(out, "\\x{b:02x}");
}

// The pattern is over UTF-8 bytes, so '?' consumes one byte. Slash separates
// path components and only a component consisting of '**' crosses directories.
fn component(part: &str, out: &mut String) -> Option<()> {
    let bytes = part.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        match b {
            b'*' => {
                while bytes.get(i) == Some(&b'*') {
                    i += 1;
                }
                out.push_str("[^/]*");
            }
            b'?' => out.push_str("[^/]"),
            b'\\' => {
                literal(out, *bytes.get(i)?);
                i += 1;
            }
            b'[' => {
                // A class may contain slash through a range or negation,
                // but wildmatch tests each component in isolation.
                out.push_str("[[");
                if matches!(bytes.get(i), Some(b'!' | b'^')) {
                    out.push('^');
                    i += 1;
                }
                let first = i;
                loop {
                    let member = *bytes.get(i)?;
                    if member == b']' && i > first {
                        i += 1;
                        break;
                    }
                    if bytes[i..].starts_with(b"[:") {
                        let end = bytes[i..].windows(2).position(|w| w == b":]")? + i + 2;
                        let class = std::str::from_utf8(&bytes[i..end]).ok()?;
                        if !matches!(
                            class,
                            "[:alnum:]"
                                | "[:alpha:]"
                                | "[:blank:]"
                                | "[:cntrl:]"
                                | "[:digit:]"
                                | "[:graph:]"
                                | "[:lower:]"
                                | "[:print:]"
                                | "[:punct:]"
                                | "[:space:]"
                                | "[:upper:]"
                                | "[:xdigit:]"
                        ) {
                            return None;
                        }
                        out.push_str(class);
                        i = end;
                        continue;
                    }
                    if member == b'\\' {
                        i += 1;
                        literal(out, *bytes.get(i)?);
                    } else if member == b'-' && i > first && bytes.get(i + 1) != Some(&b']') {
                        out.push('-');
                    } else {
                        literal(out, member);
                    }
                    i += 1;
                }
                out.push_str("]&&[^/]]");
            }
            _ => literal(out, b),
        }
    }
    Some(())
}

fn pattern(raw: &str) -> Option<(String, bool)> {
    let mut line = raw;
    while let Some(rest) = line.strip_suffix(' ') {
        if rest.bytes().rev().take_while(|b| *b == b'\\').count() % 2 != 0 {
            break;
        }
        line = rest;
    }
    if line.starts_with('#') {
        return None;
    }
    let include = line.starts_with('!');
    let text = line.strip_prefix('!').unwrap_or(line);
    let glob = text.trim_matches('/');
    if glob.is_empty() {
        return None;
    }
    let mut expression = String::from(r"\A");
    if !text.starts_with('/') && !glob.contains('/') {
        expression.push_str("(?:[^/]+/)*");
    }
    let mut star = false;
    for segment in glob.split('/') {
        if segment == "**" {
            if !star {
                expression.push_str("(?:[^/]+/)*");
            }
            star = true;
        } else {
            component(segment, &mut expression)?;
            expression.push('/');
            star = false;
        }
    }
    if star {
        expression.push_str("[^/]+/");
    }
    expression.push_str(r"\z");
    Some((expression, !include))
}

impl Ignore {
    fn load(base: &Path) -> Result<Option<Rc<Self>>> {
        let file = base.join(".gitignore");
        if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Ok(None);
        }
        let Ok(reader) = platform::read_regular(&file, true) else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        if reader.take(1_048_577).read_to_end(&mut bytes).is_err() {
            return Ok(None);
        }
        ensure!(
            bytes.len() <= 1_048_576,
            ".gitignore が大きすぎるため、検索先を絞ってください"
        );
        let text = String::from_utf8_lossy(&bytes);
        let mut rules = Vec::new();
        let mut excluded = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let Some((expr, ignore)) = pattern(line) else {
                continue;
            };
            // A malformed range must not disable the other lines.
            if line.contains('[')
                && regex::bytes::RegexBuilder::new(&expr)
                    .unicode(false)
                    .build()
                    .is_err()
            {
                continue;
            }
            rules.push(expr);
            excluded.push(ignore);
        }
        if rules.is_empty() {
            return Ok(None);
        }
        let patterns = regex::bytes::RegexSetBuilder::new(rules)
            .unicode(false)
            .build()
            .context(".gitignore の検索条件を確認してください")?;
        Ok(Some(Rc::new(Self {
            base: base.to_owned(),
            patterns,
            excluded,
        })))
    }

    fn decision(&self, path: &Path) -> Option<bool> {
        let relative = path.strip_prefix(&self.base).ok()?;
        let mut s = String::new();
        for name in relative {
            s.push_str(name.to_str()?);
            s.push('/');
        }
        self.patterns
            .matches(s.as_bytes())
            .into_iter()
            .last()
            .map(|i| self.excluded[i])
    }
}

fn skip(name: &str, depth: usize) -> bool {
    (depth > 0 && name.starts_with('.'))
        || matches!(
            name,
            ".git"
                | ".svn"
                | ".hg"
                | ".jj"
                | ".sl"
                | ".repo"
                | "CVS"
                | "node_modules"
                | ".next"
                | "dist"
                | "build"
                | ".cache"
                | "vendor"
                | "__pycache__"
                | ".turbo"
                | ".parcel-cache"
        )
}

pub(super) fn scan(root: &Path) -> Result<(Vec<PathBuf>, bool)> {
    let mut queue = VecDeque::from([(root.to_owned(), 0, Vec::new())]);
    let mut found = Vec::new();
    let mut seen = 0;
    while let Some((parent, depth, mut rules)) = queue.pop_front() {
        if found.len() >= LIMIT {
            return Ok((found, true));
        }
        if parent.resolved().ok().as_deref() != Some(&parent) {
            continue;
        }
        let entries = match fs::read_dir(&parent) {
            Ok(entries) => entries,
            Err(err) if depth == 0 => return Err(err.into()),
            Err(_) => continue,
        };
        if let Some(local) = Ignore::load(&parent)? {
            rules.push(local);
        }
        let mut dirs = Vec::new();
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if skip(&name, depth) {
                continue;
            }
            seen += 1;
            ensure!(
                seen <= 50_000,
                "このフォルダーは大きいため、範囲を絞ってください"
            );
            dirs.push(name);
        }
        dirs.sort_by_cached_key(|s| s.to_lowercase());
        for name in dirs {
            if found.len() >= LIMIT {
                return Ok((found, true));
            }
            let dir = parent.join(name);
            let ignored = rules
                .iter()
                .rev()
                .find_map(|r| r.decision(&dir))
                .unwrap_or(false);
            if (depth > 0 && ignored)
                || !dir.starts_with(root)
                || dir.resolved().ok().as_deref() != Some(&dir)
            {
                continue;
            }
            // A root-level repository remains selectable under a blanket /* rule.
            if admission::is_git(&dir) {
                found.push(dir);
            } else if !ignored && depth < DEPTH {
                queue.push_back((dir, depth + 1, rules.clone()));
            }
        }
    }
    Ok((found, false))
}
