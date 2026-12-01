use serde::{Deserialize, Serialize};
use serde_json::Value;

/// All user-editable settings. Stored as one JSON blob in the `settings` table.
/// `#[serde(default)]` lets us add fields later without breaking old saves.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    // General / schedule
    pub launch_at_login: bool,
    /// 0 = Sunday … 6 = Saturday
    pub active_days: Vec<u8>,
    /// "HH:MM", local time
    pub work_start: String,
    pub work_end: String,
    pub auto_start_on_schedule: bool,
    pub stop_outside_hours: bool,

    // Timer
    pub work_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    pub cycles_before_long_break: u32,
    pub auto_start_breaks: bool,
    pub auto_start_work: bool,
    /// Freeze the focus block while the computer (or, on macOS, the display) sleeps.
    pub pause_on_sleep: bool,

    // Daily break
    pub break_time_enabled: bool,
    /// "HH:MM", local time
    pub break_time: String,
    pub break_time_minutes: u32,
    /// How often to ask again while the user keeps working.
    pub break_reminder_minutes: u32,

    // Check-ins
    pub snooze_minutes: u32,
    /// 0 = never auto-dismiss
    pub auto_dismiss_seconds: u32,
    pub idle_threshold_minutes: u32,
    pub checkin_hotkey: String,
    pub play_sound: bool,

    // Appearance
    /// "hover" (hidden until you point at the notch) | "always" (live pill) | "checkins" (only pops for check-ins)
    pub island_mode: String,
    pub show_in_dock: bool,
    /// "system" | "light" | "dark"
    pub theme: String,
    /// "system" follows the macOS accent colour; otherwise a hex colour
    pub accent: String,

    pub onboarded: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            launch_at_login: true,
            active_days: vec![0, 1, 2, 3, 4], // Sun–Thu
            work_start: "09:00".into(),
            work_end: "17:00".into(),
            auto_start_on_schedule: true,
            stop_outside_hours: true,
            work_minutes: 20,
            short_break_minutes: 5,
            long_break_minutes: 15,
            cycles_before_long_break: 4,
            auto_start_breaks: true,
            auto_start_work: true,
            pause_on_sleep: false,
            break_time_enabled: false,
            break_time: "13:00".into(),
            break_time_minutes: 30,
            break_reminder_minutes: 5,
            snooze_minutes: 5,
            auto_dismiss_seconds: 120,
            idle_threshold_minutes: 5,
            checkin_hotkey: "CmdOrCtrl+Shift+Space".into(),
            play_sound: true,
            island_mode: "hover".into(),
            show_in_dock: false,
            theme: "system".into(),
            accent: "system".into(),
            onboarded: false,
        }
    }
}

/// A check-in question. `kind` is one of:
/// task | short_text | long_text | number | rating | single_select | multi_select | yes_no | tags
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    #[serde(default)]
    pub id: i64,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub required: bool,
    /// { placeholder?, choices?: string[], min?, max?, lowLabel?, highLabel? }
    #[serde(default = "empty_obj")]
    pub options: Value,
    /// { questionId, op: "eq"|"neq"|"lte"|"gte"|"answered", value }
    #[serde(default)]
    pub condition: Option<Value>,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub archived: bool,
    #[serde(default = "one")]
    pub version: i64,
}

fn empty_obj() -> Value {
    Value::Object(Default::default())
}
fn one() -> i64 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: i64,
    pub title: String,
    pub source: String,
    pub jira_key: Option<String>,
    pub last_used_at: Option<String>,
}

/// A saved answer, with a snapshot of the question as it was when answered,
/// so editing/deleting questions never corrupts history.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    pub question_id: i64,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub value: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkin {
    pub id: i64,
    pub session_id: Option<i64>,
    pub started_at: String,
    pub ended_at: String,
    pub task_id: Option<i64>,
    pub task_title: Option<String>,
    pub answers: Vec<Answer>,
    pub missed: bool,
    pub created_at: String,
}

/// Incoming answer from the UI (no snapshot yet).
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerIn {
    pub question_id: i64,
    pub value: Value,
}
