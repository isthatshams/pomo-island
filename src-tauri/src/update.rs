//! Updates from GitHub Releases. The app looks for a newer signed build at launch and every few
//! hours, but only installs when asked, so it never restarts in the middle of a block on its own.
//! The endpoint and public key are in `tauri.conf.json` under `plugins.updater`.

use crate::timer;
use serde::Serialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Default)]
pub struct Updates {
    available: Mutex<Option<Update>>,
    installing: AtomicBool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The running version.
    version: String,
    /// A newer version that can be installed.
    available: Option<String>,
}

pub fn status(app: &AppHandle) -> Status {
    Status {
        version: app.package_info().version.to_string(),
        available: app.state::<Updates>().available.lock().unwrap().as_ref().map(|u| u.version.clone()),
    }
}

pub async fn check(app: &AppHandle) -> Result<Status, String> {
    let found = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?;
    *app.state::<Updates>().available.lock().unwrap() = found;
    let s = status(app);
    let _ = app.emit("update:changed", &s);
    Ok(s)
}

/// Downloads, verifies and installs the available update, then restarts. On Linux, `.deb` and
/// `.rpm` installs ask for the user's password.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    if timer::pending(app).is_some() {
        return Err("Answer or skip the waiting check-in first".into());
    }
    let state = app.state::<Updates>();
    let update = state.available.lock().unwrap().clone().ok_or("No update is available")?;
    if state.installing.swap(true, Ordering::SeqCst) {
        return Err("The update is already installing".into());
    }
    let result = async {
        let bytes = update.download(|_, _| {}, || {}).await?;
        // Installing can wait on a password prompt, so keep it off the async workers.
        tauri::async_runtime::spawn_blocking(move || update.install(bytes)).await?
    }
    .await;
    if let Err(e) = result {
        state.installing.store(false, Ordering::SeqCst);
        return Err(e.to_string());
    }
    // A check-in that came up during the download is saved as missed, and the session is closed.
    timer::skip_checkin(app);
    timer::stop(app);
    app.restart();
}

pub fn spawn(app: AppHandle) {
    // A development build must not replace itself with a release.
    if cfg!(debug_assertions) {
        return;
    }
    std::thread::Builder::new()
        .name("pomo-update".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(30)); // let launch settle
            loop {
                if let Err(e) = tauri::async_runtime::block_on(check(&app)) {
                    eprintln!("update check: {e}");
                }
                std::thread::sleep(CHECK_EVERY);
            }
        })
        .expect("spawn update thread");
}
