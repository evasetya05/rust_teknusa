use axum::extract::{Path as AxumPath, RawForm, State};
use axum::response::{IntoResponse, Redirect, Response};
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::state::AppState;
use super::repository::{
    fetch_active_users_for_batch, fetch_batches_for_user, fetch_one_batch, grant_user_leads_access,
};
use super::types::{first_val, parse_form_pairs};

pub async fn batch_list(State(state): State<AppState>, session: SessionContext) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let eid = session.entity_filter_id();
    let batches = fetch_batches_for_user(&state, eid.as_deref(), session.is_admin(), user.id).await;

    let mut ctx = Context::new();
    ctx.insert("batches", &batches);
    render_page(&state, &session, "leads/batch_list.html", ctx)
}

pub async fn batch_create_get(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }

    let mut ctx = Context::new();
    ctx.insert("is_edit", &false);
    ctx.insert(
        "default_entity_id",
        &session.entity_filter_id().unwrap_or_default(),
    );
    ctx.insert("users_list", &fetch_active_users_for_batch(&state).await);
    ctx.insert("selected_users", &Vec::<i32>::new());
    render_page(&state, &session, "leads/batch_form.html", ctx)
}

pub async fn batch_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_admin_or_403() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let form = parse_form_pairs(&raw);
    let name = first_val(&form, "name");
    if name.is_empty() {
        session.push_flash("error", "Nama batch lead wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/leads/batches/create/");
    }

    let entity_raw = first_val(&form, "entity");
    let entity_id = if entity_raw.is_empty() {
        session.entity_filter_id()
    } else {
        Some(normalize_uuid(&entity_raw))
    };
    let description = first_val(&form, "description");

    let res = crate::db::pg_query(
        "INSERT INTO leads_batch (entity_id, name, description, created_by_id, created_at)
         VALUES (?, ?, ?, ?, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(entity_id)
    .bind(&name)
    .bind(&description)
    .bind(user.id)
    .fetch_one(&state.db)
    .await;

    match res {
        Ok(ok) => {
            let batch_id: i64 = ok.get("id");
            if let Some(uids) = form.get("allowed_users") {
                for raw_uid in uids {
                    if let Ok(uid) = raw_uid.trim().parse::<i32>() {
                        let _ = crate::db::pg_query(
                            "INSERT INTO leads_batch_users (batch_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                        )
                        .bind(batch_id)
                        .bind(uid)
                        .execute(&state.db)
                        .await;
                        grant_user_leads_access(&state, uid, Some(batch_id)).await;
                    }
                }
            }
            session.push_flash("success", "Batch Lead berhasil dibuat.");
            redirect_with_session(&state, &session.payload, "/leads/batches/")
        }
        Err(e) => {
            session.push_flash("error", format!("Gagal membuat Batch Lead: {}", e));
            redirect_with_session(&state, &session.payload, "/leads/batches/create/")
        }
    }
}

pub async fn batch_edit_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }
    let Some(batch) = fetch_one_batch(&state, pk).await else {
        return Redirect::to("/leads/batches/").into_response();
    };
    let selected_users: Vec<i32> = crate::db::pg_query_scalar(
        "SELECT user_id FROM leads_batch_users WHERE batch_id = ?",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut ctx = Context::new();
    ctx.insert("is_edit", &true);
    ctx.insert("batch", &batch);
    ctx.insert("users_list", &fetch_active_users_for_batch(&state).await);
    ctx.insert("selected_users", &selected_users);
    render_page(&state, &session, "leads/batch_form.html", ctx)
}

pub async fn batch_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }
    let form = parse_form_pairs(&raw);
    let name = first_val(&form, "name");
    if name.is_empty() {
        session.push_flash("error", "Nama batch lead wajib diisi.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/leads/batches/{}/edit/", pk),
        );
    }

    let entity_raw = first_val(&form, "entity");
    let entity_id = if entity_raw.is_empty() {
        None
    } else {
        Some(normalize_uuid(&entity_raw))
    };
    let description = first_val(&form, "description");

    let _ = crate::db::pg_query(
        "UPDATE leads_batch SET entity_id = ?, name = ?, description = ? WHERE id = ?",
    )
    .bind(entity_id)
    .bind(&name)
    .bind(&description)
    .bind(pk)
    .execute(&state.db)
    .await;

    let _ = crate::db::pg_query("DELETE FROM leads_batch_users WHERE batch_id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;

    if let Some(uids) = form.get("allowed_users") {
        for raw_uid in uids {
            if let Ok(uid) = raw_uid.trim().parse::<i32>() {
                let _ = crate::db::pg_query(
                    "INSERT INTO leads_batch_users (batch_id, user_id) VALUES (?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(pk)
                .bind(uid)
                .execute(&state.db)
                .await;
                grant_user_leads_access(&state, uid, Some(pk)).await;
            }
        }
    }

    session.push_flash("success", "Batch Lead & hak akses user berhasil diperbarui.");
    redirect_with_session(&state, &session.payload, "/leads/batches/")
}

pub async fn batch_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_admin_or_403() {
        return resp;
    }
    let _ = crate::db::pg_query("UPDATE leads_lead SET batch_id = NULL WHERE batch_id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    let _ = crate::db::pg_query("DELETE FROM leads_batch WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;

    session.push_flash("success", "Batch Lead berhasil dihapus.");
    redirect_with_session(&state, &session.payload, "/leads/batches/")
}

