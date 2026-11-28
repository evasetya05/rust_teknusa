use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime, Utc};
use sqlx::Row;
use tera::Context;

use crate::agent::rules::format_comma_i64;
use crate::state::AppState;
use super::types::{
    opt_i64, AccountView, ClosingPeriodView, DimensionItemView, JournalItemView, RatioTxView,
};

pub(crate) async fn fetch_accounts(
    state: &AppState,
    eid: Option<&str>,
    active_only: bool,
) -> Vec<AccountView> {
    let mut sql = String::from(
        "SELECT id, entity_id, account_type, account_name, coa, balance_type, active, locked, coa_role_default
         FROM ledger_account WHERE 1=1",
    );
    if active_only {
        sql.push_str(" AND active = 1");
    }
    if eid.is_some() {
        sql.push_str(" AND entity_id = ?");
    }
    sql.push_str(" ORDER BY account_name ASC");
    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| AccountView {
            id: r.get("id"),
            entity_id: r.get("entity_id"),
            account_type: r.get("account_type"),
            account_name: r.get("account_name"),
            coa: r.get("coa"),
            balance_type: r.get("balance_type"),
            active: r.get("active"),
            locked: r.get("locked"),
            coa_role_default: r.get::<Option<String>, _>("coa_role_default").unwrap_or_default(),
        })
        .collect()
}

pub(crate) async fn fetch_dim_table(
    state: &AppState,
    table: &str,
    eid: Option<&str>,
) -> Vec<DimensionItemView> {
    let mut sql = format!("SELECT id, code, name FROM {} WHERE is_active = 1", table);
    if eid.is_some() {
        sql.push_str(" AND entity_id = ?");
    }
    sql.push_str(" ORDER BY code ASC, name ASC");
    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| DimensionItemView {
            id: r.get("id"),
            code: r.get("code"),
            name: r.get("name"),
            extra: String::new(),
        })
        .collect()
}

pub(crate) async fn insert_dimension_lists(
    state: &AppState,
    eid: Option<&str>,
    ctx: &mut Context,
) {
    ctx.insert("cost_centers", &fetch_dim_table(state, "ledger_costcenter", eid).await);
    ctx.insert("profit_centers", &fetch_dim_table(state, "ledger_profitcenter", eid).await);
    ctx.insert("projects", &fetch_dim_table(state, "ledger_project", eid).await);
    ctx.insert("activities", &fetch_dim_table(state, "ledger_activity", eid).await);
    ctx.insert("locations", &fetch_dim_table(state, "ledger_location", eid).await);
    ctx.insert("partners", &fetch_dim_table(state, "ledger_partner", eid).await);
    ctx.insert("products", &fetch_dim_table(state, "ledger_product", eid).await);
}

pub(crate) async fn fetch_journal_items(state: &AppState, je_id: i64) -> Vec<JournalItemView> {
    crate::db::pg_query(
        "SELECT ji.id, ji.account_id, a.account_name, a.account_type, a.coa,
                ji.cost_center_id, cc.name AS cc_name,
                ji.profit_center_id, pc.name AS pc_name,
                ji.project_id, prj.name AS prj_name,
                ji.activity_id, act.name AS act_name,
                ji.location_id, loc.name AS loc_name,
                ji.partner_id, prt.name AS prt_name,
                ji.product_id, prd.name AS prd_name,
                ji.debit, ji.credit, ji.note
         FROM ledger_journalitem ji
         JOIN ledger_account a ON a.id = ji.account_id
         LEFT JOIN ledger_costcenter cc ON cc.id = ji.cost_center_id
         LEFT JOIN ledger_profitcenter pc ON pc.id = ji.profit_center_id
         LEFT JOIN ledger_project prj ON prj.id = ji.project_id
         LEFT JOIN ledger_activity act ON act.id = ji.activity_id
         LEFT JOIN ledger_location loc ON loc.id = ji.location_id
         LEFT JOIN ledger_partner prt ON prt.id = ji.partner_id
         LEFT JOIN ledger_product prd ON prd.id = ji.product_id
         WHERE ji.journal_entry_id = ?
         ORDER BY ji.id ASC",
    )
    .bind(je_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|r| JournalItemView {
        id: r.get("id"),
        account_id: r.get("account_id"),
        account_name: r.get("account_name"),
        account_type: r.get("account_type"),
        coa: r.get("coa"),
        cost_center_id: r.get("cost_center_id"),
        cost_center_name: r.get::<Option<String>, _>("cc_name").unwrap_or_default(),
        profit_center_id: r.get("profit_center_id"),
        profit_center_name: r.get::<Option<String>, _>("pc_name").unwrap_or_default(),
        project_id: r.get("project_id"),
        project_name: r.get::<Option<String>, _>("prj_name").unwrap_or_default(),
        activity_id: r.get("activity_id"),
        activity_name: r.get::<Option<String>, _>("act_name").unwrap_or_default(),
        location_id: r.get("location_id"),
        location_name: r.get::<Option<String>, _>("loc_name").unwrap_or_default(),
        partner_id: r.get("partner_id"),
        partner_name: r.get::<Option<String>, _>("prt_name").unwrap_or_default(),
        product_id: r.get("product_id"),
        product_name: r.get::<Option<String>, _>("prd_name").unwrap_or_default(),
        debit: r.get::<i32, _>("debit") as i64,
        credit: r.get::<i32, _>("credit") as i64,
        note: r.get::<Option<String>, _>("note").unwrap_or_default(),
    })
    .collect()
}

pub(crate) async fn insert_journal_items(
    state: &AppState,
    je_id: i64,
    form: &HashMap<String, Vec<String>>,
) {
    let empty: Vec<String> = Vec::new();
    let accounts = form.get("account_id[]").unwrap_or(&empty);
    let debits = form.get("debit[]").unwrap_or(&empty);
    let credits = form.get("credit[]").unwrap_or(&empty);
    let notes = form.get("note[]").unwrap_or(&empty);
    let ccs = form.get("cost_center_id[]").unwrap_or(&empty);
    let pcs = form.get("profit_center_id[]").unwrap_or(&empty);
    let prjs = form.get("project_id[]").unwrap_or(&empty);
    let acts = form.get("activity_id[]").unwrap_or(&empty);
    let locs = form.get("location_id[]").unwrap_or(&empty);
    let prts = form.get("partner_id[]").unwrap_or(&empty);
    let prds = form.get("product_id[]").unwrap_or(&empty);

    for (i, acc_raw) in accounts.iter().enumerate() {
        let Ok(account_id) = acc_raw.trim().parse::<i64>() else {
            continue;
        };
        let debit: i32 = debits
            .get(i)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
            .round() as i32;
        let credit: i32 = credits
            .get(i)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
            .round() as i32;
        let note = notes.get(i).map(|s| s.trim().to_string()).unwrap_or_default();

        let cc_id = opt_i64(ccs.get(i));
        let pc_id = opt_i64(pcs.get(i));
        let prj_id = opt_i64(prjs.get(i));
        let act_id = opt_i64(acts.get(i));
        let loc_id = opt_i64(locs.get(i));
        let prt_id = opt_i64(prts.get(i));
        let prd_id = opt_i64(prds.get(i));

        let _ = crate::db::pg_query(
            "INSERT INTO ledger_journalitem
             (journal_entry_id, account_id, cost_center_id, profit_center_id, project_id, activity_id, location_id, partner_id, product_id, debit, credit, note)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(je_id)
        .bind(account_id)
        .bind(cc_id)
        .bind(pc_id)
        .bind(prj_id)
        .bind(act_id)
        .bind(loc_id)
        .bind(prt_id)
        .bind(prd_id)
        .bind(debit)
        .bind(credit)
        .bind(note)
        .execute(&state.db)
        .await;
    }
}

pub(crate) async fn fetch_closing_periods(
    state: &AppState,
    eid: Option<&str>,
    closed_only: bool,
) -> Vec<ClosingPeriodView> {
    let mut sql = String::from(
        "SELECT id, period, is_closed, closed_at, closed_by FROM ledger_closingperiod WHERE 1=1",
    );
    if closed_only {
        sql.push_str(" AND is_closed = 1");
    }
    if eid.is_some() {
        sql.push_str(" AND entity_id = ?");
    } else {
        sql.push_str(" AND entity_id IS NULL");
    }
    sql.push_str(" ORDER BY period DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let ca: Option<NaiveDateTime> = r.get("closed_at");
            ClosingPeriodView {
                id: r.get("id"),
                period: r.get("period"),
                is_closed: r.get("is_closed"),
                closed_at: ca.map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default(),
                closed_by: r.get::<Option<String>, _>("closed_by").unwrap_or_default(),
            }
        })
        .collect()
}

pub async fn get_or_create_open_period(state: &AppState, eid: Option<&str>) -> String {
    let open: Option<String> = if let Some(e) = eid {
        crate::db::pg_query_scalar(
            "SELECT period FROM ledger_closingperiod WHERE is_closed = 0 AND entity_id = ? ORDER BY period DESC LIMIT 1",
        )
        .bind(e)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
    } else {
        crate::db::pg_query_scalar(
            "SELECT period FROM ledger_closingperiod WHERE is_closed = 0 AND entity_id IS NULL ORDER BY period DESC LIMIT 1",
        )
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
    };
    if let Some(p) = open {
        return p;
    }
    let cur = Utc::now().format("%Y-%m").to_string();
    ensure_period_exists(state, &cur, eid).await;
    cur
}

pub(crate) async fn ensure_period_exists(state: &AppState, period: &str, eid: Option<&str>) {
    let exists: Option<i64> = if let Some(e) = eid {
        crate::db::pg_query_scalar(
            "SELECT id FROM ledger_closingperiod WHERE period = ? AND entity_id = ? LIMIT 1",
        )
        .bind(period)
        .bind(e)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
    } else {
        crate::db::pg_query_scalar(
            "SELECT id FROM ledger_closingperiod WHERE period = ? AND entity_id IS NULL LIMIT 1",
        )
        .bind(period)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
    };
    if exists.is_none() {
        let _ = crate::db::pg_query(
            "INSERT INTO ledger_closingperiod (entity_id, period, is_closed) VALUES (?, ?, 0) ON CONFLICT DO NOTHING",
        )
        .bind(eid)
        .bind(period)
        .execute(&state.db)
        .await;
    }
}

pub fn next_month_period(period: &str) -> Option<String> {
    let (y_s, m_s) = period.trim().split_once('-')?;
    let y: i32 = y_s.parse().ok()?;
    let m: u32 = m_s.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    Some(format!("{:04}-{:02}", ny, nm))
}

pub(crate) async fn fetch_posted_items_for_account(
    state: &AppState,
    account_id: i64,
    eid: Option<&str>,
    mode: &str,
    period: &str,
    year: &str,
) -> Vec<(String, String, i32, i32)> {
    let mut sql = String::from(
        "SELECT je.date, je.description, ji.debit, ji.credit
         FROM ledger_journalitem ji
         JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
         WHERE ji.account_id = ? AND je.is_posted = 1",
    );
    if mode == "year" {
        if let Ok(y) = year.parse::<i32>() {
            sql.push_str(&format!(" AND EXTRACT(YEAR FROM je.date)::INTEGER = {}", y));
        } else {
            return Vec::new();
        }
    } else if !period.is_empty() {
        sql.push_str(" AND je.period = ?");
    } else {
        return Vec::new();
    }
    if eid.is_some() {
        sql.push_str(" AND je.entity_id = ?");
    }
    sql.push_str(" ORDER BY je.date ASC, ji.id ASC");

    let mut q = crate::db::pg_query(&sql).bind(account_id);
    if mode != "year" {
        q = q.bind(period);
    }
    if let Some(e) = eid {
        q = q.bind(e);
    }

    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let dt: NaiveDate = r.get("date");
            (
                dt.format("%Y-%m-%d").to_string(),
                r.get("description"),
                r.get("debit"),
                r.get("credit"),
            )
        })
        .collect()
}

pub(crate) async fn sum_account_dc(
    state: &AppState,
    account_id: i64,
    eid: Option<&str>,
    mode: &str,
    period: &str,
    year: &str,
    posted_only: bool,
) -> (i64, i64) {
    let mut sql = String::from(
        "SELECT COALESCE(SUM(ji.debit), 0) AS d, COALESCE(SUM(ji.credit), 0) AS c
         FROM ledger_journalitem ji
         JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
         WHERE ji.account_id = ?",
    );
    if posted_only {
        sql.push_str(" AND je.is_posted = 1");
    }
    if eid.is_some() {
        sql.push_str(" AND je.entity_id = ?");
    }
    if mode == "year" {
        if let Ok(y) = year.parse::<i32>() {
            sql.push_str(&format!(" AND EXTRACT(YEAR FROM je.date)::INTEGER = {}", y));
        }
    } else if !period.is_empty() {
        sql.push_str(" AND je.period = ?");
    }

    let mut q = crate::db::pg_query(&sql).bind(account_id);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    if mode != "year" && !period.is_empty() {
        q = q.bind(period);
    }
    q.fetch_one(&state.db)
        .await
        .map(|r| {
            (
                r.try_get::<i64, _>(0).unwrap_or(0),
                r.try_get::<i64, _>(1).unwrap_or(0),
            )
        })
        .unwrap_or((0, 0))
}

pub(crate) async fn calculate_account_balance(
    state: &AppState,
    acc: &AccountView,
    eid: Option<&str>,
    mode: &str,
    period: &str,
    year: &str,
    posted_only: bool,
) -> i64 {
    let (d, c) = sum_account_dc(state, acc.id, eid, mode, period, year, posted_only).await;
    if acc.balance_type == "Debit" {
        d - c
    } else {
        c - d
    }
}

pub(crate) async fn balance_by_prefix(
    state: &AppState,
    accounts: &[AccountView],
    prefixes: &[&str],
    eid: Option<&str>,
    mode: &str,
    period: &str,
    year: &str,
) -> (f64, Vec<serde_json::Value>) {
    let mut total = 0.0_f64;
    let mut detail = Vec::new();
    for acc in accounts {
        let code = account_coa_code(acc);
        if !prefixes.iter().any(|p| code.starts_with(p)) {
            continue;
        }
        let (d, c) = sum_account_dc(state, acc.id, eid, mode, period, year, false).await;
        let bal = if acc.balance_type == "Debit" {
            d - c
        } else {
            c - d
        };
        let bal_f = bal as f64;
        total += bal_f;
        detail.push(serde_json::json!({
            "id": acc.id,
            "coa": code,
            "name": acc.account_name,
            "account_type": acc.account_type,
            "balance_type": acc.balance_type,
            "debit": d,
            "credit": c,
            "balance": format_comma_i64(bal),
            "balance_num": bal,
        }));
    }
    (total, detail)
}

pub(crate) fn account_coa_code(acc: &AccountView) -> &str {
    if !acc.coa.is_empty() && acc.coa != "Default CoA" {
        acc.coa.as_str()
    } else {
        acc.account_name.split(':').next().unwrap_or("").trim()
    }
}

pub(crate) async fn fetch_ratio_transactions_for_accounts(
    state: &AppState,
    accounts: &[AccountView],
    eid: Option<&str>,
    mode: &str,
    period: &str,
    year: &str,
    use_balance_type: bool,
) -> Vec<RatioTxView> {
    if accounts.is_empty() {
        return Vec::new();
    }

    let account_map: HashMap<i64, &AccountView> = accounts.iter().map(|a| (a.id, a)).collect();
    let account_ids: Vec<i64> = accounts.iter().map(|a| a.id).collect();

    let mut sql = String::from(
        "SELECT je.id AS journal_id, je.date, COALESCE(je.period, '') AS period,
                je.description, COALESCE(ji.note, '') AS note, je.is_posted,
                ji.account_id, ji.debit, ji.credit
         FROM ledger_journalitem ji
         JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
         WHERE ji.account_id = ANY(?)",
    );
    if eid.is_some() {
        sql.push_str(" AND je.entity_id = ?");
    }
    let parsed_year = if mode == "year" {
        year.parse::<i32>().ok()
    } else {
        None
    };
    if parsed_year.is_some() {
        sql.push_str(" AND EXTRACT(YEAR FROM je.date)::INTEGER = ?");
    } else if mode != "year" && !period.is_empty() {
        sql.push_str(" AND je.period = ?");
    }
    sql.push_str(" ORDER BY je.date DESC, je.id DESC, ji.id ASC");

    let mut q = crate::db::pg_query(&sql).bind(account_ids);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    if let Some(y) = parsed_year {
        q = q.bind(y);
    } else if mode != "year" && !period.is_empty() {
        q = q.bind(period);
    }

    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            let account_id: i64 = r.get("account_id");
            let acc = account_map.get(&account_id)?;
            let debit = r.get::<i32, _>("debit") as i64;
            let credit = r.get::<i32, _>("credit") as i64;
            let amount = if use_balance_type {
                if acc.balance_type == "Debit" {
                    debit - credit
                } else {
                    credit - debit
                }
            } else if matches!(acc.account_type.as_str(), "ASSET" | "EXPENSES" | "COGS") {
                debit - credit
            } else {
                credit - debit
            };
            let dt: NaiveDate = r.get("date");
            Some(RatioTxView {
                journal_id: r.get("journal_id"),
                date: dt.format("%Y-%m-%d").to_string(),
                period: r.get("period"),
                description: r.get("description"),
                note: r.get("note"),
                is_posted: r.get("is_posted"),
                account_id,
                coa: account_coa_code(acc).to_string(),
                account_name: acc.account_name.clone(),
                account_type: acc.account_type.clone(),
                debit,
                credit,
                amount,
            })
        })
        .collect()
}

