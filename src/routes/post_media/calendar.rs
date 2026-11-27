use axum::extract::State;
use axum::response::{IntoResponse, Json, Response};
use chrono::{NaiveDate, NaiveDateTime};
use sqlx::Row;
use tera::Context;

use crate::auth::{render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::state::AppState;

pub async fn post_media_calendar(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    render_page(&state, &session, "post_media/channel_calendar.html", Context::new())
}

pub async fn post_media_calendar_events(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    if session.user.is_none() || !session.has_app_access("post_media") {
        return Json(serde_json::json!([])).into_response();
    }

    let eid = session.entity_filter_id();
    let mut sql = String::from(
        "SELECT c.id, c.judul, c.jenis_konten, c.rencana_tanggal_posting, c.tanggal_posting,
                c.is_posted, dc.name AS channel_name, e.name AS entity_name
         FROM post_media_channel c
         LEFT JOIN post_media_digitalchannel dc ON dc.id = c.channel_id
         LEFT JOIN entity_entity e ON e.id = c.entity_id
         WHERE (c.rencana_tanggal_posting IS NOT NULL OR c.tanggal_posting IS NOT NULL)",
    );
    if let Some(ref e) = eid {
        if !e.is_empty() {
            sql.push_str(" AND c.entity_id = ?");
        }
    }
    sql.push_str(" ORDER BY c.id DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(ref e) = eid {
        if !e.is_empty() {
            q = q.bind(normalize_uuid(e));
        }
    }

    let events: Vec<serde_json::Value> = q
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            let id: i64 = r.get("id");
            let judul: String = r.get("judul");
            let is_posted: bool = r.get("is_posted");
            let rencana: Option<NaiveDate> = r.get("rencana_tanggal_posting");
            let aktual: Option<NaiveDateTime> = r.get("tanggal_posting");
            let channel_name = r
                .get::<Option<String>, _>("channel_name")
                .unwrap_or_default();

            let start_date = if is_posted {
                aktual
                    .map(|dt| dt.date())
                    .or(rencana)?
            } else {
                rencana
                    .or_else(|| aktual.map(|dt| dt.date()))?
            };

            // Rencana = Merah (#dc2626), Sudah Rilis / Posted = Hijau (#16a34a)
            let color = if is_posted { "#16a34a" } else { "#dc2626" };
            let prefix = if is_posted { "[Rilis]" } else { "[Rencana]" };
            let title = if channel_name.is_empty() {
                format!("{} {}", prefix, judul)
            } else {
                format!("{} [{}] {}", prefix, channel_name, judul)
            };

            Some(serde_json::json!({
                "title": title,
                "start": start_date.format("%Y-%m-%d").to_string(),
                "url": format!("/post_media/channel/{}/", id),
                "allDay": true,
                "backgroundColor": color,
                "borderColor": color,
                "textColor": "#ffffff",
            }))
        })
        .collect();

    Json(events).into_response()
}

