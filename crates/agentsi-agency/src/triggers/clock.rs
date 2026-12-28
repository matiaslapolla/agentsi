//! The wall clock of the schedules: the local date and time of the machine, with its time zone
//! and summer time. A schedule fires at most once for each local date, so a clock that goes
//! back makes no second run.

use agentsi_proto::agents_api::Weekday;

/// A local date and time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    /// From 1.
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub weekday: Weekday,
}

impl Local {
    pub fn date(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// A time zone. A test has one of its own.
pub trait Zone {
    fn local(&self, ms: i64) -> Local;
    /// The instant of a local time. A day past the end of its month goes on into the next one,
    /// and a time that summer time skips moves forward.
    fn instant(&self, year: i32, month: u32, day: i32, hour: u32, minute: u32) -> i64;
}

/// The zone of the machine, read again at each call.
pub struct System;

unsafe extern "C" {
    fn tzset();
}

const WEEK: [Weekday; 7] = [
    Weekday::Sun,
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
];

impl Zone for System {
    fn local(&self, ms: i64) -> Local {
        let secs = ms.div_euclid(1000) as libc::time_t;
        // SAFETY: `tm` is plain data that `localtime_r` writes.
        let tm = unsafe {
            tzset();
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&secs, &mut tm);
            tm
        };
        Local {
            year: tm.tm_year + 1900,
            month: tm.tm_mon as u32 + 1,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
            weekday: WEEK[tm.tm_wday as usize % 7],
        }
    }

    fn instant(&self, year: i32, month: u32, day: i32, hour: u32, minute: u32) -> i64 {
        // SAFETY: `tm` is plain data that `mktime` reads and writes.
        unsafe {
            tzset();
            let mut tm: libc::tm = std::mem::zeroed();
            tm.tm_year = year - 1900;
            tm.tm_mon = month as i32 - 1;
            tm.tm_mday = day;
            tm.tm_hour = hour as i32;
            tm.tm_min = minute as i32;
            tm.tm_isdst = -1;
            libc::mktime(&mut tm) as i64 * 1000
        }
    }
}

/// The start of the local day of `now`.
pub fn midnight(zone: &dyn Zone, now_ms: i64) -> i64 {
    let l = zone.local(now_ms);
    zone.instant(l.year, l.month, l.day as i32, 0, 0)
}

/// One start of a schedule: its local date and its instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub date: String,
    pub ms: i64,
}

fn parse(at: &str) -> Option<(u32, u32)> {
    let (h, m) = at.split_once(':')?;
    Some((h.parse().ok()?, m.parse().ok()?))
}

/// The slot of the day `offset` days from the day of `now`, when the schedule has that day.
fn slot_of(zone: &dyn Zone, days: &[Weekday], at: &str, now_ms: i64, offset: i32) -> Option<Slot> {
    let (hour, minute) = parse(at)?;
    let now = zone.local(now_ms);
    // Noon names the day in every zone.
    let noon = zone.instant(now.year, now.month, now.day as i32 + offset, 12, 0);
    let day = zone.local(noon);
    if !days.is_empty() && !days.contains(&day.weekday) {
        return None;
    }
    Some(Slot {
        date: day.date(),
        ms: zone.instant(day.year, day.month, day.day as i32, hour, minute),
    })
}

/// The newest slot that is not after `now`.
pub fn latest_slot(zone: &dyn Zone, days: &[Weekday], at: &str, now_ms: i64) -> Option<Slot> {
    (0..=8)
        .filter_map(|back| slot_of(zone, days, at, now_ms, -back))
        .find(|s| s.ms <= now_ms)
}

/// The first slot after `now`.
pub fn next_slot(zone: &dyn Zone, days: &[Weekday], at: &str, now_ms: i64) -> Option<Slot> {
    (0..=8)
        .filter_map(|ahead| slot_of(zone, days, at, now_ms, ahead))
        .find(|s| s.ms > now_ms)
}
