// Read dimensions before exposing a local file to the desktop image loader.
// The portrait cache remains content-addressed and retains the original bytes.
use super::*;
use std::io::Read;

const LIMIT: u64 = 10 * 1024 * 1024;

fn be32(buf: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        buf.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn le16(buf: &[u8], offset: usize) -> Option<u32> {
    Some(u16::from_le_bytes(buf.get(offset..offset + 2)?.try_into().ok()?) as u32)
}

fn jpeg(buf: &[u8]) -> Option<(u32, u32)> {
    let mut pos = 2;
    while buf.get(pos) == Some(&0xff) {
        while buf.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let code = *buf.get(pos)?;
        pos += 1;
        if matches!(code, 0xda | 0xd9) {
            break;
        }
        if matches!(code, 0xd0..=0xd7 | 0x01) {
            continue;
        }
        let length = u16::from_be_bytes(buf.get(pos..pos + 2)?.try_into().ok()?) as usize;
        if length < 2 {
            return None;
        }
        let block = buf.get(pos..pos + length)?;
        if matches!(code, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            return Some((
                u16::from_be_bytes(block.get(5..7)?.try_into().ok()?) as u32,
                u16::from_be_bytes(block.get(3..5)?.try_into().ok()?) as u32,
            ));
        }
        pos += length;
    }
    None
}

fn dimensions(buf: &[u8]) -> Option<(u32, u32)> {
    match image_type(buf).ok()? {
        "png" if buf.get(12..16)? == b"IHDR" && buf.ends_with(b"IEND\xaeB\x60\x82") => {
            Some((be32(buf, 16)?, be32(buf, 20)?))
        }
        "jpg" => jpeg(buf),
        "gif" if buf.len() > 13 => Some((le16(buf, 6)?, le16(buf, 8)?)),
        "webp" => match buf.get(12..16)? {
            b"VP8X" => Some((
                1 + le16(buf, 24)? + ((*buf.get(26)? as u32) << 16),
                1 + le16(buf, 27)? + ((*buf.get(29)? as u32) << 16),
            )),
            b"VP8L" if *buf.get(20)? == 0x2f => {
                let packed = u32::from_le_bytes(buf.get(21..25)?.try_into().ok()?);
                Some((1 + (packed & 0x3fff), 1 + ((packed >> 14) & 0x3fff)))
            }
            b"VP8 " if buf.get(23..26)? == [0x9d, 0x01, 0x2a] => {
                Some((le16(buf, 26)? & 0x3fff, le16(buf, 28)? & 0x3fff))
            }
            _ => None,
        },
        _ => None,
    }
}

fn embedded_png(buf: &[u8]) -> Option<&[u8]> {
    let mut pos = 8;
    let mut largest = None;
    let mut best = 0;
    while pos < buf.len() {
        let length = be32(buf, pos + 4)? as usize;
        if length < 8 {
            return None;
        }
        let end = pos.checked_add(length)?;
        let image = buf.get(pos + 8..end)?;
        if image.starts_with(b"\x89PNG")
            && let Some((w, h)) = dimensions(image)
            && w.min(h) > best
        {
            largest = Some(image);
            best = w.min(h);
        }
        pos = end;
    }
    largest
}

pub(super) fn prepare(p: &V, path: &Path) -> Result<V> {
    ensure!(
        path.is_absolute() && path.resolved()? == path,
        "実際の画像ファイルを指定してください"
    );
    let file = platform::read_regular(path, false)?;
    let length = file.metadata()?.len();
    ensure!(length <= LIMIT, "10 MiB 以下の画像を指定してください");
    let mut data = Vec::with_capacity(length as usize);
    file.take(LIMIT + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 == length,
        "読み込み中に画像が変更されました"
    );
    if p.yes("folderIcon") {
        ensure!(matches!(image_type(&data)?, "jpg" | "png" | "webp"),"PNG・JPEG・WebP の画像を選んでください");
    }
    let image = if data.starts_with(b"icns") {
        embedded_png(&data).context("ICNS に利用できる PNG がありません")?
    } else {
        &data
    };
    let (width, height) =
        dimensions(image).context("PNG・JPEG・GIF・WebP の画像を指定してください")?;
    ensure!(
        width.min(height) >= if p.yes("folderIcon") { 1 } else { 128 },
        "画像の短辺は128ピクセル以上必要です"
    );
    ensure!(
        (width as u64) * (height as u64) <= 64 * 1024 * 1024,
        "画素数の少ない画像を選んでください"
    );
    Ok(json!({"portrait":store_portrait(p,image)?,"width":width,"height":height}))
}

#[test]
fn profile_picture_checks_dimensions_and_embedded_icons() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&512u32.to_be_bytes());
    png.extend_from_slice(&128u32.to_be_bytes());
    png.extend_from_slice(b"IEND\xaeB\x60\x82");
    assert_eq!(dimensions(&png), Some((512, 128)));
    let mut icns = b"icns\0\0\0\0ic09".to_vec();
    icns.extend_from_slice(&((png.len() + 8) as u32).to_be_bytes());
    icns.extend_from_slice(&png);
    assert_eq!(embedded_png(&icns), Some(png.as_slice()));
    icns.pop();
    assert_eq!(embedded_png(&icns), None);
    assert_eq!(
        dimensions(b"GIF89a\xff\x00\x02\x01\0\0\0;"),
        Some((255, 258))
    );
    assert_eq!(
        dimensions(b"\xff\xd8\xff\xc2\x00\x07\x08\x01\x02\x01\x03"),
        Some((259, 258))
    );
    assert_eq!(dimensions(b"\xff\xd8\xff\xc2\x00\x07"), None);
}
