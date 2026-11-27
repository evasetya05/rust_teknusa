use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct BoardView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub entity_name: String,
    pub name: String,
    pub description: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChecklistStats {
    pub total: usize,
    pub completed: usize,
    pub percent: usize,
    pub all_done: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct TaskCardView {
    pub id: i64,
    pub column_id: i64,
    pub board_id: i64,
    pub board_name: String,
    pub title: String,
    pub description: String,
    pub priority: String,
    pub start_date: String,
    pub due_date: String,
    pub due_date_short: String,
    pub completed: bool,
    pub assignees_count: usize,
    pub comments_count: usize,
    pub attachments_count: usize,
    pub checklist_stats: Option<ChecklistStats>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ColumnView {
    pub id: i64,
    pub name: String,
    pub position: u32,
    pub tasks: Vec<TaskCardView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChecklistItemView {
    pub id: i64,
    pub title: String,
    pub is_completed: bool,
    pub created_by: Option<String>,
    pub completed_by: Option<String>,
}

#[derive(Deserialize)]
pub struct BoardCreateForm {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Deserialize)]
pub struct CalendarQuery {
    pub month: Option<String>,
    pub board: Option<String>,
}

#[derive(Deserialize)]
pub struct TaskAddQuery {
    pub board: Option<i64>,
    pub due_date: Option<String>,
}

#[derive(Deserialize)]
pub struct MoveTaskForm {
    pub task_id: i64,
    pub column_id: i64,
}

#[derive(Deserialize)]
pub struct CommentForm {
    pub comment: String,
    #[serde(default)]
    pub next: String,
}

#[derive(Deserialize)]
pub struct ChecklistAddForm {
    pub title: String,
    #[serde(default)]
    pub ajax: String,
}

pub(crate) fn opt_display_name(
    u: Option<String>,
    f: Option<String>,
    l: Option<String>,
) -> Option<String> {
    let uname = u?;
    let full = format!(
        "{} {}",
        f.as_deref().unwrap_or("").trim(),
        l.as_deref().unwrap_or("").trim()
    )
    .trim()
    .to_string();
    Some(if full.is_empty() { uname } else { full })
}

pub(crate) fn compute_checklist_stats(items: &[ChecklistItemView]) -> ChecklistStats {
    let total = items.len();
    let completed = items.iter().filter(|i| i.is_completed).count();
    let percent = if total > 0 {
        (completed * 100) / total
    } else {
        0
    };
    ChecklistStats {
        total,
        completed,
        percent,
        all_done: total > 0 && completed == total,
    }
}

pub(crate) fn parse_multi_form(raw: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for pair in String::from_utf8_lossy(raw).split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let kd = urlencoding::decode(&k.replace('+', " "))
            .unwrap_or_else(|_| k.into())
            .into_owned();
        let vd = urlencoding::decode(&v.replace('+', " "))
            .unwrap_or_else(|_| v.into())
            .into_owned();
        map.entry(kd).or_default().push(vd);
    }
    map
}

pub(crate) fn first_val(map: &HashMap<String, Vec<String>>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.first())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

