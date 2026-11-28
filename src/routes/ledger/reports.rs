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

    let mut pendapatan_accounts = Vec::new();
    let mut hpp_accounts = Vec::new();
    let mut biaya_accounts = Vec::new();
    let mut aset_accounts = Vec::new();
    let mut modal_accounts = Vec::new();

    for acc in accounts {
        let (d, c) =
            sum_account_dc(&state, acc.id, eid.as_deref(), mode, &period, &year, false).await;
        let bal = if matches!(acc.account_type.as_str(), "ASSET" | "EXPENSES" | "COGS") {
            d - c
        } else {
            c - d
        };
        let saldo = bal as f64;
        let code = if !acc.coa.is_empty() && acc.coa != "Default CoA" {
            acc.coa.as_str()
        } else {
            acc.account_name.split(':').next().unwrap_or("").trim()
        };
        let detail_item = serde_json::json!({
            "id": acc.id,
            "coa": code,
            "name": acc.account_name,
            "account_type": acc.account_type,
            "balance_type": acc.balance_type,
            "debit": d,
            "credit": c,
            "balance_num": bal,
        });
        match acc.account_type.as_str() {
            "INCOME" => {
                total_pendapatan += saldo;
                pendapatan_accounts.push(detail_item);
            }
            "COGS" => {
                total_hpp += saldo;
                hpp_accounts.push(detail_item);
            }
            "EXPENSES" => {
                total_biaya += saldo;
                biaya_accounts.push(detail_item);
            }
            "ASSET" => {
                total_aset += saldo;
                aset_accounts.push(detail_item);
            }
            "CAPITAL" => {
                total_modal += saldo;
                modal_accounts.push(detail_item);
            }
            _ => {}
        }
    }

    let laba_kotor = total_pendapatan - total_hpp;
    let laba_bersih = laba_kotor - total_biaya;

    let net_profit_components = vec![
        ratio_component("Pendapatan (INCOME)", "+", total_pendapatan, &pendapatan_accounts),
        ratio_component("HPP / COGS (COGS)", "-", total_hpp, &hpp_accounts),
        ratio_component("Biaya Operasional (EXPENSES)", "-", total_biaya, &biaya_accounts),
    ];
    let gross_profit_components = vec![
        ratio_component("Pendapatan (INCOME)", "+", total_pendapatan, &pendapatan_accounts),
        ratio_component("HPP / COGS (COGS)", "-", total_hpp, &hpp_accounts),
    ];
    let revenue_components = vec![ratio_component(
        "Pendapatan (INCOME)",
        "+",
        total_pendapatan,
        &pendapatan_accounts,
    )];

    let ratios = vec![
        ratio_with_breakdown(
            "roa",
            "Return on Assets (ROA)",
            "Laba Bersih / Total Aset",
            laba_bersih,
            total_aset,
            "Laba Bersih",
            net_profit_components.clone(),
            "Total Aset",
            vec![ratio_component("Aset (ASSET)", "+", total_aset, &aset_accounts)],
        ),
        ratio_with_breakdown(
            "roe",
            "Return on Equity (ROE)",
            "Laba Bersih / Total Modal",
            laba_bersih,
            total_modal,
            "Laba Bersih",
            net_profit_components.clone(),
            "Total Modal",
            vec![ratio_component("Modal (CAPITAL)", "+", total_modal, &modal_accounts)],
        ),
        ratio_with_breakdown(
            "npm",
            "Net Profit Margin (NPM)",
            "Laba Bersih / Pendapatan",
            laba_bersih,
            total_pendapatan,
            "Laba Bersih",
            net_profit_components,
            "Total Pendapatan",
            revenue_components.clone(),
        ),
        ratio_with_breakdown(
            "gpm",
            "Gross Profit Margin (GPM)",
            "Laba Kotor / Pendapatan",
            laba_kotor,
            total_pendapatan,
            "Laba Kotor",
            gross_profit_components,
            "Total Pendapatan",
            revenue_components,
        ),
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

fn ratio_component(
    label: &str,
    sign: &str,
    subtotal: f64,
    accounts: &[serde_json::Value],
) -> serde_json::Value {
    serde_json::json!({
        "label": label,
        "sign": sign,
        "subtotal": subtotal,
        "accounts": accounts,
    })
}

fn ratio_with_breakdown(
    key: &str,
    nama: &str,
    rumus: &str,
    num: f64,
    den: f64,
    num_label: &str,
    num_components: Vec<serde_json::Value>,
    den_label: &str,
    den_components: Vec<serde_json::Value>,
) -> serde_json::Value {
    let hasil = if den != 0.0 { num / den } else { 0.0 };
    serde_json::json!({
        "key": key,
        "nama": nama,
        "rumus": rumus,
        "hasil": format!("{:.2}", hasil),
        "detail": format!("➡️ {:.2} / {:.2} = {:.2}", num, den, hasil),
        "num_label": num_label,
        "num_value": num,
        "num_components": num_components,
        "den_label": den_label,
        "den_value": den,
        "den_components": den_components,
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

    let aset_comp = ratio_component("Aset (Prefix 1)", "+", aset_lancar, &aset_lancar_detail);
    let kewajiban_comp = ratio_component("Kewajiban (Prefix 2)", "+", kewajiban_lancar, &kewajiban_detail);
    let ekuitas_comp = ratio_component("Ekuitas (Prefix 3)", "+", ekuitas, &ekuitas_detail);
    let persediaan_comp = ratio_component("Persediaan (Prefix 1200)", "-", persediaan, &persediaan_detail);

    let ratios = vec![
        ratio_with_breakdown(
            "current_ratio",
            "Current Ratio",
            "Aset Lancar / Kewajiban Lancar",
            aset_lancar,
            kewajiban_lancar,
            "Aset Lancar (Prefix 1)",
            vec![aset_comp.clone()],
            "Kewajiban Lancar (Prefix 2)",
            vec![kewajiban_comp.clone()],
        ),
        ratio_with_breakdown(
            "quick_ratio",
            "Quick Ratio",
            "(Aset Lancar - Persediaan) / Kewajiban Lancar",
            aset_lancar - persediaan,
            kewajiban_lancar,
            "Aset Lancar - Persediaan",
            vec![aset_comp.clone(), persediaan_comp],
            "Kewajiban Lancar (Prefix 2)",
            vec![kewajiban_comp.clone()],
        ),
        ratio_with_breakdown(
            "debt_to_asset",
            "Debt to Asset",
            "Kewajiban / Total Aset",
            kewajiban_lancar,
            aset_lancar,
            "Kewajiban (Prefix 2)",
            vec![kewajiban_comp.clone()],
            "Total Aset (Prefix 1)",
            vec![aset_comp.clone()],
        ),
        ratio_with_breakdown(
            "debt_to_equity",
            "Debt to Equity",
            "Kewajiban / Ekuitas",
            kewajiban_lancar,
            ekuitas,
            "Kewajiban (Prefix 2)",
            vec![kewajiban_comp],
            "Ekuitas (Prefix 3)",
            vec![ekuitas_comp.clone()],
        ),
        ratio_with_breakdown(
            "equity_to_asset",
            "Equity to Asset",
            "Ekuitas / Total Aset",
            ekuitas,
            aset_lancar,
            "Ekuitas (Prefix 3)",
            vec![ekuitas_comp],
            "Total Aset (Prefix 1)",
            vec![aset_comp],
        ),
    ];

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
    ctx.insert("aset_lancar_num", &aset_lancar);
    ctx.insert("kewajiban_lancar_num", &kewajiban_lancar);
    ctx.insert("persediaan_num", &persediaan);
    ctx.insert("ekuitas_num", &ekuitas);
    ctx.insert("aset_lancar_detail", &aset_lancar_detail);
    ctx.insert("kewajiban_detail", &kewajiban_detail);
    ctx.insert("persediaan_detail", &persediaan_detail);
    ctx.insert("ekuitas_detail", &ekuitas_detail);
    ctx.insert("ratios", &ratios);
    render_page(&state, &session, "ledger/solvabilitas.html", ctx)
}

