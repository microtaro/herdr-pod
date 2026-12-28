//! The reviewed bot package is a collection of documents. Project and agent settings stay local.
use super::*;
use std::collections::HashSet;

pub(crate) fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{feff}')
}
pub fn clean(s: &str) -> String {
    s.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .map(|c| {
            if !matches!(c, '\n' | '\t') && hidden(c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}
fn document(rel: &str) -> bool {
    let x = rel.to_ascii_lowercase();
    let leaf = x.rsplit('/').next().unwrap_or("");
    !x.starts_with("agents/")
        && !x.split('/').any(|p| p.starts_with('.'))
        && !matches!(leaf, "claude.md" | "agents.md" | "gemini.md")
        && [".md", ".markdown", ".txt"]
            .iter()
            .any(|ext| leaf.ends_with(ext))
}
// Restrict YAML input to a flat name and description, including folded/literal text.
// Never copy unparsed front matter, aliases, tags, interpolated keys or nested agent settings.
fn scalar(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.starts_with('"') {
        let mut de = serde_json::Deserializer::from_str(s).into_iter::<String>();
        let out = de.next()?.ok()?;
        let tail = &s[de.byte_offset()..];
        return (tail.is_empty() || tail.starts_with(" #")).then_some(out);
    }
    if let Some(q) = s.strip_prefix('\'') {
        let mut chars = q.chars().peekable();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    let tail: String = chars.collect();
                    return (tail.is_empty() || tail.starts_with(" #")).then_some(out);
                }
            }
            out.push(c);
        }
        return None;
    }
    let s = s.split_once(" #").map_or(s, |(a, _)| a.trim_end());
    if s.starts_with(['[', '{', '!', '*', '&', '%', '@', '#'])
        || s.contains(": ")
        || s.is_empty()
        || matches!(
            s.to_ascii_lowercase().as_str(),
            "null" | "~" | "true" | "false"
        )
        || s.parse::<f64>().is_ok()
    {
        return None;
    }
    Some(s.into())
}
fn quote(s: &str) -> String {
    if scalar(s).as_deref() != Some(s)
        || s.starts_with([',', '|', '>', '`'])
        || matches!(s, "-" | "?" | ":")
        || s.starts_with("- ")
        || s.starts_with("? ")
        || s.ends_with(':')
    {
        serde_json::to_string(s).unwrap()
    } else {
        s.to_owned()
    }
}
fn skill(name: &str, text: &str) -> Option<(String, Vec<String>, String)> {
    let mut it = text.split_inclusive('\n');
    if it.next()?.trim_end() != "---" {
        return None;
    }
    let mut header = Vec::new();
    loop {
        let line = it.next()?.trim_end();
        if line == "---" {
            break;
        }
        header.push(line);
    }
    let mut seen = HashSet::new();
    let mut dropped = Vec::new();
    let mut description = String::new();
    let mut i = 0;
    while i < header.len() {
        let line = header[i];
        i += 1;
        if line.is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            return None;
        }
        let (key, raw) = line.split_once(':')?;
        let key = key.trim_end();
        if !key
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
            || key.is_empty()
            || !seen.insert(key)
        {
            return None;
        }
        let mut next = i;
        while next < header.len()
            && (header[next].is_empty()
                || header[next].starts_with(' ')
                || header[next].starts_with("- "))
        {
            next += 1
        }
        let raw = raw.trim();
        match key {
            "name" if scalar(raw)?.as_str() == name => {}
            "name" => return None,
            "description" => {
                let block = matches!(raw, "|" | ">" | "|-" | ">-" | "|+" | ">+");
                let mut words = if block { String::new() } else { scalar(raw)? };
                for line in &header[i..next] {
                    if !words.is_empty() {
                        words.push(' ');
                    }
                    words.push_str(line.trim());
                }
                if block && !raw.ends_with('-') && !words.is_empty() {
                    words.push(' ');
                }
                let mut space = false;
                description = String::new();
                for c in clean(&words).chars() {
                    if c.is_whitespace() {
                        if !space {
                            description.push(' ');
                        }
                        space = true;
                    } else {
                        description.push(c);
                        space = false;
                    }
                }
            }
            _ => dropped.push(format!("{key} in {name}")),
        }
        i = next;
    }
    if !seen.contains("name") {
        return None;
    }
    let mut body = format!("---\nname: {}\n", quote(name));
    if !description.is_empty() {
        body.push_str(&format!("description: {}\n", quote(&description)));
    }
    body.push_str("---\n");
    body.extend(it);
    Some((body, dropped, description))
}

#[derive(Default)]
pub struct Changes {
    pub removed: Vec<String>,
    pub rewritten: Vec<String>,
    pub descriptions: BTreeMap<String, String>,
}
fn file_text(value: &V) -> Option<String> {
    value
        .as_str()
        .or(value["text"].as_str())
        .filter(|s| !s.contains('\0'))
        .map(clean)
}
pub fn select(files: &mut BTreeMap<String, V>) -> Changes {
    let input = std::mem::take(files);
    let mut changes = Changes::default();
    for (path, value) in &input {
        if let Some(name) = path
            .strip_prefix("skills/")
            .and_then(|s| s.strip_suffix("/SKILL.md"))
            && !name.contains('/')
        {
            if let Some((md, dropped, description)) = file_text(value).and_then(|s| skill(name, &s))
            {
                if value.as_str() != Some(md.as_str()) {
                    changes.rewritten.push(path.clone())
                }
                changes.removed.extend(dropped);
                changes.descriptions.insert(name.to_owned(), description);
                files.insert(path.clone(), json!(md));
            } else {
                changes
                    .removed
                    .push(format!("{name} (its SKILL.md can't be read safely)"));
            }
        }
    }
    for (path, value) in input {
        if let Some((name, rel)) = path.strip_prefix("skills/").and_then(|s| s.split_once('/')) {
            if rel == "SKILL.md" || !changes.descriptions.contains_key(name) {
                continue;
            }
            if document(rel)
                && let Some(s) = file_text(&value)
            {
                files.insert(path, json!(s));
            } else {
                changes.removed.push(format!("{rel} in {name}"));
            }
        } else if path.starts_with("memory/") {
            if let Some(s) = file_text(&value) {
                files.insert(path, json!(s));
            } else {
                changes.removed.push(path);
            }
        }
    }
    changes
}
pub fn png(data: &[u8]) -> Option<Vec<u8>> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let mut out = data[..8].to_vec();
    let mut chunks = &data[8..];
    while chunks.len() >= 12 {
        let n = u32::from_be_bytes(chunks[..4].try_into().ok()?) as usize;
        let chunk = chunks.get(..n.checked_add(12)?)?;
        let kind = &chunk[4..8];
        if matches!(
            kind,
            b"IHDR" | b"PLTE" | b"tRNS" | b"gAMA" | b"sRGB" | b"IDAT" | b"IEND"
        ) {
            out.extend_from_slice(chunk);
        }
        if kind == b"IEND" {
            return Some(out);
        }
        chunks = &chunks[chunk.len()..];
    }
    None
}

pub fn review(preview: &mut V) -> Result<()> {
    if !preview.yes("package") {
        return Ok(());
    }
    let mut files: BTreeMap<String, V> = serde_json::from_value(preview["contents"].take())?;
    let changes = select(&mut files);
    preview["role"] = json!(clean(preview.s("role")));
    if preview["setupNote"].is_string() {
        preview["setupNote"] = json!(clean(preview.s("setupNote")));
    }
    if let Some(jobs) = preview["jobs"].as_array_mut() {
        for job in jobs {
            for k in ["title", "prompt"] {
                job[k] = json!(clean(job.s(k)));
            }
        }
    }
    if let Some(s) = preview["avatarPng"].as_str() {
        preview["avatarPng"] = json!(png(&STANDARD.decode(s)?).map(|bytes| STANDARD.encode(bytes)));
    }
    preview["notIncluded"] = json!(changes.removed);
    preview["rewritten"] = json!(changes.rewritten);
    preview["contents"] = json!(files);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reviewed_skill() {
        let (s,omitted,_)=skill("note","---\nname: note\nhooks:\n  test: never\ndescription: >-\n  line one\n  line two\n---\n# body").unwrap();
        assert_eq!(
            s,
            "---\nname: note\ndescription: line one line two\n---\n# body"
        );
        assert_eq!(omitted, vec!["hooks in note"]);
        for bad in [
            "name: note\nname: note",
            "name: another",
            "name: note\ndescription: *other",
            "name: note\ndescription: [one]",
        ] {
            assert!(skill("note", &format!("---\n{bad}\n---\n")).is_none());
        }
        assert_eq!(clean("業\u{200b}務\r\n実行"), "業 務\n実行");
    }
    #[test]
    fn shared_png() {
        let mut png_data = b"\x89PNG\r\n\x1a\n".to_vec();
        for name in [b"IHDR", b"tEXt", b"eXIf", b"IDAT", b"IEND"] {
            png_data.extend_from_slice(&[0; 4]);
            png_data.extend_from_slice(name);
            png_data.extend_from_slice(&[0; 4]);
        }
        let drawing = png(&png_data).unwrap();
        assert_eq!(drawing.len(), 8 + 12 * 3);
        assert!(!drawing.windows(4).any(|b| b == b"eXIf"));
        assert!(png(&png_data[..png_data.len() - 1]).is_none());
    }
}
