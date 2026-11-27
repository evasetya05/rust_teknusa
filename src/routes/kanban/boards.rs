use axum::extract::{Path as AxumPath, RawForm, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::NaiveDate;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    fetch_active_users, fetch_boards_for_user, fetch_one_board, grant_user_kanban_access,
};
use super::types::{first_val, parse_multi_form, ChecklistStats, ColumnView, TaskCardView};

pub async fn board_list(State(state): State<AppState>, session: SessionContext) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let eid = session.entity_filter_id();
    let boards = fetch_boards_for_user(&state, eid.as_deref(), session.is_admin(), user.id).await;
    let mut ctx = Context::new();
    ctx.insert("boards", &boards);
    render_page(&state, &session, "kanban/board_list.html", ctx)
}

pub async fn board_add_get(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let mut ctx = Context::new();
    ctx.insert("users_list", &fetch_active_users(&state).await);
    render_page(&state, &session, "kanban/board_form.html", ctx)
}

pub async fn board_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let form = parse_multi_form(&raw);
    let name = first_val(&form, "name");
    let description = first_val(&form, "description");
    let eid = session.entity_filter_id();
    let res = crate::db::pg_query(
        "INSERT INTO kanban_board (entity_id, name, description, created_by_id, created_at)
         VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(eid)
    .bind(&name)
    .bind(&description)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    match res {
        Ok(ok) => {
            let board_id: i64 = ok.get("id");
            for (pos, col_name) in [(1i32, "To Do"), (2i32, "In Progress"), (3i32, "Done")] {
                let _ = crate::db::pg_query(
                    "INSERT INTO kanban_column (board_id, name, position) VALUES (?, ?, ?)",
                )
                .bind(board_id)
                .bind(col_name)
                .bind(pos)
                .execute(&state.db)
                .await;
            }
            if let Some(uids) = form.get("allowed_users") {
                for raw_uid in uids {
                    if let Ok(uid) = raw_uid.trim().parse::<i32>() {
                        grant_user_kanban_access(&state, uid, Some(board_id)).await;
                    }
                }
            }
            session.push_flash("success", "Board berhasil dibuat.");
            redirect_with_session(
                &state,
                &session.payload,
                &format!("/kanban/board/{}/", board_id),
            )
        }
        Err(e) => {
            session.push_flash("error", format!("Gagal membuat board: {}", e));
            redirect_with_session(&state, &session.payload, "/kanban/")
        }
    }
}

pub async fn board_detail(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let is_admin = session.is_admin();
    let Some(board) = fetch_one_board(&state, pk).await else {
        return Redirect::to("/kanban/").into_response();
    };
    if !is_admin {
        let board_eid = board.entity_id.as_deref().map(crate::models::normalize_uuid).unwrap_or_default();
        let has_board_access: Option<i64> = crate::db::pg_query_scalar(
            "SELECT 1::BIGINT FROM kanban_board b
             WHERE b.id = ?
               AND (b.created_by_id = ?
                    OR EXISTS (SELECT 1 FROM kanban_board_users bu WHERE bu.board_id = b.id AND bu.user_id = ?)
                    OR EXISTS (SELECT 1 FROM kanban_task t JOIN kanban_column c ON c.id = t.column_id JOIN kanban_task_assignees ka ON ka.task_id = t.id WHERE c.board_id = b.id AND ka.user_id = ?))
             LIMIT 1",
        )
        .bind(pk)
        .bind(user.id)
        .bind(user.id)
        .bind(user.id)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);

        if has_board_access.is_none() && !session.allowed_entity_ids.contains(&board_eid) {
            return Redirect::to("/kanban/").into_response();
        }
    }

    let col_rows = crate::db::pg_query(
        "SELECT id, name, position FROM kanban_column WHERE board_id = ? ORDER BY position ASC, id ASC",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut columns = Vec::new();
    for cr in col_rows {
        let col_id: i64 = cr.get("id");
        let task_rows = if is_admin {
            crate::db::pg_query(
                "SELECT t.id, t.column_id, t.title, t.description, t.priority, t.start_date, t.due_date, t.completed,
                        (SELECT COUNT(*) FROM kanban_task_assignees a WHERE a.task_id = t.id) AS assignees_cnt,
                        (SELECT COUNT(*) FROM kanban_taskcomment cm WHERE cm.task_id = t.id) AS comments_cnt,
                        (SELECT COUNT(*) FROM kanban_taskattachment at WHERE at.task_id = t.id) AS attachments_cnt,
                        (SELECT COUNT(*) FROM kanban_taskchecklistitem ch WHERE ch.task_id = t.id) AS chk_total,
                        (SELECT COUNT(*) FROM kanban_taskchecklistitem ch WHERE ch.task_id = t.id AND ch.is_completed = 1) AS chk_done
                 FROM kanban_task t
                 WHERE t.column_id = ?
                 ORDER BY t.position ASC, t.id ASC",
            )
            .bind(col_id)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
        } else {
            crate::db::pg_query(
                "SELECT t.id, t.column_id, t.title, t.description, t.priority, t.start_date, t.due_date, t.completed,
                        (SELECT COUNT(*) FROM kanban_task_assignees a WHERE a.task_id = t.id) AS assignees_cnt,
                        (SELECT COUNT(*) FROM kanban_taskcomment cm WHERE cm.task_id = t.id) AS comments_cnt,
                        (SELECT COUNT(*) FROM kanban_taskattachment at WHERE at.task_id = t.id) AS attachments_cnt,
                        (SELECT COUNT(*) FROM kanban_taskchecklistitem ch WHERE ch.task_id = t.id) AS chk_total,
                        (SELECT COUNT(*) FROM kanban_taskchecklistitem ch WHERE ch.task_id = t.id AND ch.is_completed = 1) AS chk_done
                 FROM kanban_task t
                 WHERE t.column_id = ?
                   AND (t.created_by_id = ? OR EXISTS (SELECT 1 FROM kanban_task_assignees ka WHERE ka.task_id = t.id AND ka.user_id = ?))
                 ORDER BY t.position ASC, t.id ASC",
            )
            .bind(col_id)
            .bind(user.id)
            .bind(user.id)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default()
        };

        let tasks: Vec<TaskCardView> = task_rows
            .into_iter()
            .map(|tr| {
                let sd: Option<NaiveDate> = tr.get("start_date");
                let dd: Option<NaiveDate> = tr.get("due_date");
                let chk_total: i64 = tr.try_get("chk_total").unwrap_or(0);
                let chk_done: i64 = tr.try_get("chk_done").unwrap_or(0);
                let checklist_stats = if chk_total > 0 {
                    let pct = ((chk_done as f64 / chk_total as f64) * 100.0) as usize;
                    Some(ChecklistStats {
                        total: chk_total as usize,
                        completed: chk_done as usize,
                        percent: pct,
                        all_done: chk_done == chk_total,
                    })
                } else {
                    None
                };

                TaskCardView {
                    id: tr.get("id"),
                    column_id: col_id,
                    board_id: pk,
                    board_name: board.name.clone(),
                    title: tr.get("title"),
                    description: tr.get("description"),
                    priority: tr.get("priority"),
                    start_date: sd.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
                    due_date: dd.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
                    due_date_short: dd.map(|d| d.format("%b %d").to_string()).unwrap_or_default(),
                    completed: tr.get("completed"),
                    assignees_count: tr.try_get::<i64, _>("assignees_cnt").unwrap_or(0) as usize,
                    comments_count: tr.try_get::<i64, _>("comments_cnt").unwrap_or(0) as usize,
                    attachments_count: tr.try_get::<i64, _>("attachments_cnt").unwrap_or(0) as usize,
                    checklist_stats,
                }
            })
            .collect();

        columns.push(ColumnView {
            id: col_id,
            name: cr.get("name"),
            position: cr.get::<i32, _>("position") as u32,
            tasks,
        });
    }

    let mut ctx = Context::new();
    ctx.insert("board", &board);
    ctx.insert("columns", &columns);
    render_page(&state, &session, "kanban/board_detail.html", ctx)
}

