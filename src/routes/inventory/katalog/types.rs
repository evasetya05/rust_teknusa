use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct SupplierOption {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub partner_type: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct SupplierPriceView {
    pub id: i64,
    pub product_id: i64,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub supplier_phone: String,
    pub buy_price: f64,
    pub buy_price_rp: i64,
    pub ppn_mode: String,
    pub ppn_mode_label: String,
    pub hpp: f64,
    pub hpp_rp: i64,
    pub notes: String,
    pub is_active: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProductRegionPriceSummary {
    pub region_id: i64,
    pub region_name: String,
    pub final_price_rp: i64,
    pub is_double_handling: bool,
    pub retailer_final_price_rp: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct SupplierProductLinkView {
    pub price_id: i64,
    pub product_id: i64,
    pub product_code: String,
    pub product_name: String,
    pub unit: String,
    pub weight_kg: f64,
    pub buy_price_rp: i64,
    pub ppn_mode: String,
    pub ppn_mode_label: String,
    pub hpp_rp: i64,
    pub notes: String,
    pub is_active: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct SupplierCatalogGroup {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub phone: String,
    pub products: Vec<SupplierProductLinkView>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProductCatalogView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub code: String,
    pub name: String,
    pub description: String,
    pub unit: String,
    pub weight_kg: f64,
    pub image_path: Option<String>,
    pub image_url: Option<String>,
    pub badge: String,
    pub is_active: bool,
    pub active_supplier_name: String,
    pub active_buy_price: f64,
    pub active_ppn_mode: String,
    pub active_ppn_mode_label: String,
    pub active_hpp: f64,
    pub active_hpp_rp: i64,
    pub supplier_prices: Vec<SupplierPriceView>,
    pub region_prices: Vec<ProductRegionPriceSummary>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RegionView {
    pub id: i64,
    pub entity_id: Option<String>,
    pub name: String,
    pub slug: String,
    pub shipping_rate_per_kg: f64,
    pub shipping_rate_rp: i64,
    pub default_handling_fee: f64,
    pub default_handling_rp: i64,
    pub default_inbound_shipping_fee: f64,
    pub default_inbound_shipping_rp: i64,
    pub default_inbound_handling_fee: f64,
    pub default_inbound_handling_rp: i64,
    pub whatsapp_contact: String,
    pub is_active: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PricingRuleView {
    pub id: Option<i64>,
    pub product_id: i64,
    pub region_id: i64,
    pub is_double_handling: bool,
    pub inbound_shipping_fee: Option<f64>,
    pub inbound_handling_fee: Option<f64>,
    pub shipping_override_flat: Option<f64>,
    pub handling_fee_override: Option<f64>,
    pub other_cost: f64,
    pub margin_type: String,
    pub margin_value: f64,
    pub rounding_multiple: i64,
    pub apply_pph_final: bool,
    pub pph_rate_percent: f64,
    pub retailer_margin_type: String,
    pub retailer_margin_value: f64,
    pub retailer_rounding_multiple: i64,
    pub is_active: bool,
}

/// Internal Admin projection row (contains confidential HPP, supplier, logistics, tax & margin).
/// NEVER passed to public web templates or PDF generator.
#[derive(Clone, Debug, Serialize)]
pub struct PricingProjectionRow {
    pub product_id: i64,
    pub product_code: String,
    pub product_name: String,
    pub unit: String,
    pub weight_kg: f64,
    pub badge: String,
    pub image_url: Option<String>,
    pub supplier_name: String,
    pub buy_price_rp: i64,
    pub ppn_mode: String,
    pub ppn_mode_label: String,
    pub has_active_supplier: bool,
    pub hpp_rp: i64,
    pub is_double_handling: bool,
    pub inbound_shipping_rp: i64,
    pub inbound_handling_rp: i64,
    pub inbound_total_rp: i64,
    pub warehouse_cost_rp: i64,
    pub shipping_cost_rp: i64,
    pub is_shipping_override: bool,
    pub handling_cost_rp: i64,
    pub is_handling_override: bool,
    pub other_cost_rp: i64,
    pub outbound_total_rp: i64,
    pub logistics_total_rp: i64,
    pub landed_cost_rp: i64,
    pub margin_type: String,
    pub margin_value: f64,
    pub rounding_multiple: i64,
    pub raw_selling_price_rp: i64,
    pub final_price_rp: i64,
    pub apply_pph_final: bool,
    pub pph_rate_percent: f64,
    pub pph_amount_rp: i64,
    pub net_profit_rp: i64,
    pub net_profit_pct: f64,
    pub net_profit_pct_fmt: String,
    pub profit_status: String,
    pub retailer_margin_type: String,
    pub retailer_margin_value: f64,
    pub retailer_rounding_multiple: i64,
    pub retailer_final_price_rp: i64,
    pub retailer_profit_rp: i64,
    pub retailer_profit_pct_fmt: String,
    pub rule: PricingRuleView,
}

/// Publicly safe product card item for external catalog web & PDF.
/// Strictly omits supplier, warehouse, HPP, shipping, handling, tax, and margin.
#[derive(Clone, Debug, Serialize)]
pub struct PublicCatalogItem {
    pub product_id: i64,
    pub name: String,
    pub unit: String,
    pub weight_kg: f64,
    pub badge: String,
    pub image_path: Option<String>,
    pub image_url: Option<String>,
    pub final_price_rp: i64,
    pub final_price_fmt: String,
    pub price_per_kg_fmt: String,
    pub is_call_for_price: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PublicCatalogView {
    pub publication_id: i64,
    pub slug: String,
    pub title: String,
    pub region_name: String,
    pub valid_until_text: String,
    pub whatsapp_contact: String,
    pub whatsapp_url: String,
    pub entity_name: String,
    pub entity_logo_url: Option<String>,
    pub is_public: bool,
    pub items: Vec<PublicCatalogItem>,
}

#[derive(Clone, Debug, Serialize)]
pub struct PublicationRow {
    pub id: i64,
    pub region_id: i64,
    pub region_name: String,
    pub slug: String,
    pub title: String,
    pub valid_until_text: String,
    pub whatsapp_contact: String,
    pub is_public: bool,
    pub item_count: i64,
    pub selected_product_ids: Vec<i64>,
    pub created_at: String,
}

#[derive(Deserialize)]
pub struct PricingPageQuery {
    pub region_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct GeneratorPageQuery {
    pub region_id: Option<i64>,
    pub edit_id: Option<i64>,
}

#[derive(Deserialize)]
pub struct RegionForm {
    pub name: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub shipping_rate_per_kg: String,
    #[serde(default)]
    pub default_handling_fee: String,
    #[serde(default)]
    pub default_inbound_shipping_fee: String,
    #[serde(default)]
    pub default_inbound_handling_fee: String,
    #[serde(default)]
    pub whatsapp_contact: String,
}

#[derive(Deserialize)]
pub struct SupplierCreateForm {
    pub name: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub address: String,
}

#[derive(Deserialize)]
pub struct SupplierPriceForm {
    pub supplier_id: String,
    pub buy_price: String,
    #[serde(default)]
    pub ppn_mode: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub set_active: Option<String>,
}

#[derive(Deserialize)]
pub struct SupplierPriceEditForm {
    pub buy_price: String,
    #[serde(default)]
    pub ppn_mode: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub set_active: Option<String>,
}

#[derive(Deserialize)]
pub struct SupplierLinkProductForm {
    pub product_id: String,
    pub buy_price: String,
    #[serde(default)]
    pub ppn_mode: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub set_active: Option<String>,
}

#[derive(Deserialize)]
pub struct PricingRuleForm {
    pub product_id: String,
    pub region_id: String,
    #[serde(default)]
    pub is_double_handling: Option<String>,
    #[serde(default)]
    pub inbound_shipping_fee: String,
    #[serde(default)]
    pub inbound_handling_fee: String,
    #[serde(default)]
    pub shipping_override_flat: String,
    #[serde(default)]
    pub handling_fee_override: String,
    #[serde(default)]
    pub other_cost: String,
    #[serde(default)]
    pub margin_type: String,
    #[serde(default)]
    pub margin_value: String,
    #[serde(default)]
    pub rounding_multiple: String,
    #[serde(default)]
    pub apply_pph_final: Option<String>,
    #[serde(default)]
    pub pph_rate_percent: String,
    #[serde(default)]
    pub retailer_margin_type: String,
    #[serde(default)]
    pub retailer_margin_value: String,
    #[serde(default)]
    pub retailer_rounding_multiple: String,
}

pub(crate) fn parse_multi_form(raw: &[u8]) -> HashMap<String, Vec<String>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for pair in String::from_utf8_lossy(raw).split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let kd = urlencoding::decode(&k.replace('+', " "))
            .unwrap_or_else(|_| k.into())
            .into_owned();
        let vd = urlencoding::decode(&v.replace('+', " "))
            .unwrap_or_else(|_| v.into())
            .into_owned();
        map.entry(kd).or_default().push(vd);
    }
    map
}

pub(crate) fn first_val(map: &HashMap<String, Vec<String>>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.first())
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub(crate) fn parse_opt_f64(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().replace(',', ".");
    if cleaned.is_empty() {
        return None;
    }
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

pub(crate) fn parse_f64_or(raw: &str, default: f64) -> f64 {
    parse_opt_f64(raw).unwrap_or(default)
}

pub(crate) fn ppn_mode_label(mode: &str) -> &'static str {
    match mode {
        "include_ppn" => "Include PPN 11%",
        "exclude_ppn" => "Exclude PPN 11% (+11% ke HPP)",
        _ => "Non-PPN / Nett",
    }
}

