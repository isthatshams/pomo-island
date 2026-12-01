use crate::models::*;
use crate::timer::{self, PendingCheckin, Snapshot};
use crate::sync::{self, Jira, SyncEntry, Tempo};
use crate::{Core, db, export, island, update};
use chrono::Local;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

type R<T> = Result<T, String>;

// ---------- settings ----------

#[tauri::command]
pub fn get_settings(core: State<Core>) -> Settings {
    core.settings.read().unwrap().clone()
}

#[tauri::command]
pub fn save_settings(app: AppHandle, core: State<Core>, settings: Settings) -> R<Settings> {
    let mut s = settings;
    s.work_minutes = s.work_minutes.clamp(1, 240);
    s.short_break_minutes = s.short_break_minutes.clamp(1, 120);
    s.long_break_minutes = s.long_break_minutes.clamp(1, 240);
    s.snooze_minutes = s.snooze_minutes.clamp(1, 120);
    s.idle_threshold_minutes = s.idle_threshold_minutes.clamp(1, 120);
    s.break_time_minutes = s.break_time_minutes.clamp(1, 240);
    s.break_reminder_minutes = s.break_reminder_minutes.clamp(1, 120);
    s.active_days.sort_unstable();
    s.active_days.dedup();
    s.active_days.retain(|d| *d < 7);

    db::save_settings(&core.db.lock().unwrap(), &s)?;
    let old = std::mem::replace(&mut *core.settings.write().unwrap(), s.clone());
    crate::apply_settings(&app, &s, Some(&old));
    let _ = app.emit("settings:changed", &s);
    timer::broadcast(&app);
    Ok(s)
}

// ---------- questions ----------

#[tauri::command]
pub fn list_questions(core: State<Core>, include_archived: Option<bool>) -> R<Vec<Question>> {
    db::list_questions(&core.db.lock().unwrap(), include_archived.unwrap_or(false))
}

#[tauri::command]
pub fn save_question(app: AppHandle, core: State<Core>, question: Question) -> R<Question> {
    if question.label.trim().is_empty() {
        return Err("Question text can't be empty".into());
    }
    let q = db::save_question(&core.db.lock().unwrap(), &question)?;
    let _ = app.emit("questions:changed", ());
    Ok(q)
}

#[tauri::command]
pub fn delete_question(app: AppHandle, core: State<Core>, id: i64) -> R<()> {
    db::delete_question(&core.db.lock().unwrap(), id)?;
    let _ = app.emit("questions:changed", ());
    Ok(())
}

#[tauri::command]
pub fn reorder_questions(app: AppHandle, core: State<Core>, ids: Vec<i64>) -> R<()> {
    db::reorder_questions(&core.db.lock().unwrap(), &ids)?;
    let _ = app.emit("questions:changed", ());
    Ok(())
}

#[tauri::command]
pub fn list_tasks(core: State<Core>) -> R<Vec<Task>> {
    db::list_tasks(&core.db.lock().unwrap(), 500)
}

// ---------- timer ----------

#[tauri::command]
pub fn timer_snapshot(app: AppHandle) -> Snapshot {
    timer::snapshot(&app)
}

#[tauri::command]
pub fn timer_start(app: AppHandle, kind: Option<String>) {
    timer::start(&app, kind.as_deref().unwrap_or("work"))
}

#[tauri::command]
pub fn timer_pause(app: AppHandle) {
    timer::pause(&app)
}

#[tauri::command]
pub fn timer_resume(app: AppHandle) {
    timer::resume(&app)
}

#[tauri::command]
pub fn timer_skip(app: AppHandle) {
    timer::skip(&app)
}

#[tauri::command]
pub fn timer_skip_break(app: AppHandle) {
    timer::skip_break(&app)
}

#[tauri::command]
pub fn break_take(app: AppHandle) {
    timer::take_daily_break(&app)
}

#[tauri::command]
pub fn break_defer(app: AppHandle) {
    timer::defer_daily_break(&app)
}

#[tauri::command]
pub fn break_dismiss(app: AppHandle) {
    timer::dismiss_daily_break(&app)
}

#[tauri::command]
pub fn timer_stop(app: AppHandle) {
    timer::stop(&app)
}

// ---------- check-ins ----------

#[tauri::command]
pub fn checkin_now(app: AppHandle) {
    timer::checkin_now(&app)
}

#[tauri::command]
pub fn pending_checkin(app: AppHandle) -> Option<PendingCheckin> {
    timer::pending(&app)
}

#[tauri::command]
pub fn submit_checkin(app: AppHandle, answers: Vec<AnswerIn>) -> R<i64> {
    timer::submit_checkin(&app, answers)
}

#[tauri::command]
pub fn skip_checkin(app: AppHandle) {
    timer::skip_checkin(&app)
}

#[tauri::command]
pub fn snooze_checkin(app: AppHandle) {
    timer::snooze_checkin(&app)
}

#[tauri::command]
pub fn current_task(core: State<Core>) -> Option<Task> {
    core.timer.lock().unwrap().current_task.clone()
}

#[tauri::command]
pub fn list_checkins(core: State<Core>, from: String, to: String) -> R<Vec<Checkin>> {
    db::list_checkins(&core.db.lock().unwrap(), &from, &to)
}

/// Edit or backfill (missed → answered) a saved check-in.
#[tauri::command]
pub fn update_checkin(
    app: AppHandle,
    core: State<Core>,
    id: i64,
    started_at: String,
    ended_at: String,
    answers: Vec<AnswerIn>,
) -> R<()> {
    {
        let conn = core.db.lock().unwrap();
        let (answers, task) = db::build_answers(&conn, &answers, &Local::now().to_rfc3339())?;
        db::update_checkin(&conn, id, &started_at, &ended_at, task.map(|t| t.id), &answers, answers.is_empty())?;
    }
    let _ = app.emit("checkins:changed", ());
    Ok(())
}

#[tauri::command]
pub fn delete_checkin(app: AppHandle, core: State<Core>, id: i64) -> R<()> {
    db::delete_checkin(&core.db.lock().unwrap(), id)?;
    let _ = app.emit("checkins:changed", ());
    Ok(())
}

/// Writes an export to ~/Downloads and reveals it in Finder. Returns the path.
#[tauri::command]
pub fn export_data(app: AppHandle, core: State<Core>, format: String, from: String, to: String) -> R<String> {
    let rows = db::list_checkins(&core.db.lock().unwrap(), &from, &to)?;
    let (body, ext) = if format == "json" {
        (serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?, "json")
    } else {
        (export::to_csv(&rows), "csv")
    };
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    let path = dir.join(format!("pomo-island_{from}_to_{to}.{ext}"));
    std::fs::write(&path, body).map_err(|e| e.to_string())?;
    let _ = app.opener().reveal_item_in_dir(&path);
    Ok(path.display().to_string())
}

// ---------- windows ----------

#[tauri::command]
pub fn island_geometry(app: AppHandle) -> island::Geometry {
    island::geometry(&app)
}

#[tauri::command]
pub fn island_layout(app: AppHandle, width: f64, height: f64, focus: Option<bool>) {
    island::layout(&app, width, height, focus.unwrap_or(false))
}

#[tauri::command]
pub fn island_hide(app: AppHandle) {
    island::hide(&app)
}

#[tauri::command]
pub fn island_release_focus(app: AppHandle) {
    island::release_focus(&app)
}

#[tauri::command]
pub fn open_main(app: AppHandle, section: Option<String>) {
    crate::show_main(&app, section)
}

// ---------- Jira + Tempo ----------
// Network calls run on Tauri's async pool (`async` attribute) so the UI never blocks, and the DB
// lock is only held between requests, never across one.

fn integration_changed(app: &AppHandle, core: &Core) -> R<sync::Status> {
    let s = sync::status(&core.db.lock().unwrap())?;
    let _ = app.emit("integration:changed", &s);
    Ok(s)
}

#[tauri::command]
pub fn integration_status(core: State<Core>) -> R<sync::Status> {
    sync::status(&core.db.lock().unwrap())
}

/// Pulls the issues matching the saved JQL into the task picker. Returns how many came back.
pub fn refresh_issues(app: &AppHandle) -> R<usize> {
    let core = app.state::<Core>();
    let i = sync::load(&core.db.lock().unwrap())?;
    let token = sync::secret(sync::JIRA).ok_or("Connect Jira in Settings first.")?;
    let issues = Jira::new(&i.jira_site, &i.jira_email, &token).search(&i.jql)?;
    {
        let conn = core.db.lock().unwrap();
        for (id, key, summary) in &issues {
            db::upsert_jira_task(&conn, id, key, summary)?;
        }
        let mut i = sync::load(&conn)?;
        i.issues_synced_at = Some(Local::now().to_rfc3339());
        sync::save(&conn, &i)?;
    }
    let _ = app.emit("tasks:changed", ());
    Ok(issues.len())
}

#[tauri::command(async)]
pub fn jira_connect(app: AppHandle, core: State<Core>, site: String, email: String, token: String, jql: Option<String>) -> R<sync::Status> {
    let site = sync::normalize_site(&site);
    if site.is_empty() || !site.contains('.') {
        return Err("Enter your Jira site, like yourcompany.atlassian.net.".into());
    }
    if !email.contains('@') {
        return Err("Enter the email you sign in to Jira with.".into());
    }
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("Paste your Atlassian API token.".into());
    }
    let (account_id, display_name) = Jira::new(&site, &email, &token).myself()?;
    sync::set_secret(sync::JIRA, &token)?;
    {
        let conn = core.db.lock().unwrap();
        let mut i = sync::load(&conn)?;
        i.jira_site = site;
        i.jira_email = email.trim().to_string();
        i.account_id = account_id;
        i.display_name = display_name;
        if let Some(q) = jql.filter(|q| !q.trim().is_empty()) {
            i.jql = q.trim().to_string();
        }
        sync::save(&conn, &i)?;
    }
    // Connected either way; a bad JQL shows up when they press Refresh.
    let fetched = refresh_issues(&app);
    let s = integration_changed(&app, &core)?;
    fetched.map(|_| s).map_err(|e| format!("Connected, but loading issues failed: {e}"))
}

#[tauri::command(async)]
pub fn jira_refresh(app: AppHandle, core: State<Core>) -> R<sync::Status> {
    refresh_issues(&app)?;
    integration_changed(&app, &core)
}

#[tauri::command(async)]
pub fn tempo_connect(app: AppHandle, core: State<Core>, token: String) -> R<sync::Status> {
    let token = token.trim().to_string();
    if token.is_empty() {
        return Err("Paste your Tempo API token.".into());
    }
    let account = sync::load(&core.db.lock().unwrap())?.account_id;
    if account.is_empty() {
        return Err("Connect Jira first. Tempo logs time against your Jira account.".into());
    }
    Tempo::new(&token).check(&account, &Local::now().format("%Y-%m-%d").to_string())?;
    sync::set_secret(sync::TEMPO_KEY, &token)?;
    integration_changed(&app, &core)
}

#[tauri::command]
pub fn integration_disconnect(app: AppHandle, core: State<Core>, service: String) -> R<sync::Status> {
    match service.as_str() {
        "jira" => {
            sync::delete_secret(sync::JIRA);
            let conn = core.db.lock().unwrap();
            let mut i = sync::load(&conn)?;
            i.account_id.clear();
            i.display_name.clear();
            sync::save(&conn, &i)?;
        }
        "tempo" => sync::delete_secret(sync::TEMPO_KEY),
        _ => return Err(format!("Unknown service {service}")),
    }
    integration_changed(&app, &core)
}

#[tauri::command]
pub fn sync_preview(core: State<Core>, day: String) -> R<Vec<SyncEntry>> {
    sync::preview(&core.db.lock().unwrap(), &day)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushIn {
    pub task_id: i64,
    pub description: Option<String>,
}

#[derive(serde::Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub created: u32,
    pub updated: u32,
    pub deleted: u32,
    pub unchanged: u32,
    pub failed: Vec<PushFailure>,
}

#[derive(serde::Serialize)]
pub struct PushFailure {
    pub title: String,
    pub error: String,
}

/// Sends the picked entries of a day to Tempo. Safe to run again: synced entries are updated in place.
#[tauri::command(async)]
pub fn sync_push(app: AppHandle, day: String, entries: Vec<PushIn>) -> R<PushResult> {
    push_day(&app, &day, Some(entries))
}

/// `picks: None` sends everything that needs it (new, changed, removed) with the generated notes;
/// used by auto-send.
pub fn push_day(app: &AppHandle, day: &str, picks: Option<Vec<PushIn>>) -> R<PushResult> {
    let core = app.state::<Core>();
    let (integ, current) = {
        let conn = core.db.lock().unwrap();
        (sync::load(&conn)?, sync::preview(&conn, day)?)
    };
    let picks = picks.unwrap_or_else(|| {
        current
            .iter()
            .filter(|e| matches!(e.status.as_str(), "new" | "changed" | "removed"))
            .map(|e| PushIn { task_id: e.task_id, description: None })
            .collect()
    });
    let mut out = PushResult::default();
    if picks.is_empty() {
        return Ok(out);
    }
    let jira_token = sync::secret(sync::JIRA).filter(|_| !integ.account_id.is_empty()).ok_or("Connect Jira in Settings first.")?;
    let tempo_token = sync::secret(sync::TEMPO_KEY).ok_or("Connect Tempo in Settings first.")?;
    let jira = Jira::new(&integ.jira_site, &integ.jira_email, &jira_token);
    let tempo = Tempo::new(&tempo_token);
    let now = Local::now().to_rfc3339();

    for pick in picks {
        let Some(e) = current.iter().find(|e| e.task_id == pick.task_id) else { continue };
        let result = (|| -> R<&'static str> {
            match e.status.as_str() {
                "noIssue" => Err("This task has no Jira key. Rename it to include one, like ABC-123.".into()),
                "removed" => {
                    tempo.delete(e.tempo_id.as_deref().unwrap_or_default())?;
                    db::delete_worklog(&core.db.lock().unwrap(), day, e.task_id)?;
                    Ok("deleted")
                }
                _ => {
                    let desc = pick
                        .description
                        .map(|d| d.trim().to_string())
                        .filter(|d| !d.is_empty())
                        .unwrap_or_else(|| e.description.clone());
                    if e.status == "synced" && desc == e.description {
                        return Ok("unchanged");
                    }
                    let cached = db::task_jira(&core.db.lock().unwrap(), e.task_id)?.and_then(|t| t.2);
                    let issue_id = match cached {
                        Some(id) => id,
                        None => {
                            let id = jira.issue_id(e.jira_key.as_deref().unwrap_or_default())?;
                            db::set_task_jira_id(&core.db.lock().unwrap(), e.task_id, &id)?;
                            id
                        }
                    };
                    let mut w = db::WorklogRow {
                        task_id: e.task_id,
                        tempo_id: e.tempo_id.clone(),
                        seconds: e.seconds,
                        start_time: e.start_time.clone(),
                        description: desc,
                        source_desc: e.source_desc.clone(),
                    };
                    w.tempo_id = Some(tempo.upsert(&issue_id, &integ.account_id, day, &w)?);
                    db::save_worklog(&core.db.lock().unwrap(), day, &w, &now)?;
                    Ok(if e.tempo_id.is_some() { "updated" } else { "created" })
                }
            }
        })();
        match result {
            Ok("created") => out.created += 1,
            Ok("updated") => out.updated += 1,
            Ok("deleted") => out.deleted += 1,
            Ok(_) => out.unchanged += 1,
            Err(error) => out.failed.push(PushFailure { title: e.title.clone(), error }),
        }
    }
    let _ = app.emit("worklogs:changed", day);
    Ok(out)
}

#[tauri::command]
pub fn set_auto_send(app: AppHandle, core: State<Core>, on: bool) -> R<sync::Status> {
    {
        let conn = core.db.lock().unwrap();
        let mut i = sync::load(&conn)?;
        if on && !i.auto_send {
            // Only days from now on: never push history from before the switch was turned on.
            i.auto_send_since = Some(Local::now().format("%Y-%m-%d").to_string());
        }
        i.auto_send = on;
        sync::save(&conn, &i)?;
    }
    integration_changed(&app, &core)
}

/// Opens one of the known help pages (token settings) in the browser.
#[tauri::command]
pub fn open_link(app: AppHandle, core: State<Core>, which: String) -> R<()> {
    let site = sync::load(&core.db.lock().unwrap())?.jira_site;
    let url = match which.as_str() {
        "jira-token" => "https://id.atlassian.com/manage-profile/security/api-tokens".to_string(),
        "tempo-token" => format!("https://{site}/plugins/servlet/ac/io.tempo.jira/tempo-app#!/configuration/api-integration"),
        "tempo-timesheet" => format!("https://{site}/plugins/servlet/ac/io.tempo.jira/tempo-app#!/my-work/week"),
        _ => return Err(format!("Unknown link {which}")),
    };
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

// ---------- updates ----------

#[tauri::command]
pub fn update_status(app: AppHandle) -> update::Status {
    update::status(&app)
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> R<update::Status> {
    update::check(&app).await
}

#[tauri::command]
pub async fn update_install(app: AppHandle) -> R<()> {
    update::install(&app).await
}
