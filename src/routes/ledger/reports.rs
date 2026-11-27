use axum::extract::{Query, State};
use axum::response::Response;
use chrono::{Datelike, NaiveDate, Utc};
use sqlx::Row;
use tera::Context;

use crate::auth::{render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    balance_by_prefix, calculate_account_balance, fetch_accounts, fetch_closing_periods,
    fetch_posted_items_for_account, get_or_create_open_period, sum_account_dc,
};
use super::types::ModeFilterQuery;

pub async fn ledger_report(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ModeFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mode = if q.mode == "year" { "year" } else { "period" };

    get_or_create_open_period(&state, eid.as_deref()).await;
    let periods = fetch_closing_periods(&state, eid.as_deref(), false).await;

    let mut selected_period = q.period.trim().to_string();
    if mode == "period" && selected_period.is_empty() {
        if let Some(open) = periods.iter().find(|p| !p.is_closed) {
            selected_period = open.period.clone();
        } else if let Some(first) = periods.first() {
            selected_period = first.period.clone();
        } else {
            selected_period = Utc::now().format("%Y-%m").to_string();
        }
    }

    let mut selected_year = q.year.trim().to_string();
    if mode == "year" && selected_year.is_empty() {
        selected_year = Utc::now().year().to_string();
    }

    let is_period_closed = periods
        .iter()
        .find(|p| p.period == selected_period)
        .map(|p| p.is_closed)
        .unwrap_or(false);

    let accounts = fetch_accounts(&state, eid.as_deref(), false).await;
    let mut ledger_data = Vec::new();

    for acc in accounts {
        let year_num: i32 = selected_year.parse().unwrap_or_else(|_| Utc::now().year());

        // Opening balance
        let mut ob_sql = String::from(
            "SELECT COALESCE(SUM(ji.debit - ji.credit), 0)
             FROM ledger_journalitem ji
             JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
             WHERE ji.account_id = ? AND je.is_posted = 1",
        );
        if mode == "year" {
            ob_sql.push_str(" AND EXTRACT(YEAR FROM je.date)::INTEGER < ?");
        } else {
            ob_sql.push_str(" AND je.period < ?");
        }
        if eid.is_some() {
            ob_sql.push_str(" AND je.entity_id = ?");
        }
        let mut ob_q = crate::db::pg_query(&ob_sql).bind(acc.id);
        if mode == "year" {
            ob_q = ob_q.bind(year_num);
        } else {
            ob_q = ob_q.bind(&selected_period);
        }
        if let Some(ref e) = eid {
            ob_q = ob_q.bind(e);
        }
        let opening_balance: i64 = ob_q
            .fetch_one(&state.db)
            .await
            .map(|r| r.try_get::<i64, _>(0).unwrap_or(0))
            .unwrap_or(0);

        // Transactions in period/year
        let mut it_sql = String::from(
            "SELECT je.date, je.description, ji.debit, ji.credit
             FROM ledger_journalitem ji
             JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
             WHERE ji.account_id = ? AND je.is_posted = 1",
        );
        if mode == "year" {
            it_sql.push_str(" AND EXTRACT(YEAR FROM je.date)::INTEGER = ?");
        } else {
            it_sql.push_str(" AND je.period = ?");
        }
        if eid.is_some() {
            it_sql.push_str(" AND je.entity_id = ?");
        }
        it_sql.push_str(" ORDER BY je.date ASC, ji.id ASC");

        let mut it_q = crate::db::pg_query(&it_sql).bind(acc.id);
        if mode == "year" {
            it_q = it_q.bind(year_num);
        } else {
            it_q = it_q.bind(&selected_period);
        }
        if let Some(ref e) = eid {
            it_q = it_q.bind(e);
        }

        let item_rows = it_q.fetch_all(&state.db).await.unwrap_or_default();
        let mut balance = opening_balance;
        let mut rows = Vec::new();
        for r in item_rows {
            let d: i32 = r.get("debit");
            let c: i32 = r.get("credit");
            let dt: NaiveDate = r.get("date");
            let desc: String = r.get("description");
            balance += (d as i64) - (c as i64);
            rows.push(serde_json::json!({
                "date": dt.format("%Y-%m-%d").to_string(),
                "desc": desc,
                "debit": d,
                "credit": c,
                "balance": balance,
            }));
        }

        ledger_data.push(serde_json::json!({
            "account": acc,
            "rows": rows,
            "opening_balance": opening_balance,
            "closing_balance": balance,
        }));
    }

    let mut ctx = Context::new();
    ctx.insert("ledger_data", &ledger_data);
    ctx.insert("mode", mode);
    ctx.insert("selected_period", &selected_period);
    ctx.insert("selected_year", &selected_year);
    ctx.insert("periods", &periods);
    ctx.insert("is_period_closed", &is_period_closed);
    render_page(&state, &session, "ledger/ledger_report.html", ctx)
}

pub async fn profit_and_loss_report(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ModeFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mode = if q.mode == "year" { "year" } else { "period" };
    let closing_periods = fetch_closing_periods(&state, eid.as_deref(), true).await;

    let mut selected_period = q.period.trim().to_string();
    if mode == "period" {
        if selected_period.is_empty() {
            if let Some(first) = closing_periods.first() {
                selected_period = first.period.clone();
            }
        }
        if !closing_periods.iter().any(|p| p.period == selected_period) {
            selected_period.clear();
        }
    }
    let selected_year = q.year.trim().to_string();

    let accounts = fetch_accounts(&state, eid.as_deref(), true).await;
    let mut income_data = Vec::new();
    let mut expense_data = Vec::new();
    let mut total_income: i64 = 0;
    let mut total_expense: i64 = 0;

    for acc in accounts {
        if acc.account_type != "INCOME" && acc.account_type != "EXPENSES" {
            continue;
        }
        let items = fetch_posted_items_for_account(
            &state,
            acc.id,
            eid.as_deref(),
            mode,
            &selected_period,
            &selected_year,
        )
        .await;

        let mut balance: i64 = 0;
        let mut rows = Vec::new();
        let mut subtotal: i64 = 0;

        for (dt, desc, d, c) in items {
            if acc.account_type == "INCOME" {
                balance += c as i64;
                subtotal += c as i64;
            } else {
                balance += (d as i64) - (c as i64);
                subtotal += (d as i64) - (c as i64);
            }
            rows.push(serde_json::json!({
                "date": dt,
                "desc": desc,
                "debit": d,
                "credit": c,
                "balance": balance,
            }));
        }

        if acc.account_type == "INCOME" {
            total_income += subtotal;
            income_data.push(serde_json::json!({
                "account": acc,
                "rows": rows,
                "subtotal": subtotal,
            }));
        } else {
            total_expense += subtotal;
            expense_data.push(serde_json::json!({
                "account": acc,
                "rows": rows,
                "subtotal": subtotal,
            }));
        }
    }

    let mut ctx = Context::new();
    ctx.insert("mode", mode);
    ctx.insert("selected_period", &selected_period);
    ctx.insert("selected_year", &selected_year);
    ctx.insert("closing_periods", &closing_periods);
    ctx.insert("income_data", &income_data);
    ctx.insert("expense_data", &expense_data);
    ctx.insert("total_income", &total_income);
    ctx.insert("total_expense", &total_expense);
    ctx.insert("net_income", &(total_income - total_expense));
    render_page(&state, &session, "ledger/profit_loss.html", ctx)
}

pub async fn balance_sheet_view(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ModeFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mode = if q.mode == "year" { "year" } else { "period" };
    let periods = fetch_closing_periods(&state, eid.as_deref(), false).await;

    let mut selected_period = q.period.trim().to_string();
    if mode == "period" && selected_period.is_empty() {
        if let Some(first) = periods.first() {
            selected_period = first.period.clone();
        }
    }
    let selected_year = q.year.trim().to_string();

    let accounts = fetch_accounts(&state, eid.as_deref(), true).await;
    let mut assets = Vec::new();
    let mut liabilities = Vec::new();
    let mut equities = Vec::new();
    let mut total_assets: i64 = 0;
    let mut total_liabilities: i64 = 0;
    let mut total_equities: i64 = 0;

    for acc in accounts {
        if !matches!(acc.account_type.as_str(), "ASSET" | "LIABILITY" | "CAPITAL") {
            continue;
        }
        let bal = calculate_account_balance(
            &state,
            &acc,
            eid.as_deref(),
            mode,
            &selected_period,
            &selected_year,
            true,
        )
        .await;

        let row = serde_json::json!({ "account": acc, "balance": bal });
        match acc.account_type.as_str() {
            "ASSET" => {
                total_assets += bal;
                assets.push(row);
            }
            "LIABILITY" => {
                total_liabilities += bal;
                liabilities.push(row);
            }
            "CAPITAL" => {
                total_equities += bal;
                equities.push(row);
            }
            _ => {}
        }
    }

    let mut ctx = Context::new();
    ctx.insert("mode", mode);
    ctx.insert("periods", &periods);
    ctx.insert("selected_period", &selected_period);
    ctx.insert("selected_year", &selected_year);
    ctx.insert("assets", &assets);
    ctx.insert("liabilities", &liabilities);
    ctx.insert("equities", &equities);
    ctx.insert("total_assets", &total_assets);
    ctx.insert("total_liabilities", &total_liabilities);
    ctx.insert("total_equities", &total_equities);
    ctx.insert(
        "total_liabilities_equities",
        &(total_liabilities + total_equities),
    );
    render_page(&state, &session, "ledger/balance_sheet.html", ctx)
}

pub async fn profitabilitas_view(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ModeFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mode = if q.mode == "year" { "year" } else { "period" };
    let all_periods = fetch_closing_periods(&state, eid.as_deref(), false).await;

    let mut period = q.period.trim().to_string();
    let year = q.year.trim().to_string();

    if mode == "period" && period.is_empty() {
        if let Some(closed) = all_periods.iter().find(|p| p.is_closed) {
            period = closed.period.clone();
        } else {
            period = get_or_create_open_period(&state, eid.as_deref()).await;
        }
    }

    let accounts = fetch_accounts(&state, eid.as_deref(), true).await;
    let mut total_pendapatan = 0.0_f64;
    let mut total_hpp = 0.0_f64;
    let mut total_biaya = 0.0_f64;
    let mut total_aset = 0.0_f64;
    let mut total_modal = 0.0_f64;

    for acc in accounts {
        let (d, c) =
            sum_account_dc(&state, acc.id, eid.as_deref(), mode, &period, &year, false).await;
        let saldo = if matches!(acc.account_type.as_str(), "ASSET" | "EXPENSES" | "COGS") {
            (d - c) as f64
        } else {
            (c - d) as f64
        };
        match acc.account_type.as_str() {
            "INCOME" => total_pendapatan += saldo,
            "COGS" => total_hpp += saldo,
            "EXPENSES" => total_biaya += saldo,
            "ASSET" => total_aset += saldo,
            "CAPITAL" => total_modal += saldo,
            _ => {}
        }
    }

    let laba_kotor = total_pendapatan - total_hpp;
    let laba_bersih = laba_kotor - total_biaya;

    let ratios = vec![
        ratio_entry("Return on Assets (ROA)", "Laba Bersih / Total Aset", laba_bersih, total_aset),
        ratio_entry("Return on Equity (ROE)", "Laba Bersih / Total Modal", laba_bersih, total_modal),
        ratio_entry("Net Profit Margin (NPM)", "Laba Bersih / Pendapatan", laba_bersih, total_pendapatan),
        ratio_entry("Gross Profit Margin (GPM)", "Laba Kotor / Pendapatan", laba_kotor, total_pendapatan),
    ];

    let mut ctx = Context::new();
    ctx.insert("mode", mode);
    ctx.insert("periode", &period);
    ctx.insert("tahun", &year);
    ctx.insert("periods", &all_periods);
    ctx.insert("pendapatan", &total_pendapatan);
    ctx.insert("hpp", &total_hpp);
    ctx.insert("biaya", &total_biaya);
    ctx.insert("laba_kotor", &laba_kotor);
    ctx.insert("laba_bersih", &laba_bersih);
    ctx.insert("ratios", &ratios);
    render_page(&state, &session, "ledger/profitabilitas.html", ctx)
}

fn ratio_entry(nama: &str, rumus: &str, num: f64, den: f64) -> serde_json::Value {
    let hasil = if den != 0.0 { num / den } else { 0.0 };
    serde_json::json!({
        "nama": nama,
        "rumus": rumus,
        "hasil": format!("{:.2}", hasil),
        "detail": format!("➡️ {:.2} / {:.2} = {:.2}", num, den, hasil),
    })
}

pub async fn solvabilitas_view(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<ModeFilterQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let closed_periods = fetch_closing_periods(&state, eid.as_deref(), true).await;
    let mode = if q.mode == "year" { "year" } else { "period" };

    let mut selected_period = q.period.trim().to_string();
    let mut selected_year = q.year.trim().to_string();
    if mode == "year" {
        if selected_year.is_empty() {
            if let Some(first) = closed_periods.first() {
                selected_year = first.period.chars().take(4).collect();
            }
        }
    } else if selected_period.is_empty() {
        if let Some(first) = closed_periods.first() {
            selected_period = first.period.clone();
        }
    }

    let mut ctx = Context::new();
    if selected_period.is_empty() && selected_year.is_empty() {
        ctx.insert("error", "Belum ada periode yang bisa ditampilkan.");
        ctx.insert("periods", &closed_periods);
        ctx.insert("mode", mode);
        return render_page(&state, &session, "ledger/solvabilitas.html", ctx);
    }

    let accounts = fetch_accounts(&state, eid.as_deref(), false).await;
    let (aset_lancar, aset_lancar_detail) = balance_by_prefix(
        &state,
        &accounts,
        &["1"],
        eid.as_deref(),
        mode,
        &selected_period,
        &selected_year,
    )
    .await;
    let (kewajiban_lancar, kewajiban_detail) = balance_by_prefix(
        &state,
        &accounts,
        &["2"],
        eid.as_deref(),
        mode,
        &selected_period,
        &selected_year,
    )
    .await;
    let (ekuitas, ekuitas_detail) = balance_by_prefix(
        &state,
        &accounts,
        &["3"],
        eid.as_deref(),
        mode,
        &selected_period,
        &selected_year,
    )
    .await;
    let (persediaan, persediaan_detail) = balance_by_prefix(
        &state,
        &accounts,
        &["1200"],
        eid.as_deref(),
        mode,
        &selected_period,
        &selected_year,
    )
    .await;

    let rasio_lancar = if kewajiban_lancar != 0.0 { aset_lancar / kewajiban_lancar } else { 0.0 };
    let rasio_cepat = if kewajiban_lancar != 0.0 {
        (aset_lancar - persediaan) / kewajiban_lancar
    } else {
        0.0
    };
    let rasio_utang_aset = if aset_lancar != 0.0 { kewajiban_lancar / aset_lancar } else { 0.0 };
    let rasio_utang_modal = if ekuitas != 0.0 { kewajiban_lancar / ekuitas } else { 0.0 };
    let rasio_ekuitas_aset = if aset_lancar != 0.0 { ekuitas / aset_lancar } else { 0.0 };

    ctx.insert("mode", mode);
    ctx.insert("periods", &closed_periods);
    ctx.insert("period", &selected_period);
    ctx.insert("year", &selected_year);
    ctx.insert("rasio_lancar", &format!("{:.2}", rasio_lancar));
    ctx.insert("rasio_cepat", &format!("{:.2}", rasio_cepat));
    ctx.insert("rasio_utang_aset", &format!("{:.2}", rasio_utang_aset));
    ctx.insert("rasio_utang_modal", &format!("{:.2}", rasio_utang_modal));
    ctx.insert("rasio_ekuitas_aset", &format!("{:.2}", rasio_ekuitas_aset));
    ctx.insert("aset_lancar", &format!("{:.2}", aset_lancar));
    ctx.insert("kewajiban_lancar", &format!("{:.2}", kewajiban_lancar));
    ctx.insert("persediaan", &format!("{:.2}", persediaan));
    ctx.insert("ekuitas", &format!("{:.2}", ekuitas));
    ctx.insert("aset_lancar_detail", &aset_lancar_detail);
    ctx.insert("kewajiban_detail", &kewajiban_detail);
    ctx.insert("persediaan_detail", &persediaan_detail);
    ctx.insert("ekuitas_detail", &ekuitas_detail);
    render_page(&state, &session, "ledger/solvabilitas.html", ctx)
}

