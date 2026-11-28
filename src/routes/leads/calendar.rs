use axum::extract::State;
use axum::response::{IntoResponse, Json, Response};
use chrono::{NaiveDate, Utc};
use sqlx::Row;
use tera::Context;

use crate::auth::{render_page, SessionContext};
use crate::state::AppState;

pub async fn lead_calendar(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    render_page(&state, &session, "leads/lead_calendar.html", Context::new())
}

pub async fn lead_calendar_events(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    let Some(ref user) = session.user else {
        return Json(serde_json::json!([])).into_response();
    };
    let eid = session.entity_filter_id();
    let mut sql = String::from(
        "SELECT id, name, next_follow_up, follow_up_completed, status
         FROM leads_lead
         WHERE next_follow_up IS NOT NULL AND follow_up_completed = 0",
    );
    if eid.is_some() {
        sql.push_str(" AND entity_id = ?");
    }
    if !session.is_admin() {
        sql.push_str(
            " AND (assigned_to_id = ? OR batch_id IN (SELECT batch_id FROM leads_batch_users WHERE user_id = ?))",
        );
    }
    let mut q = crate::db::pg_query(&sql);
    if let Some(ref e) = eid {
        q = q.bind(e);
    }
    if !session.is_admin() {
        q = q.bind(user.id).bind(user.id);
    }
    let today = Utc::now().date_naive();
    let events: Vec<serde_json::Value> = q
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let name: String = r.get("name");
            let dt: NaiveDate = r.get("next_follow_up");
            let status: String = r.get("status");
            let is_overdue = dt < today && status != "won" && status != "lost";
            let is_today = dt == today && status != "won" && status != "lost";

            // Rollover overdue uncompleted follow-up to today so it remains visible on today's calendar
            let display_date = if is_overdue { today } else { dt };
            let title = if is_overdue {
                format!(
                    "[Overdue {}] Follow-up: {}",
                    dt.format("%d %b"),
                    name
                )
            } else {
                format!("Follow-up: {}", name)
            };

            let color = if status == "won" {
                "#10b981"
            } else if is_overdue {
                "#dc2626"
            } else if is_today {
                "#d97706"
            } else {
                "#2563eb"
            };
            serde_json::json!({
                "title": title,
                "start": display_date.format("%Y-%m-%d").to_string(),
                "url": format!("/leads/lead/{}/", id),
                "allDay": true,
                "backgroundColor": color,
                "borderColor": color,
                "textColor": "#ffffff",
            })
        })
        .collect();

    Json(events).into_response()
}

