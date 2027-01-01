//! Owner CLI only. Keep clipboard bytes out of RPC, argv and the mod's output.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
mod codec;
mod convert;

const TEXT_LIMIT: usize = 16 * 1024 * 1024;
const IMAGE_LIMIT: usize = 18 * 1024 * 1024;
const PIXEL_LIMIT: u64 = 32 * 1024 * 1024;

// One STA data object for paths, labels and the image. No user-controlled script
// input. Request the original PNG first, then Windows' Bitmap conversion of DIB.
const READ: &str = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$source = [System.Windows.Forms.Clipboard]::GetDataObject()
$result = @{ paths = @(); text = ''; png = ''; issue = '' }
if ($null -ne $source) {
  if ($source.GetDataPresent('FileDrop', $false)) {
    $result.paths = @($source.GetData('FileDrop', $false))
    if ($result.paths.Count -gt 256) { $result.paths = @(); $result.issue = 'paths' }
  }
  if ($source.GetDataPresent('UnicodeText', $true)) {
    $result.text = [string]$source.GetData('UnicodeText', $true)
    if ([Text.Encoding]::UTF8.GetByteCount($result.text) -gt 16MB) {
      $result.text = ''; $result.longText = $true
    }
  }
  if (!$result.issue -and (!$result.paths.Count -or $result.text -or $result.longText)) {
    try {
      $stream = $source.GetData('PNG', $false)
      if ($stream -is [IO.MemoryStream]) {
        if ($stream.Length -gt 18MB) { $result.issue = 'size' }
        else { $result.png = [Convert]::ToBase64String($stream.ToArray()) }
      }
      if (!$result.png -and !$result.issue -and $source.GetDataPresent('Bitmap', $true)) {
        $bitmap = $source.GetData('Bitmap', $true)
        try {
          $result.png = Encode-Image $bitmap $false
          if (!$result.png) { $result.issue = 'size' }
        } finally { if ($bitmap) { $bitmap.Dispose() } }
      }
    } catch { $result.issue = 'image' }
  }
}
[Console]::Write((ConvertTo-Json -Compress -InputObject $result))
"#;

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn file_label(line: &str) -> String {
    let line = line.trim();
    if let Some(url) = line.strip_prefix("file://") {
        let Some((_, path)) = url.split_once('/') else {
            return line.to_owned();
        };
        let mut bytes = path.as_bytes().iter().copied();
        let mut decoded = Vec::new();
        while let Some(byte) = bytes.next() {
            if byte != b'%' {
                decoded.push(byte);
                continue;
            }
            let mut hex = || bytes.next().and_then(|b| (b as char).to_digit(16));
            let (Some(a), Some(b)) = (hex(), hex()) else {
                return line.to_owned();
            };
            decoded.push((a * 16 + b) as u8);
        }
        if let Ok(path) = String::from_utf8(decoded) {
            return basename(&path).to_owned();
        }
    }
    if line.starts_with('/')
        || matches!(
            line.as_bytes(),
            [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..]
        )
    {
        return basename(line).to_owned();
    }
    line.to_owned()
}

// Orca clipboardEventCopiedFilePaths and textOnlyLabelsCopiedFiles.
fn only_files(paths: &[String], body: &str) -> bool {
    if paths.is_empty() || paths.iter().any(String::is_empty) {
        return false;
    }
    if body.is_empty() {
        return true;
    }
    let mut names: Vec<_> = paths.iter().map(|s| basename(s)).collect();
    let mut labels: Vec<_> = body
        .trim()
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .take(paths.len() + 1)
        .map(file_label)
        .collect();
    names.sort_unstable();
    labels.sort_unstable();
    names == labels
}

fn checked_png(encoded: &str) -> Result<Vec<u8>> {
    ensure!(
        encoded.len() <= IMAGE_LIMIT / 3 * 4,
        "貼り付ける画像は18 MiBまでです。"
    );
    let data = STANDARD.decode(encoded).context("画像を読み取れません。")?;
    ensure!(
        data.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
            && data.len() >= 45
            && data.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
            && data.windows(4).any(|w| w == b"IDAT"),
        "PNG 画像が壊れています。"
    );
    let width = u32::from_be_bytes(data[16..20].try_into()?) as u64;
    let height = u32::from_be_bytes(data[20..24].try_into()?) as u64;
    ensure!(
        (1..=PIXEL_LIMIT).contains(&(width * height)),
        "貼り付ける画像の大きさを確認してください。"
    );
    Ok(data)
}

fn inert(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-')
}
fn allocated(name: &str) -> bool {
    let id = if let Some(id) = name
        .strip_suffix(".png")
        .or_else(|| name.strip_suffix(".part"))
    {
        id
    } else if let Some((id, base)) = name
        .strip_suffix(".jpg")
        .and_then(|name| name.split_once('-'))
    {
        if base.is_empty() || base.len() > 158 || !base.chars().all(inert) {
            return false;
        }
        id
    } else {
        return false;
    };
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
fn prepare_dir(dir: &Path) -> Result<()> {
    if let Err(error) = platform::private_dir(dir) {
        ensure!(
            error.kind() == io::ErrorKind::AlreadyExists && dir.symlink_metadata()?.is_dir(),
            "貼り付けの保存先を確認してください。"
        );
    }
    // Abandoned transfers can outlive the window. Never remove Explorer paths.
    for item in fs::read_dir(dir)?.flatten() {
        let lifetime = if item.file_name().to_string_lossy().ends_with(".part") {
            600
        } else {
            7 * 86400
        };
        if allocated(&item.file_name().to_string_lossy())
            && item.file_type().is_ok_and(|t| t.is_file())
            && item
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age >= Duration::from_secs(lifetime))
        {
            let _ = fs::remove_file(item.path());
        }
    }
    Ok(())
}
fn save(dir: &Path, data: &[u8], converted: Option<&Path>) -> Result<PathBuf> {
    let path = if let Some(path) = converted {
        let mut stem = String::new();
        for ch in path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .chars()
        {
            if stem.len() + ch.len_utf8() > 158 {
                break;
            }
            stem.push(if inert(ch) { ch } else { '_' });
        }
        if stem.is_empty() {
            stem.push_str("image");
        }
        dir.join(format!("{}-{stem}.jpg", uid()))
    } else {
        dir.join(format!("{}.png", uid()))
    };
    write_private(dir, path, data)
}

fn write_private(dir: &Path, path: PathBuf, data: &[u8]) -> Result<PathBuf> {
    prepare_dir(dir)?;
    let mut file = platform::private_file(&path, false)?;
    if let Err(error) = file.write_all(data) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    Ok(path)
}

fn paste(dir: &Path, value: &V) -> Result<V> {
    let paths: Vec<String> = serde_json::from_value(value["paths"].clone())?;
    let body = value.s("text");
    ensure!(
        value.s("issue") != "paths" && paths.len() <= 256,
        "一度に選択できるパスは256件までです。"
    );
    let oversized = value.yes("longText") || body.len() > TEXT_LIMIT;
    if !oversized && only_files(&paths, body) {
        ensure!(
            paths.iter().map(String::len).sum::<usize>() <= 256 * 1024
                && paths.iter().all(|p| !p.contains(char::is_control)
                    && (p.starts_with(r"\\")
                        || matches!(
                            p.as_bytes(),
                            [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..]
                        ))),
            "コピーしたファイルのパスを確認してください。"
        );
        return Ok(json!({"paths":paths}));
    }
    let body = if oversized { "" } else { body };
    let too_large = "貼り付けは16 MiBまでです。";
    if value.s("png").is_empty() && value.s("issue").is_empty() {
        ensure!(!oversized, "{too_large}");
        if !body.is_empty() {
            return Ok(json!({"paths":[],"text":body}));
        }
    }
    let image = || -> Result<PathBuf> {
        ensure!(
            value.s("issue") != "size",
            "貼り付ける画像は18 MiB、33,554,432画素までです。"
        );
        ensure!(
            value.s("issue").is_empty() && !value.s("png").is_empty(),
            "クリップボードに読み取れる画像やファイルがありません。"
        );
        save(dir, &checked_png(value.s("png"))?, None)
    };
    match image() {
        Ok(path) => {
            let mut output = json!({"paths":[path],"text":body,"temporary":path.file_name().and_then(|n|n.to_str())});
            if oversized {
                output["notice"] = json!(too_large)
            }
            Ok(output)
        }
        Err(error) if !body.is_empty() => {
            Ok(json!({"paths":[],"text":body,"notice":error.to_string()}))
        }
        Err(error) => Err(error),
    }
}

fn discard(dir: &Path, name: &str) -> Result<V> {
    ensure!(
        allocated(name) && dir.symlink_metadata()?.is_dir(),
        "貼り付けた画像を確認してください。"
    );
    match fs::remove_file(dir.join(name)) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(json!({"removed":true}))
}

// This mode is requested only by a focused Windows composer that already
// obtained the text from GPUI. Ordinary text needs neither an STA nor a
// PowerShell process. The sequence guards against mixing clipboard revisions.
#[cfg(windows)]
fn clipboard_formats() -> (u32, bool) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetClipboardSequenceNumber() -> u32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn RegisterClipboardFormatW(name: *const u16) -> u32;
    }
    let name = [80u16, 78, 71, 0]; // PNG
    // SAFETY: name is NUL-terminated, contains no user input and outlives
    // the registration. The other two calls take no pointers.
    unsafe {
        let sequence = GetClipboardSequenceNumber();
        let png = RegisterClipboardFormatW(name.as_ptr());
        let rich = [15, 2, 8, 17, png]
            .into_iter()
            .any(|f| f != 0 && IsClipboardFormatAvailable(f) != 0);
        (sequence, rich)
    }
}

#[cfg(any(windows, test))]
fn read_key(
    dir: &Path,
    probe: impl Fn() -> (u32, bool),
    read: impl FnOnce() -> Result<V>,
) -> Result<V> {
    let (before, rich) = probe();
    if !rich {
        return Ok(json!({"textOnly":true}));
    }
    let value = read()?;
    let (after, _) = probe();
    ensure!(
        before != 0 && before == after,
        "貼り付け中にクリップボードが変わりました"
    );
    page_text(dir, paste(dir, &value)?)
}

pub(super) fn run(args: &[String]) -> Result<V> {
    ensure!(
        env::var_os(arguments::SESSION_ENV).is_none(),
        "端末の所有者が操作してください"
    );
    let dir = platform::home()?.join(".herdr-pod-paste");
    ensure!(dir.is_absolute(), "保存先を確認してください。");
    match args {
        [] => page_text(&dir, paste(&dir, &codec::windows(None)?)?),
        #[cfg(windows)]
        [action] if action == "mixed" => read_key(&dir, clipboard_formats, || codec::windows(None)),
        [action, name, offset] if action == "text" => text_page(&dir, name, offset.parse()?),
        [action, path] if action == "convert" => {
            codec::convert_file(&dir, Path::new(path)).or_else(|_| Ok(json!({"issue":"failed"})))
        }
        [action, name] if action == "discard" => discard(&dir, name),
        _ => bail!("貼り付けの操作を確認してください。"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_snapshot() -> Result<()> {
        let dir = env::temp_dir().join(format!("pod-paste-{}", uid()));
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aLegAAAAASUVORK5CYII=";
        let mut payload = json!({"paths":[r"C:\tmp\one.png",r"D:\two files.txt"],"text":"file:///D:/two%20files.txt\r\none.png","png":png});
        assert_eq!(paste(&dir, &payload)?["paths"], payload["paths"]);
        assert!(!dir.exists());
        payload["text"] = json!("確認してください");
        let pasted = paste(&dir, &payload)?;
        assert_eq!(pasted["text"], payload["text"]);
        let path = Path::new(pasted["paths"][0].as_str().unwrap());
        assert_eq!(fs::read(path)?, STANDARD.decode(png)?);
        assert!(discard(&dir, "../user.png").is_err());
        assert!(path.is_file());
        discard(&dir, pasted.s("temporary"))?;
        assert!(!path.exists());
        payload["png"] = json!("");
        assert_eq!(
            paste(&dir, &payload)?,
            json!({"paths":[],"text":"確認してください"})
        );
        payload["paths"] = json!([]);
        assert_eq!(
            paste(&dir, &payload)?,
            json!({"paths":[],"text":"確認してください"})
        );
        assert!(!only_files(&["host".into()], "file://host"));
        payload["png"] = json!("broken");
        let retained = paste(&dir, &payload)?;
        assert_eq!(retained["text"], payload["text"]);
        assert!(retained["notice"].is_string());
        payload["text"] = json!("");
        assert!(paste(&dir, &payload).is_err());
        payload["paths"] = json!(vec![r"C:\a"; 257]);
        assert!(paste(&dir, &payload).is_err());
        payload["paths"] = json!(vec![r"C:\a"; 256]);
        assert_eq!(paste(&dir, &payload)?["paths"], payload["paths"]);
        payload["text"] = json!("a".repeat(TEXT_LIMIT + 1));
        assert!(paste(&dir, &payload).is_err());
        payload["png"] = json!(png);
        let kept = paste(&dir, &payload)?;
        assert_eq!(kept["text"], "");
        assert!(kept.s("notice").contains("16 MiB"));
        assert_eq!(kept["paths"].as_array().unwrap().len(), 1);
        discard(&dir, kept.s("temporary"))?;
        let mut bad = STANDARD.decode(png)?;
        bad[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(checked_png(&STANDARD.encode(&bad)).is_err());
        fs::remove_dir(dir)?;
        Ok(())
    }
}

// Herdr limits exec output to 8 MiB. For longer text, keep one snapshot and
// return bounded JSON pages without re-reading the live clipboard.
fn page_text(dir: &Path, mut payload: V) -> Result<V> {
    let text = payload.s("text");
    if text.len() <= 1024 * 1024 || serde_json::to_vec(&payload)?.len() <= 7 * 1024 * 1024 {
        return Ok(payload);
    }
    ensure!(text.len() <= TEXT_LIMIT, "貼り付けは16 MiBまでです。");
    let name = format!("{}.part", uid());
    let result = write_private(dir, dir.join(&name), text.as_bytes());
    let length = text.len();
    payload["text"] = json!("");
    if result.is_ok() {
        payload["textFile"] = json!(name);
        payload["textBytes"] = json!(length);
    } else {
        payload["notice"] = json!("貼り付ける本文を一時保存できませんでした。");
    }
    Ok(payload)
}

fn text_page(dir: &Path, name: &str, start: usize) -> Result<V> {
    use std::io::{Read, Seek, SeekFrom};
    ensure!(
        name.ends_with(".part") && allocated(name) && dir.symlink_metadata()?.is_dir(),
        "貼り付けの一時ファイルを確認してください。"
    );
    let mut file = platform::read_regular(&dir.join(name), true)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.len() <= TEXT_LIMIT as u64
            && (start as u64) < metadata.len()
            && metadata
                .modified()?
                .elapsed()
                .is_ok_and(|age| age < Duration::from_secs(600)),
        "貼り付けの時間が切れました。"
    );
    let len = metadata.len() as usize;
    file.seek(SeekFrom::Start(start as u64))?;
    let mut page = vec![0; (len - start).min(1024 * 1024)];
    file.read_exact(&mut page)?;
    let text = match std::str::from_utf8(&page) {
        Ok(s) => s,
        Err(e) if e.error_len().is_none() && e.valid_up_to() > 0 && start + page.len() < len => {
            std::str::from_utf8(&page[..e.valid_up_to()])?
        }
        Err(e) => return Err(e.into()),
    };
    Ok(json!({"text":text,"next":start+text.len()}))
}

#[cfg(test)]
#[test]
fn clipboard_large_text_pages_preserve_utf8_and_do_not_read_images() -> Result<()> {
    let dir = env::temp_dir().join(format!("pod-pasted-text-{}", uid()));
    let source = "あ".repeat(3 * 1024 * 1024);
    let payload = page_text(&dir, json!({"text":source,"paths":["unchanged.png"]}))?;
    assert_eq!(payload["paths"][0], "unchanged.png");
    assert_eq!(payload["text"], "");
    let name = payload.s("textFile");
    let mut text = String::new();
    while text.len() < source.len() {
        let page = text_page(&dir, name, text.len())?;
        assert!(serde_json::to_vec(&page)?.len() < 8 * 1024 * 1024);
        text.push_str(page.s("text"));
        assert_eq!(page.n("next") as usize, text.len());
    }
    assert_eq!(text, source);
    assert!(text_page(&dir, name, 1).is_err());
    assert!(text_page(&dir, &format!("../{name}"), 0).is_err());
    assert!(text_page(&dir, &format!("{}.png", uid()), 0).is_err());
    discard(&dir, name)?;
    assert!(text_page(&dir, name, 0).is_err());
    fs::remove_dir(dir)?;
    Ok(())
}

#[test]
fn mixed_paste_keeps_the_original_clipboard_generation() -> Result<()> {
    let dir = env::temp_dir().join(uid());
    assert!(read_key(&dir, || (8, false), || panic!("text only"))?.yes("textOnly"));
    let paths = json!({"paths":["C:\\test.txt"],"text":"test.txt"});
    assert_eq!(
        read_key(&dir, || (8, true), || Ok(paths.clone()))?["paths"],
        paths["paths"]
    );
    let n = std::cell::Cell::new(8);
    assert!(
        read_key(
            &dir,
            || (n.get(), true),
            || {
                n.set(9);
                Ok(paths)
            }
        )
        .is_err()
    );
    assert!(!dir.exists());
    Ok(())
}
