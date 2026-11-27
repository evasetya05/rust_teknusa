use std::collections::HashMap;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct LookupRow {
    pub id: i64,
    pub name: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ChannelView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub entity_name: String,
    pub channel_id: Option<i64>,
    pub channel_name: String,
    pub funnel_stage_id: Option<i64>,
    pub funnel_stage_name: String,
    pub kategori_biaya_id: Option<i64>,
    pub kategori_biaya_name: String,
    pub amount: String,
    pub rencana_tanggal_posting: String,
    pub tanggal_posting: String,
    pub is_posted: bool,
    pub jenis_konten: String,
    pub judul: String,
    pub isi_konten: String,
    pub media_file: String,
    pub media_url: String,
    pub is_image: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct LabeledMetric {
    pub label: String,
    pub value: i64,
    pub raw_key: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PerfView {
    pub id: i64,
    pub period: String,
    pub as_of_date: String,
    pub metrics_map: HashMap<String, i64>,
    pub labeled: Vec<LabeledMetric>,
}

#[derive(Deserialize)]
pub struct ChannelFilterQuery {
    #[serde(default)]
    pub entity: String,
    #[serde(default)]
    pub channel: String,
}

#[derive(Deserialize)]
pub struct IdeGenerateForm {
    #[serde(default)]
    pub kirim_telegram: Option<String>,
}

pub fn is_image_filename(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
        || lower.ends_with(".svg")
}

pub fn metric_fields_for_platform(platform_raw: &str) -> Vec<&'static str> {
    match platform_raw.to_lowercase().as_str() {
        "ig" | "instagram" => vec![
            "views",
            "view_f",
            "view_nf",
            "account_reached",
            "interaction",
            "profile",
        ],
        "threads" => vec!["impressions", "likes", "replies", "reposts"],
        "linkedin" => vec!["impressions", "reactions", "comments", "shares"],
        "linkedin_newsletter" | "linkedin newsletter" => vec![
            "impressions",
            "member_reached",
            "profile_activity",
            "views",
            "social_engagement",
        ],
        "linkedin_company" | "linkedin company" => vec![
            "impressions",
            "member_reached",
            "engagement",
            "clicks",
            "reactions",
            "comments",
            "repost",
        ],
        "tiktok" => vec!["views", "hearts", "comments", "shares"],
        "blog" | "blog post" => vec!["views", "comments", "clicks"],
        _ => vec![
            "views",
            "impressions",
            "likes",
            "reactions",
            "comments",
            "shares",
        ],
    }
}

pub fn metric_label(platform_raw: &str, key: &str) -> String {
    let p = platform_raw.to_lowercase();
    let lbl = match (p.as_str(), key) {
        ("ig" | "instagram", "view" | "views") => "View",
        ("ig" | "instagram", "view_f") => "View Followers",
        ("ig" | "instagram", "view_nf") => "View Non-Followers",
        ("ig" | "instagram", "account_reached") => "Account Reached",
        ("ig" | "instagram", "interaction") => "Interaction",
        ("ig" | "instagram", "profile") => "Profile Activity",
        ("threads", "impressions") => "Views",
        ("threads", "likes") => "Likes",
        ("threads", "replies") => "Replies",
        ("threads", "reposts") => "Reposts",
        ("linkedin", "impressions") => "Impressions",
        ("linkedin", "reactions") => "Reactions",
        ("linkedin", "comments") => "Comments",
        ("linkedin", "shares") => "Shares",
        ("linkedin_newsletter" | "linkedin newsletter", "impressions") => "Impressions",
        ("linkedin_newsletter" | "linkedin newsletter", "member_reached") => "Members Reached",
        ("linkedin_newsletter" | "linkedin newsletter", "profile_activity") => "Profile Activity",
        ("linkedin_newsletter" | "linkedin newsletter", "views") => "Views",
        ("linkedin_newsletter" | "linkedin newsletter", "social_engagement") => "Social Engagement",
        ("linkedin_company" | "linkedin company", "impressions") => "Impressions",
        ("linkedin_company" | "linkedin company", "member_reached") => "Members Reached",
        ("linkedin_company" | "linkedin company", "engagement") => "Engagement",
        ("linkedin_company" | "linkedin company", "clicks") => "Clicks",
        ("linkedin_company" | "linkedin company", "reactions") => "Reactions",
        ("linkedin_company" | "linkedin company", "comments") => "Comments",
        ("linkedin_company" | "linkedin company", "repost") => "Repost",
        ("tiktok", "views") => "Views",
        ("tiktok", "hearts") => "Hearts",
        ("tiktok", "comments") => "Comments",
        ("tiktok", "shares") => "Shares",
        ("blog" | "blog post", "views") => "Views",
        ("blog" | "blog post", "comments") => "Comments",
        ("blog" | "blog post", "clicks") => "Clicks",
        _ => key,
    };
    lbl.to_string()
}

pub fn format_labeled_metrics(
    platform: &str,
    json_str: &str,
) -> (HashMap<String, i64>, Vec<LabeledMetric>) {
    let mut map: HashMap<String, i64> = HashMap::new();
    if let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(json_str)
    {
        for (k, v) in obj {
            if let Some(num) = v.as_i64() {
                map.insert(k, num);
            }
        }
    }
    let order = [
        "impressions",
        "views",
        "likes",
        "reactions",
        "hearts",
        "comments",
        "shares",
        "clicks",
        "replies",
        "reposts",
    ];
    let mut labeled: Vec<LabeledMetric> = map
        .iter()
        .map(|(k, v)| LabeledMetric {
            label: metric_label(platform, k),
            value: *v,
            raw_key: k.clone(),
        })
        .collect();
    labeled.sort_by_key(|m| {
        order
            .iter()
            .position(|&x| x == m.raw_key)
            .unwrap_or(order.len())
    });
    (map, labeled)
}

pub(crate) fn opt_i64_str(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok()
}

pub(crate) fn parse_dt_opt(raw: &str) -> Option<NaiveDateTime> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S"))
        .or_else(|_| {
            chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d")
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap())
        })
        .ok()
}

pub(crate) fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
