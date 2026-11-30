use chrono::NaiveDateTime;
use sqlx::Row;

use crate::models::normalize_uuid;
use crate::state::AppState;
use super::types::{MindEdgeView, MindNodeView, MindProjectView};

pub(crate) fn find_non_overlapping_pos(
    existing: &[(i32, i32)],
    preferred_x: i32,
    preferred_y: i32,
) -> (i32, i32) {
    let min_dx = 250;
    let min_dy = 125;
    let base_x = preferred_x.max(20);
    let base_y = preferred_y.max(20);

    let overlaps = |x: i32, y: i32| -> bool {
        existing
            .iter()
            .any(|&(ex, ey)| (x - ex).abs() < min_dx && (y - ey).abs() < min_dy)
    };

    if !overlaps(base_x, base_y) {
        return (base_x, base_y);
    }

    for col in 0..12 {
        let cx = base_x + col * 270;
        for row in 0..20 {
            let cy = base_y + row * 135;
            if !overlaps(cx, cy) {
                return (cx, cy);
            }
            if row > 0 {
                let cy_up = base_y - row * 135;
                if cy_up >= 20 && !overlaps(cx, cy_up) {
                    return (cx, cy_up);
                }
            }
        }
    }

    (base_x + 40, base_y + 140)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_non_overlapping_pos_avoids_existing_boxes() {
        let existing = vec![(360, 220), (640, 220)];
        let (nx, ny) = find_non_overlapping_pos(&existing, 640, 220);
        for &(ex, ey) in &existing {
            assert!(
                (nx - ex).abs() >= 250 || (ny - ey).abs() >= 125,
                "new position ({}, {}) overlaps existing ({}, {})",
                nx,
                ny,
                ex,
                ey
            );
        }
    }
}

pub async fn grant_user_mind_map_access(
    state: &AppState,
    user_id: i32,
    project_id: Option<i64>,
) {
    let _ = crate::db::pg_query(
        "INSERT INTO auth_user_app_access (user_id, app_name) VALUES (?, 'mind_map') ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .execute(&state.db)
    .await;

    if let Some(pid) = project_id {
        let _ = crate::db::pg_query(
            "INSERT INTO mind_map_project_users (project_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(pid)
        .bind(user_id)
        .execute(&state.db)
        .await;

        let proj_eid: Option<String> = crate::db::pg_query_scalar(
            "SELECT entity_id FROM mind_map_project WHERE id = ? LIMIT 1",
        )
        .bind(pid)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
        .flatten();

        if let Some(eid) = proj_eid {
            if !eid.trim().is_empty() {
                let _ = crate::db::pg_query(
                    "INSERT INTO auth_user_entity_access (user_id, entity_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(user_id)
                .bind(normalize_uuid(&eid))
                .execute(&state.db)
                .await;
            }
        }
    }
}

pub(crate) async fn fetch_active_users(state: &AppState) -> Vec<serde_json::Value> {
    crate::db::pg_query(
        "SELECT id, username, first_name, last_name, is_staff, is_superuser
         FROM auth_user WHERE is_active = 1 ORDER BY username",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| {
        let u: String = r.get("username");
        let f: String = r.get("first_name");
        let l: String = r.get("last_name");
        let is_staff: bool = r.get("is_staff");
        let is_super: bool = r.get("is_superuser");
        let full = format!("{} {}", f.trim(), l.trim()).trim().to_string();
        serde_json::json!({
            "id": r.get::<i32, _>("id"),
            "username": u,
            "name": if full.is_empty() { u } else { full },
            "is_admin": is_staff || is_super,
        })
    })
    .collect()
}

pub(crate) async fn fetch_projects_for_user(
    state: &AppState,
    eid: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<MindProjectView> {
    let mut sql = String::from(
        "SELECT p.id, p.entity_id, e.name AS entity_name, p.name, p.description, p.created_by_id, p.created_at,
                (SELECT COUNT(*) FROM mind_map_node n WHERE n.project_id = p.id) AS node_count,
                (SELECT COUNT(*) FROM mind_map_edge ed WHERE ed.project_id = p.id) AS edge_count
         FROM mind_map_project p
         LEFT JOIN entity_entity e ON e.id = p.entity_id
         WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND p.entity_id = ?");
    }
    if !is_admin {
        sql.push_str(
            " AND (p.created_by_id = ?
               OR EXISTS (SELECT 1 FROM mind_map_project_users pu WHERE pu.project_id = p.id AND pu.user_id = ?))",
        );
    }
    sql.push_str(" ORDER BY p.updated_at DESC, p.id DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    if !is_admin {
        q = q.bind(user_id).bind(user_id);
    }

    let rows = q.fetch_all(&state.db).await.unwrap_or_default();
    let mut result = Vec::with_capacity(rows.len());
    for r in rows {
        let pid: i64 = r.get("id");
        let dt: NaiveDateTime = r.get("created_at");
        let created_by_id: Option<i32> = r.get("created_by_id");
        let allowed_users: Vec<String> = crate::db::pg_query_scalar(
            "SELECT u.username FROM mind_map_project_users pu
             JOIN auth_user u ON u.id = pu.user_id
             WHERE pu.project_id = ? ORDER BY u.username ASC",
        )
        .bind(pid)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();
        let users_count = allowed_users.len() as i64;
        result.push(MindProjectView {
            id: pid,
            entity_id: r.get("entity_id"),
            entity_name: r
                .get::<Option<String>, _>("entity_name")
                .unwrap_or_else(|| "Umum".to_string()),
            name: r.get("name"),
            description: r.get("description"),
            created_by_id,
            created_at: dt.format("%d %b %Y").to_string(),
            node_count: r.try_get("node_count").unwrap_or(0),
            edge_count: r.try_get("edge_count").unwrap_or(0),
            users_count,
            allowed_users,
            can_manage: is_admin || created_by_id == Some(user_id),
        });
    }
    result
}

pub(crate) async fn fetch_one_project(
    state: &AppState,
    pk: i64,
    is_admin: bool,
    user_id: i32,
) -> Option<MindProjectView> {
    let r = crate::db::pg_query(
        "SELECT p.id, p.entity_id, e.name AS entity_name, p.name, p.description, p.created_by_id, p.created_at,
                (SELECT COUNT(*) FROM mind_map_node n WHERE n.project_id = p.id) AS node_count,
                (SELECT COUNT(*) FROM mind_map_edge ed WHERE ed.project_id = p.id) AS edge_count
         FROM mind_map_project p
         LEFT JOIN entity_entity e ON e.id = p.entity_id
         WHERE p.id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;

    let dt: NaiveDateTime = r.get("created_at");
    let created_by_id: Option<i32> = r.get("created_by_id");
    let allowed_users: Vec<String> = crate::db::pg_query_scalar(
        "SELECT u.username FROM mind_map_project_users pu
         JOIN auth_user u ON u.id = pu.user_id
         WHERE pu.project_id = ? ORDER BY u.username ASC",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    let users_count = allowed_users.len() as i64;

    Some(MindProjectView {
        id: r.get("id"),
        entity_id: r.get("entity_id"),
        entity_name: r
            .get::<Option<String>, _>("entity_name")
            .unwrap_or_else(|| "Umum".to_string()),
        name: r.get("name"),
        description: r.get("description"),
        created_by_id,
        created_at: dt.format("%d %b %Y").to_string(),
        node_count: r.try_get("node_count").unwrap_or(0),
        edge_count: r.try_get("edge_count").unwrap_or(0),
        users_count,
        allowed_users,
        can_manage: is_admin || created_by_id == Some(user_id),
    })
}

pub(crate) async fn user_can_access_project(
    state: &AppState,
    project_id: i64,
    is_admin: bool,
    user_id: i32,
) -> bool {
    if is_admin {
        return true;
    }
    let has: Option<i64> = crate::db::pg_query_scalar(
        "SELECT 1::BIGINT FROM mind_map_project p
         WHERE p.id = ?
           AND (p.created_by_id = ?
                OR EXISTS (SELECT 1 FROM mind_map_project_users pu WHERE pu.project_id = p.id AND pu.user_id = ?))
         LIMIT 1",
    )
    .bind(project_id)
    .bind(user_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);
    has.is_some()
}

pub(crate) async fn user_is_project_admin(
    state: &AppState,
    project_id: i64,
    is_admin: bool,
    user_id: i32,
) -> bool {
    if is_admin {
        return true;
    }
    let has: Option<i64> = crate::db::pg_query_scalar(
        "SELECT 1::BIGINT FROM mind_map_project WHERE id = ? AND created_by_id = ? LIMIT 1",
    )
    .bind(project_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);
    has.is_some()
}

pub(crate) async fn fetch_project_nodes(state: &AppState, project_id: i64) -> Vec<MindNodeView> {
    crate::db::pg_query(
        "SELECT n.id, n.project_id, n.title, n.description, n.color, n.pos_x, n.pos_y,
                n.kanban_board_id, b.name AS board_name,
                n.kanban_task_id, t.title AS task_title, c.board_id AS task_board_id,
                n.lead_id, l.name AS lead_name, COALESCE(l.company, '') AS lead_company
         FROM mind_map_node n
         LEFT JOIN kanban_board b ON b.id = n.kanban_board_id
         LEFT JOIN kanban_task t ON t.id = n.kanban_task_id
         LEFT JOIN kanban_column c ON c.id = t.column_id
         LEFT JOIN leads_lead l ON l.id = n.lead_id
         WHERE n.project_id = ?
         ORDER BY n.id ASC",
    )
    .bind(project_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| MindNodeView {
        id: r.get("id"),
        project_id: r.get("project_id"),
        title: r.get("title"),
        description: r.get("description"),
        color: r.get("color"),
        pos_x: r.get("pos_x"),
        pos_y: r.get("pos_y"),
        kanban_board_id: r.get("kanban_board_id"),
        kanban_board_name: r
            .get::<Option<String>, _>("board_name")
            .unwrap_or_default(),
        kanban_task_id: r.get("kanban_task_id"),
        kanban_task_title: r
            .get::<Option<String>, _>("task_title")
            .unwrap_or_default(),
        kanban_task_board_id: r.get("task_board_id"),
        lead_id: r.get("lead_id"),
        lead_name: r.get::<Option<String>, _>("lead_name").unwrap_or_default(),
        lead_company: r
            .get::<Option<String>, _>("lead_company")
            .unwrap_or_default(),
    })
    .collect()
}

pub(crate) async fn fetch_project_edges(state: &AppState, project_id: i64) -> Vec<MindEdgeView> {
    crate::db::pg_query(
        "SELECT ed.id, ed.project_id, ed.source_node_id, ns.title AS source_title,
                ed.target_node_id, nt.title AS target_title, ed.label, ed.color
         FROM mind_map_edge ed
         JOIN mind_map_node ns ON ns.id = ed.source_node_id
         JOIN mind_map_node nt ON nt.id = ed.target_node_id
         WHERE ed.project_id = ?
         ORDER BY ed.id ASC",
    )
    .bind(project_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| MindEdgeView {
        id: r.get("id"),
        project_id: r.get("project_id"),
        source_node_id: r.get("source_node_id"),
        source_title: r.get("source_title"),
        target_node_id: r.get("target_node_id"),
        target_title: r.get("target_title"),
        label: r.get("label"),
        color: r.get("color"),
    })
    .collect()
}

pub(crate) async fn fetch_linkable_kanban_boards(
    state: &AppState,
    eid: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<serde_json::Value> {
    let mut sql = String::from(
        "SELECT b.id, b.name, COALESCE(e.name, 'Umum') AS entity_name
         FROM kanban_board b
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND (b.entity_id = ? OR b.entity_id IS NULL)");
    }
    if !is_admin {
        sql.push_str(
            " AND (b.created_by_id = ?
               OR EXISTS (SELECT 1 FROM kanban_board_users bu WHERE bu.board_id = b.id AND bu.user_id = ?))",
        );
    }
    sql.push_str(" ORDER BY b.name ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    if !is_admin {
        q = q.bind(user_id).bind(user_id);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "entity_name": r.get::<String, _>("entity_name"),
            })
        })
        .collect()
}

pub(crate) async fn fetch_linkable_kanban_tasks(
    state: &AppState,
    eid: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<serde_json::Value> {
    let mut sql = String::from(
        "SELECT t.id, t.title, c.name AS col_name, b.id AS board_id, b.name AS board_name
         FROM kanban_task t
         JOIN kanban_column c ON c.id = t.column_id
         JOIN kanban_board b ON b.id = c.board_id
         WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND (b.entity_id = ? OR b.entity_id IS NULL)");
    }
    if !is_admin {
        sql.push_str(
            " AND (b.created_by_id = ?
               OR EXISTS (SELECT 1 FROM kanban_board_users bu WHERE bu.board_id = b.id AND bu.user_id = ?))",
        );
    }
    sql.push_str(" ORDER BY b.name ASC, c.position ASC, t.title ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    if !is_admin {
        q = q.bind(user_id).bind(user_id);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "title": r.get::<String, _>("title"),
                "col_name": r.get::<String, _>("col_name"),
                "board_id": r.get::<i64, _>("board_id"),
                "board_name": r.get::<String, _>("board_name"),
            })
        })
        .collect()
}

pub(crate) async fn fetch_linkable_leads(
    state: &AppState,
    eid: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<serde_json::Value> {
    let mut sql = String::from(
        "SELECT l.id, l.name, COALESCE(l.company, '') AS company, COALESCE(b.name, '') AS batch_name
         FROM leads_lead l
         LEFT JOIN leads_batch b ON b.id = l.batch_id
         WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND (l.entity_id = ? OR l.entity_id IS NULL)");
    }
    if !is_admin {
        sql.push_str(
            " AND (l.assigned_to_id = ?
               OR EXISTS (SELECT 1 FROM leads_batch_users bu WHERE bu.batch_id = l.batch_id AND bu.user_id = ?))",
        );
    }
    sql.push_str(" ORDER BY l.name ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    if !is_admin {
        q = q.bind(user_id).bind(user_id);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "company": r.get::<String, _>("company"),
                "batch_name": r.get::<String, _>("batch_name"),
            })
        })
        .collect()
}

