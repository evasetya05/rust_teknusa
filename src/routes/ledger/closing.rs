use axum::extract::{Path as AxumPath, State};
use axum::response::Response;
use chrono::Utc;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    ensure_period_exists, fetch_accounts, fetch_closing_periods, next_month_period,
};

pub async fn closing_period_list(
    State(state): State<AppState>,
    mut session: SessionContext,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let periods = fetch_closing_periods(&state, eid.as_deref(), false).await;

    if periods.is_empty() {
        let cur = Utc::now().format("%Y-%m").to_string();
        ensure_period_exists(&state, &cur, eid.as_deref()).await;
        session.push_flash(
            "info",
            format!("Periode awal {} dibuat otomatis.", cur),
        );
        return redirect_with_session(
            &state,
            &session.payload,
            "/ledger/closing/closing-periods/",
        );
    }

    if !periods.iter().any(|p| !p.is_closed) {
        let cur = Utc::now().format("%Y-%m").to_string();
        ensure_period_exists(&state, &cur, eid.as_deref()).await;
        if let Some(ref e) = eid {
            let _ = crate::db::pg_query(
                "UPDATE ledger_closingperiod SET is_closed = 0 WHERE period = ? AND entity_id = ?",
            )
            .bind(&cur)
            .bind(e)
            .execute(&state.db)
            .await;
        } else {
            let _ = crate::db::pg_query(
                "UPDATE ledger_closingperiod SET is_closed = 0 WHERE period = ? AND entity_id IS NULL",
            )
            .bind(&cur)
            .execute(&state.db)
            .await;
        }
        return redirect_with_session(
            &state,
            &session.payload,
            "/ledger/closing/closing-periods/",
        );
    }

    let mut ctx = Context::new();
    ctx.insert("periods", &periods);
    render_page(&state, &session, "ledger/closing_period_list.html", ctx)
}

pub async fn close_period(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(period): AxumPath<String>,
) -> Response {
    let user = match session.require_auth_redirect() {
        Ok(u) => u.clone(),
        Err(resp) => return resp,
    };
    let eid = session.entity_filter_id();
    ensure_period_exists(&state, &period, eid.as_deref()).await;

    let is_closed: Option<bool> = if let Some(ref e) = eid {
        crate::db::pg_query_scalar(
            "SELECT is_closed FROM ledger_closingperiod WHERE period = ? AND entity_id = ? LIMIT 1",
        )
        .bind(&period)
        .bind(e)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
    } else {
        crate::db::pg_query_scalar(
            "SELECT is_closed FROM ledger_closingperiod WHERE period = ? AND entity_id IS NULL LIMIT 1",
        )
        .bind(&period)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
    };

    if is_closed == Some(true) {
        session.push_flash("warning", format!("Periode {} sudah tertutup.", period));
        return redirect_with_session(
            &state,
            &session.payload,
            "/ledger/closing/closing-periods/",
        );
    }

    // Post all unposted journals into this period
    if let Some(ref e) = eid {
        let _ = crate::db::pg_query(
            "UPDATE ledger_journalentry SET period = ?, is_posted = 1 WHERE is_posted = 0 AND entity_id = ?",
        )
        .bind(&period)
        .bind(e)
        .execute(&state.db)
        .await;
        let _ = crate::db::pg_query(
            "UPDATE ledger_closingperiod SET is_closed = 1, closed_at = CURRENT_TIMESTAMP, closed_by = ? WHERE period = ? AND entity_id = ?",
        )
        .bind(&user.username)
        .bind(&period)
        .bind(e)
        .execute(&state.db)
        .await;
    } else {
        let _ = crate::db::pg_query(
            "UPDATE ledger_journalentry SET period = ?, is_posted = 1 WHERE is_posted = 0",
        )
        .bind(&period)
        .execute(&state.db)
        .await;
        let _ = crate::db::pg_query(
            "UPDATE ledger_closingperiod SET is_closed = 1, closed_at = CURRENT_TIMESTAMP, closed_by = ? WHERE period = ? AND entity_id IS NULL",
        )
        .bind(&user.username)
        .bind(&period)
        .execute(&state.db)
        .await;
    }

    adjust_retained_earnings(&state, &mut session, &period, eid.as_deref()).await;

    if let Some(next_month) = next_month_period(&period) {
        ensure_period_exists(&state, &next_month, eid.as_deref()).await;
        if let Some(ref e) = eid {
            let _ = crate::db::pg_query(
                "UPDATE ledger_closingperiod SET is_closed = 0, closed_at = NULL, closed_by = NULL WHERE period = ? AND entity_id = ?",
            )
            .bind(&next_month)
            .bind(e)
            .execute(&state.db)
            .await;
        } else {
            let _ = crate::db::pg_query(
                "UPDATE ledger_closingperiod SET is_closed = 0, closed_at = NULL, closed_by = NULL WHERE period = ? AND entity_id IS NULL",
            )
            .bind(&next_month)
            .execute(&state.db)
            .await;
        }
        session.push_flash(
            "success",
            format!("Periode {} ditutup, periode {} dibuka otomatis.", period, next_month),
        );
    } else {
        session.push_flash("error", "Format periode tidak valid. Gunakan YYYY-MM.");
    }

    redirect_with_session(
        &state,
        &session.payload,
        "/ledger/closing/closing-periods/",
    )
}

async fn adjust_retained_earnings(
    state: &AppState,
    session: &mut SessionContext,
    period: &str,
    eid: Option<&str>,
) {
    let mut inc_sql = String::from(
        "SELECT COALESCE(SUM(ji.credit), 0) - COALESCE(SUM(ji.debit), 0) AS total
         FROM ledger_journalitem ji
         JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
         JOIN ledger_account a ON a.id = ji.account_id
         WHERE a.account_type = 'INCOME' AND je.period = ?",
    );
    let mut exp_sql = String::from(
        "SELECT COALESCE(SUM(ji.debit), 0) - COALESCE(SUM(ji.credit), 0) AS total
         FROM ledger_journalitem ji
         JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
         JOIN ledger_account a ON a.id = ji.account_id
         WHERE a.account_type = 'EXPENSES' AND je.period = ?",
    );
    if eid.is_some() {
        inc_sql.push_str(" AND je.entity_id = ? AND a.entity_id = ?");
        exp_sql.push_str(" AND je.entity_id = ? AND a.entity_id = ?");
    }

    let mut q1 = crate::db::pg_query(&inc_sql).bind(period);
    let mut q2 = crate::db::pg_query(&exp_sql).bind(period);
    if let Some(e) = eid {
        q1 = q1.bind(e).bind(e);
        q2 = q2.bind(e).bind(e);
    }

    let total_income: i64 = q1
        .fetch_one(&state.db)
        .await
        .map(|r| r.try_get::<i64, _>(0).unwrap_or(0))
        .unwrap_or(0);
    let total_expense: i64 = q2
        .fetch_one(&state.db)
        .await
        .map(|r| r.try_get::<i64, _>(0).unwrap_or(0))
        .unwrap_or(0);

    let net_profit = total_income - total_expense;
    if net_profit == 0 {
        session.push_flash(
            "info",
            format!("Tidak ada laba/rugi untuk periode {}.", period),
        );
        return;
    }

    let accounts = fetch_accounts(state, eid, false).await;
    let retained = accounts
        .iter()
        .find(|a| a.account_name.to_lowercase().contains("retained earnings"))
        .or_else(|| accounts.iter().find(|a| a.account_type == "CAPITAL"));

    let Some(ret_acc) = retained else {
        session.push_flash("warning", "⚠ Akun Retained Earnings tidak ditemukan.");
        return;
    };

    let today = Utc::now().date_naive();
    let desc = format!("Automatic Retained Earnings Adjustment for {}", period);
    if let Ok(ok) = crate::db::pg_query(
        "INSERT INTO ledger_journalentry (entity_id, date, description, created_at, period, is_posted)
         VALUES (?, ?, ?, CURRENT_TIMESTAMP, ?, TRUE) RETURNING id",
    )
    .bind(eid)
    .bind(today)
    .bind(&desc)
    .bind(period)
    .fetch_one(&state.db)
    .await
    {
        let je_id: i64 = ok.get("id");
        if net_profit > 0 {
            let _ = crate::db::pg_query(
                "INSERT INTO ledger_journalitem (journal_entry_id, account_id, debit, credit, note)
                 VALUES (?, ?, 0, ?, 'Transfer Profit to Retained Earnings')",
            )
            .bind(je_id)
            .bind(ret_acc.id)
            .bind(net_profit)
            .execute(&state.db)
            .await;
        } else {
            let _ = crate::db::pg_query(
                "INSERT INTO ledger_journalitem (journal_entry_id, account_id, debit, credit, note)
                 VALUES (?, ?, ?, 0, 'Transfer Loss to Retained Earnings')",
            )
            .bind(je_id)
            .bind(ret_acc.id)
            .bind(net_profit.abs())
            .execute(&state.db)
            .await;
        }
        session.push_flash(
            "success",
            format!("✅ Retained earnings disesuaikan otomatis untuk periode {}.", period),
        );
    }
}

