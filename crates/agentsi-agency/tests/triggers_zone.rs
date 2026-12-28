//! The schedules across summer time and a change of the time zone. One test in this file,
//! because the zone of a process is in its environment.

use agentsi_agency::triggers::clock::{System, Zone, latest_slot, next_slot};
use std::collections::BTreeSet;

const HOUR: i64 = 60 * 60 * 1000;

fn zone(name: &str) {
    // SAFETY: the only thread of this test binary that reads the environment is this one.
    unsafe { std::env::set_var("TZ", name) };
}

fn at(year: i32, month: u32, day: i32, hour: u32, minute: u32) -> i64 {
    System.instant(year, month, day, hour, minute)
}

/// What the runner does: it starts the newest slot that did not run yet, then sleeps until the
/// next one. Gives the dates that ran and when.
struct Runner {
    since: i64,
    done: BTreeSet<String>,
    runs: Vec<(String, i64)>,
}

impl Runner {
    fn wake(&mut self, at_ms: i64, time: &str) -> i64 {
        if let Some(slot) = latest_slot(&System, &[], time, at_ms)
            && slot.ms >= self.since
            && at_ms - slot.ms < 12 * HOUR
            && self.done.insert(slot.date.clone())
        {
            self.runs.push((slot.date, at_ms));
        }
        next_slot(&System, &[], time, at_ms).unwrap().ms
    }

    fn until(&mut self, from: i64, to: i64, time: &str) {
        let mut now = from;
        while now <= to {
            let next = self.wake(now, time);
            assert!(next > now, "the timer goes forward");
            now = next;
        }
    }

    fn dates(&self) -> Vec<&str> {
        self.runs.iter().map(|(d, _)| d.as_str()).collect()
    }
}

fn runner(since: i64) -> Runner {
    Runner {
        since,
        done: BTreeSet::new(),
        runs: Vec::new(),
    }
}

#[test]
fn summer_time_and_the_time_zone_make_no_double_run_and_no_lost_run() {
    zone("Europe/Madrid");
    // 02:30 does not exist on 28 March 2027: the run comes once, an hour later.
    let from = at(2027, 3, 26, 12, 0);
    let mut r = runner(from);
    r.until(from, at(2027, 3, 30, 12, 0), "02:30");
    assert_eq!(
        r.dates(),
        ["2027-03-27", "2027-03-28", "2027-03-29", "2027-03-30"]
    );
    // 02:30 comes twice on 31 October 2027: one run.
    let from = at(2027, 10, 29, 12, 0);
    let mut r = runner(from);
    r.until(from, at(2027, 11, 2, 12, 0), "02:30");
    assert_eq!(
        r.dates(),
        ["2027-10-30", "2027-10-31", "2027-11-01", "2027-11-02"]
    );
    // Both passes of the repeated hour, as after a wake of the timer.
    let first = at(2027, 10, 30, 12, 0) + 14 * HOUR + HOUR / 2;
    r.wake(first, "02:30");
    r.wake(first + HOUR, "02:30");
    assert_eq!(r.runs.len(), 4);

    // West after the run of the day: the same date comes again, and no second run.
    zone("Asia/Tokyo");
    let nine = at(2027, 6, 1, 9, 0);
    let mut r = runner(nine - HOUR);
    r.wake(nine, "09:00");
    zone("America/Lima");
    let next = r.wake(nine + HOUR, "09:00");
    r.wake(next, "09:00");
    let after = r.wake(next, "09:00");
    r.wake(after, "09:00");
    assert_eq!(r.dates(), ["2027-06-01", "2027-06-02"]);

    // East past the hour of today: it runs at once, not tomorrow.
    zone("America/Lima");
    let early = at(2027, 6, 10, 6, 0);
    // On since the day before, after that day's hour.
    let mut r = runner(at(2027, 6, 9, 10, 0));
    r.wake(early, "09:00");
    assert!(r.runs.is_empty());
    zone("Europe/Madrid");
    r.wake(early + 60_000, "09:00");
    assert_eq!(r.dates(), ["2027-06-10"]);

    // Asleep for days: only the last one runs, when it is less than 12 hours old.
    let from = at(2027, 6, 14, 8, 0);
    let mut r = runner(from);
    r.wake(at(2027, 6, 17, 10, 0), "09:00");
    assert_eq!(r.dates(), ["2027-06-17"]);
    r.wake(at(2027, 6, 20, 22, 0), "09:00");
    assert_eq!(r.runs.len(), 1, "13 hours old");
}
