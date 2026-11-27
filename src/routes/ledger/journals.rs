use std::collections::BTreeMap;

use axum::extract::{Path as AxumPath, RawForm, State};
use axum::response::{IntoResponse, Redirect, Response};
use chrono::{NaiveDate, Utc};
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    fetch_accounts, fetch_journal_items, get_or_create_open_period, insert_dimension_lists,
    insert_journal_items,
};
use super::types::{first_form_val, parse_multi_form, JournalEntryView};

pub async fn create_journal_entry_get(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mut ctx = Context::new();
    ctx.insert("today", &Utc::now().format("%Y-%m-%d").to_string());
    ctx.insert("accounts", &fetch_accounts(&state, eid.as_deref(), false).await);
    insert_dimension_lists(&state, eid.as_deref(), &mut ctx).await;
    render_page(&state, &session, "ledger/journal_entry.html", ctx)
}

pub async fn create_journal_entry_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let form = parse_multi_form(&raw);
    let date_str = first_form_val(&form, "date");
    let date = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d")
        .unwrap_or_else(|_| Utc::now().date_naive());
    let description = first_form_val(&form, "description");

    let open_period = get_or_create_open_period(&state, eid.as_deref()).await;
    let date_period = date.format("%Y-%m").to_string();
    if date_period != open_period {
        session.push_flash(
            "warning",
            format!(
                "Tanggal jurnal {} berbeda dari periode open ({}). Transaksi dimasukkan ke periode {}.",
                date_period, open_period, open_period
            ),
        );
    }

    let res = crate::db::pg_query(
        "INSERT INTO ledger_journalentry (entity_id, date, description, created_at, period, is_posted)
         VALUES (?, ?, ?, CURRENT_TIMESTAMP, ?, FALSE) RETURNING id",
    )
    .bind(eid.as_deref())
    .bind(date)
    .bind(&description)
    .bind(&open_period)
    .fetch_one(&state.db)
    .await;

    if let Ok(ok) = res {
        let je_id: i64 = ok.get("id");
        insert_journal_items(&state, je_id, &form).await;
        session.push_flash(
            "success",
            format!("Jurnal berhasil dibuat untuk periode {}.", open_period),
        );
    } else {
        session.push_flash("error", "Gagal menyimpan jurnal.");
    }

    redirect_with_session(&state, &session.payload, "/ledger/journal/journal/list/")
}

pub async fn journal_list(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mut sql = String::from(
        "SELECT id, entity_id, date, description, period, is_posted
         FROM ledger_journalentry WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND entity_id = ?");
    }
    sql.push_str(" ORDER BY period DESC, date DESC, id DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(ref e) = eid {
        q = q.bind(e);
    }
    let rows = q.fetch_all(&state.db).await.unwrap_or_default();

    let mut grouped: BTreeMap<String, Vec<JournalEntryView>> = BTreeMap::new();
    let mut period_order: Vec<String> = Vec::new();
    for r in rows {
        let je_id: i64 = r.get("id");
        let period: Option<String> = r.get("period");
        let pkey = period
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Tanpa Periode".to_string());
        if !period_order.contains(&pkey) {
            period_order.push(pkey.clone());
        }
        let items = fetch_journal_items(&state, je_id).await;
        let total_debit: i64 = items.iter().map(|i| i.debit).sum();
        let total_credit: i64 = items.iter().map(|i| i.credit).sum();
        let dt: NaiveDate = r.get("date");
        grouped.entry(pkey).or_default().push(JournalEntryView {
            id: je_id,
            entity_id: r.get("entity_id"),
            date: dt.format("%Y-%m-%d").to_string(),
            description: r.get("description"),
            period: r.get::<Option<String>, _>("period").unwrap_or_default(),
            is_posted: r.get("is_posted"),
            items,
            total_debit,
            total_credit,
        });
    }

    let grouped_list: Vec<serde_json::Value> = period_order
        .into_iter()
        .map(|p| {
            let entries = grouped.remove(&p).unwrap_or_default();
            serde_json::json!({ "period": p, "journals": entries })
        })
        .collect();

    let mut ctx = Context::new();
    ctx.insert("grouped_journals", &grouped_list);
    render_page(&state, &session, "ledger/journal_list.html", ctx)
}

pub async fn journal_edit_get(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let row = crate::db::pg_query(
        "SELECT id, entity_id, date, description, period, is_posted FROM ledger_journalentry WHERE id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let Some(r) = row else {
        return Redirect::to("/ledger/journal/journal/list/").into_response();
    };
    let eid: Option<String> = r.get("entity_id");
    let items = fetch_journal_items(&state, pk).await;
    let total_debit: i64 = items.iter().map(|i| i.debit).sum();
    let total_credit: i64 = items.iter().map(|i| i.credit).sum();
    let dt: NaiveDate = r.get("date");

    let journal = JournalEntryView {
        id: pk,
        entity_id: eid.clone(),
        date: dt.format("%Y-%m-%d").to_string(),
        description: r.get("description"),
        period: r.get::<Option<String>, _>("period").unwrap_or_default(),
        is_posted: r.get("is_posted"),
        items: items.clone(),
        total_debit,
        total_credit,
    };

    let mut ctx = Context::new();
    ctx.insert("journal", &journal);
    ctx.insert("journal_items", &items);
    ctx.insert("accounts", &fetch_accounts(&state, eid.as_deref(), false).await);
    insert_dimension_lists(&state, eid.as_deref(), &mut ctx).await;
    render_page(&state, &session, "ledger/journal_edit.html", ctx)
}

pub async fn journal_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let form = parse_multi_form(&raw);
    let description = first_form_val(&form, "description");
    let is_posted = first_form_val(&form, "post") == "1";

    let _ = crate::db::pg_query("UPDATE ledger_journalentry SET description = ?, is_posted = ? WHERE id = ?")
        .bind(&description)
        .bind(is_posted)
        .bind(pk)
        .execute(&state.db)
        .await;

    let _ = crate::db::pg_query("DELETE FROM ledger_journalitem WHERE journal_entry_id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;

    insert_journal_items(&state, pk, &form).await;
    session.push_flash("success", "Perubahan jurnal berhasil disimpan.");
    redirect_with_session(&state, &session.payload, "/ledger/journal/journal/list/")
}

