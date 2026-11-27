use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path as AxumPath, Query, RawForm, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Redirect, Response};
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::state::AppState;
use super::repository::{
    fetch_channels, fetch_latest_1m_perf, fetch_lookup, fetch_one_channel, get_or_create_perf,
};
use super::types::{
    csv_escape, metric_fields_for_platform, ChannelFilterQuery, ChannelView,
};

pub async fn channel_analytics(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ChannelFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let digital_channels = fetch_lookup(&state, "post_media_digitalchannel").await;
    let active_entity_filter = if !q.entity.trim().is_empty() {
        Some(normalize_uuid(q.entity.trim()))
    } else {
        session.entity_filter_id()
    };

    let channels = fetch_channels(
        &state,
        active_entity_filter.as_deref(),
        &q.channel,
        true,
    )
    .await;

    let mut data_by_entity = Vec::new();
    for ent in &session.entities {
        if let Some(ref ef) = active_entity_filter {
            if normalize_uuid(&ent.id) != normalize_uuid(ef) {
                continue;
            }
        }
        let mut list: Vec<ChannelView> = channels
            .iter()
            .filter(|c| {
                c.entity_id
                    .as_deref()
                    .map(|id| normalize_uuid(id) == normalize_uuid(&ent.id))
                    .unwrap_or(false)
            })
            .cloned()
            .collect();
        if list.is_empty() {
            continue;
        }
        list.sort_by(|a, b| b.tanggal_posting.cmp(&a.tanggal_posting));
        let mut channel_data = Vec::new();
        for ch in list {
            let perf_1m = fetch_latest_1m_perf(&state, ch.id, &ch.channel_name).await;
            channel_data.push(serde_json::json!({
                "obj": ch,
                "perf_1m": perf_1m,
            }));
        }
        data_by_entity.push(serde_json::json!({
            "entity": ent,
            "channels": channel_data,
        }));
    }

    if session.is_admin() && active_entity_filter.is_none() {
        let mut unassigned: Vec<ChannelView> = channels
            .iter()
            .filter(|c| c.entity_id.is_none())
            .cloned()
            .collect();
        if !unassigned.is_empty() {
            unassigned.sort_by(|a, b| b.tanggal_posting.cmp(&a.tanggal_posting));
            let mut channel_data = Vec::new();
            for ch in unassigned {
                let perf_1m = fetch_latest_1m_perf(&state, ch.id, &ch.channel_name).await;
                channel_data.push(serde_json::json!({
                    "obj": ch,
                    "perf_1m": perf_1m,
                }));
            }
            data_by_entity.push(serde_json::json!({
                "entity": { "id": "", "name": "Umum / Tanpa Perusahaan" },
                "channels": channel_data,
            }));
        }
    }

    let mut ctx = Context::new();
    ctx.insert("digital_channels", &digital_channels);
    ctx.insert(
        "selected_entity",
        &active_entity_filter.unwrap_or_default(),
    );
    ctx.insert("selected_channel_type", &q.channel);
    ctx.insert("data_by_entity", &data_by_entity);
    render_page(&state, &session, "post_media/channel_analytics.html", ctx)
}

pub async fn export_channel_analytics(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ChannelFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let active_entity_filter = if !q.entity.trim().is_empty() {
        Some(normalize_uuid(q.entity.trim()))
    } else {
        session.entity_filter_id()
    };

    let channels = fetch_channels(
        &state,
        active_entity_filter.as_deref(),
        &q.channel,
        true,
    )
    .await;
    let mut csv = String::from(
        "\u{FEFF}Perusahaan,Judul,Jenis Konten,Channel,Tanggal Posting,Performance (1 Bulan)\n",
    );

    for ch in channels {
        let perf = fetch_latest_1m_perf(&state, ch.id, &ch.channel_name).await;
        let metrics_str = if let Some(p) = perf {
            if p.labeled.is_empty() {
                "Tidak ada data".to_string()
            } else {
                p.labeled
                    .iter()
                    .map(|m| format!("{}: {}", m.label, m.value))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        } else {
            "Tidak ada data".to_string()
        };
        csv.push_str(&format!(
            "{},{},{},{},{},{}\n",
            csv_escape(&ch.entity_name),
            csv_escape(&ch.judul),
            csv_escape(&ch.jenis_konten),
            csv_escape(&ch.channel_name),
            csv_escape(&ch.tanggal_posting),
            csv_escape(&metrics_str),
        ));
    }

    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(
        CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"channel_analytics.csv\""),
    );
    (headers, csv).into_response()
}

pub async fn update_performance_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let Some(ch) = fetch_one_channel(&state, pk).await else {
        return Redirect::to("/post_media/").into_response();
    };
    let mut performances = BTreeMap::new();
    for p in ["24h", "1w", "1m"] {
        performances.insert(p, get_or_create_perf(&state, pk, p, &ch.channel_name).await);
    }
    let metric_fields = metric_fields_for_platform(&ch.channel_name);
    let mut ctx = Context::new();
    ctx.insert("channel", &ch);
    ctx.insert("performances", &performances);
    ctx.insert("metric_fields", &metric_fields);
    render_page(&state, &session, "post_media/update_performance.html", ctx)
}

pub async fn update_performance_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let Some(ch) = fetch_one_channel(&state, pk).await else {
        return Redirect::to("/post_media/").into_response();
    };

    let mut pairs: HashMap<String, String> = HashMap::new();
    for part in String::from_utf8_lossy(&raw).split('&') {
        if let Some((k, v)) = part.split_once('=') {
            let kd = urlencoding::decode(&k.replace('+', " "))
                .unwrap_or_else(|_| k.into())
                .into_owned();
            let vd = urlencoding::decode(&v.replace('+', " "))
                .unwrap_or_else(|_| v.into())
                .into_owned();
            pairs.insert(kd, vd);
        }
    }

    let period = pairs.get("period").map(|s| s.as_str()).unwrap_or("24h");
    if matches!(period, "24h" | "1w" | "1m") {
        let mut perf = get_or_create_perf(&state, pk, period, &ch.channel_name).await;
        let fields = metric_fields_for_platform(&ch.channel_name);
        for f in fields {
            if let Some(raw_v) = pairs.get(f) {
                if let Ok(num) = raw_v.trim().parse::<i64>() {
                    perf.metrics_map.insert(f.to_string(), num);
                }
            }
        }
        let json_str =
            serde_json::to_string(&perf.metrics_map).unwrap_or_else(|_| "{}".to_string());
        let _ = crate::db::pg_query(
            "UPDATE post_media_channelperformance SET metrics = ? WHERE id = ?",
        )
        .bind(json_str)
        .bind(perf.id)
        .execute(&state.db)
        .await;
    }

    session.push_flash("success", "Performa channel berhasil disimpan.");
    redirect_with_session(
        &state,
        &session.payload,
        &format!("/post_media/channel/{}/", pk),
    )
}
