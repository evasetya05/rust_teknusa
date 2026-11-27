use std::collections::HashMap;

use chrono::NaiveDateTime;
use sqlx::Row;

use crate::state::AppState;
use super::types::{opt_display_name, BoardView, ChecklistItemView};

pub(crate) async fn fetch_boards_for_user(
    state: &AppState,
    eid: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<BoardView> {
    let mut sql = String::from(
        "SELECT b.id, b.entity_id, e.name AS entity_name, b.name, b.description, b.created_at
         FROM kanban_board b
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND b.entity_id = ?");
    }
    if !is_admin {
        sql.push_str(&format!(
            " AND (b.created_by_id = {0}
               OR EXISTS (SELECT 1 FROM kanban_board_users bu WHERE bu.board_id = b.id AND bu.user_id = {0})
               OR EXISTS (SELECT 1 FROM kanban_task t JOIN kanban_column c ON c.id = t.column_id JOIN kanban_task_assignees ka ON ka.task_id = t.id WHERE c.board_id = b.id AND ka.user_id = {0}))",
            user_id
        ));
    }
    sql.push_str(" ORDER BY b.name ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let dt: NaiveDateTime = r.get("created_at");
            BoardView {
                id: r.get("id"),
                entity_id: r.get("entity_id"),
                entity_name: r.get::<Option<String>, _>("entity_name").unwrap_or_default(),
                name: r.get("name"),
                description: r.get("description"),
                created_at: dt.format("%d %b %Y").to_string(),
            }
        })
        .collect()
}

pub(crate) async fn fetch_boards(state: &AppState, eid: Option<&str>) -> Vec<BoardView> {
    fetch_boards_for_user(state, eid, true, 0).await
}

pub(crate) async fn fetch_one_board(state: &AppState, pk: i64) -> Option<BoardView> {
    let r = crate::db::pg_query(
        "SELECT b.id, b.entity_id, e.name AS entity_name, b.name, b.description, b.created_at
         FROM kanban_board b
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         WHERE b.id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;
    let dt: NaiveDateTime = r.get("created_at");
    Some(BoardView {
        id: r.get("id"),
        entity_id: r.get("entity_id"),
        entity_name: r.get::<Option<String>, _>("entity_name").unwrap_or_default(),
        name: r.get("name"),
        description: r.get("description"),
        created_at: dt.format("%d %b %Y").to_string(),
    })
}

pub(crate) async fn fetch_columns_for_board_or_entity(
    state: &AppState,
    board_id: Option<i64>,
    eid: Option<&str>,
) -> Vec<serde_json::Value> {
    let mut sql = String::from(
        "SELECT c.id, c.name, b.name AS board_name
         FROM kanban_column c
         JOIN kanban_board b ON b.id = c.board_id
         WHERE 1=1",
    );
    if board_id.is_some() {
        sql.push_str(" AND c.board_id = ?");
    } else if eid.is_some() {
        sql.push_str(" AND b.entity_id = ?");
    }
    sql.push_str(" ORDER BY b.name ASC, c.position ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(bid) = board_id {
        q = q.bind(bid);
    } else if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "board_name": r.get::<String, _>("board_name"),
            })
        })
        .collect()
}

pub(crate) async fn fetch_active_users(state: &AppState) -> Vec<serde_json::Value> {
    crate::db::pg_query("SELECT id, username, first_name, last_name, is_staff, is_superuser FROM auth_user WHERE is_active = 1 ORDER BY username")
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

pub(crate) async fn fetch_labels(state: &AppState) -> Vec<serde_json::Value> {
    crate::db::pg_query("SELECT id, name, color FROM kanban_label ORDER BY name")
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "name": r.get::<String, _>("name"),
                "color": r.get::<String, _>("color"),
            })
        })
        .collect()
}

pub(crate) async fn grant_user_kanban_access(
    state: &AppState,
    user_id: i32,
    board_id: Option<i64>,
) {
    let _ = crate::db::pg_query(
        "INSERT INTO auth_user_app_access (user_id, app_name) VALUES (?, 'kanban') ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .execute(&state.db)
    .await;

    if let Some(bid) = board_id {
        let _ = crate::db::pg_query(
            "INSERT INTO kanban_board_users (board_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
        )
        .bind(bid)
        .bind(user_id)
        .execute(&state.db)
        .await;

        let board_eid: Option<String> = crate::db::pg_query_scalar(
            "SELECT entity_id FROM kanban_board WHERE id = ? LIMIT 1",
        )
        .bind(bid)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
        .flatten();

        if let Some(eid) = board_eid {
            if !eid.trim().is_empty() {
                let _ = crate::db::pg_query(
                    "INSERT INTO auth_user_entity_access (user_id, entity_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(user_id)
                .bind(crate::models::normalize_uuid(&eid))
                .execute(&state.db)
                .await;
            }
        }
    }
}

pub(crate) async fn sync_task_m2m(
    state: &AppState,
    task_id: i64,
    form: &HashMap<String, Vec<String>>,
) {
    let board_id: Option<i64> = crate::db::pg_query_scalar(
        "SELECT c.board_id FROM kanban_task t JOIN kanban_column c ON c.id = t.column_id WHERE t.id = ? LIMIT 1",
    )
    .bind(task_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let _ = crate::db::pg_query("DELETE FROM kanban_task_assignees WHERE task_id = ?")
        .bind(task_id)
        .execute(&state.db)
        .await;
    if let Some(uids) = form.get("assignees") {
        for raw in uids {
            if let Ok(uid) = raw.trim().parse::<i32>() {
                let _ = crate::db::pg_query(
                    "INSERT INTO kanban_task_assignees (task_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(task_id)
                .bind(uid)
                .execute(&state.db)
                .await;
                grant_user_kanban_access(state, uid, board_id).await;
            }
        }
    }

    let _ = crate::db::pg_query("DELETE FROM kanban_task_labels WHERE task_id = ?")
        .bind(task_id)
        .execute(&state.db)
        .await;
    if let Some(lids) = form.get("labels") {
        for raw in lids {
            if let Ok(lid) = raw.trim().parse::<i64>() {
                let _ = crate::db::pg_query(
                    "INSERT INTO kanban_task_labels (task_id, label_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(task_id)
                .bind(lid)
                .execute(&state.db)
                .await;
            }
        }
    }
}

pub(crate) async fn fetch_task_comments(state: &AppState, task_id: i64) -> Vec<serde_json::Value> {
    crate::db::pg_query(
        "SELECT c.id, c.comment, c.created_at, u.username, u.first_name, u.last_name
         FROM kanban_taskcomment c
         JOIN auth_user u ON u.id = c.author_id
         WHERE c.task_id = ? ORDER BY c.created_at DESC",
    )
    .bind(task_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| {
        let dt: NaiveDateTime = r.get("created_at");
        let uname: String = r.get("username");
        let f: String = r.get("first_name");
        let l: String = r.get("last_name");
        let full = format!("{} {}", f.trim(), l.trim()).trim().to_string();
        let author = if full.is_empty() { uname.clone() } else { full };
        let initials: String = uname.chars().take(2).collect::<String>().to_uppercase();
        serde_json::json!({
            "id": r.get::<i64, _>("id"),
            "comment": r.get::<String, _>("comment"),
            "created_at": dt.format("%d %b %Y, %H:%M").to_string(),
            "author_name": author,
            "author_initials": initials,
        })
    })
    .collect()
}

pub(crate) async fn fetch_task_attachments(
    state: &AppState,
    task_id: i64,
) -> Vec<serde_json::Value> {
    crate::db::pg_query(
        "SELECT a.id, a.file, a.uploaded_at, u.username
         FROM kanban_taskattachment a
         LEFT JOIN auth_user u ON u.id = a.uploaded_by_id
         WHERE a.task_id = ? ORDER BY a.uploaded_at DESC",
    )
    .bind(task_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| {
        let dt: NaiveDateTime = r.get("uploaded_at");
        let file: String = r.get("file");
        let display_name = file.rsplit('/').next().unwrap_or(&file).to_string();
        serde_json::json!({
            "id": r.get::<i64, _>("id"),
            "file_url": format!("/media/{}", file),
            "file_name": display_name,
            "uploaded_at": dt.format("%d %b %Y %H:%M").to_string(),
            "uploaded_by": r.get::<Option<String>, _>("username").unwrap_or_else(|| "User".to_string()),
        })
    })
    .collect()
}

pub(crate) async fn fetch_task_checklists(
    state: &AppState,
    task_id: i64,
) -> Vec<ChecklistItemView> {
    crate::db::pg_query(
        "SELECT ch.id, ch.title, ch.is_completed,
                uc.username AS c_user, uc.first_name AS c_fn, uc.last_name AS c_ln,
                ud.username AS d_user, ud.first_name AS d_fn, ud.last_name AS d_ln
         FROM kanban_taskchecklistitem ch
         LEFT JOIN auth_user uc ON uc.id = ch.created_by_id
         LEFT JOIN auth_user ud ON ud.id = ch.completed_by_id
         WHERE ch.task_id = ? ORDER BY ch.position ASC, ch.created_at ASC",
    )
    .bind(task_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| ChecklistItemView {
        id: r.get("id"),
        title: r.get("title"),
        is_completed: r.get("is_completed"),
        created_by: opt_display_name(r.get("c_user"), r.get("c_fn"), r.get("c_ln")),
        completed_by: opt_display_name(r.get("d_user"), r.get("d_fn"), r.get("d_ln")),
    })
    .collect()
}

