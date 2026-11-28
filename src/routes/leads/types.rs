use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::models::OptionItem;

pub const LEAD_SOURCE_CHOICES: &[(&str, &str)] = &[
    ("website", "Website"),
    ("whatsapp", "WhatsApp"),
    ("instagram", "Instagram"),
    ("linkedin", "LinkedIn"),
    ("referral", "Referral"),
    ("fb_ads", "FB Ads"),
    ("teknusa", "Teknusa"),
    ("elf", "Self"),
    ("threads", "Threads"),
    ("other", "Other"),
];

pub const PRIORITY_CHOICES: &[(&str, &str)] = &[
    ("hot", "Hot"),
    ("warm", "Warm"),
    ("cold", "Cold"),
];

pub const STATUS_CHOICES: &[(&str, &str)] = &[
    ("new", "New"),
    ("contacted", "Contacted"),
    ("qualified", "Qualified"),
    ("proposal_sent", "Proposal Sent"),
    ("negotiation", "Negotiation"),
    ("won", "Won"),
    ("lost", "Lost"),
];

pub fn status_label(key: &str) -> &'static str {
    STATUS_CHOICES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or("New")
}

pub fn source_label(key: &str) -> &'static str {
    LEAD_SOURCE_CHOICES
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or("Tidak diketahui")
}

#[derive(Clone, Debug, Serialize)]
pub struct LeadView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub entity_name: String,
    pub batch_id: Option<i64>,
    pub batch_name: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub company: String,
    pub account_medsos: String,
    pub lead_source: String,
    pub lead_source_label: String,
    pub assigned_to_id: Option<i32>,
    pub assigned_to_name: String,
    pub priority: String,
    pub priority_label: String,
    pub estimated_value: String,
    pub estimated_value_num: f64,
    pub next_follow_up: String,
    pub follow_up_completed: bool,
    pub follow_up_completed_at: String,
    pub is_follow_up_overdue: bool,
    pub status: String,
    pub status_label: String,
    pub created_at: String,
    pub jumlah_interaksi: i64,
    pub interaksi_terakhir: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct BatchView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub entity_name: String,
    pub name: String,
    pub description: String,
    pub lead_count: i64,
    pub users_count: i64,
    pub allowed_users: Vec<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct InteractionView {
    pub id: i64,
    pub lead_id: i64,
    pub lead_name: String,
    pub note: String,
    pub created_at: String,
}

#[derive(Deserialize)]
pub struct LeadListQuery {
    pub lead_source: Option<String>,
    pub batch_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct LeadCreateQuery {
    pub batch_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct LeadDetailPost {
    #[serde(default)]
    pub batch_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub next_follow_up: String,
    #[serde(default)]
    pub follow_up_completed: Option<String>,
}

#[derive(Deserialize)]
pub struct LeadAssignBatchPost {
    #[serde(default)]
    pub batch_id: String,
}

pub(crate) fn choice_options(items: &[(&str, &str)]) -> Vec<OptionItem> {
    items
        .iter()
        .map(|(k, v)| OptionItem {
            value: k.to_string(),
            label: v.to_string(),
        })
        .collect()
}

pub(crate) fn parse_form_pairs(raw: &[u8]) -> HashMap<String, Vec<String>> {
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

pub(crate) fn first_val(map: &HashMap<String, Vec<String>>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.first())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub(crate) fn opt_str(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

pub(crate) fn non_empty_or(s: &str, default: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        default.to_string()
    } else {
        t.to_string()
    }
}

