//! Keep all file admission and size decisions in Rust. The local image
//! codec supplies the original dimensions and each encoded byte count.
use super::*;

pub(super) const SOURCE_MAX: usize = 64 * 1024 * 1024;
pub(super) const JPEG_MAX: usize = 5 * 1024 * 1024 / 4 * 3;
const DECODE_PIXELS: u64 = 64_000_000;
const ATTEMPTS: u8 = 6;

#[derive(Debug, PartialEq)]
pub(super) enum Format {
    Heif,
    Tiff(u16),
    Pages,
}

fn tiff(data: &[u8]) -> Option<Format> {
    let little = data.starts_with(b"II");
    let short = |i: usize| -> Option<u16> {
        let bytes = data.get(i..i + 2)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(bytes)
        } else {
            u16::from_be_bytes(bytes)
        })
    };
    let long = |i: usize| -> Option<u32> {
        let bytes = data.get(i..i + 4)?.try_into().ok()?;
        Some(if little {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        })
    };
    let start = long(4)? as usize;
    let count = short(start)? as usize;
    let end = start + 2 + count * 12;
    let more = long(end)? != 0;
    let mut compression = 1;
    let mut orientation = 1;
    let (mut width, mut height) = (0u64, 0u64);
    for entry in (start + 2..end).step_by(12) {
        let tag = short(entry)?;
        let kind = short(entry + 2)?;
        let unit = [0u64, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8, 4]
            .get(kind as usize)
            .copied()
            .unwrap_or(1);
        let len = long(entry + 4)? as u64 * unit;
        let field = long(entry + 8)?;
        if len > 4 && field as u64 + len > data.len() as u64 {
            return None;
        }
        let value = if kind == 3 {
            short(entry + 8)? as u32
        } else {
            field
        };
        match tag {
            256 => width = value as u64,
            257 => height = value as u64,
            259 => compression = value,
            274 if (2..=8).contains(&value) => orientation = value as u16,
            _ => {}
        }
    }
    if !matches!(compression, 1..=8 | 32773 | 32946) {
        return None;
    }
    if more {
        return Some(Format::Pages);
    }
    (1..=DECODE_PIXELS)
        .contains(&(width * height))
        .then_some(Format::Tiff(orientation))
}

// Walk one ISO box level. Validate the entire level, including trailing boxes.
fn boxes<'a>(mut bytes: &'a [u8], kind: &[u8; 4], mut visit: impl FnMut(&'a [u8])) -> Option<()> {
    for _ in 0..=4096 {
        if bytes.is_empty() {
            return Some(());
        }
        let n = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
        let (header, size) = match n {
            0 => (8, bytes.len()),
            1 => (
                16,
                usize::try_from(u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?)).ok()?,
            ),
            _ => (8, n as usize),
        };
        let payload = bytes.get(header..size)?;
        if bytes.get(4..8)? == kind {
            visit(payload);
        }
        bytes = bytes.get(size..)?;
    }
    bytes.is_empty().then_some(())
}
fn child<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut first = None;
    boxes(data, name, |payload| {
        if first.is_none() {
            first = Some(payload);
        }
    })?;
    first
}
pub(super) fn inspect(data: &[u8]) -> Option<Format> {
    if data.len() > SOURCE_MAX {
        return None;
    }
    if data.starts_with(b"II*\0") || data.starts_with(b"MM\0*") {
        return tiff(data);
    }
    if data.get(4..8)? != b"ftyp"
        || !matches!(
            data.get(8..12)?,
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"mif1" | b"msf1"
        )
    {
        return None;
    }
    let meta = child(data, b"meta")?;
    let properties = child(child(meta.get(4..)?, b"iprp")?, b"ipco")?;
    let mut max = 0;
    boxes(properties, b"ispe", |payload| {
        if payload.len() >= 12 {
            let width = u32::from_be_bytes(payload[4..8].try_into().unwrap()) as u64;
            let height = u32::from_be_bytes(payload[8..12].try_into().unwrap()) as u64;
            max = max.max(width * height);
        }
    })?;
    (1..=DECODE_PIXELS).contains(&max).then_some(Format::Heif)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Size(u32, u32);

impl Size {
    fn scaled(self, ratio: f64, round: bool) -> Self {
        let resize = |n: u32| {
            let v = n as f64 * ratio;
            (if round { v.round() } else { v.floor() }).max(1.0) as u32
        };
        Self(resize(self.0), resize(self.1))
    }
    fn initial(self, jpeg: bool) -> Result<Self> {
        let pixels = self.0 as u64 * self.1 as u64;
        ensure!(
            pixels > 0 && (!jpeg || pixels <= DECODE_PIXELS),
            "画像のサイズを確認してください。"
        );
        let longest = self.0.max(self.1);
        if jpeg && longest > 2000 {
            return Ok(self.scaled(2000.0 / longest as f64, true));
        }
        if pixels > PIXEL_LIMIT {
            return Ok(self.scaled((PIXEL_LIMIT as f64 / pixels as f64).sqrt(), false));
        }
        Ok(self)
    }
}

// The codec holds one decoded image. Ask for successively smaller resamples
// of the original, never of a lossy intermediate JPEG.
pub(super) fn exchange(mut read: impl BufRead, mut write: impl Write, jpeg: bool) -> Result<V> {
    let max = if jpeg { JPEG_MAX } else { IMAGE_LIMIT };
    let mut size = None;
    let mut attempts = 0;
    loop {
        let mut line = String::new();
        ensure!(read.read_line(&mut line)? > 0, "画像を読み取れません。");
        let line = line.trim();
        let next = if let Some(pair) = line.strip_prefix("@size ") {
            ensure!(size.is_none(), "変換処理が重複しています。");
            let (w, h) = pair
                .split_once(' ')
                .context("画像の寸法を確認してください。")?;
            Size(w.parse()?, h.parse()?).initial(jpeg)?
        } else if let Some(count) = line.strip_prefix("@bytes ") {
            let current: Size = size.context("元画像の寸法を確認してください。")?;
            let bytes = count.parse::<usize>()?;
            ensure!(bytes > 0, "画像を読み取れません。");
            if bytes <= max {
                writeln!(write, "ok")?;
                write.flush()?;
                let mut result = String::new();
                read.read_line(&mut result)?;
                return Ok(serde_json::from_str(&result)?);
            }
            let smaller = current.scaled(0.9 * (max as f64 / bytes as f64).sqrt(), false);
            if smaller == current || attempts >= ATTEMPTS {
                writeln!(write, "stop")?;
                write.flush()?;
                let mut result = String::new();
                read.read_line(&mut result)?;
                return Ok(serde_json::from_str(&result)?);
            }
            smaller
        } else {
            return Ok(serde_json::from_str(line)?);
        };
        attempts += 1;
        writeln!(write, "{},{}", next.0, next.1)?;
        write.flush()?;
        size = Some(next);
    }
}

pub(super) fn convert(
    dir: &Path,
    path: &Path,
    source: Vec<u8>,
    encode: impl FnOnce(Vec<u8>, u16) -> Result<V>,
) -> Result<V> {
    let orientation = match inspect(&source).context("対応できない画像です。")? {
        Format::Pages => return Ok(json!({"issue":"pages"})),
        Format::Tiff(orientation) => orientation,
        Format::Heif => 0,
    };
    let result = encode(source, orientation)?;
    let encoded = result.s("jpeg");
    ensure!(encoded.len() <= JPEG_MAX / 3 * 4, "画像が大きすぎます。");
    let jpeg = STANDARD.decode(encoded)?;
    ensure!(
        jpeg.starts_with(&[0xff, 0xd8, 0xff]) && jpeg.ends_with(&[0xff, 0xd9]),
        "JPEG への変換に失敗しました。"
    );
    let file = save(dir, &jpeg, Some(path))?;
    Ok(json!({"path":file,"temporary":file.file_name().and_then(|name|name.to_str())}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_paste_and_jpeg_from_the_original() -> Result<()> {
        assert_eq!(Size(16384, 8192).initial(false)?, Size(8192, 4096));
        assert_eq!(Size(4000, 1001).initial(true)?, Size(2000, 501));
        assert_eq!(Size(1, 5000).initial(true)?, Size(1, 2000));
        assert!(Size(10000, 10000).initial(true).is_err());
        assert!(Size(0, 1).initial(false).is_err());
        for (jpeg, max) in [(true, JPEG_MAX), (false, IMAGE_LIMIT)] {
            let input = format!(
                "@size 100 20\n@bytes {}\n@bytes {}\n{{\"ok\":true}}",
                max * 4,
                max
            );
            let mut reply = Vec::new();
            assert!(exchange(input.as_bytes(), &mut reply, jpeg)?.yes("ok"));
            assert_eq!(reply, b"100,20\n45,9\nok\n");
            let large = format!("@bytes {}\n", max + 1).repeat(6);
            let input = format!("@size 100 100\n{large}{{\"issue\":\"size\"}}");
            let mut reply = Vec::new();
            assert_eq!(
                exchange(input.as_bytes(), &mut reply, jpeg)?["issue"],
                "size"
            );
            assert_eq!(String::from_utf8(reply)?.lines().count(), 7);
        }
        Ok(())
    }
    #[test]
    fn convertible_containers_check_size_pages_and_orientation() {
        let mut file = b"II*\0\x08\0\0\0\x04\0".to_vec();
        for (tag, value) in [(256u16, 100u16), (257, 50), (259, 5), (274, 6)] {
            file.extend(tag.to_le_bytes());
            file.extend([3, 0, 1, 0, 0, 0]);
            file.extend(value.to_le_bytes());
            file.extend([0, 0]);
        }
        file.extend([0; 4]);
        assert_eq!(inspect(&file), Some(Format::Tiff(6)));
        let dir = env::temp_dir().join(format!("pod-convert-{}", uid()));
        let path = Path::new("休暇#1.tiff");
        let generated = convert(&dir, path, file.clone(), |_, angle| {
            assert_eq!(angle, 6);
            Ok(json!({"jpeg":STANDARD.encode([0xff,0xd8,0xff,1,0xff,0xd9])}))
        })
        .unwrap();
        let name = generated.s("temporary");
        assert!(name.ends_with("-休暇_1.jpg"));
        assert_eq!(
            fs::read(dir.join(name)).unwrap(),
            [0xff, 0xd8, 0xff, 1, 0xff, 0xd9]
        );
        assert!(discard(&dir, &format!("{}/../evil.jpg", uid())).is_err());
        discard(&dir, name).unwrap();
        assert!(
            convert(&dir, path, file.clone(), |_, _| Ok(
                json!({"jpeg":"aGVsbG8="})
            ))
            .is_err()
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(&dir).unwrap();
        file[58] = 3;
        assert_eq!(
            convert(&dir, path, file.clone(), |_, _| panic!()).unwrap()["issue"],
            "pages"
        );
        assert_eq!(inspect(&file), Some(Format::Pages));
        file[42] = 9;
        assert_eq!(inspect(&file), None);
        file[42] = 5;
        file[14] = 100;
        assert_eq!(inspect(&file), None);
        fn atom(key: &[u8], content: &[u8]) -> Vec<u8> {
            [
                ((content.len() + 8) as u32).to_be_bytes().as_slice(),
                key,
                content,
            ]
            .concat()
        }
        let heif = |w: u32| {
            let dimensions = [0u32.to_be_bytes(), w.to_be_bytes(), 4000u32.to_be_bytes()].concat();
            let image = atom(b"iprp", &atom(b"ipco", &atom(b"ispe", &dimensions)));
            [
                atom(b"ftyp", b"heic"),
                atom(b"meta", &[&[0u8; 4][..], &image].concat()),
            ]
            .concat()
        };
        assert_eq!(inspect(&heif(3000)), Some(Format::Heif));
        assert_eq!(inspect(&heif(20000)), None);
        assert_eq!(inspect(&heif(3000)[..49]), None);
        let empty = atom(b"free", b"");
        assert!(boxes(&empty.repeat(4097), b"free", |_| {}).is_some());
        assert!(boxes(&empty.repeat(4098), b"free", |_| {}).is_none());
    }
}
