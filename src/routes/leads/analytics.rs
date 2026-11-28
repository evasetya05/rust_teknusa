use std::collections::HashMap;

use axum::extract::State;
use axum::response::Response;
use chrono::{Duration, NaiveDate, NaiveDateTime, Utc};
use sqlx::Row;
use tera::Context;

use crate::auth::{render_page, SessionContext};
use crate::state::AppState;
use super::repository::query_leads;
use super::types::{source_label, status_label, InteractionView, LeadView};

pub(crate) struct LeadStats {
    pub metrics: serde_json::Value,
    pub breakdown: serde_json::Value,
}

pub(crate) fn compute_lead_stats(leads: &[LeadView]) -> LeadStats {
    let total_leads = leads.len();
    let active_leads = leads
        .iter()
        .filter(|l| l.status != "won" && l.status != "lost")
        .count();
    let won_leads = leads.iter().filter(|l| l.status == "won").count();
    let conversion_rate = if total_leads > 0 {
        (won_leads as f64 / total_leads as f64) * 100.0
    } else {
        0.0
    };

    let today = Utc::now().date_naive();
    let open_statuses = ["new", "contacted", "qualified", "proposal_sent", "negotiation"];
    let mut pending_followups = 0usize;
    let mut overdue_followups = 0usize;

    let mut status_map: HashMap<String, usize> = HashMap::new();
    let mut source_map: HashMap<String, usize> = HashMap::new();

    for l in leads {
        *status_map.entry(l.status.clone()).or_insert(0) += 1;
        *source_map.entry(l.lead_source.clone()).or_insert(0) += 1;

        if open_statuses.contains(&l.status.as_str()) && !l.follow_up_completed {
            if let Ok(d) = NaiveDate::parse_from_str(&l.next_follow_up, "%Y-%m-%d") {
                if d >= today {
                    pending_followups += 1;
                } else {
                    overdue_followups += 1;
                }
            }
        }
    }

    let mut breakdown_status: Vec<serde_json::Value> = status_map
        .into_iter()
        .map(|(k, c)| {
            let pct = if total_leads > 0 {
                (c as f64 / total_leads as f64) * 100.0
            } else {
                0.0
            };
            serde_json::json!({
                "key": k,
                "label": status_label(&k),
                "count": c,
                "percentage": format!("{:.1}", pct),
            })
        })
        .collect();
    breakdown_status.sort_by(|a, b| {
        b["count"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["count"].as_u64().unwrap_or(0))
    });

    let mut breakdown_sources: Vec<serde_json::Value> = source_map
        .into_iter()
        .map(|(k, c)| {
            let lbl = if k.is_empty() {
                "Tidak diketahui"
            } else {
                source_label(&k)
            };
            serde_json::json!({
                "key": if k.is_empty() { "-" } else { k.as_str() },
                "label": lbl,
                "count": c,
            })
        })
        .collect();
    breakdown_sources.sort_by(|a, b| {
        b["count"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["count"].as_u64().unwrap_or(0))
    });

    LeadStats {
        metrics: serde_json::json!({
            "total_leads": total_leads,
            "active_leads": active_leads,
            "won_leads": won_leads,
            "conversion_rate": format!("{:.1}", conversion_rate),
            "pending_followups": pending_followups,
            "overdue_followups": overdue_followups,
        }),
        breakdown: serde_json::json!({
            "status": breakdown_status,
            "sources": breakdown_sources,
        }),
    }
}

pub async fn lead_analysis(State(state): State<AppState>, session: SessionContext) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };

    let eid = session.entity_filter_id();
    let leads = query_leads(&state, eid.as_deref(), None, None, session.is_admin(), user.id).await;
    let stats = compute_lead_stats(&leads);

    let mut int_sql = String::from(
        "SELECT i.id, i.lead_id, l.name AS lead_name, i.note, i.created_at
         FROM leads_interaction i
         JOIN leads_lead l ON l.id = i.lead_id
         WHERE 1=1",
    );
    if eid.is_some() {
        int_sql.push_str(" AND l.entity_id = ?");
    }
    if !session.is_admin() {
        int_sql.push_str(
            " AND (l.assigned_to_id = ? OR l.batch_id IN (SELECT batch_id FROM leads_batch_users WHERE user_id = ?))",
        );
    }
    int_sql.push_str(" ORDER BY i.created_at DESC LIMIT 8");

    let mut q = crate::db::pg_query(&int_sql);
    if let Some(ref e) = eid {
        q = q.bind(e);
    }
    if !session.is_admin() {
        q = q.bind(user.id).bind(user.id);
    }
    let recent_interactions: Vec<InteractionView> = q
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
        .collect();

    let recent_leads: Vec<LeadView> = leads.into_iter().take(8).collect();

    let mut ctx = Context::new();
    ctx.insert("metrics", &stats.metrics);
    ctx.insert("breakdown", &stats.breakdown);
    ctx.insert("recent_leads", &recent_leads);
    ctx.insert("recent_interactions", &recent_interactions);
    render_page(&state, &session, "leads/lead_analisis.html", ctx)
}

pub async fn lead_graphic(State(state): State<AppState>, session: SessionContext) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };

    let eid = session.entity_filter_id();
    let leads = query_leads(&state, eid.as_deref(), None, None, session.is_admin(), user.id).await;
    let stats = compute_lead_stats(&leads);

    let today = Utc::now().date_naive();
    let start_date = today - Duration::days(13);

    let mut lead_day_sql = String::from(
        "SELECT DATE(created_at) AS d, COUNT(*) AS cnt FROM leads_lead WHERE DATE(created_at) >= ?",
    );
    if eid.is_some() {
        lead_day_sql.push_str(" AND entity_id = ?");
    }
    lead_day_sql.push_str(" GROUP BY DATE(created_at)");

    let mut q1 = crate::db::pg_query(&lead_day_sql).bind(start_date);
    if let Some(ref e) = eid {
        q1 = q1.bind(e);
    }
    let mut leads_map: HashMap<NaiveDate, i64> = HashMap::new();
    for r in q1.fetch_all(&state.db).await.unwrap_or_default() {
        let d: NaiveDate = r.get("d");
        let c: i64 = r.get("cnt");
        leads_map.insert(d, c);
    }

    let mut int_day_sql = String::from(
        "SELECT DATE(i.created_at) AS d, COUNT(*) AS cnt
         FROM leads_interaction i
         JOIN leads_lead l ON l.id = i.lead_id
         WHERE DATE(i.created_at) >= ?",
    );
    if eid.is_some() {
        int_day_sql.push_str(" AND l.entity_id = ?");
    }
    int_day_sql.push_str(" GROUP BY DATE(i.created_at)");

    let mut q2 = crate::db::pg_query(&int_day_sql).bind(start_date);
    if let Some(ref e) = eid {
        q2 = q2.bind(e);
    }
    let mut int_map: HashMap<NaiveDate, i64> = HashMap::new();
    for r in q2.fetch_all(&state.db).await.unwrap_or_default() {
        let d: NaiveDate = r.get("d");
        let c: i64 = r.get("cnt");
        int_map.insert(d, c);
    }

    let mut labels = Vec::with_capacity(14);
    let mut lead_counts = Vec::with_capacity(14);
    let mut interaction_counts = Vec::with_capacity(14);
    for idx in 0..14 {
        let day = start_date + Duration::days(idx);
        labels.push(day.format("%d %b").to_string());
        lead_counts.push(*leads_map.get(&day).unwrap_or(&0));
        interaction_counts.push(*int_map.get(&day).unwrap_or(&0));
    }

    let mut ctx = Context::new();
    ctx.insert("metrics", &stats.metrics);
    ctx.insert("breakdown", &stats.breakdown);
    ctx.insert(
        "charts",
        &serde_json::json!({
            "labels": labels,
            "lead_counts": lead_counts,
            "interaction_counts": interaction_counts,
        }),
    );
    render_page(&state, &session, "leads/lead_graphic.html", ctx)
}

