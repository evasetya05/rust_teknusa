use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct MindProjectView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub entity_name: String,
    pub name: String,
    pub description: String,
    pub created_by_id: Option<i32>,
    pub created_at: String,
    pub node_count: i64,
    pub edge_count: i64,
    pub users_count: i64,
    pub allowed_users: Vec<String>,
    pub can_manage: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MindNodeView {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub description: String,
    pub color: String,
    pub pos_x: i32,
    pub pos_y: i32,
    pub kanban_board_id: Option<i64>,
    pub kanban_board_name: String,
    pub kanban_task_id: Option<i64>,
    pub kanban_task_title: String,
    pub kanban_task_board_id: Option<i64>,
    pub lead_id: Option<i64>,
    pub lead_name: String,
    pub lead_company: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MindEdgeView {
    pub id: i64,
    pub project_id: i64,
    pub source_node_id: i64,
    pub source_title: String,
    pub target_node_id: i64,
    pub target_title: String,
    pub label: String,
    pub color: String,
}

#[derive(Deserialize)]
pub struct MoveNodeForm {
    pub pos_x: i32,
    pub pos_y: i32,
}

#[derive(Deserialize)]
pub struct NodeForm {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub pos_x: Option<i32>,
    #[serde(default)]
    pub pos_y: Option<i32>,
    #[serde(default)]
    pub kanban_board_id: String,
    #[serde(default)]
    pub kanban_task_id: String,
    #[serde(default)]
    pub lead_id: String,
    #[serde(default)]
    pub connect_from_node_id: String,
    #[serde(default)]
    pub connector_label: String,
}

#[derive(Deserialize)]
pub struct EdgeForm {
    pub source_node_id: i64,
    pub target_node_id: i64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub color: String,
}

#[derive(Deserialize)]
pub struct QuickCreateNodeForm {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub parent_node_id: Option<i64>,
    #[serde(default)]
    pub sibling_node_id: Option<i64>,
    #[serde(default)]
    pub color: String,
}

#[derive(Deserialize)]
pub struct RenameNodeForm {
    pub title: String,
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

pub(crate) fn opt_i64_str(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok().filter(|v| *v > 0)
}

