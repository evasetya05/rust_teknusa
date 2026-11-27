use chrono::{NaiveDate, NaiveDateTime, Utc};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use sqlx::Row;

use crate::models::OptionItem;
use crate::state::AppState;
use super::types::{
    source_label, status_label, InteractionView, LeadView, PRIORITY_CHOICES,
};

pub(crate) async fn load_users_options(state: &AppState) -> Vec<OptionItem> {
    let rows = crate::db::pg_query("SELECT id, username, first_name, last_name FROM auth_user WHERE is_active = 1 ORDER BY username")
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

pub(crate) async fn query_leads(
    state: &AppState,
    entity_id: Option<&str>,
    lead_source: Option<&str>,
) -> Vec<LeadView> {
    let mut sql = String::from(
        "SELECT l.id, l.entity_id, e.name AS entity_name, l.name, l.email, l.phone, l.company,
                l.account_medsos, l.lead_source, l.assigned_to_id,
                u.username AS assigned_username, u.first_name AS assigned_first, u.last_name AS assigned_last,
                l.priority, l.estimated_value, l.next_follow_up, l.follow_up_completed, l.follow_up_completed_at,
                l.status, l.created_at,
                (SELECT COUNT(*) FROM leads_interaction i WHERE i.lead_id = l.id) AS interaction_count,
                (SELECT MAX(i.created_at) FROM leads_interaction i WHERE i.lead_id = l.id) AS last_interaction
         FROM leads_lead l
         LEFT JOIN entity_entity e ON e.id = l.entity_id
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

    let rows = q.fetch_all(&state.db).await.unwrap_or_default();
    rows.into_iter().map(row_to_lead_view).collect()
}

pub(crate) fn row_to_lead_view(r: sqlx::postgres::PgRow) -> LeadView {
    let id: i64 = r.get("id");
    let entity_id: Option<String> = r.get("entity_id");
    let entity_name: Option<String> = r.get("entity_name");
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
        "SELECT l.id, l.entity_id, e.name AS entity_name, l.name, l.email, l.phone, l.company,
                l.account_medsos, l.lead_source, l.assigned_to_id,
                u.username AS assigned_username, u.first_name AS assigned_first, u.last_name AS assigned_last,
                l.priority, l.estimated_value, l.next_follow_up, l.follow_up_completed, l.follow_up_completed_at,
                l.status, l.created_at,
                (SELECT COUNT(*) FROM leads_interaction i WHERE i.lead_id = l.id) AS interaction_count,
                (SELECT MAX(i.created_at) FROM leads_interaction i WHERE i.lead_id = l.id) AS last_interaction
         FROM leads_lead l
         LEFT JOIN entity_entity e ON e.id = l.entity_id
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

