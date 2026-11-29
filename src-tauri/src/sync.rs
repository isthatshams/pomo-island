//! Jira Cloud (issues for the task picker) + Tempo (worklogs).
//!
//! Secrets live in the macOS Keychain (service `com.shams.pomoisland`), never in SQLite or the UI.
//! Everything here does blocking HTTP, so commands that call it run off the main thread and
//! never hold the DB lock across a request.

use crate::db::{self, WorklogRow};
use crate::models::Checkin;
use base64::Engine;
use chrono::{DateTime, FixedOffset};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

pub const DEFAULT_JQL: &str = "assignee = currentUser() AND statusCategory != Done ORDER BY updated DESC";
const TEMPO: &str = "https://api.tempo.io/4";

// ---------- connection info (non-secret, stored in the settings table) ----------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Integration {
    pub jira_site: String,
    pub jira_email: String,
    pub account_id: String,
    pub display_name: String,
    pub jql: String,
    pub issues_synced_at: Option<String>,
    /// Send each day to Tempo automatically after working hours.
    pub auto_send: bool,
    /// First day auto-send may touch ("YYYY-MM-DD"), set when it's switched on.
    pub auto_send_since: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub jira_site: String,
    pub jira_email: String,
    pub display_name: String,
    pub jql: String,
    pub jira_connected: bool,
    pub tempo_connected: bool,
    pub issue_count: i64,
    pub issues_synced_at: Option<String>,
    pub auto_send: bool,
}

pub fn load(conn: &Connection) -> db::DbResult<Integration> {
    let mut i: Integration = db::get_json(conn, "integration")?;
    if i.jql.trim().is_empty() {
        i.jql = DEFAULT_JQL.into();
    }
    Ok(i)
}

pub fn save(conn: &Connection, i: &Integration) -> db::DbResult<()> {
    db::set_json(conn, "integration", i)
}

pub fn status(conn: &Connection) -> db::DbResult<Status> {
    let i = load(conn)?;
    Ok(Status {
        jira_connected: !i.account_id.is_empty() && secret(JIRA).is_some(),
        tempo_connected: secret(TEMPO_KEY).is_some(),
        issue_count: db::count_jira_tasks(conn)?,
        jira_site: i.jira_site,
        jira_email: i.jira_email,
        display_name: i.display_name,
        jql: i.jql,
        issues_synced_at: i.issues_synced_at,
        auto_send: i.auto_send,
    })
}

// ---------- Keychain ----------

pub const JIRA: &str = "jira-api-token";
pub const TEMPO_KEY: &str = "tempo-api-token";
const SERVICE: &str = "com.shams.pomoisland";

/// Keychain reads are cached so macOS asks for access at most once per launch.
static SECRETS: LazyLock<Mutex<HashMap<&'static str, Option<String>>>> = LazyLock::new(Default::default);

pub fn secret(name: &'static str) -> Option<String> {
    let mut cache = SECRETS.lock().unwrap();
    cache
        .entry(name)
        .or_insert_with(|| keyring::Entry::new(SERVICE, name).ok()?.get_password().ok())
        .clone()
}

pub fn set_secret(name: &'static str, value: &str) -> Result<(), String> {
    keyring::Entry::new(SERVICE, name)
        .and_then(|e| e.set_password(value))
        .map_err(|e| format!("Couldn't save to the Keychain: {e}"))?;
    SECRETS.lock().unwrap().insert(name, Some(value.to_string()));
    Ok(())
}

pub fn delete_secret(name: &'static str) {
    if let Ok(e) = keyring::Entry::new(SERVICE, name) {
        let _ = e.delete_credential();
    }
    SECRETS.lock().unwrap().insert(name, None);
}

// ---------- HTTP ----------

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .user_agent("PomoIsland/0.1")
        .build()
});

fn send(req: ureq::Request, body: Option<Value>) -> Result<Value, String> {
    let req = req.set("Accept", "application/json");
    let res = match body {
        Some(b) => req.send_json(b),
        None => req.call(),
    };
    match res {
        Ok(r) => {
            let text = r.into_string().map_err(|e| e.to_string())?;
            if text.trim().is_empty() { Ok(Value::Null) } else { serde_json::from_str(&text).map_err(|e| e.to_string()) }
        }
        Err(ureq::Error::Status(code, r)) => Err(explain(code, &r.into_string().unwrap_or_default())),
        Err(e) => Err(format!("Couldn't reach the server. Check your connection. ({e})")),
    }
}

/// HTTP status → a sentence that says what to do, plus the server's own message when it has one.
fn explain(code: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        v["errorMessages"][0]
            .as_str()
            .or(v["errors"][0]["message"].as_str())
            .or(v["message"].as_str())
            .map(str::to_string)
            .or_else(|| v["errors"].as_object().and_then(|o| o.values().next()).and_then(|m| m.as_str()).map(str::to_string))
    });
    let base = match code {
        401 => "The token was rejected. Check that it's correct and hasn't expired.".to_string(),
        403 => "This account isn't allowed to do that.".to_string(),
        404 => "Not found.".to_string(),
        429 => "Too many requests. Wait a minute and try again.".to_string(),
        c if c >= 500 => format!("The server had a problem ({c}). Try again later."),
        c => format!("Request failed ({c})."),
    };
    match detail {
        Some(d) if !d.is_empty() => format!("{base} {d}"),
        _ => base,
    }
}

/// "https://x.atlassian.net/" → "x.atlassian.net"
pub fn normalize_site(s: &str) -> String {
    let s = s.trim().trim_start_matches("https://").trim_start_matches("http://");
    s.split('/').next().unwrap_or("").to_ascii_lowercase()
}

pub struct Jira {
    site: String,
    auth: String,
}

impl Jira {
    pub fn new(site: &str, email: &str, token: &str) -> Self {
        let raw = format!("{}:{}", email.trim(), token.trim());
        Self {
            site: normalize_site(site),
            auth: format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw)),
        }
    }

    fn get(&self, path: &str) -> ureq::Request {
        AGENT.get(&format!("https://{}{path}", self.site)).set("Authorization", &self.auth)
    }

    /// (accountId, displayName)
    pub fn myself(&self) -> Result<(String, String), String> {
        let v = send(self.get("/rest/api/3/myself"), None)?;
        let id = v["accountId"].as_str().ok_or("Jira didn't return an account id")?;
        Ok((id.to_string(), v["displayName"].as_str().unwrap_or("").to_string()))
    }

    /// (id, key, summary) for every issue matching `jql`, up to 500.
    pub fn search(&self, jql: &str) -> Result<Vec<(String, String, String)>, String> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..5 {
            let mut body = json!({ "jql": jql, "fields": ["summary"], "maxResults": 100 });
            if let Some(t) = &token {
                body["nextPageToken"] = json!(t);
            }
            let req = AGENT
                .post(&format!("https://{}/rest/api/3/search/jql", self.site))
                .set("Authorization", &self.auth);
            let v = send(req, Some(body))?;
            for i in v["issues"].as_array().into_iter().flatten() {
                if let (Some(id), Some(key)) = (i["id"].as_str(), i["key"].as_str()) {
                    out.push((id.into(), key.into(), i["fields"]["summary"].as_str().unwrap_or("").into()));
                }
            }
            token = v["nextPageToken"].as_str().map(str::to_string);
            if token.is_none() || v["isLast"].as_bool() == Some(true) {
                break;
            }
        }
        Ok(out)
    }

    /// Numeric issue id for a key (Tempo needs the id, not the key).
    pub fn issue_id(&self, key: &str) -> Result<String, String> {
        let v = send(self.get(&format!("/rest/api/3/issue/{key}?fields=summary")), None)
            .map_err(|e| format!("{key}: {e}"))?;
        v["id"].as_str().map(str::to_string).ok_or_else(|| format!("{key}: Jira didn't return an issue id"))
    }
}

pub struct Tempo {
    auth: String,
}

impl Tempo {
    pub fn new(token: &str) -> Self {
        Self { auth: format!("Bearer {}", token.trim()) }
    }

    /// Cheap authenticated call used to validate the token.
    pub fn check(&self, account_id: &str, day: &str) -> Result<(), String> {
        let req = AGENT
            .get(&format!("{TEMPO}/worklogs/user/{account_id}?from={day}&to={day}&limit=1"))
            .set("Authorization", &self.auth);
        send(req, None).map(|_| ())
    }

    fn body(issue_id: &str, account_id: &str, day: &str, w: &WorklogRow) -> Value {
        json!({
            "issueId": issue_id.parse::<i64>().unwrap_or_default(),
            "authorAccountId": account_id,
            "timeSpentSeconds": w.seconds,
            "startDate": day,
            "startTime": w.start_time,
            "description": w.description,
        })
    }

    /// Creates (or updates, when `tempo_id` is set) a worklog; returns its Tempo id.
    pub fn upsert(&self, issue_id: &str, account_id: &str, day: &str, w: &WorklogRow) -> Result<String, String> {
        let body = Self::body(issue_id, account_id, day, w);
        let res = match &w.tempo_id {
            Some(id) => {
                let req = AGENT.put(&format!("{TEMPO}/worklogs/{id}")).set("Authorization", &self.auth);
                match send(req, Some(body.clone())) {
                    // Deleted in Tempo since the last sync → create it again.
                    Err(e) if e.starts_with("Not found") => self.post(body),
                    r => r,
                }
            }
            None => self.post(body),
        }?;
        res["tempoWorklogId"]
            .as_i64()
            .map(|n| n.to_string())
            .or_else(|| res["tempoWorklogId"].as_str().map(str::to_string))
            .ok_or_else(|| "Tempo didn't return a worklog id".into())
    }

    fn post(&self, body: Value) -> Result<Value, String> {
        send(AGENT.post(&format!("{TEMPO}/worklogs")).set("Authorization", &self.auth), Some(body))
    }

    pub fn delete(&self, tempo_id: &str) -> Result<(), String> {
        let req = AGENT.delete(&format!("{TEMPO}/worklogs/{tempo_id}")).set("Authorization", &self.auth);
        match send(req, None) {
            Err(e) if e.starts_with("Not found") => Ok(()),
            r => r.map(|_| ()),
        }
    }
}

// ---------- day review ----------

/// `new` | `synced` | `changed` | `noIssue` | `removed`
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SyncEntry {
    pub task_id: i64,
    pub title: String,
    pub jira_key: Option<String>,
    pub seconds: i64,
    pub start_time: String,
    pub blocks: u32,
    /// What will be sent: the user's edited note if they edited it, else the generated one.
    pub description: String,
    /// Generated from the check-in answers.
    pub source_desc: String,
    pub status: String,
    pub tempo_id: Option<String>,
}

struct Agg {
    seconds: i64,
    start: String,
    blocks: u32,
    notes: Vec<String>,
}

/// Groups a day's check-ins by task into one worklog each and compares them with what was synced.
/// `jira` maps task id → (title, jira key).
pub fn build_entries(
    checkins: &[Checkin],
    synced: &[WorklogRow],
    jira: &HashMap<i64, (String, Option<String>)>,
) -> Vec<SyncEntry> {
    let mut by_task: BTreeMap<i64, Agg> = BTreeMap::new();
    for c in checkins.iter().filter(|c| !c.missed) {
        let Some(task_id) = c.task_id else { continue };
        let (Ok(s), Ok(e)) = (
            DateTime::<FixedOffset>::parse_from_rfc3339(&c.started_at),
            DateTime::<FixedOffset>::parse_from_rfc3339(&c.ended_at),
        ) else {
            continue;
        };
        let start = s.format("%H:%M:%S").to_string();
        let a = by_task.entry(task_id).or_insert(Agg { seconds: 0, start: start.clone(), blocks: 0, notes: vec![] });
        a.seconds += (e - s).num_seconds().max(0);
        a.blocks += 1;
        if start < a.start {
            a.start = start;
        }
        for ans in c.answers.iter().filter(|a| a.kind == "long_text") {
            if let Some(t) = ans.value.as_str().map(str::trim).filter(|t| !t.is_empty()) {
                if !a.notes.iter().any(|n| n == t) {
                    a.notes.push(t.to_string());
                }
            }
        }
    }

    let prev: HashMap<i64, &WorklogRow> = synced.iter().map(|w| (w.task_id, w)).collect();
    let mut out: Vec<SyncEntry> = by_task
        .into_iter()
        .map(|(task_id, a)| {
            let (title, key) = jira.get(&task_id).cloned().unwrap_or_default();
            // Tempo counts in whole minutes; never send 0.
            let seconds = ((a.seconds + 30) / 60).max(1) * 60;
            let source_desc = if a.notes.is_empty() {
                key.as_ref().map(|k| format!("Working on {k}")).unwrap_or_default()
            } else {
                a.notes.join("\n")
            };
            let p = prev.get(&task_id);
            let kept_edit = p.filter(|p| p.source_desc == source_desc).map(|p| p.description.clone());
            let status = match (&key, p.and_then(|p| p.tempo_id.as_ref())) {
                (None, _) => "noIssue",
                (Some(_), None) => "new",
                (Some(_), Some(_)) => {
                    let p = p.unwrap();
                    if p.seconds == seconds && p.start_time == a.start && kept_edit.is_some() { "synced" } else { "changed" }
                }
            };
            SyncEntry {
                task_id,
                title,
                jira_key: key,
                seconds,
                start_time: a.start,
                blocks: a.blocks,
                description: kept_edit.unwrap_or_else(|| source_desc.clone()),
                source_desc,
                status: status.into(),
                tempo_id: p.and_then(|p| p.tempo_id.clone()),
            }
        })
        .collect();

    // Synced earlier, but every block for that task has since been removed or reassigned.
    let live: Vec<i64> = out.iter().map(|e| e.task_id).collect();
    for w in synced.iter().filter(|w| w.tempo_id.is_some() && !live.contains(&w.task_id)) {
        let (title, key) = jira.get(&w.task_id).cloned().unwrap_or_default();
        out.push(SyncEntry {
            task_id: w.task_id,
            title,
            jira_key: key,
            seconds: 0,
            start_time: w.start_time.clone(),
            blocks: 0,
            description: w.description.clone(),
            source_desc: w.source_desc.clone(),
            status: "removed".into(),
            tempo_id: w.tempo_id.clone(),
        });
    }
    out
}

/// The day's review list, straight from the DB.
pub fn preview(conn: &Connection, day: &str) -> db::DbResult<Vec<SyncEntry>> {
    let checkins = db::list_checkins(conn, day, day)?;
    let synced = db::list_worklogs(conn, day)?;
    let mut jira = HashMap::new();
    for id in checkins.iter().filter_map(|c| c.task_id).chain(synced.iter().map(|w| w.task_id)) {
        if jira.contains_key(&id) {
            continue;
        }
        if let Some((title, key, _)) = db::task_jira(conn, id)? {
            jira.insert(id, (title, key));
        }
    }
    Ok(build_entries(&checkins, &synced, &jira))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Answer;

    fn ci(task: i64, start: &str, end: &str, note: &str) -> Checkin {
        Checkin {
            id: 0,
            session_id: None,
            started_at: format!("2026-11-29T{start}:00+03:00"),
            ended_at: format!("2026-11-29T{end}:00+03:00"),
            task_id: Some(task),
            task_title: None,
            answers: vec![Answer { question_id: 2, label: "What".into(), kind: "long_text".into(), value: json!(note) }],
            missed: false,
            created_at: String::new(),
        }
    }

    #[test]
    fn groups_and_diffs() {
        let jira = HashMap::from([
            (1, ("ABC-1 Login".to_string(), Some("ABC-1".to_string()))),
            (2, ("Email".to_string(), None)),
            (3, ("ABC-3 Old".to_string(), Some("ABC-3".to_string()))),
        ]);
        let rows = vec![
            ci(1, "10:00", "10:20", "fixed form"),
            ci(1, "09:00", "09:20", "fixed form"),
            ci(1, "11:00", "11:20", "tests"),
            ci(2, "12:00", "12:20", ""),
        ];
        let synced = vec![
            WorklogRow {
                task_id: 1,
                tempo_id: Some("77".into()),
                seconds: 3600,
                start_time: "09:00:00".into(),
                description: "edited by hand".into(),
                source_desc: "fixed form\ntests".into(),
            },
            WorklogRow {
                task_id: 3,
                tempo_id: Some("88".into()),
                seconds: 1200,
                start_time: "08:00:00".into(),
                description: String::new(),
                source_desc: String::new(),
            },
        ];
        let e = build_entries(&rows, &synced, &jira);
        assert_eq!(e.len(), 3);
        assert_eq!(e[0].seconds, 3600);
        assert_eq!(e[0].start_time, "09:00:00");
        assert_eq!(e[0].blocks, 3);
        assert_eq!(e[0].status, "synced");
        assert_eq!(e[0].description, "edited by hand");
        assert_eq!(e[1].status, "noIssue");
        assert_eq!(e[2].status, "removed");

        // a new note changes the generated description → needs an update
        let mut rows2 = rows.clone();
        rows2[2].answers[0].value = json!("tests + review");
        let e2 = build_entries(&rows2, &synced, &jira);
        assert_eq!(e2[0].status, "changed");
        assert_eq!(e2[0].description, "fixed form\ntests + review");
    }

    #[test]
    fn sites() {
        assert_eq!(normalize_site("https://Acme.atlassian.net/jira/"), "acme.atlassian.net");
    }
}
