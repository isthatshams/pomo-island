//! Auto-send: after working hours, push each day's worklogs to Tempo without opening the review.
//!
//! Runs on its own thread every few minutes. It only touches the network when a day actually has
//! something to send (new, changed or removed entries), so late edits in History are picked up on
//! the next pass. Days before `auto_send_since` are never touched. Failures are retried hourly and
//! the island only says so when the set of failures changes.

use crate::timer::Notice;
use crate::{Core, commands, sync};
use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime};
use std::collections::HashMap;
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager};

const PASS_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
const RETRY_AFTER_FAILURE: std::time::Duration = std::time::Duration::from_secs(60 * 60);
const LOOKBACK_DAYS: i64 = 6;

#[derive(Default)]
struct DayState {
    retry_at: Option<Instant>,
    /// Failures we last told the user about, so the same error isn't announced every hour.
    told: String,
}

pub fn spawn(app: AppHandle) {
    std::thread::Builder::new()
        .name("pomo-autosend".into())
        .spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(60)); // let launch settle
            let mut days: HashMap<NaiveDate, DayState> = HashMap::new();
            loop {
                if let Err(e) = pass(&app, &mut days) {
                    eprintln!("auto-send: {e}");
                }
                std::thread::sleep(PASS_EVERY);
            }
        })
        .expect("spawn auto-send thread");
}

/// Days that may be sent now: from `since` (at most a week back) up to yesterday, plus today once
/// working hours are over. Overnight schedules only send finished (past) days.
fn eligible_days(since: NaiveDate, work_start: &str, work_end: &str, now: chrono::NaiveDateTime) -> Vec<NaiveDate> {
    let today = now.date();
    let first = since.max(today - Duration::days(LOOKBACK_DAYS));
    let hm = |s: &str| NaiveTime::parse_from_str(s, "%H:%M").ok();
    let today_done = match (hm(work_start), hm(work_end)) {
        (Some(start), Some(end)) if start < end => now.time() >= end,
        _ => false,
    };
    let mut out = Vec::new();
    let mut d = first;
    while d < today || (d == today && today_done) {
        out.push(d);
        d += Duration::days(1);
    }
    out
}

fn label(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        "today".into()
    } else if day + Duration::days(1) == today {
        "yesterday".into()
    } else {
        day.weekday().to_string() // Mon, Tue…
    }
}

fn pass(app: &AppHandle, days: &mut HashMap<NaiveDate, DayState>) -> Result<(), String> {
    let core = app.state::<Core>();
    let status = sync::status(&core.db.lock().unwrap())?;
    let integ = sync::load(&core.db.lock().unwrap())?;
    if !integ.auto_send || !status.jira_connected || !status.tempo_connected {
        return Ok(());
    }
    let Some(since) = integ.auto_send_since.as_deref().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()) else {
        return Ok(());
    };
    let settings = core.settings.read().unwrap().clone();
    let now = Local::now().naive_local();
    let today = now.date();
    // Don't send today while its last block is still waiting for a check-in.
    let pending = core.timer.lock().unwrap().pending.is_some();

    for day in eligible_days(since, &settings.work_start, &settings.work_end, now) {
        if day == today && pending {
            continue;
        }
        let st = days.entry(day).or_default();
        if st.retry_at.is_some_and(|t| Instant::now() < t) {
            continue;
        }
        let key = day.format("%Y-%m-%d").to_string();
        let todo = sync::preview(&core.db.lock().unwrap(), &key)?
            .into_iter()
            .filter(|e| matches!(e.status.as_str(), "new" | "changed" | "removed"))
            .count();
        if todo == 0 {
            continue;
        }

        let r = commands::push_day(app, &key, None)?;
        let sent = r.created + r.updated + r.deleted;
        let when = label(day, today);
        if r.failed.is_empty() {
            st.retry_at = None;
            st.told.clear();
            if sent > 0 {
                notice(app, "tempoSent", "Sent to Tempo", &format!(
                    "{sent} {} for {when} {}.",
                    if sent == 1 { "worklog" } else { "worklogs" },
                    if r.updated + r.deleted > 0 { "updated" } else { "logged" },
                ), None);
            }
        } else {
            st.retry_at = Some(Instant::now() + RETRY_AFTER_FAILURE);
            let sig: String = r.failed.iter().map(|f| format!("{}|{}\n", f.title, f.error)).collect();
            if sig != st.told {
                st.told = sig;
                let n = r.failed.len();
                let first = &r.failed[0];
                notice(app, "tempoFailed", "Tempo needs a look", &format!(
                    "{n} {} for {when} couldn't be sent. {}: {}",
                    if n == 1 { "worklog" } else { "worklogs" },
                    first.title,
                    first.error,
                ), Some(key));
            }
        }
    }
    Ok(())
}

fn notice(app: &AppHandle, kind: &str, title: &str, body: &str, day: Option<String>) {
    let _ = app.emit(
        "island:notice",
        Notice { kind: kind.into(), title: title.into(), body: body.into(), day },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> chrono::NaiveDateTime {
        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }
    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn days_to_send() {
        // before the end of the day: only earlier days, never before `since`
        assert_eq!(eligible_days(d("2026-11-28"), "09:00", "17:00", at("2026-11-29 16:59")), vec![d("2026-11-28")]);
        // after work: today too
        assert_eq!(eligible_days(d("2026-11-29"), "09:00", "17:00", at("2026-11-29 17:00")), vec![d("2026-11-29")]);
        // lookback is capped at a week
        assert_eq!(eligible_days(d("2026-01-01"), "09:00", "17:00", at("2026-11-29 10:00")).len(), 6);
        // overnight schedule: today waits for tomorrow
        assert!(eligible_days(d("2026-11-29"), "22:00", "02:00", at("2026-11-29 23:00")).is_empty());
    }
}
