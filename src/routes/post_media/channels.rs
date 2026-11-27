use std::collections::BTreeMap;

use axum::extract::{Path as AxumPath, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use chrono::NaiveDate;
use rust_decimal::Decimal;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    fetch_channels, fetch_lookup, fetch_one_channel, get_or_create_perf, insert_channel_lookups,
};
use super::types::{
    opt_i64_str, parse_dt_opt, ChannelFilterQuery, ChannelFormInput, ChannelView,
};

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

    let markets = fetch_lookup(&state, "post_media_market").await;
    let digital_channels = fetch_lookup(&state, "post_media_digitalchannel").await;
    let channels = fetch_channels(&state, &q.market, &q.channel, false).await;

    let mut market_channels = Vec::new();
    for m in &markets {
        if !q.market.is_empty() && m.name != q.market {
            continue;
        }
        let matching: Vec<&ChannelView> = channels
            .iter()
            .filter(|c| c.for_market_id == Some(m.id))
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

        market_channels.push(serde_json::json!({
            "market": m,
            "groups": groups_vec,
        }));
    }

    let unassigned: Vec<&ChannelView> = channels
        .iter()
        .filter(|c| c.for_market_id.is_none())
        .collect();
    if q.market.is_empty() && !unassigned.is_empty() {
        market_channels.push(serde_json::json!({
            "market": { "id": 0, "name": "Umum / Tanpa Market" },
            "groups": [{ "channel_name": "Konten", "channels": unassigned }],
        }));
    }

    let mut ctx = Context::new();
    ctx.insert("market_channels", &market_channels);
    ctx.insert("markets", &markets);
    ctx.insert("digital_channels", &digital_channels);
    ctx.insert("selected_market", &q.market);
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
    ctx.insert("title", "Tambah Channel");
    ctx.insert("is_edit", &false);
    insert_channel_lookups(&state, &mut ctx).await;
    render_page(&state, &session, "post_media/channel_form.html", ctx)
}

pub async fn channel_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<ChannelFormInput>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let _ = crate::db::pg_query(
        "INSERT INTO post_media_channel
         (akun_id, for_market_id, channel_id, funnel_stage_id, kategori_biaya_id, amount,
          rencana_tanggal_posting, tanggal_posting, is_posted, jenis_konten, judul, isi_konten, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
    )
    .bind(opt_i64_str(&form.akun))
    .bind(opt_i64_str(&form.for_market))
    .bind(opt_i64_str(&form.channel))
    .bind(opt_i64_str(&form.funnel_stage))
    .bind(opt_i64_str(&form.kategori_biaya))
    .bind(form.amount.trim().parse::<Decimal>().ok())
    .bind(NaiveDate::parse_from_str(form.rencana_tanggal_posting.trim(), "%Y-%m-%d").ok())
    .bind(parse_dt_opt(&form.tanggal_posting))
    .bind(form.is_posted.is_some())
    .bind(form.jenis_konten.trim())
    .bind(form.judul.trim())
    .bind(form.isi_konten.trim())
    .execute(&state.db)
    .await;

    session.push_flash("success", "Konten channel berhasil ditambahkan.");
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
    ctx.insert("title", "Edit Channel");
    ctx.insert("is_edit", &true);
    ctx.insert("channel", &ch);
    insert_channel_lookups(&state, &mut ctx).await;
    render_page(&state, &session, "post_media/channel_form.html", ctx)
}

pub async fn channel_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    Form(form): Form<ChannelFormInput>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let _ = crate::db::pg_query(
        "UPDATE post_media_channel
         SET akun_id = ?, for_market_id = ?, channel_id = ?, funnel_stage_id = ?, kategori_biaya_id = ?,
             amount = ?, rencana_tanggal_posting = ?, tanggal_posting = ?, is_posted = ?,
             jenis_konten = ?, judul = ?, isi_konten = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(opt_i64_str(&form.akun))
    .bind(opt_i64_str(&form.for_market))
    .bind(opt_i64_str(&form.channel))
    .bind(opt_i64_str(&form.funnel_stage))
    .bind(opt_i64_str(&form.kategori_biaya))
    .bind(form.amount.trim().parse::<Decimal>().ok())
    .bind(NaiveDate::parse_from_str(form.rencana_tanggal_posting.trim(), "%Y-%m-%d").ok())
    .bind(parse_dt_opt(&form.tanggal_posting))
    .bind(form.is_posted.is_some())
    .bind(form.jenis_konten.trim())
    .bind(form.judul.trim())
    .bind(form.isi_konten.trim())
    .bind(pk)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Konten channel berhasil diperbarui.");
    redirect_with_session(&state, &session.payload, "/post_media/")
}

