use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::Form;
use chrono::NaiveDate;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::repository::{
    fetch_accounts, fetch_closing_periods, fetch_dim_table, insert_dimension_lists,
};
use super::types::{CreateDimensionForm, DimensionReportQuery};

pub async fn dimension_report(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<DimensionReportQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();

    let dim_meta_list = [
        ("cost_center", "Cost Center (Pusat Biaya)", "cost_center_id", "ledger_costcenter"),
        ("profit_center", "Profit Center (Pusat Laba)", "profit_center_id", "ledger_profitcenter"),
        ("project", "Project (Proyek)", "project_id", "ledger_project"),
        ("activity", "Activity (Aktivitas / Kegiatan)", "activity_id", "ledger_activity"),
        ("location", "Location (Lokasi / Cabang)", "location_id", "ledger_location"),
        ("partner", "Partner (Customer / Vendor / Mitra)", "partner_id", "ledger_partner"),
        ("product", "Product (Barang / Jasa)", "product_id", "ledger_product"),
    ];

    let dim_type = dim_meta_list
        .iter()
        .find(|(k, _, _, _)| *k == q.dimension.trim())
        .map(|(k, _, _, _)| *k)
        .unwrap_or("cost_center");

    let (_, dim_label, fk_col, dim_table) = dim_meta_list
        .iter()
        .find(|(k, _, _, _)| *k == dim_type)
        .unwrap();

    let mode = match q.mode.as_str() {
        "year" => "year",
        "range" => "range",
        _ => "period",
    };

    let closing_periods = fetch_closing_periods(&state, eid.as_deref(), false).await;
    let mut selected_period = q.period.trim().to_string();
    if mode == "period" && selected_period.is_empty() {
        if let Some(first) = closing_periods.first() {
            selected_period = first.period.clone();
        }
    }

    let dim_objects = fetch_dim_table(&state, dim_table, eid.as_deref()).await;
    let accounts = fetch_accounts(&state, eid.as_deref(), true).await;

    let mut sql = format!(
        "SELECT ji.id, je.id AS entry_id, je.date, je.description, je.period,
                a.id AS account_id, a.account_name, a.account_type, a.coa,
                ji.debit, ji.credit, ji.note, ji.{} AS active_dim_id
         FROM ledger_journalitem ji
         JOIN ledger_journalentry je ON je.id = ji.journal_entry_id
         JOIN ledger_account a ON a.id = ji.account_id
         WHERE je.is_posted = 1",
        fk_col
    );
    if eid.is_some() {
        sql.push_str(" AND je.entity_id = ?");
    }
    if mode == "year" && !q.year.trim().is_empty() {
        if let Ok(y) = q.year.trim().parse::<i32>() {
            sql.push_str(&format!(" AND EXTRACT(YEAR FROM je.date)::INTEGER = {}", y));
        }
    } else if mode == "range" && !q.start_date.trim().is_empty() && !q.end_date.trim().is_empty() {
        sql.push_str(" AND je.date BETWEEN ? AND ?");
    } else if mode == "period" && !selected_period.is_empty() {
        sql.push_str(" AND je.period = ?");
    }

    match q.account_type.as_str() {
        "income" => sql.push_str(" AND a.account_type = 'INCOME'"),
        "expense" => sql.push_str(" AND a.account_type IN ('EXPENSES', 'COGS')"),
        "income_expense" => sql.push_str(" AND a.account_type IN ('INCOME', 'EXPENSES', 'COGS')"),
        _ => {}
    }

    if let Ok(acc_id) = q.account_id.trim().parse::<i64>() {
        sql.push_str(&format!(" AND a.id = {}", acc_id));
    }
    sql.push_str(" ORDER BY je.date ASC, je.id ASC, ji.id ASC");

    let mut query = crate::db::pg_query(&sql);
    if let Some(ref e) = eid {
        query = query.bind(e);
    }
    if mode == "range" && !q.start_date.trim().is_empty() && !q.end_date.trim().is_empty() {
        query = query.bind(q.start_date.trim()).bind(q.end_date.trim());
    } else if mode == "period" && !selected_period.is_empty() {
        query = query.bind(&selected_period);
    }

    let items = query.fetch_all(&state.db).await.unwrap_or_default();

    struct DimAgg {
        tx_count: i64,
        debit: i64,
        credit: i64,
        income: i64,
        expense: i64,
    }
    let mut agg_map: HashMap<Option<i64>, DimAgg> = HashMap::new();
    let mut detail_rows = Vec::new();
    let mut running_balance: i64 = 0;

    let dim_name_map: HashMap<i64, (String, String)> = dim_objects
        .iter()
        .map(|d| (d.id, (d.code.clone(), d.name.clone())))
        .collect();

    for r in &items {
        let active_dim: Option<i64> = r.get("active_dim_id");
        let d: i64 = r.get::<i32, _>("debit") as i64;
        let c: i64 = r.get::<i32, _>("credit") as i64;
        let acc_type: String = r.get("account_type");
        let acc_up = acc_type.to_uppercase();

        let entry = agg_map.entry(active_dim).or_insert(DimAgg {
            tx_count: 0,
            debit: 0,
            credit: 0,
            income: 0,
            expense: 0,
        });
        entry.tx_count += 1;
        entry.debit += d;
        entry.credit += c;
        if acc_up == "INCOME" {
            entry.income += c - d;
        } else if acc_up == "EXPENSES" || acc_up == "COGS" {
            entry.expense += d - c;
        }

        let include_detail = if q.dimension_id == "unassigned" {
            active_dim.is_none()
        } else if !q.dimension_id.trim().is_empty() {
            q.dimension_id.trim().parse::<i64>().ok() == active_dim
        } else {
            true
        };
        if include_detail {
            running_balance += d - c;
            let dt: NaiveDate = r.get("date");
            let dim_str = active_dim
                .and_then(|id| dim_name_map.get(&id))
                .map(|(code, name)| format!("{} - {}", code, name))
                .unwrap_or_else(|| "-".to_string());
            detail_rows.push(serde_json::json!({
                "date": dt.format("%Y-%m-%d").to_string(),
                "entry_id": r.get::<i64, _>("entry_id"),
                "description": r.get::<String, _>("description"),
                "period": r.get::<Option<String>, _>("period").unwrap_or_default(),
                "account_code": r.get::<String, _>("coa"),
                "account_name": r.get::<String, _>("account_name"),
                "account_type": acc_type,
                "dimension_value": dim_str,
                "debit": d,
                "credit": c,
                "running_balance": running_balance,
                "note": r.get::<Option<String>, _>("note").unwrap_or_default(),
            }));
        }
    }

    let mut summary_rows = Vec::new();
    let mut grand_debit = 0i64;
    let mut grand_credit = 0i64;
    let mut grand_income = 0i64;
    let mut grand_expense = 0i64;
    let mut grand_tx = 0i64;

    for dobj in &dim_objects {
        if !q.dimension_id.trim().is_empty() && q.dimension_id.trim() != dobj.id.to_string() {
            continue;
        }
        if let Some(agg) = agg_map.get(&Some(dobj.id)) {
            grand_debit += agg.debit;
            grand_credit += agg.credit;
            grand_income += agg.income;
            grand_expense += agg.expense;
            grand_tx += agg.tx_count;
            summary_rows.push(serde_json::json!({
                "id": dobj.id.to_string(),
                "code": dobj.code,
                "name": dobj.name,
                "tx_count": agg.tx_count,
                "debit": agg.debit,
                "credit": agg.credit,
                "net_mutation": agg.debit - agg.credit,
                "income": agg.income,
                "expense": agg.expense,
                "margin": agg.income - agg.expense,
            }));
        }
    }

    if q.dimension_id.trim().is_empty() || q.dimension_id == "unassigned" {
        if let Some(agg) = agg_map.get(&None) {
            grand_debit += agg.debit;
            grand_credit += agg.credit;
            grand_income += agg.income;
            grand_expense += agg.expense;
            grand_tx += agg.tx_count;
            summary_rows.push(serde_json::json!({
                "id": "unassigned",
                "code": "-",
                "name": format!("⚠️ [Tanpa {}]", dim_label.split('(').next().unwrap_or("").trim()),
                "tx_count": agg.tx_count,
                "debit": agg.debit,
                "credit": agg.credit,
                "net_mutation": agg.debit - agg.credit,
                "income": agg.income,
                "expense": agg.expense,
                "margin": agg.income - agg.expense,
            }));
        }
    }

    let dim_choices: Vec<serde_json::Value> = dim_meta_list
        .iter()
        .map(|(k, lbl, _, _)| {
            serde_json::json!({
                "key": k,
                "label": lbl,
                "is_selected": (*k == dim_type),
            })
        })
        .collect();

    let mut ctx = Context::new();
    ctx.insert("dim_choices", &dim_choices);
    ctx.insert("dim_type", dim_type);
    ctx.insert("dim_label", dim_label);
    ctx.insert("dim_objects", &dim_objects);
    ctx.insert("selected_dim_id", &q.dimension_id);
    ctx.insert("accounts", &accounts);
    ctx.insert("selected_account_id", &q.account_id);
    ctx.insert(
        "account_filter_type",
        if q.account_type.is_empty() {
            "all"
        } else {
            &q.account_type
        },
    );
    ctx.insert("closing_periods", &closing_periods);
    ctx.insert("mode", mode);
    ctx.insert("selected_period", &selected_period);
    ctx.insert("selected_year", &q.year);
    ctx.insert("start_date", &q.start_date);
    ctx.insert("end_date", &q.end_date);
    ctx.insert("summary_rows", &summary_rows);
    ctx.insert("detail_rows", &detail_rows);
    ctx.insert("grand_total_debit", &grand_debit);
    ctx.insert("grand_total_credit", &grand_credit);
    ctx.insert("grand_total_income", &grand_income);
    ctx.insert("grand_total_expense", &grand_expense);
    ctx.insert("grand_total_margin", &(grand_income - grand_expense));
    ctx.insert("grand_total_net_mutation", &(grand_debit - grand_credit));
    ctx.insert("grand_total_transactions", &grand_tx);
    render_page(&state, &session, "ledger/dimension_report.html", ctx)
}

pub async fn dimensions_manage_get(
    State(state): State<AppState>,
    session: SessionContext,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mut ctx = Context::new();
    insert_dimension_lists(&state, eid.as_deref(), &mut ctx).await;
    render_page(&state, &session, "ledger/dimensions.html", ctx)
}

pub async fn dimensions_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<CreateDimensionForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let table = match form.dim_type.as_str() {
        "cost_center" => "ledger_costcenter",
        "profit_center" => "ledger_profitcenter",
        "project" => "ledger_project",
        "activity" => "ledger_activity",
        "location" => "ledger_location",
        "partner" => "ledger_partner",
        "product" => "ledger_product",
        _ => {
            session.push_flash("error", "Jenis dimensi tidak valid.");
            return redirect_with_session(&state, &session.payload, "/ledger/dimensions/");
        }
    };

    let sql = match form.dim_type.as_str() {
        "partner" => format!(
            "INSERT INTO {} (entity_id, partner_type, code, name, is_active, created_at, updated_at) VALUES (?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
            table
        ),
        "product" => format!(
            "INSERT INTO {} (entity_id, product_type, code, name, is_active, created_at, updated_at) VALUES (?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
            table
        ),
        "location" => format!(
            "INSERT INTO {} (entity_id, code, name, address, is_active, created_at, updated_at) VALUES (?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
            table
        ),
        _ => format!(
            "INSERT INTO {} (entity_id, code, name, description, is_active, created_at, updated_at) VALUES (?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
            table
        ),
    };

    let res = if form.dim_type == "partner" || form.dim_type == "product" {
        let etype = if form.extra_type.trim().is_empty() {
            if form.dim_type == "partner" {
                "customer"
            } else {
                "goods"
            }
        } else {
            form.extra_type.trim()
        };
        crate::db::pg_query(&sql)
            .bind(eid.as_deref())
            .bind(etype)
            .bind(form.code.trim())
            .bind(form.name.trim())
            .execute(&state.db)
            .await
    } else {
        crate::db::pg_query(&sql)
            .bind(eid.as_deref())
            .bind(form.code.trim())
            .bind(form.name.trim())
            .bind(form.description.trim())
            .execute(&state.db)
            .await
    };

    if res.is_ok() {
        session.push_flash("success", "Data master dimensi berhasil ditambahkan.");
    } else {
        session.push_flash("error", "Gagal menambahkan data dimensi.");
    }
    redirect_with_session(&state, &session.payload, "/ledger/dimensions/")
}

