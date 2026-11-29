use axum::extract::{Path as AxumPath, Query, RawForm, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Redirect, Response};
use axum::Form;
use chrono::NaiveDate;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    fetch_board_allowed_users, fetch_columns_for_board_or_entity, fetch_labels,
    fetch_task_attachments, fetch_task_checklists, fetch_task_comments, sync_task_m2m,
    user_can_access_board,
};
use super::types::{
    compute_checklist_stats, first_val, parse_multi_form, ChecklistItemView, MoveTaskForm,
    TaskAddQuery,
};

pub async fn task_add_get(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<TaskAddQuery>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let eid = session.entity_filter_id();
    let columns = fetch_columns_for_board_or_entity(
        &state,
        q.board,
        eid.as_deref(),
        session.is_admin(),
        user.id,
    )
    .await;
    let users = fetch_board_allowed_users(&state, q.board).await;
    let labels = fetch_labels(&state).await;

    let mut ctx = Context::new();
    ctx.insert("is_edit", &false);
    ctx.insert("columns", &columns);
    ctx.insert("users_list", &users);
    ctx.insert("labels_list", &labels);
    ctx.insert("default_due_date", &q.due_date.unwrap_or_default());
    ctx.insert("board_id_param", &q.board);
    render_page(&state, &session, "kanban/task_form.html", ctx)
}

pub async fn task_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let form = parse_multi_form(&raw);
    let title = first_val(&form, "title");
    let column_id: i64 = first_val(&form, "column").parse().unwrap_or(0);
    if title.is_empty() || column_id == 0 {
        session.push_flash("error", "Judul dan Kolom task wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/kanban/");
    }
    let description = first_val(&form, "description");
    let priority = {
        let p = first_val(&form, "priority");
        if p.is_empty() { "medium".to_string() } else { p }
    };
    let start_date = NaiveDate::parse_from_str(&first_val(&form, "start_date"), "%Y-%m-%d").ok();
    let due_date = NaiveDate::parse_from_str(&first_val(&form, "due_date"), "%Y-%m-%d").ok();
    let completed = form.contains_key("completed");

    let board_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT board_id FROM kanban_column WHERE id = ?")
            .bind(column_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);
    let Some(bid) = board_id else {
        session.push_flash("error", "Kolom board tidak valid.");
        return redirect_with_session(&state, &session.payload, "/kanban/");
    };
    if !user_can_access_board(&state, bid, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke board ini.");
        return redirect_with_session(&state, &session.payload, "/kanban/");
    }

    let res = crate::db::pg_query(
        "INSERT INTO kanban_task (column_id, title, description, priority, start_date, due_date, position, completed, created_by_id, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, 0, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(column_id)
    .bind(&title)
    .bind(&description)
    .bind(&priority)
    .bind(start_date)
    .bind(due_date)
    .bind(completed)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    if let Ok(ok) = res {
        let task_id: i64 = ok.get("id");
        sync_task_m2m(&state, task_id, &form).await;
        session.push_flash("success", "Task berhasil ditambahkan.");
        let target = format!("/kanban/board/{}/", bid);
        redirect_with_session(&state, &session.payload, &target)
    } else {
        session.push_flash("error", "Gagal membuat task.");
        redirect_with_session(&state, &session.payload, "/kanban/")
    }
}

pub async fn task_edit_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let row = crate::db::pg_query(
        "SELECT t.id, t.column_id, c.board_id, b.name AS board_name, t.title, t.description,
                t.priority, t.start_date, t.due_date, t.completed, t.created_by_id
         FROM kanban_task t
         JOIN kanban_column c ON c.id = t.column_id
         JOIN kanban_board b ON b.id = c.board_id
         WHERE t.id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let Some(r) = row else {
        return Redirect::to("/kanban/").into_response();
    };
    let board_id: i64 = r.get("board_id");
    let sd: Option<NaiveDate> = r.get("start_date");
    let dd: Option<NaiveDate> = r.get("due_date");

    if !user_can_access_board(&state, board_id, session.is_admin(), user.id).await {
        return Redirect::to("/kanban/").into_response();
    }

    let selected_assignees: Vec<i32> =
        crate::db::pg_query_scalar("SELECT user_id FROM kanban_task_assignees WHERE task_id = ?")
            .bind(pk)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();
    let selected_labels: Vec<i64> =
        crate::db::pg_query_scalar("SELECT label_id FROM kanban_task_labels WHERE task_id = ?")
            .bind(pk)
            .fetch_all(&state.db)
            .await
            .unwrap_or_default();

    let comments = fetch_task_comments(&state, pk).await;
    let attachments = fetch_task_attachments(&state, pk).await;
    let checklists = fetch_task_checklists(&state, pk).await;
    let pending: Vec<ChecklistItemView> = checklists
        .iter()
        .filter(|c| !c.is_completed)
        .cloned()
        .collect();
    let completed_items: Vec<ChecklistItemView> = checklists
        .iter()
        .filter(|c| c.is_completed)
        .cloned()
        .collect();
    let stats = compute_checklist_stats(&checklists);

    let mut ctx = Context::new();
    ctx.insert("is_edit", &true);
    ctx.insert(
        "object",
        &serde_json::json!({
            "id": pk,
            "column_id": r.get::<i64, _>("column_id"),
            "board_id": board_id,
            "board_name": r.get::<String, _>("board_name"),
            "title": r.get::<String, _>("title"),
            "description": r.get::<String, _>("description"),
            "priority": r.get::<String, _>("priority"),
            "start_date": sd.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
            "due_date": dd.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
            "completed": r.get::<bool, _>("completed"),
        }),
    );
    ctx.insert(
        "columns",
        &fetch_columns_for_board_or_entity(
            &state,
            Some(board_id),
            None,
            session.is_admin(),
            user.id,
        )
        .await,
    );
    ctx.insert("users_list", &fetch_board_allowed_users(&state, Some(board_id)).await);
    ctx.insert("labels_list", &fetch_labels(&state).await);
    ctx.insert("selected_assignees", &selected_assignees);
    ctx.insert("selected_labels", &selected_labels);
    ctx.insert("comments", &comments);
    ctx.insert("attachments", &attachments);
    ctx.insert("checklists_pending", &pending);
    ctx.insert("checklists_completed", &completed_items);
    ctx.insert("checklist_stats", &stats);
    render_page(&state, &session, "kanban/task_form.html", ctx)
}

pub async fn task_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let existing_board_id: Option<i64> = crate::db::pg_query_scalar(
        "SELECT c.board_id FROM kanban_task t JOIN kanban_column c ON c.id = t.column_id WHERE t.id = ?",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);
    if let Some(ebid) = existing_board_id {
        if !user_can_access_board(&state, ebid, session.is_admin(), user.id).await {
            return Redirect::to("/kanban/").into_response();
        }
    }
    let form = parse_multi_form(&raw);
    let title = first_val(&form, "title");
    let column_id: i64 = first_val(&form, "column").parse().unwrap_or(0);
    let description = first_val(&form, "description");
    let priority = {
        let p = first_val(&form, "priority");
        if p.is_empty() { "medium".to_string() } else { p }
    };
    let start_date = NaiveDate::parse_from_str(&first_val(&form, "start_date"), "%Y-%m-%d").ok();
    let due_date = NaiveDate::parse_from_str(&first_val(&form, "due_date"), "%Y-%m-%d").ok();
    let completed = form.contains_key("completed");

    let _ = crate::db::pg_query(
        "UPDATE kanban_task
         SET column_id = ?, title = ?, description = ?, priority = ?, start_date = ?, due_date = ?, completed = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(column_id)
    .bind(&title)
    .bind(&description)
    .bind(&priority)
    .bind(start_date)
    .bind(due_date)
    .bind(completed)
    .bind(pk)
    .execute(&state.db)
    .await;

    sync_task_m2m(&state, pk, &form).await;
    session.push_flash("success", "Task diperbarui.");
    let board_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT board_id FROM kanban_column WHERE id = ?")
            .bind(column_id)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);
    let target = board_id
        .map(|b| format!("/kanban/board/{}/", b))
        .unwrap_or_else(|| "/kanban/".to_string());
    redirect_with_session(&state, &session.payload, &target)
}

pub async fn task_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let board_id: Option<i64> = crate::db::pg_query_scalar(
        "SELECT c.board_id FROM kanban_task t JOIN kanban_column c ON c.id = t.column_id WHERE t.id = ?",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);
    if let Some(bid) = board_id {
        if !user_can_access_board(&state, bid, session.is_admin(), user.id).await {
            return Redirect::to("/kanban/").into_response();
        }
    }
    let _ = crate::db::pg_query("DELETE FROM kanban_task WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    session.push_flash("success", "Task dihapus.");
    let target = board_id
        .map(|b| format!("/kanban/board/{}/", b))
        .unwrap_or_else(|| "/kanban/".to_string());
    redirect_with_session(&state, &session.payload, &target)
}

pub async fn task_move_post(
    State(state): State<AppState>,
    session: SessionContext,
    Form(form): Form<MoveTaskForm>,
) -> Response {
    if session.user.is_none() {
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({"ok": false}))).into_response();
    }
    let _ = crate::db::pg_query(
        "UPDATE kanban_task SET column_id = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(form.column_id)
    .bind(form.task_id)
    .execute(&state.db)
    .await;
    Json(serde_json::json!({ "status": "success" })).into_response()
}

