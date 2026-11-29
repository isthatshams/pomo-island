//! Timer state machine. Runs on a background thread that ticks every second.
//!
//! Idle ─start─▶ Work ─done─▶ (check-in) ─▶ Short/Long Break ─done─▶ Work …
//!
//! Lock order (to avoid deadlocks): timer → db. Never take `timer` while holding `db`.

use crate::models::{Answer, AnswerIn, Settings, Task};
use crate::{Core, db, idle, island, schedule, tray};
use chrono::{DateTime, Duration, Local, NaiveDate};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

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
    /// breakReady | breakOver | welcomeBack | dayDone | tempoSent | tempoFailed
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
}

impl TimerState {
    pub fn phase(&self) -> Phase {
        self.phase.unwrap_or(Phase::Idle)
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
    pub within_schedule: bool,
    pub away: bool,
}

pub fn snapshot_of(t: &TimerState, s: &Settings, now: DateTime<Local>) -> Snapshot {
    let remaining = if t.paused {
        t.paused_remaining
    } else {
        t.ends_at.map(|e| (e - now).num_seconds().max(0)).unwrap_or(0)
    };
    Snapshot {
        phase: t.phase(),
        paused: t.paused,
        remaining,
        duration: t.duration,
        cycle: t.cycle,
        cycles_before_long_break: s.cycles_before_long_break,
        current_task: t.current_task.as_ref().map(|t| t.title.clone()),
        has_pending: t.pending.is_some(),
        within_schedule: schedule::within(s, now),
        away: t.away,
    }
}

fn settings(app: &AppHandle) -> Settings {
    app.state::<Core>().settings.read().unwrap().clone()
}

// ---------- transitions (caller holds the timer lock) ----------

fn begin_phase(app: &AppHandle, t: &mut TimerState, phase: Phase, minutes: u32) {
    let core = app.state::<Core>();
    let now = Local::now();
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

fn go_idle(app: &AppHandle, t: &mut TimerState, status: &str) {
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
    begin_phase(app, t, Phase::Work, s.work_minutes);
}

fn start_break_inner(app: &AppHandle, t: &mut TimerState, s: &Settings, long: bool) {
    if long {
        begin_phase(app, t, Phase::LongBreak, s.long_break_minutes);
    } else {
        begin_phase(app, t, Phase::ShortBreak, s.short_break_minutes);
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
                go_idle(app, t, "done");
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
                go_idle(app, t, "done");
                notice(app, "dayDone", "That's a wrap", "Working hours are over. Review the day and send it to Tempo.");
                return;
            }
            let long = s.cycles_before_long_break > 0 && t.cycle % s.cycles_before_long_break == 0;
            if s.auto_start_breaks {
                start_break_inner(app, t, s, long);
            } else {
                go_idle(app, t, "done");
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
                go_idle(app, t, "done");
                notice(app, "breakOver", "Break's over", "Ready for the next focus block?");
            }
        }
        Phase::Idle => {}
    }
}

// ---------- public actions ----------

fn with_timer<R>(app: &AppHandle, f: impl FnOnce(&mut TimerState, &Settings) -> R) -> R {
    let s = settings(app);
    let core = app.state::<Core>();
    let r = {
        let mut t = core.timer.lock().unwrap();
        f(&mut t, &s)
    };
    broadcast(app);
    r
}

pub fn start(app: &AppHandle, kind: &str) {
    with_timer(app, |t, s| match kind {
        "break" => {
            let long = t.break_ready.unwrap_or(false);
            start_break_inner(app, t, s, long)
        }
        "long_break" => start_break_inner(app, t, s, true),
        _ => start_work_inner(app, t, s, true),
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
        if t.paused {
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
            t.ends_at = Some(Local::now());
            t.paused = false;
            complete_phase(app, t, s, 0, 0.0);
        }
    })
}

pub fn stop(app: &AppHandle) {
    with_timer(app, |t, _| {
        go_idle(app, t, "stopped");
        t.break_ready = None;
        t.auto_started_on = Some(Local::now().date_naive()); // don't auto-restart today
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
    {
        let mut t = core.timer.lock().unwrap();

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
    }
    broadcast(app);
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
