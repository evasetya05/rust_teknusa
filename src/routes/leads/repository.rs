use chrono::{NaiveDate, NaiveDateTime, Utc};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use sqlx::Row;

use crate::models::{normalize_uuid, OptionItem};
use crate::state::AppState;
use super::types::{
    source_label, status_label, BatchView, InteractionView, LeadView, PRIORITY_CHOICES,
};

pub(crate) async fn load_users_options(state: &AppState) -> Vec<OptionItem> {
    let rows = crate::db::pg_query(
        "SELECT id, username, first_name, last_name FROM auth_user WHERE is_active = 1 ORDER BY username",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    rows.into_iter()
        .map(|r| {
            let id: i32 = r.get("id");
            let uname: String = r.get("username");
            let fnm: String = r.get("first_name");
            let lnm: String = r.get("last_name");
            let full = format!("{} {}", fnm.trim(), lnm.trim()).trim().to_string();
            OptionItem {
                value: id.to_string(),
                label: if full.is_empty() { uname } else { full },
            }
        })
        .collect()
}

pub(crate) async fn fetch_active_users_for_batch(state: &AppState) -> Vec<serde_json::Value> {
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

pub(crate) async fn grant_user_leads_access(
    state: &AppState,
    user_id: i32,
    batch_id: Option<i64>,
) {
    let _ = crate::db::pg_query(
        "INSERT INTO auth_user_app_access (user_id, app_name) VALUES (?, 'leads') ON CONFLICT DO NOTHING",
    )
    .bind(user_id)
    .execute(&state.db)
    .await;

    if let Some(bid) = batch_id {
        let batch_eid: Option<String> = crate::db::pg_query_scalar(
            "SELECT entity_id FROM leads_batch WHERE id = ? LIMIT 1",
        )
        .bind(bid)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
        .flatten();

        if let Some(eid) = batch_eid {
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

pub(crate) async fn fetch_batches_for_user(
    state: &AppState,
    entity_id: Option<&str>,
    is_admin: bool,
    user_id: i32,
) -> Vec<BatchView> {
    let mut sql = String::from(
        "SELECT b.id, b.entity_id, e.name AS entity_name, b.name, b.description, b.created_at,
                (SELECT COUNT(*) FROM leads_lead l WHERE l.batch_id = b.id) AS lead_count,
                (SELECT COUNT(*) FROM leads_batch_users bu WHERE bu.batch_id = b.id) AS users_count
         FROM leads_batch b
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         WHERE 1=1",
    );
    if entity_id.is_some() {
        sql.push_str(" AND (b.entity_id = ? OR b.entity_id IS NULL)");
    }
    if !is_admin {
        sql.push_str(
            " AND (b.created_by_id = ? OR EXISTS (SELECT 1 FROM leads_batch_users bu2 WHERE bu2.batch_id = b.id AND bu2.user_id = ?))",
        );
    }
    sql.push_str(" ORDER BY b.created_at DESC, b.id DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(eid) = entity_id {
        q = q.bind(eid);
    }
    if !is_admin {
        q = q.bind(user_id).bind(user_id);
    }

    let rows = q.fetch_all(&state.db).await.unwrap_or_default();
    let mut result = Vec::with_capacity(rows.len());
    for r in rows {
        let bid: i64 = r.get("id");
        let dt: NaiveDateTime = r.get("created_at");
        let allowed_users: Vec<String> = crate::db::pg_query_scalar(
            "SELECT u.username FROM leads_batch_users bu JOIN auth_user u ON u.id = bu.user_id WHERE bu.batch_id = ? ORDER BY u.username ASC",
        )
        .bind(bid)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

        result.push(BatchView {
            id: bid,
            entity_id: r.get("entity_id"),
            entity_name: r
                .get::<Option<String>, _>("entity_name")
                .unwrap_or_else(|| "Umum".to_string()),
            name: r.get("name"),
            description: r.get("description"),
            lead_count: r.try_get("lead_count").unwrap_or(0),
            users_count: r.try_get("users_count").unwrap_or(0),
            allowed_users,
            created_at: dt.format("%d %b %Y").to_string(),
        });
    }
    result
}

pub(crate) async fn user_can_use_batch(
    state: &AppState,
    batch_id: i64,
    is_admin: bool,
    user_id: i32,
) -> bool {
    let row = crate::db::pg_query(
        "SELECT id, created_by_id FROM leads_batch WHERE id = ? LIMIT 1",
    )
    .bind(batch_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten();

    let Some(r) = row else {
        return false;
    };
    if is_admin {
        return true;
    }
    let created_by: Option<i32> = r.try_get("created_by_id").ok().flatten();
    if created_by == Some(user_id) {
        return true;
    }
    let assigned: Option<i64> = crate::db::pg_query_scalar(
        "SELECT 1::BIGINT FROM leads_batch_users WHERE batch_id = ? AND user_id = ? LIMIT 1",
    )
    .bind(batch_id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);
    assigned.is_some()
}

pub(crate) async fn fetch_one_batch(state: &AppState, pk: i64) -> Option<BatchView> {
    let r = crate::db::pg_query(
        "SELECT b.id, b.entity_id, e.name AS entity_name, b.name, b.description, b.created_at,
                (SELECT COUNT(*) FROM leads_lead l WHERE l.batch_id = b.id) AS lead_count,
                (SELECT COUNT(*) FROM leads_batch_users bu WHERE bu.batch_id = b.id) AS users_count
         FROM leads_batch b
         LEFT JOIN entity_entity e ON e.id = b.entity_id
         WHERE b.id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;

    let dt: NaiveDateTime = r.get("created_at");
    let allowed_users: Vec<String> = crate::db::pg_query_scalar(
        "SELECT u.username FROM leads_batch_users bu JOIN auth_user u ON u.id = bu.user_id WHERE bu.batch_id = ? ORDER BY u.username ASC",
    )
    .bind(pk)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    Some(BatchView {
        id: r.get("id"),
        entity_id: r.get("entity_id"),
        entity_name: r
            .get::<Option<String>, _>("entity_name")
            .unwrap_or_else(|| "Umum".to_string()),
        name: r.get("name"),
        description: r.get("description"),
        lead_count: r.try_get("lead_count").unwrap_or(0),
        users_count: r.try_get("users_count").unwrap_or(0),
        allowed_users,
        created_at: dt.format("%d %b %Y").to_string(),
    })
}

pub(crate) async fn user_can_access_lead(
    state: &AppState,
    lead: &LeadView,
    is_admin: bool,
    user_id: i32,
) -> bool {
    if is_admin {
        return true;
    }
    if lead.assigned_to_id == Some(user_id) {
        return true;
    }
    if let Some(bid) = lead.batch_id {
        let allowed: Option<i64> = crate::db::pg_query_scalar(
            "SELECT 1::BIGINT FROM leads_batch b
             WHERE b.id = ?
               AND (b.created_by_id = ? OR EXISTS (SELECT 1 FROM leads_batch_users bu WHERE bu.batch_id = b.id AND bu.user_id = ?))
             LIMIT 1",
        )
        .bind(bid)
        .bind(user_id)
        .bind(user_id)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);
        return allowed.is_some();
    }
    false
}

pub(crate) async fn query_leads(
    state: &AppState,
    entity_id: Option<&str>,
    lead_source: Option<&str>,
    batch_id: Option<i64>,
    is_admin: bool,
    user_id: i32,
) -> Vec<LeadView> {
    let mut sql = String::from(
        "SELECT l.id, l.entity_id, e.name AS entity_name, l.batch_id, b.name AS batch_name,
                l.name, l.email, l.phone, l.company,
                l.account_medsos, l.lead_source, l.assigned_to_id,
                u.username AS assigned_username, u.first_name AS assigned_first, u.last_name AS assigned_last,
                l.priority, l.estimated_value, l.next_follow_up, l.follow_up_completed, l.follow_up_completed_at,
                l.status, l.created_at,
                (SELECT COUNT(*) FROM leads_interaction i WHERE i.lead_id = l.id) AS interaction_count,
                (SELECT MAX(i.created_at) FROM leads_interaction i WHERE i.lead_id = l.id) AS last_interaction
         FROM leads_lead l
         LEFT JOIN entity_entity e ON e.id = l.entity_id
         LEFT JOIN leads_batch b ON b.id = l.batch_id
         LEFT JOIN auth_user u ON u.id = l.assigned_to_id
         WHERE 1=1",
    );

    if entity_id.is_some() {
        sql.push_str(" AND l.entity_id = ?");
    }
    if let Some(src) = lead_source {
        if !src.is_empty() {
            sql.push_str(" AND l.lead_source = ?");
        }
    }
    if batch_id.is_some() {
        sql.push_str(" AND l.batch_id = ?");
    }
    if !is_admin {
        sql.push_str(
            " AND (l.assigned_to_id = ? OR l.batch_id IN (SELECT batch_id FROM leads_batch_users WHERE user_id = ?))",
        );
    }
    sql.push_str(" ORDER BY l.created_at DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(eid) = entity_id {
        q = q.bind(eid);
    }
    if let Some(src) = lead_source {
        if !src.is_empty() {
            q = q.bind(src);
        }
    }
    if let Some(bid) = batch_id {
        q = q.bind(bid);
    }
    if !is_admin {
        q = q.bind(user_id).bind(user_id);
    }

    let rows = q.fetch_all(&state.db).await.unwrap_or_default();
    rows.into_iter().map(row_to_lead_view).collect()
}

pub(crate) fn row_to_lead_view(r: sqlx::postgres::PgRow) -> LeadView {
    let id: i64 = r.get("id");
    let entity_id: Option<String> = r.get("entity_id");
    let entity_name: Option<String> = r.get("entity_name");
    let batch_id: Option<i64> = r.try_get("batch_id").unwrap_or(None);
    let batch_name: Option<String> = r.try_get("batch_name").unwrap_or(None);
    let name: String = r.get("name");
    let email: Option<String> = r.get("email");
    let phone: Option<String> = r.get("phone");
    let company: Option<String> = r.get("company");
    let account_medsos: Option<String> = r.get("account_medsos");
    let lead_source_opt: Option<String> = r.get("lead_source");
    let assigned_to_id: Option<i32> = r.get("assigned_to_id");
    let assigned_uname: Option<String> = r.get("assigned_username");
    let assigned_first: Option<String> = r.get("assigned_first");
    let assigned_last: Option<String> = r.get("assigned_last");
    let priority: String = r.get("priority");
    let est: Option<Decimal> = r.get("estimated_value");
    let next_fu: Option<NaiveDate> = r.get("next_follow_up");
    let follow_up_completed: bool = r.try_get("follow_up_completed").unwrap_or(false);
    let follow_up_completed_at: Option<NaiveDateTime> =
        r.try_get("follow_up_completed_at").unwrap_or(None);
    let status: String = r.get("status");
    let created_at: NaiveDateTime = r.get("created_at");
    let interaction_count: i64 = r.try_get("interaction_count").unwrap_or(0);
    let last_interaction: Option<NaiveDateTime> = r.try_get("last_interaction").unwrap_or(None);

    let today = Utc::now().date_naive();
    let is_follow_up_overdue = next_fu
        .map(|d| !follow_up_completed && d < today && status != "won" && status != "lost")
        .unwrap_or(false);

    let full_assigned = format!(
        "{} {}",
        assigned_first.as_deref().unwrap_or("").trim(),
        assigned_last.as_deref().unwrap_or("").trim()
    )
    .trim()
    .to_string();
    let assigned_to_name = if !full_assigned.is_empty() {
        full_assigned
    } else {
        assigned_uname.unwrap_or_default()
    };

    let src = lead_source_opt.unwrap_or_default();
    let est_num = est.and_then(|d| d.to_f64()).unwrap_or(0.0);
    let est_str = est.map(|d| d.round_dp(2).to_string()).unwrap_or_default();

    LeadView {
        id,
        entity_id,
        entity_name: entity_name.unwrap_or_else(|| "-".to_string()),
        batch_id,
        batch_name: batch_name.unwrap_or_default(),
        name,
        email: email.unwrap_or_default(),
        phone: phone.unwrap_or_default(),
        company: company.unwrap_or_default(),
        account_medsos: account_medsos.unwrap_or_default(),
        lead_source_label: if src.is_empty() {
            "-".to_string()
        } else {
            source_label(&src).to_string()
        },
        lead_source: src,
        assigned_to_id,
        assigned_to_name,
        priority_label: PRIORITY_CHOICES
            .iter()
            .find(|(k, _)| *k == priority)
            .map(|(_, v)| (*v).to_string())
            .unwrap_or_else(|| priority.clone()),
        priority,
        estimated_value: est_str,
        estimated_value_num: est_num,
        next_follow_up: next_fu.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
        follow_up_completed,
        follow_up_completed_at: follow_up_completed_at
            .map(|dt| dt.format("%d %b %Y %H:%M").to_string())
            .unwrap_or_default(),
        is_follow_up_overdue,
        status_label: status_label(&status).to_string(),
        status,
        created_at: created_at.format("%d %b %Y %H:%M").to_string(),
        jumlah_interaksi: interaction_count,
        interaksi_terakhir: last_interaction
            .map(|dt| dt.format("%d %b %Y %H:%M").to_string())
            .unwrap_or_default(),
    }
}

pub(crate) async fn fetch_one_lead(state: &AppState, pk: i64) -> Option<LeadView> {
    let row = crate::db::pg_query(
        "SELECT l.id, l.entity_id, e.name AS entity_name, l.batch_id, b.name AS batch_name,
                l.name, l.email, l.phone, l.company,
                l.account_medsos, l.lead_source, l.assigned_to_id,
                u.username AS assigned_username, u.first_name AS assigned_first, u.last_name AS assigned_last,
                l.priority, l.estimated_value, l.next_follow_up, l.follow_up_completed, l.follow_up_completed_at,
                l.status, l.created_at,
                (SELECT COUNT(*) FROM leads_interaction i WHERE i.lead_id = l.id) AS interaction_count,
                (SELECT MAX(i.created_at) FROM leads_interaction i WHERE i.lead_id = l.id) AS last_interaction
         FROM leads_lead l
         LEFT JOIN entity_entity e ON e.id = l.entity_id
         LEFT JOIN leads_batch b ON b.id = l.batch_id
         LEFT JOIN auth_user u ON u.id = l.assigned_to_id
         WHERE l.id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;
    Some(row_to_lead_view(row))
}

pub(crate) async fn fetch_lead_interactions(state: &AppState, lead_id: i64) -> Vec<InteractionView> {
    crate::db::pg_query(
        "SELECT i.id, i.lead_id, l.name AS lead_name, i.note, i.created_at
         FROM leads_interaction i
         JOIN leads_lead l ON l.id = i.lead_id
         WHERE i.lead_id = ?
         ORDER BY i.created_at DESC",
    )
    .bind(lead_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| {
        let dt: NaiveDateTime = r.get("created_at");
        InteractionView {
            id: r.get("id"),
            lead_id: r.get("lead_id"),
            lead_name: r.get("lead_name"),
            note: r.get("note"),
            created_at: dt.format("%d %b %Y %H:%M").to_string(),
        }
    })
    .collect()
}
