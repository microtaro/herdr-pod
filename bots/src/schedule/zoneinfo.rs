//! Read the system TZif transition table (tzfile(5)). Use the 64-bit section
//! of v2+ files, without setting process-wide TZ. The system date utility
//! handles POSIX footer rules beyond the stored transitions and leap tables.
use super::*;

struct Block {
    count: usize,
    types: usize,
    end: usize,
}
fn read_header(bytes: &[u8], width: usize) -> Option<Block> {
    let head = bytes.get(..44)?;
    if &head[..4] != b"TZif" {
        return None;
    }
    let mut fields = head[20..]
        .chunks_exact(4)
        .map(|s| u32::from_be_bytes(s.try_into().unwrap()) as usize);
    let ut = fields.next()?;
    let standard = fields.next()?;
    let leap = fields.next()?;
    let count = fields.next()?;
    let types = fields.next()?;
    let names = fields.next()?;
    if leap != 0 || !(1..=256).contains(&types) || count > bytes.len() {
        return None;
    }
    let end = 44 + ut + standard + count * (width + 1) + types * 6 + names;
    (end <= bytes.len()).then_some(Block { count, types, end })
}

pub(super) fn convert(minutes: &[i64], zone: &str) -> Option<Vec<libc::tm>> {
    let bytes = std::fs::read(Path::new("/usr/share/zoneinfo").join(zone)).ok()?;
    decode(minutes, &bytes)
}

fn decode(minutes: &[i64], bytes: &[u8]) -> Option<Vec<libc::tm>> {
    let prefix = read_header(bytes, 4)?;
    if !matches!(bytes[4], b'2' | b'3' | b'4') {
        return None;
    }
    let bytes = &bytes[prefix.end..];
    let block = read_header(bytes, 8)?;
    let stamps = &bytes[44..44 + block.count * 8];
    let (indices, info) = bytes[44 + stamps.len()..].split_at(block.count);
    let transitions = stamps
        .chunks_exact(8)
        .map(|s| i64::from_be_bytes(s.try_into().unwrap()))
        .collect::<Vec<_>>();
    let footer = std::str::from_utf8(&bytes[block.end..]).ok()?.trim();
    // A constant specification like JST-9 or <+0545>-5:45 needs no new offset.
    let variable = footer.contains(',') || footer.ends_with(|ch: char| ch.is_ascii_alphabetic());
    minutes
        .iter()
        .map(|minute| {
            let t = minute.checked_mul(60)?;
            let i = transitions.partition_point(|&start| start <= t);
            if variable && i == transitions.len() {
                return None;
            }
            let idx = if i == 0 { 0 } else { indices[i - 1] as usize };
            if idx >= block.types {
                return None;
            }
            let record = &info[idx * 6..][..6];
            let offset = i32::from_be_bytes(record[..4].try_into().ok()?);
            let mut wall =
                local(t.checked_add(i64::from(offset))?.checked_mul(1000)?, "UTC").ok()?;
            wall.tm_isdst = i32::from(record[4]);
            Some(wall)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transitions_and_truncated_files() {
        let path = "/usr/share/zoneinfo/America/New_York";
        let bytes = std::fs::read(path).unwrap();
        for n in 0..bytes.len().min(100) {
            assert!(decode(&[0], &bytes[..n]).is_none());
        }
        let result = convert(&[1710053940 / 60, 1710054000 / 60], "America/New_York").unwrap();
        assert_eq!((result[0].tm_hour, result[0].tm_min), (1, 59));
        assert_eq!((result[1].tm_hour, result[1].tm_min), (3, 0));
        assert!(decode(&[i64::MAX], &bytes).is_none());
    }
}
