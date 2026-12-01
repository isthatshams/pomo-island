mod autosend;
mod commands;
mod daily_break;
mod db;
mod export;
mod idle;
mod island;
mod models;
mod schedule;
mod sync;
mod timer;
mod tray;
mod update;

use models::Settings;
use rusqlite::Connection;
use std::sync::{Mutex, RwLock};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// Shared app state.
pub struct Core {
    pub db: Mutex<Connection>,
    pub settings: RwLock<Settings>,
    pub timer: Mutex<timer::TimerState>,
}

pub fn show_main(app: &AppHandle, section: Option<String>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        if let Some(s) = section {
            let _ = w.emit("main:navigate", s);
        }
    }
}

/// Side effects of settings: launch-at-login and the global check-in hotkey.
pub fn apply_settings(app: &AppHandle, new: &Settings, old: Option<&Settings>) {
    // Dock icon: menu-bar-only by default, like Raycast or Bartender.
    #[cfg(target_os = "macos")]
    if old.map(|o| o.show_in_dock != new.show_in_dock).unwrap_or(true) {
        let policy = if new.show_in_dock { tauri::ActivationPolicy::Regular } else { tauri::ActivationPolicy::Accessory };
        let _ = app.set_activation_policy(policy);
        if old.is_some() {
            show_main(app, None); // switching policy can push the window behind other apps
        }
    }

    // Only register the login item for real (bundled) builds, not `tauri dev`.
    if !cfg!(debug_assertions) {
        let auto = app.autolaunch();
        let enabled = auto.is_enabled().unwrap_or(false);
        if new.launch_at_login && !enabled {
            let _ = auto.enable();
        } else if !new.launch_at_login && enabled {
            let _ = auto.disable();
        }
    }

    if old.map(|o| o.checkin_hotkey != new.checkin_hotkey).unwrap_or(true) {
        let gs = app.global_shortcut();
        let _ = gs.unregister_all();
        if !new.checkin_hotkey.trim().is_empty() {
            if let Err(e) = gs.register(new.checkin_hotkey.as_str()) {
                eprintln!("could not register hotkey {:?}: {e}", new.checkin_hotkey);
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app, None)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        timer::checkin_now(app);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            let conn = db::open(&dir.join("pomo.db"))?;
            let settings = db::get_settings(&conn)?;
            let current_task = db::last_task(&conn)?;

            app.manage(Core {
                db: Mutex::new(conn),
                settings: RwLock::new(settings.clone()),
                timer: Mutex::new(timer::TimerState { current_task, ..Default::default() }),
            });

            if let Some(win) = app.get_webview_window("island") {
                island::configure(&win);
            }
            tray::build(app.handle())?;
            apply_settings(app.handle(), &settings, None);

            let launched_at_login = std::env::args().any(|a| a == "--autostart");
            if !settings.onboarded && !launched_at_login {
                show_main(app.handle(), None);
            }

            timer::restore(app.handle());
            timer::spawn_loop(app.handle().clone());
            island::spawn_hover_watch(app.handle().clone());

            autosend::spawn(app.handle().clone());
            app.manage(update::Updates::default());
            update::spawn(app.handle().clone());

            // Keep the task picker's Jira issues fresh (quietly skipped when not connected).
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let connected = sync::status(&handle.state::<Core>().db.lock().unwrap()).is_ok_and(|s| s.jira_connected);
                if connected {
                    if let Err(e) = commands::refresh_issues(&handle) {
                        eprintln!("jira refresh failed: {e}");
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the settings window just hides it; the app lives in the menu bar.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::list_questions,
            commands::save_question,
            commands::delete_question,
            commands::reorder_questions,
            commands::list_tasks,
            commands::timer_snapshot,
            commands::timer_start,
            commands::timer_pause,
            commands::timer_resume,
            commands::timer_skip,
            commands::timer_skip_break,
            commands::break_take,
            commands::break_defer,
            commands::break_dismiss,
            commands::timer_stop,
            commands::checkin_now,
            commands::pending_checkin,
            commands::submit_checkin,
            commands::skip_checkin,
            commands::snooze_checkin,
            commands::current_task,
            commands::list_checkins,
            commands::update_checkin,
            commands::delete_checkin,
            commands::export_data,
            commands::island_geometry,
            commands::island_layout,
            commands::island_hide,
            commands::island_release_focus,
            commands::open_main,
            commands::integration_status,
            commands::jira_connect,
            commands::jira_refresh,
            commands::tempo_connect,
            commands::integration_disconnect,
            commands::sync_preview,
            commands::sync_push,
            commands::open_link,
            commands::set_auto_send,
            commands::update_status,
            commands::update_check,
            commands::update_install,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Pomo Island")
        .run(|app, event| {
            // Clicking the Dock icon (when shown) reopens the main window.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show_main(app, None);
            }
        });
}
