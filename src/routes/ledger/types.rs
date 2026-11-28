use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct AccountView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub account_type: String,
    pub account_name: String,
    pub coa: String,
    pub balance_type: String,
    pub active: bool,
    pub locked: bool,
    pub coa_role_default: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct DimensionItemView {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub extra: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct JournalItemView {
    pub id: i64,
    pub account_id: i64,
    pub account_name: String,
    pub account_type: String,
    pub coa: String,
    pub cost_center_id: Option<i64>,
    pub cost_center_name: String,
    pub profit_center_id: Option<i64>,
    pub profit_center_name: String,
    pub project_id: Option<i64>,
    pub project_name: String,
    pub activity_id: Option<i64>,
    pub activity_name: String,
    pub location_id: Option<i64>,
    pub location_name: String,
    pub partner_id: Option<i64>,
    pub partner_name: String,
    pub product_id: Option<i64>,
    pub product_name: String,
    pub debit: i64,
    pub credit: i64,
    pub note: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct JournalEntryView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub date: String,
    pub description: String,
    pub period: String,
    pub is_posted: bool,
    pub items: Vec<JournalItemView>,
    pub total_debit: i64,
    pub total_credit: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ClosingPeriodView {
    pub id: i64,
    pub period: String,
    pub is_closed: bool,
    pub closed_at: String,
    pub closed_by: String,
}

#[derive(Deserialize)]
pub struct AccountCreateForm {
    #[serde(default)]
    pub entity: String,
    pub account_type: String,
    pub account_name: String,
    #[serde(default)]
    pub coa: String,
    pub balance_type: String,
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub locked: Option<String>,
    #[serde(default)]
    pub coa_role_default: String,
}

#[derive(Deserialize)]
pub struct ModeFilterQuery {
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub period: String,
    #[serde(default)]
    pub year: String,
}

#[derive(Deserialize)]
pub struct DimensionReportQuery {
    #[serde(default)]
    pub dimension: String,
    #[serde(default)]
    pub dimension_id: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub period: String,
    #[serde(default)]
    pub year: String,
    #[serde(default)]
    pub start_date: String,
    #[serde(default)]
    pub end_date: String,
    #[serde(default)]
    pub account_type: String,
    #[serde(default)]
    pub account_id: String,
}

#[derive(Deserialize)]
pub struct CreateDimensionForm {
    pub dim_type: String,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub extra_type: String,
}

pub(crate) fn parse_multi_form(raw: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    let s = String::from_utf8_lossy(raw);
    for pair in s.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let k_dec = urlencoding::decode(&k.replace('+', " "))
            .unwrap_or_else(|_| k.into())
            .into_owned();
        let v_dec = urlencoding::decode(&v.replace('+', " "))
            .unwrap_or_else(|_| v.into())
            .into_owned();
        map.entry(k_dec).or_default().push(v_dec);
    }
    map
}

pub(crate) fn first_form_val(map: &HashMap<String, Vec<String>>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.first())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub(crate) fn opt_i64(s: Option<&String>) -> Option<i64> {
    s.and_then(|v| v.trim().parse::<i64>().ok())
}

#[derive(Deserialize)]
pub struct RatioTransactionsQuery {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub ratio: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub period: String,
    #[serde(default)]
    pub year: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct RatioTxView {
    pub journal_id: i64,
    pub date: String,
    pub period: String,
    pub description: String,
    pub note: String,
    pub is_posted: bool,
    pub account_id: i64,
    pub coa: String,
    pub account_name: String,
    pub account_type: String,
    pub debit: i64,
    pub credit: i64,
    pub amount: i64,
}

