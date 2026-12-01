use crate::models::Settings;
use chrono::{DateTime, Datelike, Local, Timelike};

pub fn parse_hm(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    let (h, m): (u32, u32) = (h.trim().parse().ok()?, m.trim().parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Is `now` inside the user's active days + working hours?
/// Supports overnight ranges (e.g. 22:00–02:00).
pub fn within(s: &Settings, now: DateTime<Local>) -> bool {
    let day = now.weekday().num_days_from_sunday() as u8;
    if !s.active_days.contains(&day) {
        return false;
    }
    let start = parse_hm(&s.work_start).unwrap_or(9 * 60);
    let end = parse_hm(&s.work_end).unwrap_or(17 * 60);
    let mins = now.hour() * 60 + now.minute();
    if start <= end {
        mins >= start && mins < end
    } else {
        mins >= start || mins < end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn hours_and_days() {
        let s = Settings::default(); // Sun–Thu, 09:00–17:00
        // 2026-11-29 is a Sunday
        let sun_10 = Local.with_ymd_and_hms(2026, 11, 29, 10, 0, 0).unwrap();
        let sun_8 = Local.with_ymd_and_hms(2026, 11, 29, 8, 59, 0).unwrap();
        let sun_17 = Local.with_ymd_and_hms(2026, 11, 29, 17, 0, 0).unwrap();
        let fri_10 = Local.with_ymd_and_hms(2026, 12, 4, 10, 0, 0).unwrap();
        assert!(within(&s, sun_10));
        assert!(!within(&s, sun_8));
        assert!(!within(&s, sun_17));
        assert!(!within(&s, fri_10));
    }

    #[test]
    fn overnight() {
        let s = Settings { work_start: "22:00".into(), work_end: "02:00".into(), active_days: (0..7).collect(), ..Default::default() };
        assert!(within(&s, Local.with_ymd_and_hms(2026, 11, 29, 23, 0, 0).unwrap()));
        assert!(within(&s, Local.with_ymd_and_hms(2026, 11, 29, 1, 0, 0).unwrap()));
        assert!(!within(&s, Local.with_ymd_and_hms(2026, 11, 29, 12, 0, 0).unwrap()));
    }
}
