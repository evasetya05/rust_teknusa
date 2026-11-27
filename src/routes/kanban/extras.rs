use axum::extract::{Multipart, Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Json, Redirect, Response};
use axum::Form;
use chrono::Utc;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::routes::entity::sanitize_filename;
use crate::state::AppState;
use super::repository::{
    fetch_task_attachments, fetch_task_checklists, fetch_task_comments,
};
use super::types::{compute_checklist_stats, ChecklistAddForm, CommentForm};

pub async fn task_comment_add_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(task_id): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let comments = fetch_task_comments(&state, task_id).await;
    let mut ctx = Context::new();
    ctx.insert("task_id", &task_id);
    ctx.insert("comments", &comments);
    render_page(&state, &session, "kanban/comment_form.html", ctx)
}

pub async fn task_comment_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(task_id): AxumPath<i64>,
    Form(form): Form<CommentForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    if !form.comment.trim().is_empty() {
        let _ = crate::db::pg_query(
            "INSERT INTO kanban_taskcomment (task_id, author_id, comment, created_at) VALUES (?, ?, ?, CURRENT_TIMESTAMP)",
        )
        .bind(task_id)
        .bind(user.id)
        .bind(form.comment.trim())
        .execute(&state.db)
        .await;
        session.push_flash("success", "Komentar ditambahkan.");
    }
    let next = if form.next.starts_with('/') {
        form.next
    } else {
        format!("/kanban/task/{}/edit/", task_id)
    };
    redirect_with_session(&state, &session.payload, &next)
}

pub async fn task_comment_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let task_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT task_id FROM kanban_taskcomment WHERE id = ?")
            .bind(pk)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);
    let _ = crate::db::pg_query("DELETE FROM kanban_taskcomment WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    session.push_flash("success", "Komentar dihapus.");
    let target = task_id
        .map(|tid| format!("/kanban/task/{}/edit/", tid))
        .unwrap_or_else(|| "/kanban/".to_string());
    redirect_with_session(&state, &session.payload, &target)
}

pub async fn task_attachment_add_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(task_id): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let attachments = fetch_task_attachments(&state, task_id).await;
    let mut ctx = Context::new();
    ctx.insert("task_id", &task_id);
    ctx.insert("attachments", &attachments);
    render_page(&state, &session, "kanban/attachment_form.html", ctx)
}

pub async fn task_attachment_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(task_id): AxumPath<i64>,
    mut multipart: Multipart,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let mut next_url = format!("/kanban/task/{}/edit/", task_id);
    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "next" {
            if let Ok(v) = field.text().await {
                if v.starts_with('/') {
                    next_url = v;
                }
            }
        } else if name == "file" {
            let fname = field.file_name().unwrap_or("").to_string();
            if !fname.is_empty() {
                if let Ok(bytes) = field.bytes().await {
                    let safe = sanitize_filename(&fname);
                    let rel = format!(
                        "kanban/tasks/{}_{}",
                        Utc::now().timestamp_millis(),
                        safe
                    );
                    let dest = state.config.media_root.join(&rel);
                    if let Some(parent) = dest.parent() {
                        let _ = tokio::fs::create_dir_all(parent).await;
                    }
                    if tokio::fs::write(&dest, &bytes).await.is_ok() {
                        let _ = crate::db::pg_query(
                            "INSERT INTO kanban_taskattachment (task_id, file, uploaded_by_id, uploaded_at)
                             VALUES (?, ?, ?, CURRENT_TIMESTAMP)",
                        )
                        .bind(task_id)
                        .bind(&rel)
                        .bind(user.id)
                        .execute(&state.db)
                        .await;
                        session.push_flash("success", "Lampiran diunggah.");
                    }
                }
            }
        }
    }
    redirect_with_session(&state, &session.payload, &next_url)
}

pub async fn task_attachment_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let task_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT task_id FROM kanban_taskattachment WHERE id = ?")
            .bind(pk)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);
    let _ = crate::db::pg_query("DELETE FROM kanban_taskattachment WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    session.push_flash("success", "Lampiran dihapus.");
    let target = task_id
        .map(|tid| format!("/kanban/task/{}/edit/", tid))
        .unwrap_or_else(|| "/kanban/".to_string());
    redirect_with_session(&state, &session.payload, &target)
}

pub async fn task_checklist_add_post(
    State(state): State<AppState>,
    session: SessionContext,
    headers: HeaderMap,
    AxumPath(task_id): AxumPath<i64>,
    Form(form): Form<ChecklistAddForm>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let is_ajax = headers
        .get("x-requested-with")
        .and_then(|v| v.to_str().ok())
        == Some("XMLHttpRequest")
        || form.ajax == "1";
    let title = form.title.trim();
    if title.is_empty() {
        if is_ajax {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"ok": false, "error": "Title cannot be empty."})),
            )
                .into_response();
        }
        return Redirect::to(&format!("/kanban/task/{}/edit/", task_id)).into_response();
    }

    let pos: i64 = crate::db::pg_query_scalar(
        "SELECT COUNT(*) FROM kanban_taskchecklistitem WHERE task_id = ?",
    )
    .bind(task_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let ok = crate::db::pg_query(
        "INSERT INTO kanban_taskchecklistitem (task_id, title, is_completed, position, created_by_id, created_at)
         VALUES (?, ?, FALSE, ?, ?, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(task_id)
    .bind(title)
    .bind(pos as i32)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    let item_id = ok.ok().and_then(|r| r.try_get::<i64, _>("id").ok()).unwrap_or(0);
    let items = fetch_task_checklists(&state, task_id).await;
    let stats = compute_checklist_stats(&items);

    if is_ajax {
        return Json(serde_json::json!({
            "ok": true,
            "item": {
                "id": item_id,
                "title": title,
                "is_completed": false,
                "created_by": user.display_name(),
            },
            "stats": stats,
        }))
        .into_response();
    }
    Redirect::to(&format!("/kanban/task/{}/edit/", task_id)).into_response()
}

pub async fn task_checklist_toggle_post(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let row = crate::db::pg_query("SELECT task_id, is_completed FROM kanban_taskchecklistitem WHERE id = ? LIMIT 1")
        .bind(pk)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);

    let Some(r) = row else {
        return (StatusCode::NOT_FOUND, Json(serde_json::json!({"ok": false}))).into_response();
    };
    let task_id: i64 = r.get("task_id");
    let was_done: bool = r.get("is_completed");
    let now_done = !was_done;

    if now_done {
        let _ = crate::db::pg_query(
            "UPDATE kanban_taskchecklistitem SET is_completed = 1, completed_at = CURRENT_TIMESTAMP, completed_by_id = ? WHERE id = ?",
        )
        .bind(user.id)
        .bind(pk)
        .execute(&state.db)
        .await;
    } else {
        let _ = crate::db::pg_query(
            "UPDATE kanban_taskchecklistitem SET is_completed = 0, completed_at = NULL, completed_by_id = NULL WHERE id = ?",
        )
        .bind(pk)
        .execute(&state.db)
        .await;
    }

    let items = fetch_task_checklists(&state, task_id).await;
    let stats = compute_checklist_stats(&items);
    Json(serde_json::json!({
        "ok": true,
        "id": pk,
        "is_completed": now_done,
        "stats": stats,
    }))
    .into_response()
}

pub async fn task_checklist_delete_post(
    State(state): State<AppState>,
    session: SessionContext,
    headers: HeaderMap,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let task_id: Option<i64> =
        crate::db::pg_query_scalar("SELECT task_id FROM kanban_taskchecklistitem WHERE id = ?")
            .bind(pk)
            .fetch_optional(&state.db)
            .await
            .unwrap_or(None);

    let _ = crate::db::pg_query("DELETE FROM kanban_taskchecklistitem WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;

    let tid = task_id.unwrap_or(0);
    let items = fetch_task_checklists(&state, tid).await;
    let stats = compute_checklist_stats(&items);

    let is_ajax = headers
        .get("x-requested-with")
        .and_then(|v| v.to_str().ok())
        == Some("XMLHttpRequest");
    if is_ajax {
        return Json(serde_json::json!({ "ok": true, "stats": stats })).into_response();
    }
    Redirect::to(&format!("/kanban/task/{}/edit/", tid)).into_response()
}

