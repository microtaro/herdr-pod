//! Text warnings for local package reviews. These routines only parse text.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
static KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?-u:\b)(?:sk-[a-zA-Z0-9_-]{8,}|sk-ant-[a-zA-Z0-9_-]{8,}|xox[abprse]-[a-zA-Z0-9_-]{8,}|xapp-[a-zA-Z0-9_-]{8,}|gh[opsu]_[a-zA-Z0-9_]{8,}|github_pat_[a-zA-Z0-9_]{8,}|AKIA[0-9A-Z]{12,}|AIza[a-zA-Z0-9_-]{20,}|tvly-[a-zA-Z0-9_-]{8,}|eyJ[a-zA-Z0-9_-]{10,}\.[a-zA-Z0-9_-]{10,}\.[a-zA-Z0-9_-]{5,})").unwrap()
});
static BEGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-----BEGIN [A-Z0-9 ]+-----").unwrap());
static END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"-----END [A-Z0-9 ]+-----").unwrap());
static SUB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:<\(|\$\(|\b(?:iex|invoke-expression)\s*\(+)\s*(?:curl|wget|irm|iwr|invoke-restmethod|invoke-webrequest)\b|\b(?:iex|invoke-expression)\s*\(+\s*new-object\b").unwrap()
});
static SEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\|\|?|&&|;").unwrap());
static WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)"[a-z]:[\\/][^"|&;]*"|\S+"#).unwrap());
fn secret_name(s: &str) -> bool {
    let mut decoded = Vec::new();
    let mut raw = s.as_bytes().iter().copied().peekable();
    while let Some(b) = raw.next() {
        if b == b'%' {
            let mut pair = raw.clone();
            if let Some(hi) = pair.next().and_then(|v| char::from(v).to_digit(16))
                && let Some(lo) = pair.next().and_then(|v| char::from(v).to_digit(16))
            {
                decoded.push((hi * 16 + lo) as u8);
                raw = pair;
                continue;
            }
        }
        decoded.push(if b == b'+' { b' ' } else { b });
    }
    let mut current = String::new();
    let mut lower = false;
    for ch in String::from_utf8_lossy(&decoded).chars() {
        if lower && ch.is_ascii_uppercase() {
            current.push(' ');
        }
        lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        current.push(ch.to_ascii_lowercase());
    }
    current
        .split(|c: char| c.is_whitespace() || "._-".contains(c))
        .any(|k| {
            matches!(
                k,
                "key"
                    | "apikey"
                    | "token"
                    | "secret"
                    | "password"
                    | "passwd"
                    | "pwd"
                    | "sig"
                    | "signature"
                    | "auth"
                    | "credential"
                    | "credentials"
            )
        })
}
fn query_secret(raw: &str) -> bool {
    raw.split_whitespace().any(|word| {
        let Some((scheme, rest)) = word.split_once("://") else {
            return false;
        };
        if scheme.is_empty() {
            return false;
        }
        let Some((_, query)) = rest.split_once('?') else {
            return false;
        };
        query
            .split('#')
            .next()
            .unwrap_or("")
            .split('&')
            .any(|param| {
                param
                    .split_once('=')
                    .is_some_and(|(k, v)| !v.is_empty() && secret_name(k))
            })
    })
}
fn separator(s: &str) -> bool {
    matches!(s, "|" | "||" | "&&" | ";")
}
fn starts(prev: Option<&&str>) -> bool {
    prev.is_none_or(|w| separator(w) || *w == "$")
}
fn name(w: &str) -> String {
    if w.starts_with('-') {
        return String::new();
    }
    let mut command = w
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if let Some((base, "exe" | "ps1" | "cmd" | "bat")) = command.rsplit_once('.') {
        command.truncate(base.len());
    }
    command
}
fn form_file(s: &str) -> bool {
    s.split_once('=')
        .is_some_and(|(_, s)| s.starts_with(['@', '<']))
}
fn uploads(w: &str, next: &str) -> bool {
    let (option, value) = if w.starts_with("--") {
        w.split_once('=').unwrap_or((w, next))
    } else {
        (w, next)
    };
    matches!(option, "-T" | "--upload-file")
        || matches!(
            option,
            "-d" | "--data"
                | "--data-binary"
                | "--data-raw"
                | "--data-urlencode"
                | "--data-ascii"
                | "--json"
        ) && value.starts_with('@')
        || matches!(option, "-F" | "--form") && form_file(value)
        || w.starts_with("-d@")
        || w.starts_with("-F") && form_file(w)
}
fn commands(line: &str) -> [bool; 3] {
    let input = SEP.replace_all(line, " $0 ");
    let mut words = vec![];
    for token in WORD.find_iter(&input).map(|v| v.as_str()) {
        let quoted = token.starts_with('"') && !starts(words.last());
        for part in token.split(|c: char| quoted && c.is_whitespace()) {
            let word = part
                .trim_start_matches(['"', '\'', '`', '('])
                .trim_end_matches(['"', '\'', '`', ')']);
            if !word.is_empty() {
                words.push(word);
            }
        }
    }
    let mut shell = SUB.is_match(line);
    let (mut admin, mut sends, mut fetch, mut curl) = (false, false, false, false);
    for (i, &word) in words.iter().enumerate() {
        let cmd = name(word);
        if cmd == "sudo" && i + 1 < words.len() && starts(words[..i].last()) {
            admin = true;
        }
        if matches!(
            cmd.as_str(),
            "curl" | "wget" | "irm" | "iwr" | "invoke-restmethod" | "invoke-webrequest"
        ) {
            fetch = true;
        }
        if word == "|" && fetch {
            let next = words[i + 1..]
                .iter()
                .map(|v| name(v))
                .find(|s| s != "sudo")
                .unwrap_or_default();
            shell |= matches!(
                next.as_str(),
                "sh" | "bash"
                    | "zsh"
                    | "dash"
                    | "ksh"
                    | "fish"
                    | "pwsh"
                    | "powershell"
                    | "cmd"
                    | "iex"
                    | "invoke-expression"
                    | "python"
                    | "python3"
                    | "node"
                    | "perl"
                    | "ruby"
            );
        }
        if separator(word) {
            curl = false
        } else if cmd == "curl" {
            curl = true
        } else if curl {
            sends |= uploads(word, words.get(i + 1).copied().unwrap_or(""));
        }
    }
    [shell, admin, sends]
}
pub(super) fn line_count(s: &str) -> usize {
    s.strip_suffix('\n').unwrap_or(s).split('\n').count()
}
pub(super) fn flags(text: &str) -> Vec<V> {
    let mut flags = vec![];
    let mut block = false;
    for (i, line) in text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .split('\n')
        .enumerate()
    {
        let opening = if block { None } else { BEGIN.find(line) };
        block |= opening.is_some();
        let secret = block || KEY.is_match(line) || query_secret(line);
        if block && END.is_match(opening.map_or(line, |s| &line[s.end()..])) {
            block = false;
        }
        let [shell, admin, sends] = commands(line);
        let hidden = line
            .chars()
            .any(|c| c != '\r' && c != '\t' && package::content::hidden(c));
        for (kind, found) in [
            ("secret", secret),
            ("pipe-to-shell", shell),
            ("sudo", admin),
            ("sends-file", sends),
            ("hidden-unicode", hidden),
        ] {
            if found {
                flags.push(json!({"kind":kind,"line":i+1}));
            }
        }
    }
    flags
}
pub(super) fn manifest(bot: &V) -> Vec<V> {
    fn inspect(v: &V, key: &str, out: &mut Vec<V>) {
        match v {
            V::Object(m) => {
                for (k, v) in m {
                    inspect(v, &format!("{key}.{k}"), out);
                }
            }
            V::Array(a) => {
                for (i, v) in a.iter().enumerate() {
                    inspect(v, &format!("{key}.{i}"), out);
                }
            }
            V::String(s) => {
                for mut item in flags(s) {
                    item["where"] = json!(format!("bot.json#{}", key.trim_start_matches('.')));
                    out.push(item);
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    inspect(bot, "", &mut out);
    out
}
