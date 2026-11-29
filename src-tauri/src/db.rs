use crate::models::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

pub type DbResult<T> = Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

pub fn open(path: &Path) -> DbResult<Connection> {
    let conn = Connection::open(path).map_err(e)?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON;")
        .map_err(e)?;
    migrate(&conn)?;
    Ok(conn)
}

fn migrate(conn: &Connection) -> DbResult<()> {
    let version: i64 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .map_err(e)?;

    if version < 1 {
        conn.execute_batch(
            r#"
            CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE questions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                label TEXT NOT NULL,
                kind TEXT NOT NULL,
                required INTEGER NOT NULL DEFAULT 0,
                options TEXT NOT NULL DEFAULT '{}',
                condition TEXT,
                position INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                version INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE tasks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL UNIQUE COLLATE NOCASE,
                source TEXT NOT NULL DEFAULT 'local',
                jira_key TEXT,
                jira_id TEXT,
                last_used_at TEXT
            );
            CREATE TABLE sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                kind TEXT NOT NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT,
                status TEXT NOT NULL DEFAULT 'running'
            );
            CREATE TABLE checkins (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT NOT NULL,
                task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
                answers TEXT NOT NULL DEFAULT '[]',
                missed INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );
            CREATE INDEX idx_checkins_started ON checkins(started_at);
            PRAGMA user_version = 1;
            "#,
        )
        .map_err(e)?;

        let defaults = [
            ("Which task are you working on?", "task", true,
             json!({"placeholder": "Jira key or short title, e.g. PROJ-142"}), None),
            ("What did you do in this block?", "long_text", true,
             json!({"placeholder": "Short note — this becomes your worklog comment"}), None),
            ("How satisfied are you with this block?", "rating", true,
             json!({"min": 1, "max": 5, "lowLabel": "Rough", "highLabel": "Great"}), None),
            ("What's slowing you down?", "short_text", false,
             json!({"placeholder": "Optional"}),
             Some(json!({"questionId": 3, "op": "lte", "value": 2}))),
        ];
        for (i, (label, kind, required, options, condition)) in defaults.into_iter().enumerate() {
            conn.execute(
                "INSERT INTO questions (label, kind, required, options, condition, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![label, kind, required, options.to_string(), condition.map(|c| c.to_string()), i as i64],
            )
            .map_err(e)?;
        }
    }

    if version < 2 {
        // One Tempo worklog per (day, task). `tempo_id` makes re-syncing idempotent: an existing
        // worklog is updated in place instead of being posted twice. `source_desc` is the note we
        // generated from the answers, so a hand-edited description isn't flagged as "changed".
        conn.execute_batch(
            r#"
            CREATE TABLE worklogs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                day TEXT NOT NULL,
                task_id INTEGER NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
                tempo_id TEXT,
                seconds INTEGER NOT NULL,
                start_time TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                source_desc TEXT NOT NULL DEFAULT '',
                synced_at TEXT,
                UNIQUE(day, task_id)
            );
            CREATE INDEX idx_tasks_jira_key ON tasks(jira_key);
            PRAGMA user_version = 2;
            "#,
        )
        .map_err(e)?;
    }
    Ok(())
}

// ---------- key/value blobs (settings table) ----------

pub fn get_json<T: serde::de::DeserializeOwned + Default>(conn: &Connection, key: &str) -> DbResult<T> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
        .optional()
        .map_err(e)?;
    Ok(raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

pub fn set_json<T: serde::Serialize>(conn: &Connection, key: &str, v: &T) -> DbResult<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, serde_json::to_string(v).map_err(e)?],
    )
    .map_err(e)?;
    Ok(())
}

// ---------- settings ----------

pub fn get_settings(conn: &Connection) -> DbResult<Settings> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = 'app'", [], |r| r.get(0))
        .optional()
        .map_err(e)?;
    let mut s: Settings = raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if s.accent.eq_ignore_ascii_case("#0A84FF") || s.accent.eq_ignore_ascii_case("#1527ED") {
        s.accent = "system".into(); // earlier defaults → follow the macOS accent
    }
    Ok(s)
}

pub fn save_settings(conn: &Connection, s: &Settings) -> DbResult<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('app', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![serde_json::to_string(s).map_err(e)?],
    )
    .map_err(e)?;
    Ok(())
}

// ---------- questions ----------

fn row_to_question(r: &rusqlite::Row) -> rusqlite::Result<Question> {
    let options: String = r.get(4)?;
    let condition: Option<String> = r.get(5)?;
    Ok(Question {
        id: r.get(0)?,
        label: r.get(1)?,
        kind: r.get(2)?,
        required: r.get(3)?,
        options: serde_json::from_str(&options).unwrap_or(json!({})),
        condition: condition.and_then(|c| serde_json::from_str(&c).ok()),
        position: r.get(6)?,
        archived: r.get(7)?,
        version: r.get(8)?,
    })
}

pub fn list_questions(conn: &Connection, include_archived: bool) -> DbResult<Vec<Question>> {
    let sql = if include_archived {
        "SELECT id,label,kind,required,options,condition,position,archived,version FROM questions ORDER BY position, id"
    } else {
        "SELECT id,label,kind,required,options,condition,position,archived,version FROM questions WHERE archived = 0 ORDER BY position, id"
    };
    let mut stmt = conn.prepare(sql).map_err(e)?;
    let rows = stmt.query_map([], row_to_question).map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

pub fn save_question(conn: &Connection, q: &Question) -> DbResult<Question> {
    let options = q.options.to_string();
    let condition = q.condition.as_ref().filter(|c| !c.is_null()).map(|c| c.to_string());
    let id = if q.id > 0 {
        // bump version when meaning changes (label/type), so analytics can tell versions apart
        conn.execute(
            "UPDATE questions SET
                version = version + CASE WHEN label <> ?1 OR kind <> ?2 THEN 1 ELSE 0 END,
                label = ?1, kind = ?2, required = ?3, options = ?4, condition = ?5, archived = ?6
             WHERE id = ?7",
            params![q.label, q.kind, q.required, options, condition, q.archived, q.id],
        )
        .map_err(e)?;
        q.id
    } else {
        let pos: i64 = conn
            .query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM questions", [], |r| r.get(0))
            .map_err(e)?;
        conn.execute(
            "INSERT INTO questions (label, kind, required, options, condition, position, archived) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![q.label, q.kind, q.required, options, condition, pos, q.archived],
        )
        .map_err(e)?;
        conn.last_insert_rowid()
    };
    conn.query_row(
        "SELECT id,label,kind,required,options,condition,position,archived,version FROM questions WHERE id = ?1",
        params![id],
        row_to_question,
    )
    .map_err(e)
}

pub fn delete_question(conn: &Connection, id: i64) -> DbResult<()> {
    conn.execute("DELETE FROM questions WHERE id = ?1", params![id]).map_err(e)?;
    Ok(())
}

pub fn reorder_questions(conn: &Connection, ids: &[i64]) -> DbResult<()> {
    for (i, id) in ids.iter().enumerate() {
        conn.execute("UPDATE questions SET position = ?1 WHERE id = ?2", params![i as i64, id])
            .map_err(e)?;
    }
    Ok(())
}

pub fn get_question(conn: &Connection, id: i64) -> DbResult<Option<Question>> {
    conn.query_row(
        "SELECT id,label,kind,required,options,condition,position,archived,version FROM questions WHERE id = ?1",
        params![id],
        row_to_question,
    )
    .optional()
    .map_err(e)
}

// ---------- tasks ----------

fn row_to_task(r: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: r.get(0)?,
        title: r.get(1)?,
        source: r.get(2)?,
        jira_key: r.get(3)?,
        last_used_at: r.get(4)?,
    })
}

pub fn list_tasks(conn: &Connection, limit: i64) -> DbResult<Vec<Task>> {
    let mut stmt = conn
        .prepare("SELECT id,title,source,jira_key,last_used_at FROM tasks ORDER BY last_used_at DESC NULLS LAST, id DESC LIMIT ?1")
        .map_err(e)?;
    let rows = stmt.query_map(params![limit], row_to_task).map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

pub fn last_task(conn: &Connection) -> DbResult<Option<Task>> {
    Ok(list_tasks(conn, 1)?.into_iter().next())
}

/// Find-or-create a task by title, and mark it used now.
pub fn touch_task(conn: &Connection, title: &str, now: &str) -> DbResult<Task> {
    let title = title.trim();
    let jira_key = extract_jira_key(title);
    conn.execute(
        "INSERT INTO tasks (title, jira_key, last_used_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(title) DO UPDATE SET last_used_at = excluded.last_used_at",
        params![title, jira_key, now],
    )
    .map_err(e)?;
    conn.query_row(
        "SELECT id,title,source,jira_key,last_used_at FROM tasks WHERE title = ?1",
        params![title],
        row_to_task,
    )
    .map_err(e)
}

/// Insert or refresh a task that came from Jira. Titles read "KEY Summary".
pub fn upsert_jira_task(conn: &Connection, jira_id: &str, key: &str, summary: &str) -> DbResult<()> {
    let title = format!("{key} {}", summary.trim());
    let existing: Option<i64> = conn
        .query_row("SELECT id FROM tasks WHERE jira_key = ?1 AND source = 'jira'", params![key], |r| r.get(0))
        .optional()
        .map_err(e)?;
    match existing {
        // A rename can collide with a hand-typed title; keep the old title then.
        Some(id) => {
            let _ = conn.execute("UPDATE tasks SET title = ?1, jira_id = ?2 WHERE id = ?3", params![title, jira_id, id]);
            conn.execute("UPDATE tasks SET jira_id = ?1 WHERE id = ?2", params![jira_id, id]).map_err(e)?;
        }
        None => {
            conn.execute(
                "INSERT INTO tasks (title, source, jira_key, jira_id) VALUES (?1, 'jira', ?2, ?3)
                 ON CONFLICT(title) DO UPDATE SET source = 'jira', jira_key = excluded.jira_key, jira_id = excluded.jira_id",
                params![title, key, jira_id],
            )
            .map_err(e)?;
        }
    }
    Ok(())
}

/// (title, jira_key, jira_id) for a task.
pub fn task_jira(conn: &Connection, task_id: i64) -> DbResult<Option<(String, Option<String>, Option<String>)>> {
    conn.query_row(
        "SELECT title, jira_key, jira_id FROM tasks WHERE id = ?1",
        params![task_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .optional()
    .map_err(e)
}

pub fn set_task_jira_id(conn: &Connection, task_id: i64, jira_id: &str) -> DbResult<()> {
    conn.execute("UPDATE tasks SET jira_id = ?1 WHERE id = ?2", params![jira_id, task_id]).map_err(e)?;
    Ok(())
}

pub fn count_jira_tasks(conn: &Connection) -> DbResult<i64> {
    conn.query_row("SELECT COUNT(*) FROM tasks WHERE source = 'jira'", [], |r| r.get(0)).map_err(e)
}

// ---------- worklogs ----------

#[derive(Clone, Debug)]
pub struct WorklogRow {
    pub task_id: i64,
    pub tempo_id: Option<String>,
    pub seconds: i64,
    pub start_time: String,
    pub description: String,
    pub source_desc: String,
}

pub fn list_worklogs(conn: &Connection, day: &str) -> DbResult<Vec<WorklogRow>> {
    let mut stmt = conn
        .prepare("SELECT task_id, tempo_id, seconds, start_time, description, source_desc FROM worklogs WHERE day = ?1")
        .map_err(e)?;
    let rows = stmt
        .query_map(params![day], |r| {
            Ok(WorklogRow {
                task_id: r.get(0)?,
                tempo_id: r.get(1)?,
                seconds: r.get(2)?,
                start_time: r.get(3)?,
                description: r.get(4)?,
                source_desc: r.get(5)?,
            })
        })
        .map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

pub fn save_worklog(conn: &Connection, day: &str, w: &WorklogRow, synced_at: &str) -> DbResult<()> {
    conn.execute(
        "INSERT INTO worklogs (day, task_id, tempo_id, seconds, start_time, description, source_desc, synced_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
         ON CONFLICT(day, task_id) DO UPDATE SET tempo_id = excluded.tempo_id, seconds = excluded.seconds,
           start_time = excluded.start_time, description = excluded.description,
           source_desc = excluded.source_desc, synced_at = excluded.synced_at",
        params![day, w.task_id, w.tempo_id, w.seconds, w.start_time, w.description, w.source_desc, synced_at],
    )
    .map_err(e)?;
    Ok(())
}

pub fn delete_worklog(conn: &Connection, day: &str, task_id: i64) -> DbResult<()> {
    conn.execute("DELETE FROM worklogs WHERE day = ?1 AND task_id = ?2", params![day, task_id]).map_err(e)?;
    Ok(())
}

/// Pulls a Jira-style key ("ABC-123") out of a title, if present.
pub fn extract_jira_key(s: &str) -> Option<String> {
    s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .find(|w| {
            let mut parts = w.splitn(2, '-');
            let (Some(p), Some(n)) = (parts.next(), parts.next()) else { return false };
            p.len() >= 2
                && p.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                && !n.is_empty()
                && n.chars().all(|c| c.is_ascii_digit())
        })
        .map(str::to_string)
}

// ---------- sessions ----------

pub fn start_session(conn: &Connection, kind: &str, started_at: &str) -> DbResult<i64> {
    conn.execute(
        "INSERT INTO sessions (kind, started_at) VALUES (?1, ?2)",
        params![kind, started_at],
    )
    .map_err(e)?;
    Ok(conn.last_insert_rowid())
}

pub fn end_session(conn: &Connection, id: i64, ended_at: &str, status: &str) -> DbResult<()> {
    conn.execute(
        "UPDATE sessions SET ended_at = ?1, status = ?2 WHERE id = ?3",
        params![ended_at, status, id],
    )
    .map_err(e)?;
    Ok(())
}

// ---------- check-ins ----------

pub struct NewCheckin<'a> {
    pub session_id: Option<i64>,
    pub started_at: &'a str,
    pub ended_at: &'a str,
    pub task_id: Option<i64>,
    pub answers: &'a [Answer],
    pub missed: bool,
    pub created_at: &'a str,
}

pub fn insert_checkin(conn: &Connection, c: NewCheckin) -> DbResult<i64> {
    conn.execute(
        "INSERT INTO checkins (session_id, started_at, ended_at, task_id, answers, missed, created_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![
            c.session_id,
            c.started_at,
            c.ended_at,
            c.task_id,
            serde_json::to_string(c.answers).map_err(e)?,
            c.missed,
            c.created_at
        ],
    )
    .map_err(e)?;
    Ok(conn.last_insert_rowid())
}

pub fn update_checkin(
    conn: &Connection,
    id: i64,
    started_at: &str,
    ended_at: &str,
    task_id: Option<i64>,
    answers: &[Answer],
    missed: bool,
) -> DbResult<()> {
    conn.execute(
        "UPDATE checkins SET started_at=?1, ended_at=?2, task_id=?3, answers=?4, missed=?5 WHERE id=?6",
        params![started_at, ended_at, task_id, serde_json::to_string(answers).map_err(e)?, missed, id],
    )
    .map_err(e)?;
    Ok(())
}

pub fn delete_checkin(conn: &Connection, id: i64) -> DbResult<()> {
    conn.execute("DELETE FROM checkins WHERE id = ?1", params![id]).map_err(e)?;
    Ok(())
}

/// Inclusive date range, "YYYY-MM-DD".
pub fn list_checkins(conn: &Connection, from: &str, to: &str) -> DbResult<Vec<Checkin>> {
    let mut stmt = conn
        .prepare(
            "SELECT c.id, c.session_id, c.started_at, c.ended_at, c.task_id, t.title, c.answers, c.missed, c.created_at
             FROM checkins c LEFT JOIN tasks t ON t.id = c.task_id
             WHERE substr(c.started_at, 1, 10) BETWEEN ?1 AND ?2
             ORDER BY c.started_at",
        )
        .map_err(e)?;
    let rows = stmt
        .query_map(params![from, to], |r| {
            let answers: String = r.get(6)?;
            Ok(Checkin {
                id: r.get(0)?,
                session_id: r.get(1)?,
                started_at: r.get(2)?,
                ended_at: r.get(3)?,
                task_id: r.get(4)?,
                task_title: r.get(5)?,
                answers: serde_json::from_str(&answers).unwrap_or_default(),
                missed: r.get(7)?,
                created_at: r.get(8)?,
            })
        })
        .map_err(e)?;
    rows.collect::<Result<_, _>>().map_err(e)
}

/// Turn raw UI answers into snapshot answers; resolves the `task` question into a Task row.
pub fn build_answers(
    conn: &Connection,
    input: &[AnswerIn],
    now: &str,
) -> DbResult<(Vec<Answer>, Option<Task>)> {
    let mut out = Vec::with_capacity(input.len());
    let mut task = None;
    for a in input {
        let Some(q) = get_question(conn, a.question_id)? else { continue };
        let mut value = a.value.clone();
        if q.kind == "task" {
            let title = match &value {
                Value::String(s) => s.clone(),
                Value::Object(o) => o.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                _ => String::new(),
            };
            if !title.trim().is_empty() {
                let t = touch_task(conn, &title, now)?;
                value = json!({"id": t.id, "title": t.title, "jiraKey": t.jira_key});
                task = Some(t);
            }
        }
        out.push(Answer { question_id: q.id, label: q.label, kind: q.kind, value });
    }
    Ok((out, task))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jira_keys() {
        assert_eq!(extract_jira_key("PROJ-142 fix login"), Some("PROJ-142".into()));
        assert_eq!(extract_jira_key("fix (ABC2-9)"), Some("ABC2-9".into()));
        assert_eq!(extract_jira_key("write docs"), None);
        assert_eq!(extract_jira_key("covid-19 page"), None);
    }

    #[test]
    fn migrate_and_seed() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let qs = list_questions(&conn, false).unwrap();
        assert_eq!(qs.len(), 4);
        assert_eq!(qs[0].kind, "task");
        let s = get_settings(&conn).unwrap();
        assert_eq!(s.work_minutes, 20);
    }
}
