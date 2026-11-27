use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use sqlx::Row;
use tera::Context;

use crate::models::normalize_uuid;
use crate::state::AppState;
use super::types::{
    format_labeled_metrics, is_image_filename, ChannelView, LookupRow, PerfView,
};

pub(crate) async fn fetch_lookup(state: &AppState, table: &str) -> Vec<LookupRow> {
    let sql = format!("SELECT id, name FROM {} ORDER BY name ASC", table);
    crate::db::pg_query(&sql)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| LookupRow {
            id: r.get("id"),
            name: r.get::<Option<String>, _>("name").unwrap_or_default(),
        })
        .collect()
}

pub(crate) async fn insert_channel_lookups(state: &AppState, ctx: &mut Context) {
    ctx.insert(
        "digital_channels",
        &fetch_lookup(state, "post_media_digitalchannel").await,
    );
    ctx.insert(
        "funnel_stages",
        &fetch_lookup(state, "post_media_funnelstage").await,
    );
    ctx.insert("biayas", &fetch_lookup(state, "post_media_biaya").await);
}

pub(crate) async fn fetch_channels(
    state: &AppState,
    entity_filter: Option<&str>,
    channel_filter: &str,
    channel_by_id: bool,
) -> Vec<ChannelView> {
    let mut sql = String::from(
        "SELECT c.id, c.entity_id, e.name AS entity_name, mk.name AS legacy_market_name,
                c.channel_id, dc.name AS channel_name, c.funnel_stage_id, fs.name AS fs_name,
                c.kategori_biaya_id, bya.name AS biaya_name, c.amount,
                c.rencana_tanggal_posting, c.tanggal_posting, c.is_posted,
                c.jenis_konten, c.judul, c.isi_konten, c.media_file
         FROM post_media_channel c
         LEFT JOIN entity_entity e ON e.id = c.entity_id
         LEFT JOIN post_media_market mk ON mk.id = c.for_market_id
         LEFT JOIN post_media_digitalchannel dc ON dc.id = c.channel_id
         LEFT JOIN post_media_funnelstage fs ON fs.id = c.funnel_stage_id
         LEFT JOIN post_media_biaya bya ON bya.id = c.kategori_biaya_id
         WHERE 1=1",
    );
    if let Some(eid) = entity_filter {
        if !eid.is_empty() {
            sql.push_str(" AND c.entity_id = ?");
        }
    }
    if !channel_filter.is_empty() {
        if channel_by_id && channel_filter.parse::<i64>().is_ok() {
            sql.push_str(" AND c.channel_id = ?");
        } else {
            sql.push_str(" AND dc.name = ?");
        }
    }
    sql.push_str(" ORDER BY c.created_at DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(eid) = entity_filter {
        if !eid.is_empty() {
            q = q.bind(normalize_uuid(eid));
        }
    }
    if !channel_filter.is_empty() {
        q = q.bind(channel_filter);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(row_to_channel_view)
        .collect()
}

pub(crate) async fn fetch_one_channel(state: &AppState, pk: i64) -> Option<ChannelView> {
    let row = crate::db::pg_query(
        "SELECT c.id, c.entity_id, e.name AS entity_name, mk.name AS legacy_market_name,
                c.channel_id, dc.name AS channel_name, c.funnel_stage_id, fs.name AS fs_name,
                c.kategori_biaya_id, bya.name AS biaya_name, c.amount,
                c.rencana_tanggal_posting, c.tanggal_posting, c.is_posted,
                c.jenis_konten, c.judul, c.isi_konten, c.media_file
         FROM post_media_channel c
         LEFT JOIN entity_entity e ON e.id = c.entity_id
         LEFT JOIN post_media_market mk ON mk.id = c.for_market_id
         LEFT JOIN post_media_digitalchannel dc ON dc.id = c.channel_id
         LEFT JOIN post_media_funnelstage fs ON fs.id = c.funnel_stage_id
         LEFT JOIN post_media_biaya bya ON bya.id = c.kategori_biaya_id
         WHERE c.id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;
    Some(row_to_channel_view(row))
}

fn row_to_channel_view(r: sqlx::postgres::PgRow) -> ChannelView {
    let amt: Option<Decimal> = r.get("amount");
    let rtp: Option<NaiveDate> = r.get("rencana_tanggal_posting");
    let tp: Option<NaiveDateTime> = r.get("tanggal_posting");
    let entity_name = r
        .get::<Option<String>, _>("entity_name")
        .or_else(|| r.get::<Option<String>, _>("legacy_market_name"))
        .unwrap_or_else(|| "Umum / Tanpa Perusahaan".to_string());
    let media_file = r
        .try_get::<Option<String>, _>("media_file")
        .unwrap_or(None)
        .unwrap_or_default();
    let media_url = if media_file.is_empty() {
        String::new()
    } else if media_file.starts_with('/') || media_file.starts_with("http") {
        media_file.clone()
    } else {
        format!("/media/{}", media_file)
    };
    let is_image = !media_file.is_empty() && is_image_filename(&media_file);

    ChannelView {
        id: r.get("id"),
        entity_id: r.try_get("entity_id").unwrap_or(None),
        entity_name,
        channel_id: r.get("channel_id"),
        channel_name: r.get::<Option<String>, _>("channel_name").unwrap_or_default(),
        funnel_stage_id: r.get("funnel_stage_id"),
        funnel_stage_name: r.get::<Option<String>, _>("fs_name").unwrap_or_default(),
        kategori_biaya_id: r.get("kategori_biaya_id"),
        kategori_biaya_name: r.get::<Option<String>, _>("biaya_name").unwrap_or_default(),
        amount: amt.map(|d| d.round_dp(2).to_string()).unwrap_or_default(),
        rencana_tanggal_posting: rtp.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
        tanggal_posting: tp.map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).unwrap_or_default(),
        is_posted: r.get("is_posted"),
        jenis_konten: r.get("jenis_konten"),
        judul: r.get("judul"),
        isi_konten: r.get("isi_konten"),
        media_file,
        media_url,
        is_image,
    }
}

pub(crate) async fn get_or_create_perf(
    state: &AppState,
    channel_id: i64,
    period: &str,
    platform: &str,
) -> PerfView {
    let today = Utc::now().date_naive();
    let existing = crate::db::pg_query(
        "SELECT id, period, as_of_date, metrics FROM post_media_channelperformance
         WHERE channel_id = ? AND period = ? ORDER BY as_of_date DESC, id DESC LIMIT 1",
    )
    .bind(channel_id)
    .bind(period)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    if let Some(r) = existing {
        let m_str: String = r.get("metrics");
        let (map, labeled) = format_labeled_metrics(platform, &m_str);
        let dt: NaiveDate = r.get("as_of_date");
        return PerfView {
            id: r.get("id"),
            period: r.get("period"),
            as_of_date: dt.format("%Y-%m-%d").to_string(),
            metrics_map: map,
            labeled,
        };
    }

    let ok = crate::db::pg_query(
        "INSERT INTO post_media_channelperformance (channel_id, period, as_of_date, metrics, created_at)
         VALUES (?, ?, ?, '{}', CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(channel_id)
    .bind(period)
    .bind(today)
    .fetch_one(&state.db)
    .await;

    let id = ok.ok().and_then(|row| row.try_get::<i64, _>("id").ok()).unwrap_or(0);
    PerfView {
        id,
        period: period.to_string(),
        as_of_date: today.format("%Y-%m-%d").to_string(),
        metrics_map: HashMap::new(),
        labeled: Vec::new(),
    }
}

pub(crate) async fn fetch_latest_1m_perf(
    state: &AppState,
    channel_id: i64,
    platform: &str,
) -> Option<PerfView> {
    let r = crate::db::pg_query(
        "SELECT id, period, as_of_date, metrics FROM post_media_channelperformance
         WHERE channel_id = ? AND period = '1m' ORDER BY as_of_date DESC, id DESC LIMIT 1",
    )
    .bind(channel_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;
    let m_str: String = r.get("metrics");
    let (map, labeled) = format_labeled_metrics(platform, &m_str);
    let dt: NaiveDate = r.get("as_of_date");
    Some(PerfView {
        id: r.get("id"),
        period: r.get("period"),
        as_of_date: dt.format("%Y-%m-%d").to_string(),
        metrics_map: map,
        labeled,
    })
}
