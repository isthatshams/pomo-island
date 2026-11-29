use crate::models::Checkin;
use chrono::DateTime;
use serde_json::Value;

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn value_to_text(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "yes".into() } else { "no".into() },
        Value::Number(n) => n.to_string(),
        Value::Array(a) => a.iter().map(value_to_text).collect::<Vec<_>>().join("; "),
        Value::Object(o) => o
            .get("title")
            .and_then(|t| t.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| v.to_string()),
    }
}

pub fn minutes(c: &Checkin) -> i64 {
    match (DateTime::parse_from_rfc3339(&c.started_at), DateTime::parse_from_rfc3339(&c.ended_at)) {
        (Ok(a), Ok(b)) => ((b - a).num_seconds() as f64 / 60.0).round() as i64,
        _ => 0,
    }
}

pub fn to_csv(rows: &[Checkin]) -> String {
    // Union of question labels across rows, in first-seen order.
    let mut labels: Vec<String> = vec![];
    for c in rows {
        for a in &c.answers {
            if a.kind != "task" && !labels.contains(&a.label) {
                labels.push(a.label.clone());
            }
        }
    }
    let mut out = String::from("date,start,end,minutes,task,jira_key,missed");
    for l in &labels {
        out.push(',');
        out.push_str(&csv_cell(l));
    }
    out.push('\n');
    for c in rows {
        let date = c.started_at.get(0..10).unwrap_or("");
        let start = c.started_at.get(11..16).unwrap_or("");
        let end = c.ended_at.get(11..16).unwrap_or("");
        let task = c.task_title.clone().unwrap_or_default();
        let key = crate::db::extract_jira_key(&task).unwrap_or_default();
        let mut line = vec![
            date.to_string(),
            start.to_string(),
            end.to_string(),
            minutes(c).to_string(),
            csv_cell(&task),
            key,
            c.missed.to_string(),
        ];
        for l in &labels {
            let v = c.answers.iter().find(|a| &a.label == l).map(|a| value_to_text(&a.value)).unwrap_or_default();
            line.push(csv_cell(&v));
        }
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}
