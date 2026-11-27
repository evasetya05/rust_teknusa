use std::collections::BTreeMap;

use axum::extract::{Multipart, Path as AxumPath, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{NaiveDate, Utc};
use rust_decimal::Decimal;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::routes::entity::sanitize_filename;
use crate::state::AppState;
use super::repository::{
    fetch_channels, fetch_lookup, fetch_one_channel, get_or_create_perf, insert_channel_lookups,
};
use super::types::{
    opt_i64_str, parse_dt_opt, ChannelFilterQuery, ChannelView,
};

struct ParsedChannelMultipart {
    entity_id: Option<String>,
    channel: String,
    funnel_stage: String,
    kategori_biaya: String,
    amount: String,
    rencana_tanggal_posting: String,
    tanggal_posting: String,
    is_posted: bool,
    jenis_konten: String,
    judul: String,
    isi_konten: String,
    media_file: Option<String>,
    clear_media: bool,
}

async fn parse_channel_multipart(
    state: &AppState,
    mut multipart: Multipart,
) -> ParsedChannelMultipart {
    let mut out = ParsedChannelMultipart {
        entity_id: None,
        channel: String::new(),
        funnel_stage: String::new(),
        kategori_biaya: String::new(),
        amount: String::new(),
        rencana_tanggal_posting: String::new(),
        tanggal_posting: String::new(),
        is_posted: false,
        jenis_konten: String::new(),
        judul: String::new(),
        isi_konten: String::new(),
        media_file: None,
        clear_media: false,
    };

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "media_file" {
            let fname = field.file_name().unwrap_or("").to_string();
            if !fname.is_empty() {
                if let Ok(bytes) = field.bytes().await {
                    if !bytes.is_empty() {
                        let safe = sanitize_filename(&fname);
                        let rel = format!(
                            "post_media/{}_{}",
                            Utc::now().timestamp_millis(),
                            safe
                        );
                        let dest = state.config.media_root.join(&rel);
                        if let Some(parent) = dest.parent() {
                            let _ = tokio::fs::create_dir_all(parent).await;
                        }
                        if tokio::fs::write(&dest, &bytes).await.is_ok() {
                            out.media_file = Some(rel);
                        }
                    }
                }
            }
        } else if let Ok(val) = field.text().await {
            let trimmed = val.trim();
            match name.as_str() {
                "entity" => {
                    if !trimmed.is_empty() {
                        out.entity_id = Some(normalize_uuid(trimmed));
                    }
                }
                "channel" => out.channel = trimmed.to_string(),
                "funnel_stage" => out.funnel_stage = trimmed.to_string(),
                "kategori_biaya" => out.kategori_biaya = trimmed.to_string(),
                "amount" => out.amount = trimmed.to_string(),
                "rencana_tanggal_posting" => out.rencana_tanggal_posting = trimmed.to_string(),
                "tanggal_posting" => out.tanggal_posting = trimmed.to_string(),
                "is_posted" => {
                    out.is_posted = trimmed == "1" || trimmed == "on" || trimmed == "true";
                }
                "jenis_konten" => out.jenis_konten = trimmed.to_string(),
                "judul" => out.judul = trimmed.to_string(),
                "isi_konten" => out.isi_konten = trimmed.to_string(),
                "clear_media" => {
                    out.clear_media = trimmed == "1" || trimmed == "on" || trimmed == "true";
                }
                _ => {}
            }
        }
    }

    out
}

pub async fn post_media_home(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    render_page(&state, &session, "post_media/media_home.html", Context::new())
}

pub async fn channel_list(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ChannelFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }

    let digital_channels = fetch_lookup(&state, "post_media_digitalchannel").await;
    let active_entity_filter = session.entity_filter_id();

    let channels = fetch_channels(
        &state,
        active_entity_filter.as_deref(),
        &q.channel,
        false,
    )
    .await;

    let mut entity_channels = Vec::new();
    for ent in &session.entities {
        if let Some(ref ef) = active_entity_filter {
            if normalize_uuid(&ent.id) != normalize_uuid(ef) {
                continue;
            }
        }
        let matching: Vec<&ChannelView> = channels
            .iter()
            .filter(|c| {
                c.entity_id
                    .as_deref()
                    .map(|id| normalize_uuid(id) == normalize_uuid(&ent.id))
                    .unwrap_or(false)
            })
            .collect();
        if matching.is_empty() {
            continue;
        }
        let mut grouped: BTreeMap<String, Vec<ChannelView>> = BTreeMap::new();
        for ch in matching {
            let cname = if ch.channel_name.is_empty() {
                "Unknown Channel".to_string()
            } else {
                ch.channel_name.clone()
            };
            grouped.entry(cname).or_default().push(ch.clone());
        }
        let groups_vec: Vec<serde_json::Value> = grouped
            .into_iter()
            .map(|(channel_name, mut list)| {
                list.sort_by(|a, b| {
                    a.is_posted.cmp(&b.is_posted).then_with(|| {
                        if !a.is_posted {
                            b.rencana_tanggal_posting.cmp(&a.rencana_tanggal_posting)
                        } else {
                            b.tanggal_posting.cmp(&a.tanggal_posting)
                        }
                    })
                });
                serde_json::json!({ "channel_name": channel_name, "channels": list })
            })
            .collect();

        entity_channels.push(serde_json::json!({
            "entity": ent,
            "groups": groups_vec,
        }));
    }

    if session.is_admin() && active_entity_filter.is_none() {
        let unassigned: Vec<ChannelView> = channels
            .iter()
            .filter(|c| c.entity_id.is_none())
            .cloned()
            .collect();
        if !unassigned.is_empty() {
            let mut grouped: BTreeMap<String, Vec<ChannelView>> = BTreeMap::new();
            for ch in unassigned {
                let cname = if ch.channel_name.is_empty() {
                    "Konten".to_string()
                } else {
                    ch.channel_name.clone()
                };
                grouped.entry(cname).or_default().push(ch);
            }
            let groups_vec: Vec<serde_json::Value> = grouped
                .into_iter()
                .map(|(channel_name, list)| {
                    serde_json::json!({ "channel_name": channel_name, "channels": list })
                })
                .collect();
            entity_channels.push(serde_json::json!({
                "entity": { "id": "", "name": "Umum / Tanpa Perusahaan" },
                "groups": groups_vec,
            }));
        }
    }

    let mut ctx = Context::new();
    ctx.insert("entity_channels", &entity_channels);
    ctx.insert("digital_channels", &digital_channels);
    ctx.insert(
        "selected_entity",
        &active_entity_filter.unwrap_or_default(),
    );
    ctx.insert("selected_channel", &q.channel);
    render_page(&state, &session, "post_media/channel_list.html", ctx)
}

pub async fn channel_detail(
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
        let perf = get_or_create_perf(&state, pk, p, &ch.channel_name).await;
        performances.insert(p, perf);
    }

    let mut ctx = Context::new();
    ctx.insert("channel", &ch);
    ctx.insert("performances", &performances);
    render_page(&state, &session, "post_media/channel_detail.html", ctx)
}

pub async fn channel_add_get(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let mut ctx = Context::new();
    ctx.insert("title", "Tambah Konten Media");
    ctx.insert("is_edit", &false);
    ctx.insert(
        "default_entity_id",
        &session.entity_filter_id().unwrap_or_default(),
    );
    insert_channel_lookups(&state, &mut ctx).await;
    render_page(&state, &session, "post_media/channel_form.html", ctx)
}

pub async fn channel_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    multipart: Multipart,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let parsed = parse_channel_multipart(&state, multipart).await;
    let entity_id = session.entity_filter_id().or(parsed.entity_id);

    let _ = crate::db::pg_query(
        "INSERT INTO post_media_channel
         (entity_id, channel_id, funnel_stage_id, kategori_biaya_id, amount,
          rencana_tanggal_posting, tanggal_posting, is_posted, jenis_konten, judul, isi_konten, media_file, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
    )
    .bind(entity_id)
    .bind(opt_i64_str(&parsed.channel))
    .bind(opt_i64_str(&parsed.funnel_stage))
    .bind(opt_i64_str(&parsed.kategori_biaya))
    .bind(parsed.amount.parse::<Decimal>().ok())
    .bind(NaiveDate::parse_from_str(&parsed.rencana_tanggal_posting, "%Y-%m-%d").ok())
    .bind(parse_dt_opt(&parsed.tanggal_posting))
    .bind(parsed.is_posted)
    .bind(&parsed.jenis_konten)
    .bind(&parsed.judul)
    .bind(&parsed.isi_konten)
    .bind(&parsed.media_file)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Konten media berhasil ditambahkan.");
    redirect_with_session(&state, &session.payload, "/post_media/")
}

pub async fn channel_edit_get(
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
    let mut ctx = Context::new();
    ctx.insert("title", "Edit Konten Media");
    ctx.insert("is_edit", &true);
    ctx.insert("channel", &ch);
    insert_channel_lookups(&state, &mut ctx).await;
    render_page(&state, &session, "post_media/channel_form.html", ctx)
}

pub async fn channel_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    multipart: Multipart,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let existing = fetch_one_channel(&state, pk).await;
    let parsed = parse_channel_multipart(&state, multipart).await;
    let entity_id = existing
        .as_ref()
        .and_then(|c| c.entity_id.clone())
        .or_else(|| session.entity_filter_id())
        .or(parsed.entity_id);

    let final_media = if parsed.media_file.is_some() {
        parsed.media_file
    } else if parsed.clear_media {
        None
    } else {
        existing
            .as_ref()
            .map(|c| c.media_file.clone())
            .filter(|s| !s.is_empty())
    };

    let _ = crate::db::pg_query(
        "UPDATE post_media_channel
         SET entity_id = ?, channel_id = ?, funnel_stage_id = ?, kategori_biaya_id = ?,
             amount = ?, rencana_tanggal_posting = ?, tanggal_posting = ?, is_posted = ?,
             jenis_konten = ?, judul = ?, isi_konten = ?, media_file = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(entity_id)
    .bind(opt_i64_str(&parsed.channel))
    .bind(opt_i64_str(&parsed.funnel_stage))
    .bind(opt_i64_str(&parsed.kategori_biaya))
    .bind(parsed.amount.parse::<Decimal>().ok())
    .bind(NaiveDate::parse_from_str(&parsed.rencana_tanggal_posting, "%Y-%m-%d").ok())
    .bind(parse_dt_opt(&parsed.tanggal_posting))
    .bind(parsed.is_posted)
    .bind(&parsed.jenis_konten)
    .bind(&parsed.judul)
    .bind(&parsed.isi_konten)
    .bind(final_media)
    .bind(pk)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Konten media berhasil diperbarui.");
    redirect_with_session(&state, &session.payload, "/post_media/")
}
