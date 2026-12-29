//! Local Orca BotPackageV1 transport. Only accept regular files from the
//! declared inventory. Never invoke an archive extractor on an untrusted path.
use super::*;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Read};
const TRANSPORT: &str = "dev.orca.bot-sharing/manifest.json";
const META: &str = "dev.orca.bot-sharing/bot.json";
const MAX: u64 = 40 * 1024 * 1024;

fn path_role(name: &str) -> Result<String> {
    ensure!(
        name.len() <= 4096
            && name.split('/').all(|x| !x.is_empty()
                && !x.starts_with('.')
                && !x.contains(['\\', ':'])
                && !x.contains(char::is_control)
                && !x.ends_with([' ', '.'])
                && x.len() <= 255),
        "不正なファイル名です"
    );
    let parts = name.split('/').collect::<Vec<_>>();
    Ok(match name {
        META => "manifest".into(),
        "SOUL.md" => "soul".into(),
        "avatar.png" => "avatar".into(),
        _ => match parts.as_slice() {
            ["skills", part, _, ..] if package::valid_part(part) => format!("skill:{part}"),
            ["memory", file] if file.strip_suffix(".md").is_some_and(package::valid_part) => {
                "memory".into()
            }
            _ => bail!("対象外のファイルです　{name}"),
        },
    })
}
fn describe(path: &str, executable: bool, data: &[u8]) -> Result<V> {
    let role = path_role(path)?;
    let sha = format!("{:x}", Sha256::digest(data));
    let text = std::str::from_utf8(data).ok().filter(|s| !s.contains('\0'));
    let identity = if !executable && let Some(s) = text {
        hash(
            &s.trim_start_matches('\u{feff}')
                .replace("\r\n", "\n")
                .replace('\r', "\n"),
        )
    } else {
        sha.clone()
    };
    if role == "avatar" {
        ensure!(
            package::avatar(data) && !executable,
            "画像を確認してください"
        );
    } else if !role.starts_with("skill:") {
        ensure!(text.is_some() && !executable, "テキストが必要です　{path}");
    } else if path == format!("skills/{}/SKILL.md", &role[6..]) {
        let body = text
            .unwrap_or_default()
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let mut lines = body.lines();
        let front = lines.next().is_some_and(|l| l.trim_end() == "---");
        let mut names = Vec::new();
        let mut closed = false;
        for line in lines {
            if line.trim_end() == "---" {
                closed = true;
                break;
            }
            if let Some(v) = line.strip_prefix("name:") {
                names.push(v.trim().trim_matches(['\'', '"']));
            }
        }
        ensure!(
            front && closed && names == [&role[6..]],
            "圧縮用の SKILL.md の冒頭にフォルダー名と同じ name が必要です　{path}"
        );
    }
    Ok(
        json!({"path":path,"size":data.len(),"executable":executable,"role":role,"classification":if text.is_some(){"text"}else{"binary"},"sha256":sha,"identitySha256":identity}),
    )
}
fn digest(files: &[V]) -> String {
    // JSON field order is part of this format.
    let entries=files.iter().map(|f|format!(r#"{{"path":{},"role":{},"executable":{},"classification":{},"identitySha256":{}}}"#,f["path"],f["role"],f["executable"],f["classification"],f["identitySha256"])).collect::<Vec<_>>();
    hash(&format!("[{}]", entries.join(",")))
}
fn validate(files: &[V], m: &V) -> Result<()> {
    let mut all = HashSet::new();
    let mut total = 0;
    let mut expected = HashSet::from(["manifest".into(), "soul".into()]);
    if m["avatar"]["image"] == "avatar.png" {
        expected.insert("avatar".into());
    }
    for s in m["skills"].as_array().context("スキルの一覧")? {
        expected.insert(format!("skills/{}/SKILL.md", s.s("name")));
    }
    for s in m["memory"].as_array().context("記憶の一覧")? {
        expected.insert(format!("memory/{}.md", s.s("topic")));
    }
    let mut prev = "";
    ensure!((2..=512).contains(&files.len()), "ファイル数が不正です");
    for f in files {
        let name = f.s("path");
        ensure!(
            prev.encode_utf16().cmp(name.encode_utf16()).is_lt() && all.insert(name.to_lowercase()),
            "順序または名前が重複しています"
        );
        prev = name;
        ensure!((0..=MAX as i64).contains(&f.n("size")), "容量が不正です");
        total += f.n("size");
        let role = path_role(name)?;
        if let Some(skill) = role.strip_prefix("skill:") {
            ensure!(
                m["skills"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s["name"] == skill),
                "未指定のスキルです"
            );
            expected.remove(name);
        } else {
            ensure!(
                expected.remove(if role == "memory" { name } else { &role }),
                "未指定の項目です"
            );
        }
    }
    ensure!(
        expected.is_empty() && total <= 32 * 1024 * 1024,
        "ファイル不足または容量超過です"
    );
    Ok(())
}
pub(crate) fn append(buf: &mut Vec<u8>, path: &str, exec: bool, bytes: &[u8], flag: u8) {
    let name = if path.len() > 100 {
        let text = format!(" path={path}\n");
        let mut n = text.len() + 1;
        while n != text.len() + n.to_string().len() {
            n = text.len() + n.to_string().len();
        }
        append(
            buf,
            "pax-header",
            false,
            format!("{n}{text}").as_bytes(),
            b'x',
        );
        "pax-file"
    } else {
        path
    };
    let mut block = [0u8; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    block[100..107].copy_from_slice(if exec { b"0000755" } else { b"0000644" });
    block[108..115].fill(b'0');
    block[116..123].fill(b'0');
    block[124..135].copy_from_slice(format!("{:011o}", bytes.len()).as_bytes());
    block[136..147].fill(b'0');
    block[148..156].fill(b' ');
    block[156] = flag;
    block[257..263].copy_from_slice(b"ustar\0");
    block[263..265].copy_from_slice(b"00");
    let sum: u32 = block.iter().map(|&b| b as u32).sum();
    block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    buf.extend_from_slice(&block);
    buf.extend_from_slice(bytes);
    buf.resize(buf.len().next_multiple_of(512), 0);
}
pub fn pack(dir: &Path, manifest: &V, contents: &V) -> Result<(PathBuf, V)> {
    reviewed(dir, manifest, contents, None)
}
pub fn reviewed(dir: &Path, manifest: &V, contents: &V, draft: Option<&V>) -> Result<(PathBuf, V)> {
    let mut names = vec![META, "SOUL.md"];
    if manifest["avatar"]["image"] == "avatar.png" {
        names.push("avatar.png");
    }
    names.extend(
        contents
            .as_object()
            .context("付属ファイル")?
            .keys()
            .map(String::as_str),
    );
    names.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut files = vec![];
    let mut tar = vec![];
    for name in names {
        let source = dir.join(name);
        let mode = platform::executable_file(&source, &source.symlink_metadata()?);
        let data = fs::read(&source)?;
        files.push(describe(name, mode, &data)?);
        append(&mut tar, name, mode, &data, b'0');
    }
    validate(&files, manifest)?;
    let package = uid();
    let t = schedule::local(now(), "UTC")?;
    let time = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec
    );
    let mut index = json!({"schemaVersion":1,"kind":"bot","packageId":package,"versionId":uid(),"name":format!("bot-{package}"),"displayName":manifest["name"],"description":manifest["purpose"],"createdAt":time,"files":files,"botDigest":digest(&files)});
    if let Some(prev) = draft {
        ensure!(
            prev["files"] == index["files"] && prev["botDigest"] == index["botDigest"],
            "確認した内容と異なります"
        );
        for key in ["packageId", "versionId", "name", "createdAt"] {
            index[key] = prev[key].clone();
        }
    }
    let mut first = vec![];
    append(
        &mut first,
        TRANSPORT,
        false,
        &serde_json::to_vec(&index)?,
        b'0',
    );
    let out = dir.with_extension("tar.gz");
    let dest = platform::private_file(&out, false)?;
    let mut child = platform::utility("gzip")?
        .args(["-nc"])
        .env_remove("GZIP")
        .stdin(Stdio::piped())
        .stdout(dest)
        .spawn()?;
    let mut input = child.stdin.take().unwrap();
    let result = input
        .write_all(&first)
        .and_then(|_| input.write_all(&tar))
        .and_then(|_| input.write_all(&[0; 1024]));
    drop(input);
    if !child.wait()?.success() || result.is_err() {
        let _ = fs::remove_file(&out);
        bail!("圧縮できませんでした")
    }
    Ok((out, index))
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn field(b: &[u8]) -> Result<&str> {
    let n = b.iter().position(|&a| a == 0).unwrap_or(b.len());
    ensure!(
        b[n..].iter().all(|&x| x == 0 || x == b' '),
        "ヘッダーが不正です"
    );
    Ok(std::str::from_utf8(&b[..n])?)
}
fn octal(b: &[u8]) -> Result<usize> {
    Ok(usize::from_str_radix(field(b)?.trim(), 8)?)
}
fn entry<'a>(tar: &mut &'a [u8]) -> Result<(String, bool, &'a [u8])> {
    let mut pax = None;
    loop {
        ensure!(tar.len() >= 512, "ヘッダーがありません");
        let (h, rest) = tar.split_at(512);
        let sum: usize = h
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    b as usize
                }
            })
            .sum();
        ensure!(
            &h[257..263] == b"ustar\0" && sum == octal(&h[148..156])?,
            "ヘッダーが破損しています"
        );
        let len = octal(&h[124..136])?;
        ensure!(
            len <= MAX as usize && rest.len() >= len.next_multiple_of(512),
            "容量が不正です"
        );
        let data = &rest[..len];
        *tar = &rest[len.next_multiple_of(512)..];
        let name = field(&h[..100])?;
        let prefix = field(&h[345..500])?;
        if h[156] == b'x' && pax.is_none() && len <= 4200 {
            let body = std::str::from_utf8(data)?;
            let path = body
                .strip_prefix(&format!("{len} path="))
                .and_then(|s| s.strip_suffix('\n'))
                .context("pax のパスが不正です")?;
            pax = Some(path.to_owned());
            continue;
        }
        ensure!(
            h[156] == b'0' && h[157..257].iter().all(|&b| b == 0),
            "通常ファイル以外は取り込めません"
        );
        let full = pax.unwrap_or_else(|| {
            if prefix.is_empty() {
                name.to_owned()
            } else {
                format!("{prefix}/{name}")
            }
        });
        return Ok((full, octal(&h[100..108])? & 0o111 != 0, data));
    }
}
pub fn read(file: &Path) -> Result<V> {
    ensure!(
        file.is_absolute() && file.resolved()? == file && file.metadata()?.len() <= MAX,
        "圧縮ファイルの場所とサイズを確認してください"
    );
    let mut gzip = platform::utility("gzip")?
        .env_remove("GZIP")
        .arg("-dc")
        .stdin(platform::read_regular(file, false)?)
        .stdout(Stdio::piped())
        .spawn()?;
    let mut bytes = vec![];
    let n = gzip
        .stdout
        .take()
        .unwrap()
        .take(MAX + 1)
        .read_to_end(&mut bytes);
    let ok = gzip.wait()?.success();
    ensure!(n? <= MAX as usize && ok, "解凍できませんでした");
    read_tar(&bytes)
}
fn read_tar(mut tar: &[u8]) -> Result<V> {
    let (name, exec, data) = entry(&mut tar)?;
    ensure!(
        name == TRANSPORT && !exec && data.len() <= 1024 * 1024,
        "目録を確認してください"
    );
    let index: V = serde_json::from_slice(data)?;
    let files = index["files"].as_array().context("ファイル一覧")?;
    ensure!(
        index["schemaVersion"] == 1
            && index["kind"] == "bot"
            && files.len() <= 512
            && index["botDigest"] == digest(files),
        "目録が不正です"
    );
    let dir = env::temp_dir().join(format!("herdr-bot-import-{}", uid()));
    platform::private_dir(&dir)?;
    let guard = Scratch(dir);
    let base = &guard.0;
    for record in files {
        let (name, exec, data) = entry(&mut tar)?;
        ensure!(
            describe(&name, exec, data)? == *record,
            "内容が一致しません　{name}"
        );
        let path = base.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut out = platform::private_file(&path, exec)?;
        out.write_all(data)?;
    }
    ensure!(
        tar.len() >= 1024 && tar.len().is_multiple_of(512) && tar.iter().all(|&n| n == 0),
        "余分なデータがあります"
    );
    let m: V = serde_json::from_slice(&fs::read(base.join(META))?)?;
    validate(files, &m)?;
    let mut preview = package::preview(base)?;
    preview["botDigest"] = index["botDigest"].clone();
    Ok(preview)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_path_or_link() {
        for name in [
            "/bad",
            "skills/weekly/../bad",
            "skills/weekly/D:",
            "skills/weekly/\\bad",
            "skills/weekly/.env",
            "memory/a/b",
        ] {
            assert!(path_role(name).is_err());
        }
        let mut tar = vec![];
        append(&mut tar, TRANSPORT, false, b"{}", b'2');
        assert!(entry(&mut tar.as_slice()).is_err());
        let path = format!("skills/weekly/{}.bin", "x".repeat(140));
        tar.clear();
        append(&mut tar, &path, true, b"ok", b'0');
        assert_eq!(
            entry(&mut tar.as_slice()).unwrap(),
            (path, true, b"ok".as_slice())
        );
        tar[2] ^= 1;
        assert!(entry(&mut tar.as_slice()).is_err());
    }
}
