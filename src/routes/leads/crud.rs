use axum::extract::{Path as AxumPath, Query, RawForm, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::state::AppState;
use super::repository::{
    fetch_batches_for_user, fetch_lead_interactions, fetch_one_lead, load_users_options,
    query_leads, user_can_access_lead, user_can_use_batch,
};
use super::types::{
    choice_options, first_val, non_empty_or, opt_str, parse_form_pairs, BatchView,
    LeadAssignBatchPost, LeadCreateQuery, LeadDetailPost, LeadListQuery, LEAD_SOURCE_CHOICES,
    PRIORITY_CHOICES, STATUS_CHOICES,
};

async fn load_batches_with_fallback(
    state: &AppState,
    eid: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<BatchView> {
    let mut batches = fetch_batches_for_user(state, eid, is_admin, user_id).await;
    if batches.is_empty() && eid.is_some() {
        batches = fetch_batches_for_user(state, None, is_admin, user_id).await;
    }
    batches
}

pub async fn lead_list(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<LeadListQuery>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };

    let eid = session.entity_filter_id();
    let src_filter = q.lead_source.as_deref().filter(|s| !s.is_empty());
    let leads = query_leads(
        &state,
        eid.as_deref(),
        src_filter,
        q.batch_id,
        session.is_admin(),
        user.id,
    )
    .await;
    let batches = fetch_batches_for_user(&state, eid.as_deref(), session.is_admin(), user.id).await;

    let mut ctx = Context::new();
    ctx.insert("leads", &leads);
    ctx.insert("batches", &batches);
    ctx.insert("selected_batch_id", &q.batch_id);
    ctx.insert("lead_source_choices", &choice_options(LEAD_SOURCE_CHOICES));
    ctx.insert("selected_lead_source", &q.lead_source.unwrap_or_default());
    render_page(&state, &session, "leads/lead_list.html", ctx)
}

pub async fn lead_detail_get(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };

    let Some(lead) = fetch_one_lead(&state, pk).await else {
        return Redirect::to("/leads/").into_response();
    };
    if !user_can_access_lead(&state, &lead, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke lead atau batch ini.");
        return redirect_with_session(&state, &session.payload, "/leads/");
    }
    let interactions = fetch_lead_interactions(&state, pk).await;
    let eid = session.entity_filter_id();
    let batches = load_batches_with_fallback(
        &state,
        lead.entity_id.as_deref().or(eid.as_deref()),
        session.is_admin(),
        user.id,
    )
    .await;

    let mut ctx = Context::new();
    ctx.insert("lead", &lead);
    ctx.insert("batches", &batches);
    ctx.insert("interactions", &interactions);
    ctx.insert("last_interaction", &interactions.first());
    ctx.insert("status_choices", &choice_options(STATUS_CHOICES));
    render_page(&state, &session, "leads/lead_detail.html", ctx)
}

pub async fn lead_assign_batch_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    Form(form): Form<LeadAssignBatchPost>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let Some(lead) = fetch_one_lead(&state, pk).await else {
        return Redirect::to("/leads/").into_response();
    };
    if !user_can_access_lead(&state, &lead, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke lead atau batch ini.");
        return redirect_with_session(&state, &session.payload, "/leads/");
    }

    let Ok(bid) = form.batch_id.trim().parse::<i64>() else {
        session.push_flash("error", "Silakan pilih Group Batch untuk lead ini.");
        return redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", pk));
    };

    if !user_can_use_batch(&state, bid, session.is_admin(), user.id).await {
        session.push_flash(
            "error",
            "Group Batch tidak valid atau Anda tidak memiliki akses ke batch tersebut.",
        );
        return redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", pk));
    }

    let _ = crate::db::pg_query("UPDATE leads_lead SET batch_id = ? WHERE id = ?")
        .bind(bid)
        .bind(pk)
        .execute(&state.db)
        .await;

    session.push_flash("success", "Group Batch lead berhasil diperbarui!");
    redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", pk))
}

pub async fn lead_detail_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    Form(form): Form<LeadDetailPost>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let Some(lead) = fetch_one_lead(&state, pk).await else {
        return Redirect::to("/leads/").into_response();
    };
    if !user_can_access_lead(&state, &lead, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke lead atau batch ini.");
        return redirect_with_session(&state, &session.payload, "/leads/");
    }

    let new_status = if !form.status.trim().is_empty() {
        form.status.trim().to_string()
    } else {
        lead.status.clone()
    };

    let next_fu_str = form.next_follow_up.trim();
    let parsed_next_fu: Option<NaiveDate> = if next_fu_str.is_empty() {
        NaiveDate::parse_from_str(&lead.next_follow_up, "%Y-%m-%d").ok()
    } else {
        NaiveDate::parse_from_str(next_fu_str, "%Y-%m-%d").ok()
    };

    let date_changed = !next_fu_str.is_empty() && next_fu_str != lead.next_follow_up;
    let checkbox_checked = form
        .follow_up_completed
        .as_deref()
        .map(|v| v == "1" || v == "on" || v == "true")
        .unwrap_or(false);

    // If the user schedules a new follow-up date and didn't explicitly check completed, reset completed to false.
    // If status becomes won/lost, or checkbox is checked, mark completed.
    let completed = if date_changed && !checkbox_checked {
        false
    } else if new_status == "won" || new_status == "lost" {
        true
    } else {
        checkbox_checked
    };

    let target_batch_id = if let Ok(bid) = form.batch_id.trim().parse::<i64>() {
        if user_can_use_batch(&state, bid, session.is_admin(), user.id).await {
            Some(bid)
        } else {
            lead.batch_id
        }
    } else {
        lead.batch_id
    };

    if completed {
        let _ = crate::db::pg_query(
            "UPDATE leads_lead
             SET batch_id = ?,
                 status = ?,
                 next_follow_up = ?,
                 follow_up_completed = 1,
                 follow_up_completed_at = COALESCE(follow_up_completed_at, CURRENT_TIMESTAMP)
             WHERE id = ?",
        )
        .bind(target_batch_id)
        .bind(&new_status)
        .bind(parsed_next_fu)
        .bind(pk)
        .execute(&state.db)
        .await;
    } else {
        let _ = crate::db::pg_query(
            "UPDATE leads_lead
             SET batch_id = ?,
                 status = ?,
                 next_follow_up = ?,
                 follow_up_completed = 0,
                 follow_up_completed_at = NULL
             WHERE id = ?",
        )
        .bind(target_batch_id)
        .bind(&new_status)
        .bind(parsed_next_fu)
        .bind(pk)
        .execute(&state.db)
        .await;
    }

    if !form.note.trim().is_empty() {
        let _ = crate::db::pg_query(
            "INSERT INTO leads_interaction (lead_id, note, created_at) VALUES (?, ?, CURRENT_TIMESTAMP)",
        )
        .bind(pk)
        .bind(form.note.trim())
        .execute(&state.db)
        .await;
    }

    session.push_flash("success", "Perubahan lead berhasil disimpan!");
    redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", pk))
}

pub async fn lead_follow_up_toggle_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let Some(lead) = fetch_one_lead(&state, pk).await else {
        return Redirect::to("/leads/").into_response();
    };
    if !user_can_access_lead(&state, &lead, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke lead atau batch ini.");
        return redirect_with_session(&state, &session.payload, "/leads/");
    }

    let new_done = !lead.follow_up_completed;
    if new_done {
        let _ = crate::db::pg_query(
            "UPDATE leads_lead
             SET follow_up_completed = 1,
                 follow_up_completed_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(pk)
        .execute(&state.db)
        .await;
        session.push_flash("success", "Follow-up ditandai selesai (Completed)!");
    } else {
        let _ = crate::db::pg_query(
            "UPDATE leads_lead
             SET follow_up_completed = 0,
                 follow_up_completed_at = NULL
             WHERE id = ?",
        )
        .bind(pk)
        .execute(&state.db)
        .await;
        session.push_flash("info", "Status follow-up dikembalikan ke belum selesai ( aktif di kalender ).");
    }

    redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", pk))
}

pub async fn lead_create_get(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<LeadCreateQuery>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let eid = session.entity_filter_id();
    let batches = load_batches_with_fallback(&state, eid.as_deref(), session.is_admin(), user.id).await;
    let mut ctx = Context::new();
    ctx.insert("is_edit", &false);
    ctx.insert("default_entity_id", &eid.unwrap_or_default());
    ctx.insert("batches", &batches);
    ctx.insert("selected_batch_id", &q.batch_id);
    ctx.insert("lead_source_choices", &choice_options(LEAD_SOURCE_CHOICES));
    ctx.insert("priority_choices", &choice_options(PRIORITY_CHOICES));
    ctx.insert("status_choices", &choice_options(STATUS_CHOICES));
    ctx.insert("users_options", &load_users_options(&state).await);
    render_page(&state, &session, "leads/lead_form.html", ctx)
}

pub async fn lead_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let form = parse_form_pairs(&raw);
    let name = first_val(&form, "name");
    if name.is_empty() {
        session.push_flash("error", "Nama lead wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/leads/create/");
    }

    let entity_raw = first_val(&form, "entity");
    let entity_id = if entity_raw.is_empty() {
        session.entity_filter_id()
    } else {
        Some(normalize_uuid(&entity_raw))
    };
    let batch_id: Option<i64> = first_val(&form, "batch_id").parse().ok();
    let available_batches = load_batches_with_fallback(
        &state,
        entity_id.as_deref(),
        session.is_admin(),
        user.id,
    )
    .await;
    if !available_batches.is_empty() && batch_id.is_none() {
        session.push_flash("error", "Group Batch wajib dipilih untuk setiap lead.");
        return redirect_with_session(&state, &session.payload, "/leads/create/");
    }
    if let Some(bid) = batch_id {
        if !user_can_use_batch(&state, bid, session.is_admin(), user.id).await {
            session.push_flash(
                "error",
                "Group Batch tidak valid atau Anda tidak memiliki akses ke batch tersebut.",
            );
            return redirect_with_session(&state, &session.payload, "/leads/create/");
        }
    }
    let mut assigned_to_id: Option<i32> = first_val(&form, "assigned_to").parse().ok();
    if !session.is_admin() && assigned_to_id.is_none() && batch_id.is_none() {
        assigned_to_id = Some(user.id);
    }
    let est_val: Option<Decimal> = first_val(&form, "estimated_value").parse().ok();
    let next_fu: Option<NaiveDate> =
        NaiveDate::parse_from_str(&first_val(&form, "next_follow_up"), "%Y-%m-%d").ok();
    let priority = non_empty_or(&first_val(&form, "priority"), "warm");
    let status = non_empty_or(&first_val(&form, "status"), "new");
    let lead_source = opt_str(&first_val(&form, "lead_source"));

    let res = crate::db::pg_query(
        "INSERT INTO leads_lead
         (entity_id, batch_id, name, email, phone, company, account_medsos, lead_source, assigned_to_id, priority, estimated_value, next_follow_up, status, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(entity_id)
    .bind(batch_id)
    .bind(&name)
    .bind(opt_str(&first_val(&form, "email")))
    .bind(opt_str(&first_val(&form, "phone")))
    .bind(opt_str(&first_val(&form, "company")))
    .bind(opt_str(&first_val(&form, "account_medsos")))
    .bind(lead_source)
    .bind(assigned_to_id)
    .bind(priority)
    .bind(est_val)
    .bind(next_fu)
    .bind(status)
    .fetch_one(&state.db)
    .await;

    match res {
        Ok(ok) => {
            let lead_id: i64 = ok.get("id");
            if let Some(notes) = form.get("interaction_note[]") {
                for n in notes {
                    let trimmed = n.trim();
                    if !trimmed.is_empty() {
                        let _ = crate::db::pg_query(
                            "INSERT INTO leads_interaction (lead_id, note, created_at) VALUES (?, ?, CURRENT_TIMESTAMP)",
                        )
                        .bind(lead_id)
                        .bind(trimmed)
                        .execute(&state.db)
                        .await;
                    }
                }
            }
            session.push_flash("success", "Lead berhasil disimpan!");
            redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", lead_id))
        }
        Err(e) => {
            session.push_flash("error", format!("Gagal menyimpan lead baru: {}", e));
            redirect_with_session(&state, &session.payload, "/leads/create/")
        }
    }
}

pub async fn lead_edit_get(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let Some(lead) = fetch_one_lead(&state, pk).await else {
        return Redirect::to("/leads/").into_response();
    };
    if !user_can_access_lead(&state, &lead, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke lead atau batch ini.");
        return redirect_with_session(&state, &session.payload, "/leads/");
    }
    let interactions = fetch_lead_interactions(&state, pk).await;
    let eid = session.entity_filter_id();
    let batches = load_batches_with_fallback(
        &state,
        lead.entity_id.as_deref().or(eid.as_deref()),
        session.is_admin(),
        user.id,
    )
    .await;

    let mut ctx = Context::new();
    ctx.insert("is_edit", &true);
    ctx.insert("lead", &lead);
    ctx.insert("batches", &batches);
    ctx.insert("selected_batch_id", &lead.batch_id);
    ctx.insert("interactions", &interactions);
    ctx.insert("lead_source_choices", &choice_options(LEAD_SOURCE_CHOICES));
    ctx.insert("priority_choices", &choice_options(PRIORITY_CHOICES));
    ctx.insert("status_choices", &choice_options(STATUS_CHOICES));
    ctx.insert("users_options", &load_users_options(&state).await);
    render_page(&state, &session, "leads/lead_form.html", ctx)
}

pub async fn lead_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    RawForm(raw): RawForm,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let Some(existing) = fetch_one_lead(&state, pk).await else {
        return Redirect::to("/leads/").into_response();
    };
    if !user_can_access_lead(&state, &existing, session.is_admin(), user.id).await {
        session.push_flash("error", "Anda tidak memiliki akses ke lead atau batch ini.");
        return redirect_with_session(&state, &session.payload, "/leads/");
    }
    let form = parse_form_pairs(&raw);
    let name = first_val(&form, "name");
    if name.is_empty() {
        session.push_flash("error", "Nama lead wajib diisi.");
        return redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/edit/", pk));
    }

    let entity_raw = first_val(&form, "entity");
    let entity_id = if entity_raw.is_empty() {
        None
    } else {
        Some(normalize_uuid(&entity_raw))
    };
    let batch_id: Option<i64> = first_val(&form, "batch_id").parse().ok();
    let available_batches = load_batches_with_fallback(
        &state,
        entity_id.as_deref(),
        session.is_admin(),
        user.id,
    )
    .await;
    if !available_batches.is_empty() && batch_id.is_none() {
        session.push_flash("error", "Group Batch wajib dipilih untuk setiap lead.");
        return redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/edit/", pk));
    }
    if let Some(bid) = batch_id {
        if !user_can_use_batch(&state, bid, session.is_admin(), user.id).await {
            session.push_flash(
                "error",
                "Group Batch tidak valid atau Anda tidak memiliki akses ke batch tersebut.",
            );
            return redirect_with_session(
                &state,
                &session.payload,
                &format!("/leads/lead/{}/edit/", pk),
            );
        }
    }
    let assigned_to_id: Option<i32> = first_val(&form, "assigned_to").parse().ok();
    let est_val: Option<Decimal> = first_val(&form, "estimated_value").parse().ok();
    let next_fu_str = first_val(&form, "next_follow_up");
    let next_fu: Option<NaiveDate> =
        NaiveDate::parse_from_str(&next_fu_str, "%Y-%m-%d").ok();
    let priority = non_empty_or(&first_val(&form, "priority"), "warm");
    let status = non_empty_or(&first_val(&form, "status"), "new");
    let lead_source = opt_str(&first_val(&form, "lead_source"));

    let date_changed = !next_fu_str.is_empty() && next_fu_str != existing.next_follow_up;
    let fu_completed_val = first_val(&form, "follow_up_completed");
    let checkbox_checked =
        fu_completed_val == "1" || fu_completed_val == "on" || fu_completed_val == "true";
    let completed = if date_changed && !checkbox_checked {
        false
    } else if status == "won" || status == "lost" {
        true
    } else {
        checkbox_checked
    };

    if completed {
        let _ = crate::db::pg_query(
            "UPDATE leads_lead
             SET entity_id = ?, batch_id = ?, name = ?, email = ?, phone = ?, company = ?, account_medsos = ?,
                 lead_source = ?, assigned_to_id = ?, priority = ?, estimated_value = ?, next_follow_up = ?,
                 follow_up_completed = 1, follow_up_completed_at = COALESCE(follow_up_completed_at, CURRENT_TIMESTAMP),
                 status = ?
             WHERE id = ?",
        )
        .bind(entity_id)
        .bind(batch_id)
        .bind(&name)
        .bind(opt_str(&first_val(&form, "email")))
        .bind(opt_str(&first_val(&form, "phone")))
        .bind(opt_str(&first_val(&form, "company")))
        .bind(opt_str(&first_val(&form, "account_medsos")))
        .bind(lead_source)
        .bind(assigned_to_id)
        .bind(priority)
        .bind(est_val)
        .bind(next_fu)
        .bind(status)
        .bind(pk)
        .execute(&state.db)
        .await;
    } else {
        let _ = crate::db::pg_query(
            "UPDATE leads_lead
             SET entity_id = ?, batch_id = ?, name = ?, email = ?, phone = ?, company = ?, account_medsos = ?,
                 lead_source = ?, assigned_to_id = ?, priority = ?, estimated_value = ?, next_follow_up = ?,
                 follow_up_completed = 0, follow_up_completed_at = NULL,
                 status = ?
             WHERE id = ?",
        )
        .bind(entity_id)
        .bind(batch_id)
        .bind(&name)
        .bind(opt_str(&first_val(&form, "email")))
        .bind(opt_str(&first_val(&form, "phone")))
        .bind(opt_str(&first_val(&form, "company")))
        .bind(opt_str(&first_val(&form, "account_medsos")))
        .bind(lead_source)
        .bind(assigned_to_id)
        .bind(priority)
        .bind(est_val)
        .bind(next_fu)
        .bind(status)
        .bind(pk)
        .execute(&state.db)
        .await;
    }

    if let Some(notes) = form.get("interaction_note[]") {
        for n in notes {
            let trimmed = n.trim();
            if !trimmed.is_empty() {
                let _ = crate::db::pg_query(
                    "INSERT INTO leads_interaction (lead_id, note, created_at) VALUES (?, ?, CURRENT_TIMESTAMP)",
                )
                .bind(pk)
                .bind(trimmed)
                .execute(&state.db)
                .await;
            }
        }
    }

    session.push_flash("success", "Lead berhasil disimpan!");
    redirect_with_session(&state, &session.payload, &format!("/leads/lead/{}/", pk))
}

