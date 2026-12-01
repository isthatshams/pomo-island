use crate::timer::{self, Phase, Snapshot};
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Manager, Wry};

pub struct TrayItems {
    status: MenuItem<Wry>,
    toggle: MenuItem<Wry>,
    skip: MenuItem<Wry>,
    stop: MenuItem<Wry>,
    last: Mutex<Option<Snapshot>>,
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "Not running", false, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "Start focus block", true, None::<&str>)?;
    let skip = MenuItem::with_id(app, "skip", "Skip to next phase", false, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", "Stop for today", false, None::<&str>)?;
    let checkin = MenuItem::with_id(app, "checkin", "Check in now", true, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "Open Pomo Island…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &status,
            &PredefinedMenuItem::separator(app)?,
            &toggle,
            &skip,
            &stop,
            &checkin,
            &PredefinedMenuItem::separator(app)?,
            &open,
            &quit,
        ],
    )?;

    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray@2x.png"))?;
    tauri::tray::TrayIconBuilder::with_id("main")
        .icon_templated(icon)
        .tooltip("Pomo Island")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "toggle" => timer::toggle(app),
            "skip" => timer::skip(app),
            "stop" => timer::stop(app),
            "checkin" => timer::checkin_now(app),
            "open" => crate::show_main(app, None),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    app.manage(TrayItems { status, toggle, skip, stop, last: Mutex::new(None) });
    Ok(())
}

fn mmss(secs: i64) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

/// Updates the menu-bar title and menu. Tray objects live on the main thread, and Tauri's tray
/// setters block until the main thread runs them, so from any other thread we hand the whole update
/// over (fire-and-forget) instead of calling them directly. Calling them from the timer thread while
/// holding `last` deadlocked against a main-thread command (e.g. `save_settings`) that also
/// broadcasts and waited on `last`.
pub fn update(app: &AppHandle, snap: &Snapshot) {
    #[cfg(target_os = "macos")]
    if objc2::MainThreadMarker::new().is_none() {
        let (app2, snap) = (app.clone(), snap.clone());
        let _ = app.run_on_main_thread(move || apply(&app2, &snap));
        return;
    }
    apply(app, snap);
}

fn apply(app: &AppHandle, snap: &Snapshot) {
    let Some(items) = app.try_state::<TrayItems>() else { return };
    let mut last = items.last.lock().unwrap();
    if last.as_ref() == Some(snap) {
        return;
    }

    // The icon carries identity; the title is only the countdown.
    let title = match (snap.phase, snap.paused) {
        (Phase::Idle, _) => String::new(),
        (_, true) => format!("{} paused", mmss(snap.remaining)),
        (Phase::ShortBreak | Phase::LongBreak, _) => format!("Break {}", mmss(snap.remaining)),
        _ => mmss(snap.remaining),
    };
    if let Some(tray) = app.tray_by_id("main") {
        let _ = tray.set_title(Some(title));
    }

    // Menu text only changes on state transitions, not every second.
    let changed = last
        .as_ref()
        .map(|l| {
            l.phase != snap.phase || l.paused != snap.paused || l.daily_break != snap.daily_break || l.current_task != snap.current_task
        })
        .unwrap_or(true);
    if changed {
        let status = match snap.phase {
            Phase::Idle if snap.away => "Away — paused".to_string(),
            Phase::Idle => "Not running".to_string(),
            Phase::Work => format!(
                "Focus {}/{}{}",
                (snap.cycle % snap.cycles_before_long_break.max(1)) + 1,
                snap.cycles_before_long_break,
                snap.current_task.as_ref().map(|t| format!(" · {t}")).unwrap_or_default()
            ),
            Phase::ShortBreak | Phase::LongBreak if snap.daily_break => "Daily break".into(),
            Phase::ShortBreak => "Short break".into(),
            Phase::LongBreak => "Long break".into(),
        };
        let _ = items.status.set_text(status);
        let _ = items.toggle.set_text(match (snap.phase, snap.paused) {
            (Phase::Idle, _) => "Start focus block",
            (_, true) => "Resume",
            _ => "Pause",
        });
        let running = snap.phase != Phase::Idle;
        let _ = items.skip.set_enabled(running);
        let _ = items.stop.set_enabled(running);
    }
    *last = Some(snap.clone());
}
