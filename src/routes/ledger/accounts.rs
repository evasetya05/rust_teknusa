use axum::extract::State;
use axum::response::Response;
use axum::Form;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::models::normalize_uuid;
use crate::state::AppState;
use super::repository::fetch_accounts;
use super::types::AccountCreateForm;

pub async fn ledger_index(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    render_page(&state, &session, "ledger/index.html", Context::new())
}

pub async fn account_list(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let accounts = fetch_accounts(&state, eid.as_deref(), false).await;
    let mut ctx = Context::new();
    ctx.insert("accounts", &accounts);
    render_page(&state, &session, "ledger/account_list.html", ctx)
}

pub async fn account_create_get(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let mut ctx = Context::new();
    ctx.insert(
        "default_entity_id",
        &session.entity_filter_id().unwrap_or_default(),
    );
    ctx.insert(
        "account_types",
        &["ASSET", "LIABILITY", "CAPITAL", "INCOME", "COGS", "EXPENSES"],
    );
    ctx.insert("balance_types", &["Debit", "Credit"]);
    render_page(&state, &session, "ledger/account_form.html", ctx)
}

pub async fn account_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<AccountCreateForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let entity_id = if form.entity.trim().is_empty() {
        session.entity_filter_id()
    } else {
        Some(normalize_uuid(&form.entity))
    };
    let coa = if form.coa.trim().is_empty() {
        "Default CoA"
    } else {
        form.coa.trim()
    };
    let role = if form.coa_role_default.trim().is_empty() {
        None
    } else {
        Some(form.coa_role_default.trim().to_string())
    };
    let _ = crate::db::pg_query(
        "INSERT INTO ledger_account (entity_id, account_type, account_name, coa, balance_type, active, locked, coa_role_default)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(entity_id)
    .bind(form.account_type.trim())
    .bind(form.account_name.trim())
    .bind(coa)
    .bind(form.balance_type.trim())
    .bind(form.active.is_some())
    .bind(form.locked.is_some())
    .bind(role)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Akun berhasil dibuat!");
    redirect_with_session(&state, &session.payload, "/ledger/accounts/accounts/")
}

