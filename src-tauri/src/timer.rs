//! Timer state machine. Runs on a background thread that ticks every second.
//!
//! Idle ─start─▶ Work ─done─▶ (check-in) ─▶ Short/Long Break ─done─▶ Work …
//!
//! Lock order (to avoid deadlocks): timer → db. Never take `timer` while holding `db`.

use crate::daily_break::{self, DailyBreak, Presence, Prompt, Running, Saved};
use crate::models::{Answer, AnswerIn, Settings, Task};
use crate::{Core, db, idle, island, schedule, tray};
use chrono::{DateTime, Duration, Local, NaiveDate};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

/// A gap this long between two ticks means the computer was asleep.
const SLEEP_GAP_SECS: i64 = 30;
/// A block that slept longer than this is closed off rather than resumed.
const STALE_SLEEP_HOURS: i64 = 4;
/// Time the island gets to load after launch before it's asked about the daily break.
const LAUNCH_QUIET_SECS: i64 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Work,
    ShortBreak,
    LongBreak,
}

impl Phase {
    fn kind(self) -> &'static str {
        match self {
            Phase::Idle => "idle",
            Phase::Work => "work",
            Phase::ShortBreak => "short_break",
            Phase::LongBreak => "long_break",
        }
    }
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PendingCheckin {
    pub session_id: Option<i64>,
    pub started_at: String,
    pub ended_at: String,
    pub manual: bool,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// breakTime | breakReady | breakOver | welcomeBack | dayDone | tempoSent | tempoFailed
    pub kind: String,
    pub title: String,
    pub body: String,
    /// "YYYY-MM-DD" the notice is about (Tempo notices open that day's review).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
}

#[derive(Default)]
pub struct TimerState {
    pub phase: Option<Phase>, // None == Idle (keeps Default derive simple)
    pub paused: bool,
    pub ends_at: Option<DateTime<Local>>,
    pub paused_remaining: i64,
    pub duration: i64,
    pub phase_started_at: Option<DateTime<Local>>,
    /// Start of the time range not yet covered by a check-in.
    pub block_mark: Option<DateTime<Local>>,
    pub session_id: Option<i64>,
    pub cycle: u32,
    /// Started by the user outside scheduled hours → keep cycling past work_end.
    pub manual_run: bool,
    /// The user walked away; a block was recorded as missed.
    pub away: bool,
    pub pending: Option<PendingCheckin>,
    pub remind_at: Option<DateTime<Local>>,
    pub current_task: Option<Task>,
    pub auto_started_on: Option<NaiveDate>,
    /// Break waiting to be started manually (auto_start_breaks = false).
    pub break_ready: Option<bool>,
    /// When the last tick ran; a long gap means the computer slept.
    pub last_tick: Option<DateTime<Local>>,
    /// Set while the block is paused because of sleep (not by the user).
    pub slept_at: Option<DateTime<Local>>,
    pub daily_break: Option<DailyBreak>,
    /// The running break phase is the daily break.
    pub on_daily_break: bool,
    /// "Stop for today" also silences the daily break.
    pub stopped_on: Option<NaiveDate>,
    /// The daily break as last written to the database.
    pub saved_break: Saved,
    pub quiet_until: Option<DateTime<Local>>,
}

impl TimerState {
    pub fn phase(&self) -> Phase {
        self.phase.unwrap_or(Phase::Idle)
    }

    pub fn on_break(&self) -> bool {
        matches!(self.phase(), Phase::ShortBreak | Phase::LongBreak) || self.break_ready.is_some()
    }

    fn remaining(&self, now: DateTime<Local>) -> i64 {
        if self.paused {
            self.paused_remaining
        } else {
            self.ends_at.map(|e| (e - now).num_seconds().max(0)).unwrap_or(0)
        }
    }

    /// Pauses a running focus block as of `since`, the moment sleep began.
    fn freeze_for_sleep(&mut self, since: DateTime<Local>) {
        if self.phase() != Phase::Work || self.paused {
            return;
        }
        let Some(left) = self.ends_at.map(|e| (e - since).num_seconds()).filter(|s| *s > 0) else { return };
        self.paused = true;
        self.paused_remaining = left;
        self.slept_at = Some(since);
    }

    /// Carries on after sleep. The start of the block moves forward by the time asleep, so that
    /// time never ends up in the log. Does nothing unless sleep paused the block.
    fn thaw(&mut self, now: DateTime<Local>) {
        let Some(since) = self.slept_at.take() else { return };
        self.block_mark = self.block_mark.map(|m| m + (now - since));
        self.ends_at = Some(now + Duration::seconds(self.paused_remaining));
        self.paused = false;
    }

    fn break_to_save(&self) -> Saved {
        let running = if !self.on_daily_break {
            None
        } else if self.paused {
            Some(Running::Paused(self.paused_remaining))
        } else {
            self.ends_at.map(Running::Until)
        };
        Saved { current: self.daily_break.clone(), stopped_on: self.stopped_on, running }
    }

    /// Takes back what was saved. If the app quit during the break and some is still left, returns
    /// the seconds to resume with and whether it was paused. Time spent closed counts as break.
    fn restore_break(&mut self, saved: Saved, now: DateTime<Local>) -> Option<(i64, bool)> {
        self.saved_break = saved.clone();
        self.daily_break = saved.current;
        self.stopped_on = saved.stopped_on;
        let (left, paused) = match saved.running? {
            Running::Until(end) => ((end - now).num_seconds(), false),
            Running::Paused(left) => (left, true),
        };
        let b = self.daily_break.as_mut()?;
        if left <= 0 {
            b.done = true;
            return None;
        }
        Some((left, paused))
    }

    /// Call before leaving a phase: whatever is left of the daily break stays owed.
    fn leave_daily_break(&mut self, s: &Settings, now: DateTime<Local>) {
        if !std::mem::take(&mut self.on_daily_break) {
            return;
        }
        let left = self.remaining(now);
        if let Some(b) = self.daily_break.as_mut() {
            b.ended(left, s, now);
        }
    }
}

#[derive(Clone, Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub phase: Phase,
    pub paused: bool,
    pub remaining: i64,
    pub duration: i64,
    pub cycle: u32,
    pub cycles_before_long_break: u32,
    pub current_task: Option<String>,
    pub has_pending: bool,
    /// On a break, or one is waiting to be started.
    pub on_break: bool,
    /// The running break is the daily one.
    pub daily_break: bool,
    /// The daily break has started and hasn't been taken.
    pub break_due: bool,
    pub within_schedule: bool,
    pub away: bool,
}

pub fn snapshot_of(t: &TimerState, s: &Settings, now: DateTime<Local>) -> Snapshot {
    Snapshot {
        phase: t.phase(),
        paused: t.paused,
        remaining: t.remaining(now),
        duration: t.duration,
        cycle: t.cycle,
        cycles_before_long_break: s.cycles_before_long_break,
        current_task: t.current_task.as_ref().map(|t| t.title.clone()),
        has_pending: t.pending.is_some(),
        on_break: t.on_break(),
        daily_break: t.on_daily_break,
        break_due: !t.on_daily_break && t.daily_break.as_ref().is_some_and(|b| b.due(now)),
        within_schedule: schedule::within(s, now),
        away: t.away,
    }
}

fn settings(app: &AppHandle) -> Settings {
    app.state::<Core>().settings.read().unwrap().clone()
}

// ---------- transitions (caller holds the timer lock) ----------

fn begin_phase(app: &AppHandle, t: &mut TimerState, s: &Settings, phase: Phase, minutes: u32) {
    let core = app.state::<Core>();
    let now = Local::now();
    t.leave_daily_break(s, now);
    t.slept_at = None;
    if let Some(id) = t.session_id.take() {
        let _ = db::end_session(&core.db.lock().unwrap(), id, &now.to_rfc3339(), "stopped");
    }
    let secs = (minutes.max(1) as i64) * 60;
    t.session_id = db::start_session(&core.db.lock().unwrap(), phase.kind(), &now.to_rfc3339()).ok();
    t.phase = Some(phase);
    t.paused = false;
    t.duration = secs;
    t.ends_at = Some(now + Duration::seconds(secs));
    t.phase_started_at = Some(now);
    t.break_ready = None;
    if phase == Phase::Work {
        t.block_mark = Some(now);
    }
}

fn go_idle(app: &AppHandle, t: &mut TimerState, s: &Settings, status: &str) {
    t.leave_daily_break(s, Local::now());
    t.slept_at = None;
    if let Some(id) = t.session_id.take() {
        let core = app.state::<Core>();
        let _ = db::end_session(&core.db.lock().unwrap(), id, &Local::now().to_rfc3339(), status);
    }
    t.phase = None;
    t.paused = false;
    t.ends_at = None;
    t.duration = 0;
    t.phase_started_at = None;
    t.block_mark = None;
}

fn record_missed(app: &AppHandle, t: &TimerState, p: &PendingCheckin) {
    let core = app.state::<Core>();
    let now = Local::now().to_rfc3339();
    let answers: Vec<Answer> = vec![];
    let _ = db::insert_checkin(
        &core.db.lock().unwrap(),
        db::NewCheckin {
            session_id: p.session_id,
            started_at: &p.started_at,
            ended_at: &p.ended_at,
            task_id: t.current_task.as_ref().map(|t| t.id),
            answers: &answers,
            missed: true,
            created_at: &now,
        },
    );
    let _ = app.emit("checkins:changed", ());
}

fn notice(app: &AppHandle, kind: &str, title: &str, body: &str) {
    let _ = app.emit(
        "island:notice",
        Notice { kind: kind.into(), title: title.into(), body: body.into(), day: None },
    );
}

fn show_checkin(app: &AppHandle, p: &PendingCheckin, s: &Settings) {
    if s.play_sound {
        island::play_sound(app, "Glass");
    }
    let _ = app.emit("island:checkin", p.clone());
}

fn start_work_inner(app: &AppHandle, t: &mut TimerState, s: &Settings, manual: bool) {
    let within = schedule::within(s, Local::now());
    t.manual_run = manual && !within;
    t.away = false;
    begin_phase(app, t, s, Phase::Work, s.work_minutes);
}

fn start_break_inner(app: &AppHandle, t: &mut TimerState, s: &Settings, long: bool) {
    if long {
        begin_phase(app, t, s, Phase::LongBreak, s.long_break_minutes);
    } else {
        begin_phase(app, t, s, Phase::ShortBreak, s.short_break_minutes);
    }
}

fn complete_phase(app: &AppHandle, t: &mut TimerState, s: &Settings, overshoot: i64, idle_secs: f64) {
    let core = app.state::<Core>();
    let end = t.ends_at.unwrap_or_else(Local::now);
    let phase = t.phase();
    let sid = t.session_id.take();
    if let Some(id) = sid {
        let _ = db::end_session(&core.db.lock().unwrap(), id, &end.to_rfc3339(), "done");
    }

    match phase {
        Phase::Work => {
            let range = PendingCheckin {
                session_id: sid,
                started_at: t.block_mark.or(t.phase_started_at).unwrap_or(end).to_rfc3339(),
                ended_at: end.to_rfc3339(),
                manual: false,
            };
            // Asleep / walked away: don't nag, log as missed and wait for the user.
            let missed = idle_secs >= (s.idle_threshold_minutes.max(1) * 60) as f64 || overshoot > 120;
            if missed {
                record_missed(app, t, &range);
                go_idle(app, t, s, "done");
                t.away = true;
                return;
            }
            if let Some(old) = t.pending.take() {
                record_missed(app, t, &old); // previous one never answered
            }
            t.pending = Some(range.clone());
            t.remind_at = None;
            show_checkin(app, &range, s);
            t.cycle += 1;

            let day_over = s.stop_outside_hours && !t.manual_run && !schedule::within(s, Local::now());
            if day_over {
                go_idle(app, t, s, "done");
                notice(app, "dayDone", "That's a wrap", "Working hours are over. Review the day and send it to Tempo.");
                return;
            }
            let long = s.cycles_before_long_break > 0 && t.cycle % s.cycles_before_long_break == 0;
            if s.auto_start_breaks {
                start_break_inner(app, t, s, long);
            } else {
                go_idle(app, t, s, "done");
                t.break_ready = Some(long);
                notice(app, "breakReady", "Block done", if long { "Time for a long break." } else { "Time for a short break." });
            }
        }
        Phase::ShortBreak | Phase::LongBreak => {
            let can_continue = t.manual_run || schedule::within(s, Local::now()) || !s.stop_outside_hours;
            if s.auto_start_work && can_continue {
                let manual = t.manual_run;
                start_work_inner(app, t, s, manual);
                t.manual_run = manual;
            } else {
                go_idle(app, t, s, "done");
                notice(app, "breakOver", "Break's over", "Ready for the next focus block?");
            }
        }
        Phase::Idle => {}
    }
}

/// The user is back after sleep paused the block. A short nap resumes it; a long one (or the end
/// of working hours) saves the part that was worked as missed, to be filled in from History.
fn wake(app: &AppHandle, t: &mut TimerState, s: &Settings, now: DateTime<Local>) {
    let Some(since) = t.slept_at else { return };
    let day_over = s.stop_outside_hours && !t.manual_run && !schedule::within(s, now);
    if now - since < Duration::hours(STALE_SLEEP_HOURS) && !day_over {
        t.thaw(now);
        return;
    }
    let sid = t.session_id.take();
    if let Some(id) = sid {
        let core = app.state::<Core>();
        let _ = db::end_session(&core.db.lock().unwrap(), id, &since.to_rfc3339(), "done");
    }
    let range = PendingCheckin {
        session_id: sid,
        started_at: t.block_mark.unwrap_or(since).to_rfc3339(),
        ended_at: since.to_rfc3339(),
        manual: false,
    };
    record_missed(app, t, &range);
    go_idle(app, t, s, "done");
    t.manual_run = false;
    t.away = true; // the tick starts a fresh block if it's still working hours
}

/// Announces (or repeats) the daily break on the island.
fn show_break_prompt(app: &AppHandle, s: &Settings, p: &Prompt) {
    if s.play_sound {
        island::play_sound(app, "Glass");
    }
    let mins = (p.owed + 59) / 60;
    let every = s.break_reminder_minutes.max(1);
    let (title, body) = if p.first {
        ("Break time", format!("Your {mins} min break has started. Take it, or stay working and be reminded in {every} min."))
    } else {
        ("Time for your break", format!("{mins} min of break still waiting. Next reminder in {every} min."))
    };
    notice(app, "breakTime", title, &body);
}

/// Writes the daily break to the database whenever it changed.
fn persist_break(app: &AppHandle, t: &mut TimerState) {
    let now = t.break_to_save();
    if now != t.saved_break {
        let core = app.state::<Core>();
        match db::set_json(&core.db.lock().unwrap(), daily_break::KEY, &now) {
            Ok(()) => t.saved_break = now,
            Err(e) => eprintln!("could not save the daily break: {e}"),
        }
    }
}

// ---------- public actions ----------

/// Run once at launch: brings back the daily break, resuming it if the app quit during it.
pub fn restore(app: &AppHandle) {
    let saved: Saved = {
        let core = app.state::<Core>();
        let conn = core.db.lock().unwrap();
        db::get_json(&conn, daily_break::KEY).unwrap_or_default()
    };
    with_timer(app, |t, s| {
        let now = Local::now();
        t.quiet_until = Some(now + Duration::seconds(LAUNCH_QUIET_SECS));
        if let Some((left, paused)) = t.restore_break(saved, now) {
            begin_phase(app, t, s, Phase::LongBreak, s.long_break_minutes);
            t.duration = left;
            t.ends_at = Some(Local::now() + Duration::seconds(left));
            t.paused = paused;
            t.paused_remaining = left;
            t.on_daily_break = true;
            t.auto_started_on = Some(now.date_naive()); // the day is already under way
        }
    })
}

fn with_timer<R>(app: &AppHandle, f: impl FnOnce(&mut TimerState, &Settings) -> R) -> R {
    let s = settings(app);
    let core = app.state::<Core>();
    let r = {
        let mut t = core.timer.lock().unwrap();
        let r = f(&mut t, &s);
        persist_break(app, &mut t);
        r
    };
    broadcast(app);
    r
}

pub fn start(app: &AppHandle, kind: &str) {
    with_timer(app, |t, s| {
        t.stopped_on = None;
        match kind {
            "break" => {
                let long = t.break_ready.unwrap_or(false);
                start_break_inner(app, t, s, long)
            }
            "long_break" => start_break_inner(app, t, s, true),
            _ => start_work_inner(app, t, s, true),
        }
    })
}

pub fn pause(app: &AppHandle) {
    with_timer(app, |t, _| {
        if t.phase() != Phase::Idle && !t.paused {
            t.paused_remaining = t.ends_at.map(|e| (e - Local::now()).num_seconds().max(0)).unwrap_or(0);
            t.paused = true;
        }
    })
}

pub fn resume(app: &AppHandle) {
    with_timer(app, |t, _| {
        if t.slept_at.is_some() {
            t.thaw(Local::now());
        } else if t.paused {
            t.ends_at = Some(Local::now() + Duration::seconds(t.paused_remaining));
            t.paused = false;
        }
    })
}

pub fn toggle(app: &AppHandle) {
    let (phase, paused) = {
        let core = app.state::<Core>();
        let t = core.timer.lock().unwrap();
        (t.phase(), t.paused)
    };
    match (phase, paused) {
        (Phase::Idle, _) => start(app, "work"),
        (_, true) => resume(app),
        _ => pause(app),
    }
}

pub fn skip(app: &AppHandle) {
    with_timer(app, |t, s| {
        if t.phase() != Phase::Idle {
            let now = Local::now();
            t.thaw(now);
            t.leave_daily_break(s, now); // skipping it leaves the rest owed
            t.ends_at = Some(now);
            t.paused = false;
            complete_phase(app, t, s, 0, 0.0);
        }
    })
}

/// Drops the running (or waiting) break and starts the next focus block. Does nothing if there is
/// no break, so a late click can't restart a block that is already under way.
pub fn skip_break(app: &AppHandle) {
    with_timer(app, |t, s| {
        if t.on_break() {
            let manual = t.manual_run;
            start_work_inner(app, t, s, manual);
            t.manual_run = manual;
        }
    })
}

pub fn stop(app: &AppHandle) {
    with_timer(app, |t, s| {
        go_idle(app, t, s, "stopped");
        t.break_ready = None;
        let today = Local::now().date_naive();
        t.auto_started_on = Some(today); // don't auto-restart today
        t.stopped_on = Some(today);
        if let Some(b) = t.daily_break.as_mut() {
            b.done = true;
        }
    })
}

/// Starts the daily break. A focus block under way is cut here and checked in, so the time
/// already worked is still logged.
pub fn take_daily_break(app: &AppHandle) {
    with_timer(app, |t, s| {
        let now = Local::now();
        let Some(owed) = t.daily_break.as_ref().filter(|b| b.open(now)).map(|b| b.owed) else { return };
        if t.on_daily_break {
            return;
        }
        t.thaw(now);
        let worked = t
            .block_mark
            .filter(|m| t.phase() == Phase::Work && now - *m >= Duration::minutes(1))
            .map(|m| PendingCheckin {
                session_id: t.session_id,
                started_at: m.to_rfc3339(),
                ended_at: now.to_rfc3339(),
                manual: false,
            });
        if worked.is_some() {
            if let Some(id) = t.session_id.take() {
                let core = app.state::<Core>();
                let _ = db::end_session(&core.db.lock().unwrap(), id, &now.to_rfc3339(), "done");
            }
        }
        t.away = false;
        begin_phase(app, t, s, Phase::LongBreak, s.long_break_minutes);
        t.duration = owed;
        t.ends_at = Some(Local::now() + Duration::seconds(owed));
        t.on_daily_break = true;
        if let Some(range) = worked {
            if let Some(old) = t.pending.take().filter(|p| !p.manual) {
                record_missed(app, t, &old);
            }
            t.pending = Some(range.clone());
            t.remind_at = None;
            show_checkin(app, &range, s);
        }
    })
}

/// "Stay working".
pub fn defer_daily_break(app: &AppHandle) {
    with_timer(app, |t, s| {
        if let Some(b) = t.daily_break.as_mut() {
            b.defer(s, Local::now());
        }
    })
}

/// No daily break today.
pub fn dismiss_daily_break(app: &AppHandle) {
    with_timer(app, |t, _| {
        if let Some(b) = t.daily_break.as_mut() {
            b.done = true;
        }
    })
}

/// Manual check-in (hotkey / tray / pill). Re-opens an unanswered one if it exists.
pub fn checkin_now(app: &AppHandle) {
    with_timer(app, |t, s| {
        if let Some(p) = &t.pending {
            let p = p.clone();
            show_checkin(app, &p, s);
            return;
        }
        let now = Local::now();
        t.thaw(now);
        let (start, sid) = if t.phase() == Phase::Work {
            (t.block_mark.unwrap_or(now), t.session_id)
        } else {
            (now, None)
        };
        let p = PendingCheckin {
            session_id: sid,
            started_at: start.to_rfc3339(),
            ended_at: now.to_rfc3339(),
            manual: true,
        };
        t.pending = Some(p.clone());
        show_checkin(app, &p, s);
    })
}

pub fn pending(app: &AppHandle) -> Option<PendingCheckin> {
    app.state::<Core>().timer.lock().unwrap().pending.clone()
}

pub fn submit_checkin(app: &AppHandle, answers: Vec<AnswerIn>) -> Result<i64, String> {
    let core = app.state::<Core>();
    let result = {
        let mut t = core.timer.lock().unwrap();
        let p = t.pending.clone().ok_or("No check-in is waiting")?;
        let now = Local::now().to_rfc3339();
        let id = {
            let conn = core.db.lock().unwrap();
            let (answers, task) = db::build_answers(&conn, &answers, &now)?;
            let task_id = task.as_ref().map(|t| t.id).or(t.current_task.as_ref().map(|t| t.id));
            let id = db::insert_checkin(
                &conn,
                db::NewCheckin {
                    session_id: p.session_id,
                    started_at: &p.started_at,
                    ended_at: &p.ended_at,
                    task_id,
                    answers: &answers,
                    missed: false,
                    created_at: &now,
                },
            )?;
            if task.is_some() {
                t.current_task = task;
            }
            id
        };
        t.pending = None;
        t.remind_at = None;
        if p.manual && t.phase() == Phase::Work {
            t.block_mark = DateTime::parse_from_rfc3339(&p.ended_at).ok().map(|d| d.with_timezone(&Local));
        }
        Ok(id)
    };
    let _ = app.emit("checkins:changed", ());
    broadcast(app);
    result
}

pub fn skip_checkin(app: &AppHandle) {
    with_timer(app, |t, _| {
        if let Some(p) = t.pending.take() {
            if !p.manual {
                record_missed(app, t, &p); // keep the time slot so it can be backfilled
            }
        }
        t.remind_at = None;
    })
}

pub fn snooze_checkin(app: &AppHandle) {
    with_timer(app, |t, s| {
        if t.pending.is_some() {
            t.remind_at = Some(Local::now() + Duration::minutes(s.snooze_minutes.max(1) as i64));
        }
    })
}

pub fn snapshot(app: &AppHandle) -> Snapshot {
    let s = settings(app);
    let core = app.state::<Core>();
    let t = core.timer.lock().unwrap();
    snapshot_of(&t, &s, Local::now())
}

pub fn broadcast(app: &AppHandle) {
    let snap = snapshot(app);
    let _ = app.emit("timer:tick", &snap);
    tray::update(app, &snap);
}

// ---------- background loop ----------

pub fn tick(app: &AppHandle) {
    let s = settings(app);
    let core = app.state::<Core>();
    let now = Local::now();
    let today = now.date_naive();
    let within = schedule::within(&s, now);
    let idle_secs = idle::seconds();
    let screen_off = idle::display_asleep();
    let prompt = {
        let mut t = core.timer.lock().unwrap();

        // Must come before the phase check, or a block that slept would complete on waking.
        let slept_since = t.last_tick.replace(now).filter(|l| (now - *l).num_seconds() >= SLEEP_GAP_SECS);
        if s.pause_on_sleep {
            if let Some(since) = slept_since.or(screen_off.then_some(now)) {
                t.freeze_for_sleep(since);
            }
        }
        if !screen_off && slept_since.is_none() && idle_secs < 3.0 {
            wake(app, &mut t, &s, now);
        }

        if t.phase() != Phase::Idle && !t.paused {
            if let Some(end) = t.ends_at {
                if now >= end {
                    complete_phase(app, &mut t, &s, (now - end).num_seconds(), idle_secs);
                }
            }
        }

        // Back at the keyboard after being away.
        if t.away && idle_secs < 3.0 {
            t.away = false;
            if within || t.manual_run {
                let manual = t.manual_run;
                start_work_inner(app, &mut t, &s, manual);
                notice(app, "welcomeBack", "Welcome back", "Your last block was saved as missed — fill it in from History. New block started.");
            }
        }

        // Auto-start once per day when the schedule begins and the user is active.
        if t.phase() == Phase::Idle
            && !t.away
            && t.break_ready.is_none()
            && s.auto_start_on_schedule
            && within
            && t.auto_started_on != Some(today)
            && idle_secs < 60.0
        {
            t.auto_started_on = Some(today);
            start_work_inner(app, &mut t, &s, false);
        }

        // Snoozed check-in is due again.
        if let (Some(p), Some(r)) = (t.pending.clone(), t.remind_at) {
            if now >= r {
                t.remind_at = None;
                show_checkin(app, &p, &s);
            }
        }

        let prompt = if t.stopped_on == Some(today) || t.quiet_until.is_some_and(|q| now < q) {
            None
        } else {
            let who = Presence {
                idle_secs,
                slept_since,
                screen_off,
                on_short_break: !t.on_daily_break && matches!(t.phase(), Phase::ShortBreak | Phase::LongBreak),
            };
            let taking = t.on_daily_break;
            daily_break::update(&mut t.daily_break, &s, now, who, taking)
        };
        persist_break(app, &mut t);
        prompt
    };
    broadcast(app);
    // After the broadcast, so the island already knows the break is due when the notice arrives.
    if let Some(p) = prompt {
        show_break_prompt(app, &s, &p);
    }
}

pub fn spawn_loop(app: AppHandle) {
    std::thread::Builder::new()
        .name("pomo-timer".into())
        .spawn(move || loop {
            tick(&app);
            // align to the next wall-clock second so the countdown looks steady
            let ms = 1000 - (Local::now().timestamp_subsec_millis() as u64 % 1000);
            std::thread::sleep(std::time::Duration::from_millis(ms.max(50)));
        })
        .expect("spawn timer thread");
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 11, 29, h, m, 0).unwrap()
    }
    /// A 20 min focus block that started at 10:00.
    fn block() -> TimerState {
        TimerState {
            phase: Some(Phase::Work),
            duration: 1200,
            ends_at: Some(at(10, 20)),
            block_mark: Some(at(10, 0)),
            ..Default::default()
        }
    }

    #[test]
    fn sleep_pauses_and_is_not_logged() {
        let mut t = block();
        t.freeze_for_sleep(at(10, 5));
        assert!(t.paused);
        assert_eq!(t.remaining(at(11, 0)), 15 * 60);
        t.freeze_for_sleep(at(10, 30)); // still the same sleep
        assert_eq!(t.slept_at, Some(at(10, 5)));
        t.thaw(at(11, 0));
        assert!(!t.paused);
        assert_eq!(t.ends_at, Some(at(11, 15)));
        assert_eq!(t.block_mark, Some(at(10, 55))); // 5 min worked before sleeping
    }

    /// The daily break as announced at 10:00, 30 min long.
    fn announced() -> TimerState {
        let s = Settings { break_time_enabled: true, break_time: "10:00".into(), ..Default::default() };
        let mut t = TimerState::default();
        daily_break::update(&mut t.daily_break, &s, at(10, 0), Presence::default(), false);
        t
    }

    /// Saves to a database and loads into a fresh timer, as quitting and reopening would.
    fn restart(t: &TimerState, now: DateTime<Local>) -> (TimerState, Option<(i64, bool)>) {
        let conn = db::open(std::path::Path::new(":memory:")).unwrap();
        db::set_json(&conn, daily_break::KEY, &t.break_to_save()).unwrap();
        let mut fresh = TimerState::default();
        let resume = fresh.restore_break(db::get_json(&conn, daily_break::KEY).unwrap(), now);
        (fresh, resume)
    }

    #[test]
    fn daily_break_survives_a_restart() {
        let mut t = announced();
        t.daily_break.as_mut().unwrap().done = true;
        t.stopped_on = Some(at(10, 0).date_naive());
        let (fresh, resume) = restart(&t, at(10, 2));
        assert_eq!(resume, None);
        assert_eq!(fresh.daily_break, t.daily_break);
        assert_eq!(fresh.stopped_on, t.stopped_on);

        // taken, then dismissed or finished: it isn't announced a second time
        let s = Settings { break_time_enabled: true, break_time: "10:00".into(), ..Default::default() };
        let mut slot = fresh.daily_break;
        assert_eq!(daily_break::update(&mut slot, &s, at(10, 3), Presence::default(), false), None);
    }

    #[test]
    fn quitting_during_the_break_resumes_it() {
        let t = TimerState { phase: Some(Phase::LongBreak), on_daily_break: true, ends_at: Some(at(10, 30)), ..announced() };
        assert_eq!(restart(&t, at(10, 10)).1, Some((20 * 60, false)));

        let (fresh, resume) = restart(&t, at(10, 45));
        assert_eq!(resume, None);
        assert!(fresh.daily_break.unwrap().done);

        let t = TimerState { paused: true, paused_remaining: 600, ..t };
        assert_eq!(restart(&t, at(11, 0)).1, Some((600, true)));
    }

    #[test]
    fn sleep_leaves_breaks_and_manual_pauses_alone() {
        let mut t = TimerState { phase: Some(Phase::ShortBreak), ..block() };
        t.freeze_for_sleep(at(10, 5));
        assert!(!t.paused);

        let mut t = TimerState { paused: true, paused_remaining: 60, ..block() };
        t.freeze_for_sleep(at(10, 5));
        t.thaw(at(11, 0));
        assert!(t.paused);
        assert_eq!(t.block_mark, Some(at(10, 0)));
    }
}
