//! The daily break: one a day at a set time (lunch, say). When it starts the island asks whether to
//! take it; while the user stays at the keyboard instead, it asks again every few minutes.
//! Pure state, driven by the timer tick; the timer saves it so it survives a restart.

use crate::{models::Settings, schedule};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};

/// No input for this long means nobody is there to read a reminder.
const ACTIVE_WITHIN_SECS: f64 = 60.0;
/// A break ended with less than this left counts as taken.
const NEGLIGIBLE_SECS: i64 = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyBreak {
    pub starts_at: DateTime<Local>,
    /// Reminders stop here: the end of working hours, or the end of the break if that's later.
    expires_at: DateTime<Local>,
    /// Seconds of break still to take.
    pub owed: i64,
    remind_at: DateTime<Local>,
    prompted: bool,
    pub done: bool,
}

/// Key of the saved state in the `settings` table.
pub const KEY: &str = "dailyBreak";

/// What survives a restart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Saved {
    pub current: Option<DailyBreak>,
    /// The day "Stop for today" was used.
    pub stopped_on: Option<NaiveDate>,
    /// Set while the break itself is under way.
    pub running: Option<Running>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Running {
    Until(DateTime<Local>),
    /// Paused with this many seconds left.
    Paused(i64),
}

/// What the user is doing right now.
#[derive(Clone, Copy, Default)]
pub struct Presence {
    pub idle_secs: f64,
    /// Set on the first tick after the computer slept.
    pub slept_since: Option<DateTime<Local>>,
    pub screen_off: bool,
    /// On one of the ordinary breaks between focus blocks.
    pub on_short_break: bool,
}

/// The island should ask about the break now. `first` is true when the break has just started.
#[derive(Debug, PartialEq)]
pub struct Prompt {
    pub first: bool,
    pub owed: i64,
}

fn reminder(s: &Settings) -> Duration {
    Duration::minutes(s.break_reminder_minutes.max(1) as i64)
}

impl DailyBreak {
    fn new(s: &Settings, starts_at: DateTime<Local>) -> Self {
        let length = s.break_time_minutes.max(1) as i64 * 60;
        let mut window = length;
        if schedule::within(s, starts_at) {
            if let Some(end) = schedule::parse_hm(&s.work_end) {
                let start = starts_at.hour() * 60 + starts_at.minute();
                window = window.max((end as i64 - start as i64).rem_euclid(24 * 60) * 60);
            }
        }
        Self {
            starts_at,
            expires_at: starts_at + Duration::seconds(window),
            owed: length,
            remind_at: starts_at,
            prompted: false,
            done: false,
        }
    }

    /// Can still be taken.
    pub fn open(&self, now: DateTime<Local>) -> bool {
        !self.done && now >= self.starts_at && now < self.expires_at
    }

    /// Announced, and still waiting to be taken.
    pub fn due(&self, now: DateTime<Local>) -> bool {
        self.prompted && self.open(now)
    }

    /// "Stay working": ask again later.
    pub fn defer(&mut self, s: &Settings, now: DateTime<Local>) {
        self.remind_at = now + reminder(s);
    }

    /// The break phase ended with `remaining` seconds unused.
    pub fn ended(&mut self, remaining: i64, s: &Settings, now: DateTime<Local>) {
        if remaining < NEGLIGIBLE_SECS {
            self.done = true;
        } else {
            self.owed = remaining;
            self.defer(s, now);
        }
    }
}

/// Today's (or, past midnight, yesterday's) break, if `now` falls inside it.
fn starting(s: &Settings, at: NaiveTime, now: DateTime<Local>) -> Option<DateTime<Local>> {
    let length = Duration::minutes(s.break_time_minutes.max(1) as i64);
    let today = now.date_naive();
    [Some(today), today.pred_opt()].into_iter().flatten().find_map(|date| {
        let start = date.and_time(at).and_local_timezone(Local).earliest()?;
        let active = s.active_days.contains(&(date.weekday().num_days_from_sunday() as u8));
        (active && start <= now && now - start < length).then_some(start)
    })
}

/// Call once a second. `taking` is true while the daily break itself is running.
pub fn update(
    slot: &mut Option<DailyBreak>,
    s: &Settings,
    now: DateTime<Local>,
    who: Presence,
    taking: bool,
) -> Option<Prompt> {
    let at = schedule::parse_hm(&s.break_time).and_then(|m| NaiveTime::from_hms_opt(m / 60, m % 60, 0));
    let Some(at) = at.filter(|_| s.break_time_enabled) else {
        *slot = None;
        return None;
    };
    // The time was changed in Settings: forget the old one.
    if slot.as_ref().is_some_and(|b| b.starts_at.time() != at) {
        *slot = None;
    }
    if let Some(start) = starting(s, at, now) {
        if slot.as_ref().map(|b| b.starts_at) != Some(start) {
            *slot = Some(DailyBreak::new(s, start));
        }
    }

    let b = slot.as_mut()?;
    if taking || !b.open(now) {
        return None;
    }
    // Away from the computer (idle or asleep) for as long as the break lasts: it's been taken.
    let idle = (who.idle_secs as i64).min((now - b.starts_at).num_seconds());
    let slept = who.slept_since.map_or(0, |t| (now - t.max(b.starts_at)).num_seconds());
    if idle.max(slept) >= b.owed {
        b.done = true;
        return None;
    }
    if who.screen_off || who.idle_secs >= ACTIVE_WITHIN_SECS {
        return None;
    }
    if (who.on_short_break && b.prompted) || now < b.remind_at {
        return None;
    }
    let first = !b.prompted;
    b.prompted = true;
    b.defer(s, now);
    Some(Prompt { first, owed: b.owed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// 2026-11-29 is a Sunday, a default work day.
    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 29, h, m, 0).unwrap()
    }
    fn settings() -> Settings {
        Settings { break_time_enabled: true, break_time: "13:00".into(), ..Default::default() }
    }
    fn active() -> Presence {
        Presence::default()
    }
    fn idle(secs: i64) -> Presence {
        Presence { idle_secs: secs as f64, ..Default::default() }
    }

    #[test]
    fn prompts_at_the_start_then_every_reminder() {
        let (s, mut b) = (settings(), None);
        assert_eq!(update(&mut b, &s, at(12, 59), active(), false), None);
        assert_eq!(update(&mut b, &s, at(13, 0), active(), false), Some(Prompt { first: true, owed: 1800 }));
        assert_eq!(update(&mut b, &s, at(13, 4), active(), false), None);
        assert_eq!(update(&mut b, &s, at(13, 5), active(), false), Some(Prompt { first: false, owed: 1800 }));
        // keeps going after the break would have ended, until working hours do
        assert!(update(&mut b, &s, at(15, 30), active(), false).is_some());
        assert_eq!(update(&mut b, &s, at(17, 0), active(), false), None);
    }

    #[test]
    fn reminder_interval_is_configurable() {
        let s = Settings { break_reminder_minutes: 10, ..settings() };
        let mut b = None;
        assert!(update(&mut b, &s, at(13, 0), active(), false).is_some());
        assert!(update(&mut b, &s, at(13, 9), active(), false).is_none());
        assert!(update(&mut b, &s, at(13, 10), active(), false).is_some());
    }

    #[test]
    fn off_by_default_and_only_on_work_days() {
        let mut b = None;
        assert_eq!(update(&mut b, &Settings::default(), at(13, 0), active(), false), None);
        let s = Settings { active_days: vec![1], ..settings() };
        assert_eq!(update(&mut b, &s, at(13, 0), active(), false), None);
    }

    #[test]
    fn not_announced_when_launched_after_it_ended() {
        let mut b = None;
        assert_eq!(update(&mut b, &settings(), at(14, 0), active(), false), None);
    }

    #[test]
    fn quiet_while_away_and_done_after_a_full_absence() {
        let (s, mut b) = (settings(), None);
        assert_eq!(update(&mut b, &s, at(13, 10), idle(600), false), None);
        assert_eq!(update(&mut b, &s, at(13, 30), idle(1800), false), None);
        assert_eq!(update(&mut b, &s, at(13, 40), active(), false), None);
    }

    #[test]
    fn idle_time_before_the_break_does_not_count() {
        let (s, mut b) = (settings(), None);
        assert_eq!(update(&mut b, &s, at(13, 0), idle(3600), false), None);
        assert!(update(&mut b, &s, at(13, 2), active(), false).is_some());
    }

    #[test]
    fn sleeping_through_it_counts() {
        let (s, mut b) = (settings(), None);
        update(&mut b, &s, at(13, 0), active(), false);
        let woke = Presence { slept_since: Some(at(13, 1)), ..Default::default() };
        assert_eq!(update(&mut b, &s, at(13, 40), woke, false), None);
        assert!(b.unwrap().done);
    }

    #[test]
    fn waits_out_a_short_break_after_the_first_prompt() {
        let (s, mut b) = (settings(), None);
        let resting = Presence { on_short_break: true, ..Default::default() };
        assert!(update(&mut b, &s, at(13, 0), resting, false).is_some());
        assert!(update(&mut b, &s, at(13, 6), resting, false).is_none());
        assert!(update(&mut b, &s, at(13, 7), active(), false).is_some());
    }

    #[test]
    fn ending_early_leaves_the_rest_owed() {
        let (s, mut b) = (settings(), None);
        update(&mut b, &s, at(13, 0), active(), false);
        assert_eq!(update(&mut b, &s, at(13, 8), active(), true), None); // taking it
        b.as_mut().unwrap().ended(1200, &s, at(13, 10));
        assert!(update(&mut b, &s, at(13, 14), active(), false).is_none());
        assert_eq!(update(&mut b, &s, at(13, 15), active(), false), Some(Prompt { first: false, owed: 1200 }));
        b.as_mut().unwrap().ended(5, &s, at(13, 40));
        assert!(update(&mut b, &s, at(13, 50), active(), false).is_none());
    }

    #[test]
    fn changing_the_time_replaces_the_break() {
        let (mut s, mut b) = (settings(), None);
        update(&mut b, &s, at(13, 0), active(), false);
        s.break_time = "14:00".into();
        assert_eq!(update(&mut b, &s, at(13, 10), active(), false), None);
        assert!(update(&mut b, &s, at(14, 0), active(), false).is_some_and(|p| p.first));
    }
}
