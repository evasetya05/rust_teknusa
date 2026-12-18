use std::collections::HashMap;

use chrono::NaiveDateTime;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use sqlx::Row;

use crate::state::AppState;
use super::pricing::{build_whatsapp_url, compute_hpp, compute_projection, format_rupiah_id, PricingInput};
use super::types::{
    ppn_mode_label, PricingProjectionRow, PricingRuleView, ProductCatalogView,
    ProductRegionPriceSummary, PublicCatalogItem, PublicCatalogView, PublicationRow, RegionView,
    SupplierCatalogGroup, SupplierOption, SupplierPriceView, SupplierProductLinkView,
};

fn dec_to_f64(d: Option<Decimal>) -> f64 {
    d.and_then(|v| v.to_f64()).unwrap_or(0.0)
}

pub(crate) async fn fetch_suppliers(state: &AppState, eid: Option<&str>) -> Vec<SupplierOption> {
    let mut sql = String::from(
        "SELECT id, code, name, COALESCE(phone, '') AS phone, partner_type
         FROM ledger_partner
         WHERE is_active = 1 AND LOWER(partner_type) IN ('vendor', 'supplier', 'both')",
    );
    if eid.is_some() {
        sql.push_str(" AND (entity_id = ? OR entity_id IS NULL)");
    }
    sql.push_str(" ORDER BY name ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| SupplierOption {
            id: r.get("id"),
            code: r.get("code"),
            name: r.get("name"),
            phone: r.get("phone"),
            partner_type: r.get("partner_type"),
        })
        .collect()
}

pub(crate) async fn fetch_products_with_suppliers(
    state: &AppState,
    eid: Option<&str>,
) -> Vec<ProductCatalogView> {
    let mut sql = String::from(
        "SELECT id, entity_id, code, name, COALESCE(description, '') AS description,
                COALESCE(unit, 'Pcs') AS unit, weight_kg, image_path, COALESCE(badge, '') AS badge, is_active
         FROM ledger_product
         WHERE is_active = 1",
    );
    if eid.is_some() {
        sql.push_str(" AND (entity_id = ? OR entity_id IS NULL)");
    }
    sql.push_str(" ORDER BY name ASC, id ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    let prod_rows = q.fetch_all(&state.db).await.unwrap_or_default();
    if prod_rows.is_empty() {
        return Vec::new();
    }

    let prod_ids: Vec<i64> = prod_rows.iter().map(|r| r.get("id")).collect();
    let price_rows = crate::db::pg_query(
        "SELECT sp.id, sp.product_id, sp.supplier_id, p.name AS supplier_name,
                COALESCE(p.phone, '') AS supplier_phone, sp.buy_price, sp.ppn_mode,
                COALESCE(sp.notes, '') AS notes, sp.is_active
         FROM inventory_product_supplier_prices sp
         JOIN ledger_partner p ON p.id = sp.supplier_id
         WHERE sp.product_id = ANY(?)
         ORDER BY sp.is_active DESC, sp.buy_price ASC, sp.id DESC",
    )
    .bind(&prod_ids)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut prices_by_product: HashMap<i64, Vec<SupplierPriceView>> = HashMap::new();
    for pr in price_rows {
        let product_id: i64 = pr.get("product_id");
        let buy_price = dec_to_f64(pr.try_get::<Decimal, _>("buy_price").ok());
        let ppn_mode: String = pr.get("ppn_mode");
        let hpp = compute_hpp(buy_price, &ppn_mode);
        prices_by_product
            .entry(product_id)
            .or_default()
            .push(SupplierPriceView {
                id: pr.get("id"),
                product_id,
                supplier_id: pr.get("supplier_id"),
                supplier_name: pr.get("supplier_name"),
                supplier_phone: pr.get("supplier_phone"),
                buy_price,
                buy_price_rp: buy_price.round() as i64,
                ppn_mode_label: ppn_mode_label(&ppn_mode).to_string(),
                ppn_mode,
                hpp,
                hpp_rp: hpp.round() as i64,
                notes: pr.get("notes"),
                is_active: pr.get("is_active"),
            });
    }

    prod_rows
        .into_iter()
        .map(|r| {
            let id: i64 = r.get("id");
            let weight_kg = dec_to_f64(r.try_get::<Decimal, _>("weight_kg").ok());
            let image_path: Option<String> = r
                .get::<Option<String>, _>("image_path")
                .filter(|s| !s.trim().is_empty());
            let image_url = image_path.as_ref().map(|p| format!("/media/{}", p));
            let supplier_prices = prices_by_product.remove(&id).unwrap_or_default();
            let active = supplier_prices
                .iter()
                .find(|s| s.is_active)
                .or_else(|| supplier_prices.first());

            let (active_supplier_name, active_buy_price, active_ppn_mode, active_ppn_mode_label, active_hpp) =
                if let Some(a) = active {
                    (
                        a.supplier_name.clone(),
                        a.buy_price,
                        a.ppn_mode.clone(),
                        a.ppn_mode_label.clone(),
                        a.hpp,
                    )
                } else {
                    (
                        String::new(),
                        0.0,
                        "non_ppn".to_string(),
                        ppn_mode_label("non_ppn").to_string(),
                        0.0,
                    )
                };

            ProductCatalogView {
                id,
                entity_id: r.get("entity_id"),
                code: r.get("code"),
                name: r.get("name"),
                description: r.get("description"),
                unit: r.get("unit"),
                weight_kg,
                image_path,
                image_url,
                badge: r.get("badge"),
                is_active: r.get("is_active"),
                active_supplier_name,
                active_buy_price,
                active_ppn_mode,
                active_ppn_mode_label,
                active_hpp,
                active_hpp_rp: active_hpp.round() as i64,
                supplier_prices,
                region_prices: Vec::new(),
            }
        })
        .collect()
}

pub(crate) async fn attach_region_prices_to_products(
    state: &AppState,
    products: &mut [ProductCatalogView],
    regions: &[RegionView],
) {
    if products.is_empty() || regions.is_empty() {
        return;
    }
    let mut by_product: HashMap<i64, Vec<ProductRegionPriceSummary>> = HashMap::new();
    for reg in regions {
        let rules = fetch_pricing_rules_for_region(state, reg.id).await;
        let rows = build_projection_rows(products, reg, &rules);
        for row in rows {
            by_product
                .entry(row.product_id)
                .or_default()
                .push(ProductRegionPriceSummary {
                    region_id: reg.id,
                    region_name: reg.name.clone(),
                    final_price_rp: row.final_price_rp,
                    is_double_handling: row.is_double_handling,
                    retailer_final_price_rp: row.retailer_final_price_rp,
                });
        }
    }
    for prod in products.iter_mut() {
        prod.region_prices = by_product.remove(&prod.id).unwrap_or_default();
    }
}

pub(crate) fn build_supplier_catalog_groups(
    suppliers: &[SupplierOption],
    products: &[ProductCatalogView],
) -> Vec<SupplierCatalogGroup> {
    let mut links_by_supplier: HashMap<i64, Vec<SupplierProductLinkView>> = HashMap::new();
    for prod in products {
        for sp in &prod.supplier_prices {
            links_by_supplier
                .entry(sp.supplier_id)
                .or_default()
                .push(SupplierProductLinkView {
                    price_id: sp.id,
                    product_id: prod.id,
                    product_code: prod.code.clone(),
                    product_name: prod.name.clone(),
                    unit: prod.unit.clone(),
                    weight_kg: prod.weight_kg,
                    buy_price_rp: sp.buy_price_rp,
                    ppn_mode: sp.ppn_mode.clone(),
                    ppn_mode_label: sp.ppn_mode_label.clone(),
                    hpp_rp: sp.hpp_rp,
                    notes: sp.notes.clone(),
                    is_active: sp.is_active,
                });
        }
    }
    suppliers
        .iter()
        .map(|s| {
            let mut prods = links_by_supplier.remove(&s.id).unwrap_or_default();
            prods.sort_by(|a, b| a.product_name.cmp(&b.product_name));
            SupplierCatalogGroup {
                id: s.id,
                code: s.code.clone(),
                name: s.name.clone(),
                phone: s.phone.clone(),
                products: prods,
            }
        })
        .collect()
}

pub(crate) async fn fetch_regions(state: &AppState, eid: Option<&str>) -> Vec<RegionView> {
    let mut sql = String::from(
        "SELECT id, entity_id, name, slug, shipping_rate_per_kg, default_handling_fee,
                default_inbound_shipping_fee, default_inbound_handling_fee,
                COALESCE(whatsapp_contact, '') AS whatsapp_contact, is_active
         FROM catalog_regions
         WHERE is_active = 1",
    );
    if eid.is_some() {
        sql.push_str(" AND (entity_id = ? OR entity_id IS NULL)");
    }
    sql.push_str(" ORDER BY name ASC, id ASC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    q.fetch_all(&state.db)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let ship = dec_to_f64(r.try_get::<Decimal, _>("shipping_rate_per_kg").ok());
            let hand = dec_to_f64(r.try_get::<Decimal, _>("default_handling_fee").ok());
            let in_ship = dec_to_f64(r.try_get::<Decimal, _>("default_inbound_shipping_fee").ok());
            let in_hand = dec_to_f64(r.try_get::<Decimal, _>("default_inbound_handling_fee").ok());
            RegionView {
                id: r.get("id"),
                entity_id: r.get("entity_id"),
                name: r.get("name"),
                slug: r.get("slug"),
                shipping_rate_per_kg: ship,
                shipping_rate_rp: ship.round() as i64,
                default_handling_fee: hand,
                default_handling_rp: hand.round() as i64,
                default_inbound_shipping_fee: in_ship,
                default_inbound_shipping_rp: in_ship.round() as i64,
                default_inbound_handling_fee: in_hand,
                default_inbound_handling_rp: in_hand.round() as i64,
                whatsapp_contact: r.get("whatsapp_contact"),
                is_active: r.get("is_active"),
            }
        })
        .collect()
}

pub(crate) async fn fetch_one_region(state: &AppState, region_id: i64) -> Option<RegionView> {
    let r = crate::db::pg_query(
        "SELECT id, entity_id, name, slug, shipping_rate_per_kg, default_handling_fee,
                default_inbound_shipping_fee, default_inbound_handling_fee,
                COALESCE(whatsapp_contact, '') AS whatsapp_contact, is_active
         FROM catalog_regions
         WHERE id = ? LIMIT 1",
    )
    .bind(region_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;

    let ship = dec_to_f64(r.try_get::<Decimal, _>("shipping_rate_per_kg").ok());
    let hand = dec_to_f64(r.try_get::<Decimal, _>("default_handling_fee").ok());
    let in_ship = dec_to_f64(r.try_get::<Decimal, _>("default_inbound_shipping_fee").ok());
    let in_hand = dec_to_f64(r.try_get::<Decimal, _>("default_inbound_handling_fee").ok());
    Some(RegionView {
        id: r.get("id"),
        entity_id: r.get("entity_id"),
        name: r.get("name"),
        slug: r.get("slug"),
        shipping_rate_per_kg: ship,
        shipping_rate_rp: ship.round() as i64,
        default_handling_fee: hand,
        default_handling_rp: hand.round() as i64,
        default_inbound_shipping_fee: in_ship,
        default_inbound_shipping_rp: in_ship.round() as i64,
        default_inbound_handling_fee: in_hand,
        default_inbound_handling_rp: in_hand.round() as i64,
        whatsapp_contact: r.get("whatsapp_contact"),
        is_active: r.get("is_active"),
    })
}

pub(crate) async fn fetch_pricing_rules_for_region(
    state: &AppState,
    region_id: i64,
) -> HashMap<i64, PricingRuleView> {
    let rows = crate::db::pg_query(
        "SELECT id, product_id, region_id, is_double_handling, inbound_shipping_fee,
                inbound_handling_fee, shipping_override_flat, handling_fee_override,
                other_cost, margin_type, margin_value, rounding_multiple,
                apply_pph_final, pph_rate_percent, retailer_margin_type,
                retailer_margin_value, retailer_rounding_multiple, is_active
         FROM catalog_pricing_rules
         WHERE region_id = ?",
    )
    .bind(region_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let mut map = HashMap::new();
    for r in rows {
        let product_id: i64 = r.get("product_id");
        let in_ship = r
            .try_get::<Option<Decimal>, _>("inbound_shipping_fee")
            .ok()
            .flatten()
            .and_then(|d| d.to_f64());
        let in_hand = r
            .try_get::<Option<Decimal>, _>("inbound_handling_fee")
            .ok()
            .flatten()
            .and_then(|d| d.to_f64());
        let ship_ov = r
            .try_get::<Option<Decimal>, _>("shipping_override_flat")
            .ok()
            .flatten()
            .and_then(|d| d.to_f64());
        let hand_ov = r
            .try_get::<Option<Decimal>, _>("handling_fee_override")
            .ok()
            .flatten()
            .and_then(|d| d.to_f64());
        let other_cost = dec_to_f64(r.try_get::<Decimal, _>("other_cost").ok());
        let margin_value = dec_to_f64(r.try_get::<Decimal, _>("margin_value").ok());
        let pph_rate = dec_to_f64(r.try_get::<Decimal, _>("pph_rate_percent").ok());
        let rounding: i32 = r.try_get("rounding_multiple").unwrap_or(1000);
        let ret_margin_type: String = r
            .try_get("retailer_margin_type")
            .unwrap_or_else(|_| "FIXED_RP".to_string());
        let ret_margin_val = dec_to_f64(r.try_get::<Decimal, _>("retailer_margin_value").ok());
        let ret_rounding: i32 = r.try_get("retailer_rounding_multiple").unwrap_or(1000);

        map.insert(
            product_id,
            PricingRuleView {
                id: Some(r.get("id")),
                product_id,
                region_id,
                is_double_handling: r.try_get("is_double_handling").unwrap_or(false),
                inbound_shipping_fee: in_ship,
                inbound_handling_fee: in_hand,
                shipping_override_flat: ship_ov,
                handling_fee_override: hand_ov,
                other_cost,
                margin_type: r.get("margin_type"),
                margin_value,
                rounding_multiple: rounding.max(1) as i64,
                apply_pph_final: r.get("apply_pph_final"),
                pph_rate_percent: if pph_rate > 0.0 { pph_rate } else { 0.5 },
                retailer_margin_type: ret_margin_type,
                retailer_margin_value: ret_margin_val,
                retailer_rounding_multiple: ret_rounding.max(1) as i64,
                is_active: r.get("is_active"),
            },
        );
    }
    map
}

pub(crate) fn build_projection_rows(
    products: &[ProductCatalogView],
    region: &RegionView,
    rules_map: &HashMap<i64, PricingRuleView>,
) -> Vec<PricingProjectionRow> {
    products
        .iter()
        .map(|prod| {
            let rule = rules_map.get(&prod.id).cloned().unwrap_or(PricingRuleView {
                id: None,
                product_id: prod.id,
                region_id: region.id,
                is_double_handling: false,
                inbound_shipping_fee: None,
                inbound_handling_fee: None,
                shipping_override_flat: None,
                handling_fee_override: None,
                other_cost: 0.0,
                margin_type: "PERCENT".to_string(),
                margin_value: 10.0,
                rounding_multiple: 1000,
                apply_pph_final: false,
                pph_rate_percent: 0.5,
                retailer_margin_type: "FIXED_RP".to_string(),
                retailer_margin_value: 0.0,
                retailer_rounding_multiple: 1000,
                is_active: true,
            });

            let out = compute_projection(&PricingInput {
                buy_price: prod.active_buy_price,
                ppn_mode: prod.active_ppn_mode.clone(),
                weight_kg: prod.weight_kg,
                region_shipping_rate_per_kg: region.shipping_rate_per_kg,
                region_default_handling_fee: region.default_handling_fee,
                region_default_inbound_shipping: region.default_inbound_shipping_fee,
                region_default_inbound_handling: region.default_inbound_handling_fee,
                is_double_handling: rule.is_double_handling,
                inbound_shipping_override: rule.inbound_shipping_fee,
                inbound_handling_override: rule.inbound_handling_fee,
                shipping_override_flat: rule.shipping_override_flat,
                handling_fee_override: rule.handling_fee_override,
                other_cost: rule.other_cost,
                margin_type: rule.margin_type.clone(),
                margin_value: rule.margin_value,
                rounding_multiple: rule.rounding_multiple,
                apply_pph_final: rule.apply_pph_final,
                pph_rate_percent: rule.pph_rate_percent,
                retailer_margin_type: rule.retailer_margin_type.clone(),
                retailer_margin_value: rule.retailer_margin_value,
                retailer_rounding_multiple: rule.retailer_rounding_multiple,
            });

            let net_profit_rp = out.net_profit_rp.round() as i64;
            let profit_status = if net_profit_rp <= 0 {
                "danger".to_string()
            } else if out.net_profit_pct < 5.0 {
                "warning".to_string()
            } else {
                "success".to_string()
            };

            PricingProjectionRow {
                product_id: prod.id,
                product_code: prod.code.clone(),
                product_name: prod.name.clone(),
                unit: prod.unit.clone(),
                weight_kg: prod.weight_kg,
                badge: prod.badge.clone(),
                image_url: prod.image_url.clone(),
                supplier_name: prod.active_supplier_name.clone(),
                buy_price_rp: prod.active_buy_price.round() as i64,
                ppn_mode: prod.active_ppn_mode.clone(),
                ppn_mode_label: prod.active_ppn_mode_label.clone(),
                has_active_supplier: !prod.active_supplier_name.is_empty(),
                hpp_rp: out.hpp.round() as i64,
                is_double_handling: rule.is_double_handling,
                inbound_shipping_rp: out.inbound_shipping_cost.round() as i64,
                inbound_handling_rp: out.inbound_handling_cost.round() as i64,
                inbound_total_rp: out.inbound_total.round() as i64,
                warehouse_cost_rp: out.warehouse_cost.round() as i64,
                shipping_cost_rp: out.shipping_cost.round() as i64,
                is_shipping_override: rule.shipping_override_flat.is_some(),
                handling_cost_rp: out.handling_cost.round() as i64,
                is_handling_override: rule.handling_fee_override.is_some(),
                other_cost_rp: out.other_cost.round() as i64,
                outbound_total_rp: out.outbound_total.round() as i64,
                logistics_total_rp: out.logistics_total.round() as i64,
                landed_cost_rp: out.landed_cost.round() as i64,
                margin_type: rule.margin_type.clone(),
                margin_value: rule.margin_value,
                rounding_multiple: rule.rounding_multiple,
                raw_selling_price_rp: out.raw_selling_price.round() as i64,
                final_price_rp: out.final_price,
                apply_pph_final: rule.apply_pph_final,
                pph_rate_percent: rule.pph_rate_percent,
                pph_amount_rp: out.pph_amount.round() as i64,
                net_profit_rp,
                net_profit_pct: out.net_profit_pct,
                net_profit_pct_fmt: format!("{:.2}%", out.net_profit_pct),
                profit_status,
                retailer_margin_type: rule.retailer_margin_type.clone(),
                retailer_margin_value: rule.retailer_margin_value,
                retailer_rounding_multiple: rule.retailer_rounding_multiple,
                retailer_final_price_rp: out.retailer_final_price,
                retailer_profit_rp: out.retailer_profit_rp.round() as i64,
                retailer_profit_pct_fmt: format!("{:.2}%", out.retailer_profit_pct),
                rule,
            }
        })
        .collect()
}

pub(crate) async fn fetch_publications(
    state: &AppState,
    eid: Option<&str>,
) -> Vec<PublicationRow> {
    let mut sql = String::from(
        "SELECT cp.id, cp.region_id, r.name AS region_name, cp.slug, cp.title,
                cp.valid_until_text, COALESCE(cp.whatsapp_contact, '') AS whatsapp_contact,
                cp.is_public, cp.created_at
         FROM catalog_publications cp
         JOIN catalog_regions r ON r.id = cp.region_id
         WHERE 1=1",
    );
    if eid.is_some() {
        sql.push_str(" AND (cp.entity_id = ? OR cp.entity_id IS NULL)");
    }
    sql.push_str(" ORDER BY cp.updated_at DESC, cp.id DESC");

    let mut q = crate::db::pg_query(&sql);
    if let Some(e) = eid {
        q = q.bind(e);
    }
    let rows = q.fetch_all(&state.db).await.unwrap_or_default();
    let mut result = Vec::with_capacity(rows.len());
    for r in rows {
        let id: i64 = r.get("id");
        let dt: NaiveDateTime = r.get("created_at");
        let product_ids: Vec<i64> = crate::db::pg_query_scalar(
            "SELECT product_id FROM catalog_publication_items WHERE publication_id = ? ORDER BY sort_order ASC, id ASC",
        )
        .bind(id)
        .fetch_all(&state.db)
        .await
        .unwrap_or_default();

        result.push(PublicationRow {
            id,
            region_id: r.get("region_id"),
            region_name: r.get("region_name"),
            slug: r.get("slug"),
            title: r.get("title"),
            valid_until_text: r.get("valid_until_text"),
            whatsapp_contact: r.get("whatsapp_contact"),
            is_public: r.get("is_public"),
            item_count: product_ids.len() as i64,
            selected_product_ids: product_ids,
            created_at: dt.format("%d %b %Y").to_string(),
        });
    }
    result
}

/// Builds a strictly sanitized `PublicCatalogView` for a published catalog slug.
/// Only exposes region, validity, WhatsApp contact, and public product card fields
/// (name, unit, badge, image, final price). No supplier/HPP/logistics/tax/margin ever leaves here.
fn build_public_catalog_item(
    prod: &ProductCatalogView,
    proj: &PricingProjectionRow,
) -> PublicCatalogItem {
    let is_call_for_price = proj.buy_price_rp <= 0 || proj.final_price_rp <= 0;
    let (final_price_rp, final_price_fmt, price_per_kg_fmt) = if is_call_for_price {
        (
            0,
            "Konfirmasi Harga (WA/Telp)".to_string(),
            String::new(),
        )
    } else {
        let per_kg = if prod.weight_kg > 1.0 {
            let kg_price = ((proj.final_price_rp as f64) / prod.weight_kg).round() as i64;
            format!("~ {} / kg", format_rupiah_id(kg_price))
        } else {
            String::new()
        };
        (
            proj.final_price_rp,
            format_rupiah_id(proj.final_price_rp),
            per_kg,
        )
    };

    PublicCatalogItem {
        product_id: prod.id,
        name: prod.name.clone(),
        unit: prod.unit.clone(),
        weight_kg: prod.weight_kg,
        badge: prod.badge.clone(),
        image_path: prod.image_path.clone(),
        image_url: prod.image_url.clone(),
        final_price_rp,
        final_price_fmt,
        price_per_kg_fmt,
        is_call_for_price,
    }
}

pub(crate) async fn fetch_public_catalog_by_slug(
    state: &AppState,
    slug: &str,
) -> Option<PublicCatalogView> {
    let pub_row = crate::db::pg_query(
        "SELECT cp.id, cp.entity_id, cp.region_id, cp.slug, cp.title, cp.valid_until_text,
                COALESCE(cp.whatsapp_contact, '') AS pub_wa, cp.is_public,
                COALESCE(e.name, '') AS entity_name, COALESCE(e.phone, '') AS entity_phone,
                e.logo AS entity_logo
         FROM catalog_publications cp
         LEFT JOIN entity_entity e ON e.id = cp.entity_id
         WHERE cp.slug = ? LIMIT 1",
    )
    .bind(slug.trim())
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None)?;

    let pub_id: i64 = pub_row.get("id");
    let entity_id: Option<String> = pub_row.get("entity_id");
    let region_id: i64 = pub_row.get("region_id");
    let region = fetch_one_region(state, region_id).await?;

    let selected_ids: Vec<i64> = crate::db::pg_query_scalar(
        "SELECT product_id FROM catalog_publication_items WHERE publication_id = ? ORDER BY sort_order ASC, id ASC",
    )
    .bind(pub_id)
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let all_products = fetch_products_with_suppliers(state, entity_id.as_deref()).await;
    let rules_map = fetch_pricing_rules_for_region(state, region_id).await;
    let projections = build_projection_rows(&all_products, &region, &rules_map);
    let prod_map: HashMap<i64, &ProductCatalogView> =
        all_products.iter().map(|p| (p.id, p)).collect();
    let proj_map: HashMap<i64, &PricingProjectionRow> =
        projections.iter().map(|p| (p.product_id, p)).collect();

    let items: Vec<PublicCatalogItem> = selected_ids
        .into_iter()
        .filter_map(|pid| {
            let prod = prod_map.get(&pid)?;
            let proj = proj_map.get(&pid)?;
            Some(build_public_catalog_item(prod, proj))
        })
        .collect();

    let pub_wa: String = pub_row.get("pub_wa");
    let entity_phone: String = pub_row.get("entity_phone");
    let whatsapp_contact = if !pub_wa.trim().is_empty() {
        pub_wa
    } else if !region.whatsapp_contact.trim().is_empty() {
        region.whatsapp_contact.clone()
    } else {
        entity_phone
    };

    let title: String = pub_row.get("title");
    let whatsapp_url = build_whatsapp_url(&whatsapp_contact, &title, &region.name);
    let entity_logo_url = pub_row
        .get::<Option<String>, _>("entity_logo")
        .filter(|s| !s.trim().is_empty())
        .map(|l| format!("/media/{}", l));

    Some(PublicCatalogView {
        publication_id: pub_id,
        slug: pub_row.get("slug"),
        title,
        region_name: region.name,
        valid_until_text: pub_row.get("valid_until_text"),
        whatsapp_contact,
        whatsapp_url,
        entity_name: pub_row.get("entity_name"),
        entity_logo_url,
        is_public: pub_row.get("is_public"),
        items,
    })
}

pub(crate) async fn build_ad_hoc_public_catalog(
    state: &AppState,
    eid: Option<&str>,
    region_id: i64,
    title: &str,
    valid_until_text: &str,
    whatsapp_contact_override: &str,
    selected_ids: &[i64],
) -> Option<PublicCatalogView> {
    let region = fetch_one_region(state, region_id).await?;
    let all_products = fetch_products_with_suppliers(state, eid).await;
    let rules_map = fetch_pricing_rules_for_region(state, region_id).await;
    let projections = build_projection_rows(&all_products, &region, &rules_map);

    let prod_map: HashMap<i64, &ProductCatalogView> =
        all_products.iter().map(|p| (p.id, p)).collect();
    let proj_map: HashMap<i64, &PricingProjectionRow> =
        projections.iter().map(|p| (p.product_id, p)).collect();

    let items: Vec<PublicCatalogItem> = selected_ids
        .iter()
        .filter_map(|pid| {
            let prod = prod_map.get(pid)?;
            let proj = proj_map.get(pid)?;
            Some(build_public_catalog_item(prod, proj))
        })
        .collect();

    let (entity_name, entity_phone, entity_logo_url) = if let Some(e) = eid {
        crate::db::pg_query(
            "SELECT name, COALESCE(phone, '') AS phone, logo FROM entity_entity WHERE id = ? LIMIT 1",
        )
        .bind(e)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None)
        .map(|r| {
            let logo = r
                .get::<Option<String>, _>("logo")
                .filter(|s| !s.trim().is_empty())
                .map(|l| format!("/media/{}", l));
            (
                r.get::<String, _>("name"),
                r.get::<String, _>("phone"),
                logo,
            )
        })
        .unwrap_or_default()
    } else {
        (String::new(), String::new(), None)
    };

    let wa = if !whatsapp_contact_override.trim().is_empty() {
        whatsapp_contact_override.trim().to_string()
    } else if !region.whatsapp_contact.trim().is_empty() {
        region.whatsapp_contact.clone()
    } else {
        entity_phone
    };

    let final_title = if title.trim().is_empty() {
        format!("Katalog Harga {}", region.name)
    } else {
        title.trim().to_string()
    };
    let whatsapp_url = build_whatsapp_url(&wa, &final_title, &region.name);

    Some(PublicCatalogView {
        publication_id: 0,
        slug: region.slug.clone(),
        title: final_title,
        region_name: region.name,
        valid_until_text: valid_until_text.trim().to_string(),
        whatsapp_contact: wa,
        whatsapp_url,
        entity_name,
        entity_logo_url,
        is_public: false,
        items,
    })
}

