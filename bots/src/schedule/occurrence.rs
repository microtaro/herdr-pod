//! Use the same clock for displayed and executed schedules. Calendar times and
//! minute intervals have different rules at a daylight-saving transition.
use super::*;
const MINUTE: i64 = 60_000;
const DAY: i64 = 1440;
const HORIZON: i64 = 9 * 366;

fn civil_minute(mut at: libc::tm) -> i64 {
    unsafe { platform::timegm(&mut at).div_euclid(60) }
}

pub(super) fn possible(plan: &Cron, ms: i64) -> Result<bool> {
    let today = civil_minute(local(ms, "")?).div_euclid(DAY) * DAY;
    for i in 0..HORIZON {
        if plan.date_matches(&local((today + i * DAY) * MINUTE, "UTC")?) {
            return Ok(true);
        }
    }
    Ok(false)
}

// Interval rules walk real minutes. Convert small batches to avoid one OS
// timezone call per minute. Skip a whole UTC day only when none of its
// possible local dates can match (some zones cross midnight at a transition).
fn scan_minutes(
    plan: &Cron,
    tz: &str,
    start: i64,
    mut cursor: i64,
    forward: bool,
) -> Result<Option<i64>> {
    let direction = if forward { 1 } else { -1 };
    let mut left = HORIZON * DAY;
    while left > 0 && cursor >= start {
        let day = cursor.div_euclid(DAY) * DAY;
        let mut possible = false;
        for date in [day, day - DAY, day + DAY] {
            if plan.date_matches(&local(date * MINUTE, "UTC")?) {
                possible = true;
                break;
            }
        }
        let count = left.min(if forward {
            day + DAY - cursor
        } else {
            cursor - day.max(start) + 1
        });
        if possible {
            let mut offset = 0;
            while offset < count {
                let end = (offset + 60).min(count);
                let batch = calendar_points((offset..end).map(|i| cursor + i * direction), tz)?;
                if let Some(n) = batch.iter().position(|t| plan.matches(t)) {
                    return Ok(Some((cursor + (offset + n as i64) * direction) * MINUTE));
                }
                offset = end;
            }
        }
        cursor += direction * count;
        left -= count;
    }
    Ok(None)
}

struct Offsets {
    early: i64,
    late: i64,
    transition: i64,
}
impl Offsets {
    fn on(day: i64, tz: &str) -> Result<Self> {
        if tz == "UTC" {
            return Ok(Self {
                early: 0,
                late: 0,
                transition: i64::MAX,
            });
        }
        // Query only the two endpoints on ordinary days. Use the system zone
        // database, without changing the process timezone on another thread.
        let start = day - DAY;
        let end = day + DAY * 2;
        let points = calendar_points([start, end].into_iter(), tz)?;
        let early = civil_minute(points[0]) - start;
        let late = civil_minute(points[1]) - end;
        let transition = if early == late {
            i64::MAX
        } else {
            let offset = calendar(start, end, tz)?
                .into_iter()
                .enumerate()
                .position(|(i, t)| civil_minute(t) - start - (i as i64) != early)
                .context("時差を取得できません")?;
            start + offset as i64
        };
        Ok(Self {
            early,
            late,
            transition,
        })
    }
    fn candidates(&self, wall: i64, fixed: bool) -> [Option<i64>; 2] {
        let first = wall - self.early;
        let second = wall - self.late;
        if self.early == self.late {
            return [Some(first), None];
        }
        let a = (first < self.transition).then_some(first);
        let b = (second >= self.transition).then_some(second);
        if fixed {
            // An overlapping hour has one earlier wall-clock occurrence. A
            // missing hour advances by the size of the gap.
            [Some(a.or(b).unwrap_or(first)), None]
        } else {
            [a, b]
        }
    }
}
#[cfg(windows)]
pub(super) fn instant(time: &libc::tm, tz: &str) -> Result<Option<i64>> {
    let wall = civil_minute(*time);
    let offsets = Offsets::on(wall.div_euclid(DAY) * DAY, tz)?;
    for minute in offsets.candidates(wall, false).into_iter().flatten() {
        if timestamp(&calendar(minute, minute, tz)?[0]) == timestamp(time) {
            return Ok(Some(minute * MINUTE));
        }
    }
    Ok(None)
}
pub(crate) fn occurrence(job: &V, ms: i64, forward: bool) -> Result<Option<i64>> {
    let plan = timing(job)?;
    let tz = job.s("timezone");
    let start = job.n("dtstart").saturating_add(MINUTE - 1) / MINUTE;
    let at = ms.div_euclid(MINUTE);
    let bound = if forward { (at + 1).max(start) } else { at };
    if bound < start {
        return Ok(None);
    }
    ensure!(
        bound <= 253402300799000 / MINUTE,
        "日時の範囲を確認してください"
    );
    if !plan.fixed {
        return scan_minutes(&plan, tz, start, bound, forward);
    }
    let mut local_date = calendar(bound, bound, tz)?[0];
    local_date.tm_hour = 0;
    local_date.tm_min = 0;
    let base = civil_minute(local_date);
    let fixed = plan.fixed;
    let direction = if forward { 1 } else { -1 };
    // A forward gap near midnight may shift yesterday's time into today.
    let mut best = None;
    for offset in (if forward { -1 } else { 0 })..HORIZON {
        if offset > 0 && best.is_some() {
            break;
        }
        let day = base + direction * offset * DAY;
        if !forward && day + 2 * DAY < start {
            break;
        }
        if !plan.date_matches(&local(day * MINUTE, "UTC")?) {
            continue;
        }
        let zone = Offsets::on(day, tz)?;
        for hour in 0..24 {
            if plan.bits[1] & (1 << hour) == 0 {
                continue;
            }
            let mut minutes = plan.bits[0];
            while minutes != 0 {
                let wall = day + hour * 60 + i64::from(minutes.trailing_zeros());
                minutes &= minutes - 1;
                for minute in zone.candidates(wall, fixed).into_iter().flatten() {
                    if minute < start || direction * (minute - bound) < 0 {
                        continue;
                    }
                    if best.is_none_or(|other| direction * (minute - other) < 0) {
                        best = Some(minute);
                    }
                }
            }
        }
    }
    Ok(best.map(|t| t * MINUTE))
}

/// FNV-1a over UTF-16 code units, followed by the same avalanche as Orca's idFraction.
pub(crate) fn bucket(id: &str, slots: i64) -> i64 {
    let mut n = id.encode_utf16().fold(0x811c9dc5u32, |n, c| {
        (n ^ u32::from(c)).wrapping_mul(0x01000193)
    });
    n = (n ^ (n >> 16)).wrapping_mul(0x85ebca6b);
    n = (n ^ (n >> 13)).wrapping_mul(0xc2b2ae35);
    i64::from(n ^ (n >> 16)) * slots / (1i64 << 32)
}
pub(super) fn spread(job: &V, id: &str, at: i64) -> i64 {
    match occurrence(job, at, true) {
        Ok(Some(next)) if next - at >= 15 * MINUTE => bucket(id, 180_000),
        _ => 0,
    }
}

fn recurring(job: &V) -> bool {
    job["kind"] == "normal"
        && job.yes("enabled")
        && job["deadline"].is_null()
        && !matches!(job.s("days"), "once" | "event")
}
pub(super) fn advance(db: &Store, job: &V, ms: i64) -> Result<(i64, i64)> {
    let at = occurrence(job, ms, true)?.context("次の実行時刻が見つかりません")?;
    let wake = at + spread(job, &job.n("id").to_string(), at);
    db.exec(
        "UPDATE schedules SET next_run=?1,wake_at=?2,checked=?3,updated_at=?3 WHERE id=?4",
        params![at, wake, ms, job["id"]],
    )?;
    Ok((at, wake))
}
pub(crate) fn arm(db: &Store, id: i64) -> Result<()> {
    let job = db.one("SELECT * FROM schedules WHERE id=?", [id])?;
    if recurring(&job) && job["next_run"].is_null() {
        advance(db, &job, now())?;
    }
    Ok(())
}
pub(crate) fn shown(job: &V, ms: i64) -> Result<i64> {
    if let Some(deadline) = job["deadline"].as_i64() {
        return Ok(deadline);
    }
    if !job.yes("enabled") {
        // The public automation record keeps its nominal occurrence when
        // disabled. Never arm the scheduler or change its wake time here.
        if job["kind"] == "normal" && !matches!(job.s("days"), "once" | "event") {
            if let Some(at) = serde_json::from_str::<V>(job.s("definition"))
                .ok()
                .and_then(|d| d["pausedAt"].as_i64())
            {
                return Ok(at);
            }
            if let Some(at) = job["next_run"].as_i64() {
                return Ok(at);
            }
            let saved = job["updated_at"]
                .as_i64()
                .or(job["created_at"].as_i64())
                .unwrap_or(ms);
            return Ok(occurrence(job, saved, true)?.unwrap_or(0));
        }
        return Ok(0);
    }
    if let Some(at) = job["next_run"].as_i64() {
        return Ok(if (0..=240_000).contains(&(ms - at)) {
            ms
        } else {
            at
        });
    }
    Ok(next_at(job, ms)?.unwrap_or(0))
}
/// True if the recurring scheduler owns this job. A waiting job keeps its
/// original wakeup across ticks, process restarts and non-schedule edits.
pub(super) fn tick_job(db: &Store, job: &V, ms: i64, delay: i64, fx: &mut Effects) -> Result<bool> {
    if !recurring(job) {
        return Ok(false);
    }
    let id = job.n("id");
    let (at, wake) =
        if let (Some(at), Some(wake)) = (job["next_run"].as_i64(), job["wake_at"].as_i64()) {
            (at, wake)
        } else {
            // Pre-migration schedules used a last-checked cursor.
            let checked = job.n("checked");
            advance(db, job, if checked > 0 { checked.min(ms) } else { ms })?
        };
    if ms < wake {
        maintenance::retry(db, job, ms, delay, fx)?;
        return Ok(true);
    }
    let Some(latest) = occurrence(job, ms, false)? else {
        advance(db, job, ms)?;
        return Ok(true);
    };
    let fire = if latest == at {
        wake
    } else {
        latest + spread(job, &id.to_string(), latest)
    };
    if fire > ms {
        return Ok(true);
    }
    let slot = format!("at-{latest}");
    if maintenance::too_late(job, ms, fire, delay) {
        maintenance::skip(db, job, "missedGraceWindow", latest, ms)?;
    } else if maintenance::queued(db, id, latest)? {
        maintenance::skip(db, job, "earlierRunQueued", latest, ms)?;
    } else {
        enqueue(db, job, Some(&slot), fx)?;
        db.exec(
            "UPDATE executions SET scheduled_for=? WHERE job=? AND slot=?",
            params![latest, id, slot],
        )?;
    }
    advance(db, job, ms)?;
    Ok(true)
}
