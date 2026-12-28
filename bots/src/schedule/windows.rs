//! Resolve IANA zones with the ICU shipped in Windows. Each conversion owns
//! a calendar, so changing a job cannot change another thread's timezone.
use super::*;
use std::ffi::{c_char, c_void};

#[link(name = "icu")]
unsafe extern "C" {
    fn ucal_getCanonicalTimeZoneID(
        zone: *const u16,
        len: i32,
        buf: *mut u16,
        cap: i32,
        system: *mut i8,
        status: *mut i32,
    ) -> i32;
    fn ucal_open(
        zone: *const u16,
        len: i32,
        locale: *const c_char,
        kind: i32,
        status: *mut i32,
    ) -> *mut c_void;
    fn ucal_close(cal: *mut c_void);
    fn ucal_setMillis(cal: *mut c_void, time: f64, status: *mut i32);
    fn ucal_get(cal: *const c_void, field: i32, status: *mut i32) -> i32;
}
struct Calendar(*mut c_void);
impl Drop for Calendar {
    fn drop(&mut self) {
        unsafe { ucal_close(self.0) }
    }
}

pub(super) fn validate(zone: &str) -> Result<()> {
    let id = zone.encode_utf16().collect::<Vec<_>>();
    let mut canonical = [0u16; 128];
    let mut system = 0;
    let mut status = 0;
    // ICU otherwise maps unknown names to GMT.
    unsafe {
        ucal_getCanonicalTimeZoneID(
            id.as_ptr(),
            id.len() as i32,
            canonical.as_mut_ptr(),
            canonical.len() as i32,
            &mut system,
            &mut status,
        );
    }
    ensure!(status <= 0 && system != 0, "タイムゾーンを確認してください");
    Ok(())
}

pub(super) fn convert(minutes: impl Iterator<Item = i64>, zone: &str) -> Result<Vec<libc::tm>> {
    const ZONE_OFFSET: i32 = 15;
    const DST_OFFSET: i32 = 16;
    let id = zone.encode_utf16().collect::<Vec<_>>();
    let mut status = 0;
    let raw = unsafe {
        ucal_open(
            id.as_ptr(),
            id.len() as i32,
            c"en_US".as_ptr(),
            1,
            &mut status,
        )
    };
    ensure!(!raw.is_null(), "カレンダーを開けません");
    let cal = Calendar(raw);
    minutes
        .map(|minute| {
            let ms = minute.checked_mul(60_000).context("日付の範囲外です")?;
            let (offset, dst) = unsafe {
                ucal_setMillis(cal.0, ms as f64, &mut status);
                (
                    ucal_get(cal.0, ZONE_OFFSET, &mut status),
                    ucal_get(cal.0, DST_OFFSET, &mut status),
                )
            };
            ensure!(status <= 0, "日時を変換できません");
            let mut t = local(ms + i64::from(offset + dst), "UTC")?;
            t.tm_isdst = i32::from(dst != 0);
            Ok(t)
        })
        .collect()
}
