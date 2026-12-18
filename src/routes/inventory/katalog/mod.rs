pub mod pdf;
pub mod pricing;
pub mod repository;
pub mod types;

use axum::extract::{Multipart, Path as AxumPath, Query, RawForm, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::Form;
use rust_decimal::Decimal;
use sqlx::Row;
use tera::Context;

use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use pdf::{compress_and_save_product_image, generate_catalog_pdf};
use pricing::slugify;
use repository::{
    attach_region_prices_to_products, build_ad_hoc_public_catalog, build_projection_rows,
    build_supplier_catalog_groups, fetch_one_region, fetch_pricing_rules_for_region,
    fetch_products_with_suppliers, fetch_public_catalog_by_slug, fetch_publications, fetch_regions,
    fetch_suppliers,
};
use types::{
    first_val, parse_f64_or, parse_multi_form, parse_opt_f64, GeneratorPageQuery, PricingPageQuery,
    PricingRuleForm, RegionForm, SupplierCreateForm, SupplierLinkProductForm,
    SupplierPriceEditForm, SupplierPriceForm,
};

fn f64_to_dec(val: f64) -> Decimal {
    Decimal::from_f64_retain(val).unwrap_or_default()
}

fn session_username(session: &SessionContext) -> Option<String> {
    session.user.as_ref().map(|u| u.username.clone())
}

#[allow(clippy::too_many_arguments)]
async fn log_supplier_price_history(
    state: &AppState,
    entity_id: Option<&str>,
    supplier_price_id: Option<i64>,
    product_id: i64,
    supplier_id: i64,
    action: &str,
    old_buy_price: Option<Decimal>,
    new_buy_price: Option<Decimal>,
    old_ppn_mode: Option<&str>,
    new_ppn_mode: Option<&str>,
    old_notes: Option<&str>,
    new_notes: Option<&str>,
    changed_by: Option<&str>,
) {
    let _ = crate::db::pg_query(
        "INSERT INTO inventory_supplier_price_history
         (entity_id, supplier_price_id, product_id, supplier_id, action,
          old_buy_price, new_buy_price, old_ppn_mode, new_ppn_mode,
          old_notes, new_notes, changed_by, changed_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP)",
    )
    .bind(entity_id)
    .bind(supplier_price_id)
    .bind(product_id)
    .bind(supplier_id)
    .bind(action)
    .bind(old_buy_price)
    .bind(new_buy_price)
    .bind(old_ppn_mode)
    .bind(new_ppn_mode)
    .bind(old_notes)
    .bind(new_notes)
    .bind(changed_by)
    .execute(&state.db)
    .await;
}

// =========================================================================
// 1. INTERNAL ADMIN: PROYEKSI HARGA & SIMULASI MARGIN PER WILAYAH
// =========================================================================

pub async fn pricing_dashboard(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<PricingPageQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let regions = fetch_regions(&state, eid.as_deref()).await;
    let selected_region = q
        .region_id
        .and_then(|rid| regions.iter().find(|r| r.id == rid).cloned())
        .or_else(|| regions.first().cloned());

    let products = fetch_products_with_suppliers(&state, eid.as_deref()).await;
    let projections = if let Some(ref reg) = selected_region {
        let rules = fetch_pricing_rules_for_region(&state, reg.id).await;
        build_projection_rows(&products, reg, &rules)
    } else {
        Vec::new()
    };

    let mut ctx = Context::new();
    ctx.insert("regions", &regions);
    ctx.insert("selected_region", &selected_region);
    ctx.insert("projections", &projections);
    render_page(&state, &session, "inventory/katalog/admin_pricing.html", ctx)
}

pub async fn pricing_rule_save_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<PricingRuleForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let Ok(product_id) = form.product_id.trim().parse::<i64>() else {
        session.push_flash("error", "Produk tidak valid.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/");
    };
    let Ok(region_id) = form.region_id.trim().parse::<i64>() else {
        session.push_flash("error", "Wilayah tidak valid.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/");
    };

    let is_double_handling = form
        .is_double_handling
        .as_deref()
        .map(|v| v == "1" || v == "on" || v == "true")
        .unwrap_or(false);
    let inbound_shipping = parse_opt_f64(&form.inbound_shipping_fee).map(|v| f64_to_dec(v.max(0.0)));
    let inbound_handling = parse_opt_f64(&form.inbound_handling_fee).map(|v| f64_to_dec(v.max(0.0)));
    let shipping_override = parse_opt_f64(&form.shipping_override_flat).map(f64_to_dec);
    let handling_override = parse_opt_f64(&form.handling_fee_override).map(f64_to_dec);
    let other_cost = f64_to_dec(parse_f64_or(&form.other_cost, 0.0).max(0.0));
    let margin_type = if form.margin_type.trim().eq_ignore_ascii_case("FIXED_RP") {
        "FIXED_RP"
    } else {
        "PERCENT"
    };
    let margin_value = f64_to_dec(parse_f64_or(&form.margin_value, 0.0));
    let rounding_multiple = form
        .rounding_multiple
        .trim()
        .parse::<i32>()
        .unwrap_or(1000)
        .max(1);
    let apply_pph_final = form
        .apply_pph_final
        .as_deref()
        .map(|v| v == "1" || v == "on" || v == "true")
        .unwrap_or(false);
    let pph_rate = f64_to_dec(parse_f64_or(&form.pph_rate_percent, 0.5).max(0.0));
    let retailer_margin_type = if form.retailer_margin_type.trim().eq_ignore_ascii_case("PERCENT") {
        "PERCENT"
    } else {
        "FIXED_RP"
    };
    let retailer_margin_value = f64_to_dec(parse_f64_or(&form.retailer_margin_value, 0.0).max(0.0));
    let retailer_rounding_multiple = form
        .retailer_rounding_multiple
        .trim()
        .parse::<i32>()
        .unwrap_or(1000)
        .max(1);

    let res = crate::db::pg_query(
        "INSERT INTO catalog_pricing_rules
         (entity_id, product_id, region_id, is_double_handling, inbound_shipping_fee,
          inbound_handling_fee, shipping_override_flat, handling_fee_override,
          other_cost, margin_type, margin_value, rounding_multiple, apply_pph_final,
          pph_rate_percent, retailer_margin_type, retailer_margin_value,
          retailer_rounding_multiple, is_active, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1, CURRENT_TIMESTAMP)
         ON CONFLICT (product_id, region_id) DO UPDATE SET
           is_double_handling = EXCLUDED.is_double_handling,
           inbound_shipping_fee = EXCLUDED.inbound_shipping_fee,
           inbound_handling_fee = EXCLUDED.inbound_handling_fee,
           shipping_override_flat = EXCLUDED.shipping_override_flat,
           handling_fee_override = EXCLUDED.handling_fee_override,
           other_cost = EXCLUDED.other_cost,
           margin_type = EXCLUDED.margin_type,
           margin_value = EXCLUDED.margin_value,
           rounding_multiple = EXCLUDED.rounding_multiple,
           apply_pph_final = EXCLUDED.apply_pph_final,
           pph_rate_percent = EXCLUDED.pph_rate_percent,
           retailer_margin_type = EXCLUDED.retailer_margin_type,
           retailer_margin_value = EXCLUDED.retailer_margin_value,
           retailer_rounding_multiple = EXCLUDED.retailer_rounding_multiple,
           updated_at = CURRENT_TIMESTAMP",
    )
    .bind(eid)
    .bind(product_id)
    .bind(region_id)
    .bind(is_double_handling)
    .bind(inbound_shipping)
    .bind(inbound_handling)
    .bind(shipping_override)
    .bind(handling_override)
    .bind(other_cost)
    .bind(margin_type)
    .bind(margin_value)
    .bind(rounding_multiple)
    .bind(apply_pph_final)
    .bind(pph_rate)
    .bind(retailer_margin_type)
    .bind(retailer_margin_value)
    .bind(retailer_rounding_multiple)
    .execute(&state.db)
    .await;

    match res {
        Ok(_) => session.push_flash("success", "Aturan proyeksi harga berhasil disimpan."),
        Err(e) => session.push_flash("error", format!("Gagal menyimpan aturan harga: {}", e)),
    }

    redirect_with_session(
        &state,
        &session.payload,
        &format!("/inventory/katalog/?region_id={}", region_id),
    )
}

// =========================================================================
// 2. INTERNAL ADMIN: PRODUK KATALOG (FOTO TERKOMPRESI, BERAT, BADGE) & MULTI-SUPPLIER
// =========================================================================

pub async fn products_list(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let mut products = fetch_products_with_suppliers(&state, eid.as_deref()).await;
    let suppliers = fetch_suppliers(&state, eid.as_deref()).await;
    let regions = fetch_regions(&state, eid.as_deref()).await;
    attach_region_prices_to_products(&state, &mut products, &regions).await;
    let supplier_groups = build_supplier_catalog_groups(&suppliers, &products);

    let mut ctx = Context::new();
    ctx.insert("products", &products);
    ctx.insert("suppliers", &suppliers);
    ctx.insert("supplier_groups", &supplier_groups);
    ctx.insert("regions", &regions);
    render_page(&state, &session, "inventory/katalog/admin_products.html", ctx)
}

struct ParsedProductMultipart {
    code: String,
    name: String,
    unit: String,
    weight_kg: f64,
    badge: String,
    description: String,
    image_path: Option<String>,
    image_error: Option<String>,
    supplier_id: Option<i64>,
    buy_price: Option<f64>,
    ppn_mode: String,
    supplier_notes: String,
}

async fn parse_product_multipart(
    state: &AppState,
    mut multipart: Multipart,
) -> ParsedProductMultipart {
    let mut out = ParsedProductMultipart {
        code: String::new(),
        name: String::new(),
        unit: "Pcs".to_string(),
        weight_kg: 1.0,
        badge: String::new(),
        description: String::new(),
        image_path: None,
        image_error: None,
        supplier_id: None,
        buy_price: None,
        ppn_mode: "non_ppn".to_string(),
        supplier_notes: String::new(),
    };

    while let Ok(Some(field)) = multipart.next_field().await {
        let field_name = field.name().unwrap_or("").to_string();
        if field_name == "image" {
            let fname = field.file_name().unwrap_or("").to_string();
            if !fname.is_empty() {
                if let Ok(bytes) = field.bytes().await {
                    if !bytes.is_empty() {
                        match compress_and_save_product_image(&state.config.media_root, &bytes) {
                            Ok(rel) => out.image_path = Some(rel),
                            Err(e) => {
                                out.image_error = Some(format!(
                                    "Gagal memproses gambar (pastikan JPEG/PNG/WebP): {}",
                                    e
                                ))
                            }
                        }
                    }
                }
            }
        } else if let Ok(text) = field.text().await {
            let val = text.trim().to_string();
            match field_name.as_str() {
                "code" => out.code = val,
                "name" => out.name = val,
                "unit" if !val.is_empty() => out.unit = val,
                "weight_kg" => out.weight_kg = parse_f64_or(&val, 1.0).max(0.001),
                "badge" => out.badge = val,
                "description" => out.description = val,
                "supplier_id" => out.supplier_id = val.parse::<i64>().ok().filter(|v| *v > 0),
                "buy_price" => out.buy_price = parse_opt_f64(&val),
                "ppn_mode" if !val.is_empty() => out.ppn_mode = val,
                "supplier_notes" => out.supplier_notes = val,
                _ => {}
            }
        }
    }
    out
}

pub async fn product_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    multipart: Multipart,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let parsed = parse_product_multipart(&state, multipart).await;
    if parsed.name.is_empty() {
        session.push_flash("error", "Nama produk wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    }
    if let Some(img_err) = parsed.image_error {
        session.push_flash("error", img_err);
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    }

    let code = if parsed.code.is_empty() {
        format!(
            "PRD-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..6].to_uppercase()
        )
    } else {
        parsed.code
    };
    let badge_opt = if parsed.badge.is_empty() {
        None
    } else {
        Some(parsed.badge)
    };

    let res = crate::db::pg_query(
        "INSERT INTO ledger_product
         (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
         VALUES (?, 'goods', ?, ?, ?, ?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
         RETURNING id",
    )
    .bind(&eid)
    .bind(&code)
    .bind(&parsed.name)
    .bind(&parsed.description)
    .bind(&parsed.unit)
    .bind(f64_to_dec(parsed.weight_kg))
    .bind(&parsed.image_path)
    .bind(&badge_opt)
    .fetch_one(&state.db)
    .await;

    match res {
        Ok(ok) => {
            let prod_id: i64 = ok.get("id");
            if let (Some(sup_id), Some(buy_p)) = (parsed.supplier_id, parsed.buy_price) {
                let buy_dec = f64_to_dec(buy_p.max(0.0));
                if let Ok(sp_row) = crate::db::pg_query(
                    "INSERT INTO inventory_product_supplier_prices
                     (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
                     VALUES (?, ?, ?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
                     RETURNING id",
                )
                .bind(&eid)
                .bind(prod_id)
                .bind(sup_id)
                .bind(buy_dec)
                .bind(&parsed.ppn_mode)
                .bind(&parsed.supplier_notes)
                .fetch_one(&state.db)
                .await
                {
                    let sp_id: i64 = sp_row.get("id");
                    let actor = session_username(&session);
                    log_supplier_price_history(
                        &state,
                        eid.as_deref(),
                        Some(sp_id),
                        prod_id,
                        sup_id,
                        "create",
                        None,
                        Some(buy_dec),
                        None,
                        Some(&parsed.ppn_mode),
                        None,
                        Some(&parsed.supplier_notes),
                        actor.as_deref(),
                    )
                    .await;
                }
            }
            session.push_flash("success", "Produk berhasil ditambahkan.");
        }
        Err(e) => session.push_flash("error", format!("Gagal menyimpan produk: {}", e)),
    }

    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn product_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    multipart: Multipart,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let parsed = parse_product_multipart(&state, multipart).await;
    if parsed.name.is_empty() {
        session.push_flash("error", "Nama produk wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    }
    if let Some(img_err) = parsed.image_error {
        session.push_flash("error", img_err);
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    }

    let badge_opt = if parsed.badge.is_empty() {
        None
    } else {
        Some(parsed.badge)
    };

    let res = if let Some(new_img) = parsed.image_path {
        crate::db::pg_query(
            "UPDATE ledger_product
             SET code = COALESCE(NULLIF(?, ''), code), name = ?, description = ?, unit = ?,
                 weight_kg = ?, image_path = ?, badge = ?, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(&parsed.code)
        .bind(&parsed.name)
        .bind(&parsed.description)
        .bind(&parsed.unit)
        .bind(f64_to_dec(parsed.weight_kg))
        .bind(&new_img)
        .bind(&badge_opt)
        .bind(pk)
        .execute(&state.db)
        .await
    } else {
        crate::db::pg_query(
            "UPDATE ledger_product
             SET code = COALESCE(NULLIF(?, ''), code), name = ?, description = ?, unit = ?,
                 weight_kg = ?, badge = ?, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(&parsed.code)
        .bind(&parsed.name)
        .bind(&parsed.description)
        .bind(&parsed.unit)
        .bind(f64_to_dec(parsed.weight_kg))
        .bind(&badge_opt)
        .bind(pk)
        .execute(&state.db)
        .await
    };

    match res {
        Ok(_) => session.push_flash("success", "Data produk berhasil diperbarui."),
        Err(e) => session.push_flash("error", format!("Gagal memperbarui produk: {}", e)),
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn product_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    // Soft-deactivate so existing Ledger journal items remain intact
    let _ = crate::db::pg_query(
        "UPDATE ledger_product SET is_active = 0, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(pk)
    .execute(&state.db)
    .await;
    session.push_flash("success", "Produk dinonaktifkan dari katalog.");
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn supplier_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<SupplierCreateForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let name = form.name.trim();
    if name.is_empty() {
        session.push_flash("error", "Nama supplier wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    }
    let code = if form.code.trim().is_empty() {
        format!(
            "SUP-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..5].to_uppercase()
        )
    } else {
        form.code.trim().to_string()
    };

    let res = crate::db::pg_query(
        "INSERT INTO ledger_partner (entity_id, partner_type, code, name, phone, address, is_active, created_at, updated_at)
         VALUES (?, 'vendor', ?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
    )
    .bind(&eid)
    .bind(&code)
    .bind(name)
    .bind(form.phone.trim())
    .bind(form.address.trim())
    .execute(&state.db)
    .await;

    match res {
        Ok(_) => session.push_flash("success", format!("Supplier '{}' berhasil ditambahkan.", name)),
        Err(e) => session.push_flash("error", format!("Gagal menambah supplier: {}", e)),
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn supplier_link_product_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(supplier_id): AxumPath<i64>,
    Form(form): Form<SupplierLinkProductForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let Ok(product_id) = form.product_id.trim().parse::<i64>() else {
        session.push_flash("error", "Pilih produk terlebih dahulu.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/#tab-suppliers");
    };
    let forwarded = SupplierPriceForm {
        supplier_id: supplier_id.to_string(),
        buy_price: form.buy_price,
        ppn_mode: form.ppn_mode,
        notes: form.notes,
        set_active: form.set_active,
    };
    supplier_price_add_post(State(state), session, AxumPath(product_id), Form(forwarded)).await
}

pub async fn supplier_price_add_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(product_id): AxumPath<i64>,
    Form(form): Form<SupplierPriceForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let Ok(supplier_id) = form.supplier_id.trim().parse::<i64>() else {
        session.push_flash("error", "Pilih supplier terlebih dahulu.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    };
    let buy_price = parse_f64_or(&form.buy_price, 0.0).max(0.0);
    let ppn_mode = match form.ppn_mode.trim() {
        "include_ppn" => "include_ppn",
        "exclude_ppn" => "exclude_ppn",
        _ => "non_ppn",
    };
    let set_active = form
        .set_active
        .as_deref()
        .map(|v| v == "1" || v == "on" || v == "true")
        .unwrap_or(false);

    let existing_active: i64 = crate::db::pg_query_scalar(
        "SELECT COUNT(*) FROM inventory_product_supplier_prices WHERE product_id = ? AND is_active = 1",
    )
    .bind(product_id)
    .fetch_one(&state.db)
    .await
    .unwrap_or(0);

    let existing_same = crate::db::pg_query(
        "SELECT id, entity_id, buy_price, ppn_mode, COALESCE(notes, '') AS notes, is_active
         FROM inventory_product_supplier_prices
         WHERE product_id = ? AND supplier_id = ?
         ORDER BY is_active DESC, id DESC
         LIMIT 1",
    )
    .bind(product_id)
    .bind(supplier_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let buy_dec = f64_to_dec(buy_price);
    let notes_trimmed = form.notes.trim();
    let actor = session_username(&session);

    if let Some(ex) = existing_same {
        let sp_id: i64 = ex.get("id");
        let ex_eid: Option<String> = ex.get("entity_id");
        let old_buy: Decimal = ex.get("buy_price");
        let old_ppn: String = ex.get("ppn_mode");
        let old_notes: String = ex.get("notes");
        let was_active: bool = ex.get("is_active");
        let should_activate = set_active || was_active || existing_active == 0;

        if should_activate {
            let _ = crate::db::pg_query(
                "UPDATE inventory_product_supplier_prices SET is_active = 0 WHERE product_id = ? AND id <> ?",
            )
            .bind(product_id)
            .bind(sp_id)
            .execute(&state.db)
            .await;
        }

        let res = crate::db::pg_query(
            "UPDATE inventory_product_supplier_prices
             SET buy_price = ?, ppn_mode = ?, notes = ?, is_active = ?, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(buy_dec)
        .bind(ppn_mode)
        .bind(notes_trimmed)
        .bind(should_activate)
        .bind(sp_id)
        .execute(&state.db)
        .await;

        match res {
            Ok(_) => {
                log_supplier_price_history(
                    &state,
                    ex_eid.as_deref().or(eid.as_deref()),
                    Some(sp_id),
                    product_id,
                    supplier_id,
                    "update",
                    Some(old_buy),
                    Some(buy_dec),
                    Some(&old_ppn),
                    Some(ppn_mode),
                    Some(&old_notes),
                    Some(notes_trimmed),
                    actor.as_deref(),
                )
                .await;
                session.push_flash(
                    "success",
                    "Harga supplier sudah ada dan berhasil diperbarui (riwayat tercatat).",
                );
            }
            Err(e) => session.push_flash("error", format!("Gagal memperbarui harga supplier: {}", e)),
        }
    } else {
        let should_activate = set_active || existing_active == 0;
        if should_activate {
            let _ = crate::db::pg_query(
                "UPDATE inventory_product_supplier_prices SET is_active = 0 WHERE product_id = ?",
            )
            .bind(product_id)
            .execute(&state.db)
            .await;
        }

        let res = crate::db::pg_query(
            "INSERT INTO inventory_product_supplier_prices
             (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
             RETURNING id",
        )
        .bind(&eid)
        .bind(product_id)
        .bind(supplier_id)
        .bind(buy_dec)
        .bind(ppn_mode)
        .bind(notes_trimmed)
        .bind(should_activate)
        .fetch_one(&state.db)
        .await;

        match res {
            Ok(row) => {
                let sp_id: i64 = row.get("id");
                log_supplier_price_history(
                    &state,
                    eid.as_deref(),
                    Some(sp_id),
                    product_id,
                    supplier_id,
                    "create",
                    None,
                    Some(buy_dec),
                    None,
                    Some(ppn_mode),
                    None,
                    Some(notes_trimmed),
                    actor.as_deref(),
                )
                .await;
                session.push_flash("success", "Penawaran harga supplier berhasil ditambahkan.");
            }
            Err(e) => session.push_flash("error", format!("Gagal menambah harga supplier: {}", e)),
        }
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn supplier_price_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(price_id): AxumPath<i64>,
    Form(form): Form<SupplierPriceEditForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let existing = crate::db::pg_query(
        "SELECT id, entity_id, product_id, supplier_id, buy_price, ppn_mode, COALESCE(notes, '') AS notes, is_active
         FROM inventory_product_supplier_prices
         WHERE id = ? LIMIT 1",
    )
    .bind(price_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let Some(ex) = existing else {
        session.push_flash("error", "Data harga supplier tidak ditemukan.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/products/");
    };

    let ex_eid: Option<String> = ex.get("entity_id");
    let product_id: i64 = ex.get("product_id");
    let supplier_id: i64 = ex.get("supplier_id");
    let old_buy: Decimal = ex.get("buy_price");
    let old_ppn: String = ex.get("ppn_mode");
    let old_notes: String = ex.get("notes");
    let was_active: bool = ex.get("is_active");

    let buy_price = parse_f64_or(&form.buy_price, 0.0).max(0.0);
    let buy_dec = f64_to_dec(buy_price);
    let ppn_mode = match form.ppn_mode.trim() {
        "include_ppn" => "include_ppn",
        "exclude_ppn" => "exclude_ppn",
        _ => "non_ppn",
    };
    let notes_trimmed = form.notes.trim();
    let set_active = form
        .set_active
        .as_deref()
        .map(|v| v == "1" || v == "on" || v == "true")
        .unwrap_or(false);
    let next_active = was_active || set_active;

    if next_active && !was_active {
        let _ = crate::db::pg_query(
            "UPDATE inventory_product_supplier_prices SET is_active = 0 WHERE product_id = ? AND id <> ?",
        )
        .bind(product_id)
        .bind(price_id)
        .execute(&state.db)
        .await;
    }

    let res = crate::db::pg_query(
        "UPDATE inventory_product_supplier_prices
         SET buy_price = ?, ppn_mode = ?, notes = ?, is_active = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(buy_dec)
    .bind(ppn_mode)
    .bind(notes_trimmed)
    .bind(next_active)
    .bind(price_id)
    .execute(&state.db)
    .await;

    match res {
        Ok(_) => {
            let actor = session_username(&session);
            log_supplier_price_history(
                &state,
                ex_eid.as_deref().or(session.entity_filter_id().as_deref()),
                Some(price_id),
                product_id,
                supplier_id,
                "update",
                Some(old_buy),
                Some(buy_dec),
                Some(&old_ppn),
                Some(ppn_mode),
                Some(&old_notes),
                Some(notes_trimmed),
                actor.as_deref(),
            )
            .await;
            session.push_flash(
                "success",
                "Harga supplier berhasil diperbarui (riwayat perubahan tercatat).",
            );
        }
        Err(e) => session.push_flash("error", format!("Gagal memperbarui harga supplier: {}", e)),
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn supplier_price_activate_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(price_id): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let prod_id: Option<i64> = crate::db::pg_query_scalar(
        "SELECT product_id FROM inventory_product_supplier_prices WHERE id = ? LIMIT 1",
    )
    .bind(price_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    if let Some(pid) = prod_id {
        let _ = crate::db::pg_query(
            "UPDATE inventory_product_supplier_prices SET is_active = 0 WHERE product_id = ?",
        )
        .bind(pid)
        .execute(&state.db)
        .await;
        let _ = crate::db::pg_query(
            "UPDATE inventory_product_supplier_prices SET is_active = 1, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
        )
        .bind(price_id)
        .execute(&state.db)
        .await;
        session.push_flash("success", "Supplier aktif (sumber HPP utama) berhasil diganti.");
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

pub async fn supplier_price_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(price_id): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let existing = crate::db::pg_query(
        "SELECT entity_id, product_id, supplier_id, buy_price, ppn_mode, COALESCE(notes, '') AS notes
         FROM inventory_product_supplier_prices WHERE id = ? LIMIT 1",
    )
    .bind(price_id)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    let _ = crate::db::pg_query("DELETE FROM inventory_product_supplier_prices WHERE id = ?")
        .bind(price_id)
        .execute(&state.db)
        .await;

    if let Some(ex) = existing {
        let ex_eid: Option<String> = ex.get("entity_id");
        let product_id: i64 = ex.get("product_id");
        let supplier_id: i64 = ex.get("supplier_id");
        let old_buy: Decimal = ex.get("buy_price");
        let old_ppn: String = ex.get("ppn_mode");
        let old_notes: String = ex.get("notes");
        let actor = session_username(&session);
        log_supplier_price_history(
            &state,
            ex_eid.as_deref().or(session.entity_filter_id().as_deref()),
            None,
            product_id,
            supplier_id,
            "delete",
            Some(old_buy),
            None,
            Some(&old_ppn),
            None,
            Some(&old_notes),
            None,
            actor.as_deref(),
        )
        .await;
    }

    session.push_flash("success", "Harga supplier dihapus (riwayat tercatat).");
    redirect_with_session(&state, &session.payload, "/inventory/katalog/products/")
}

// =========================================================================
// 3. INTERNAL ADMIN: MASTER WILAYAH (REGIONS) & TARIF LOGISTIK
// =========================================================================

pub async fn regions_list(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let regions = fetch_regions(&state, eid.as_deref()).await;

    let mut ctx = Context::new();
    ctx.insert("regions", &regions);
    render_page(&state, &session, "inventory/katalog/admin_regions.html", ctx)
}

pub async fn region_create_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<RegionForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let name = form.name.trim();
    if name.is_empty() {
        session.push_flash("error", "Nama wilayah wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/regions/");
    }
    let slug = if form.slug.trim().is_empty() {
        slugify(name)
    } else {
        slugify(&form.slug)
    };
    let ship = f64_to_dec(parse_f64_or(&form.shipping_rate_per_kg, 0.0).max(0.0));
    let hand = f64_to_dec(parse_f64_or(&form.default_handling_fee, 0.0).max(0.0));
    let in_ship = f64_to_dec(parse_f64_or(&form.default_inbound_shipping_fee, 0.0).max(0.0));
    let in_hand = f64_to_dec(parse_f64_or(&form.default_inbound_handling_fee, 0.0).max(0.0));
    let wa = if form.whatsapp_contact.trim().is_empty() {
        None
    } else {
        Some(form.whatsapp_contact.trim().to_string())
    };

    let res = crate::db::pg_query(
        "INSERT INTO catalog_regions
         (entity_id, name, slug, shipping_rate_per_kg, default_handling_fee,
          default_inbound_shipping_fee, default_inbound_handling_fee, whatsapp_contact, is_active, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
    )
    .bind(&eid)
    .bind(name)
    .bind(&slug)
    .bind(ship)
    .bind(hand)
    .bind(in_ship)
    .bind(in_hand)
    .bind(&wa)
    .execute(&state.db)
    .await;

    match res {
        Ok(_) => session.push_flash("success", format!("Wilayah '{}' berhasil ditambahkan.", name)),
        Err(e) => session.push_flash("error", format!("Gagal menambahkan wilayah: {}", e)),
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/regions/")
}

pub async fn region_edit_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
    Form(form): Form<RegionForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let name = form.name.trim();
    if name.is_empty() {
        session.push_flash("error", "Nama wilayah wajib diisi.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/regions/");
    }
    let slug = if form.slug.trim().is_empty() {
        slugify(name)
    } else {
        slugify(&form.slug)
    };
    let ship = f64_to_dec(parse_f64_or(&form.shipping_rate_per_kg, 0.0).max(0.0));
    let hand = f64_to_dec(parse_f64_or(&form.default_handling_fee, 0.0).max(0.0));
    let in_ship = f64_to_dec(parse_f64_or(&form.default_inbound_shipping_fee, 0.0).max(0.0));
    let in_hand = f64_to_dec(parse_f64_or(&form.default_inbound_handling_fee, 0.0).max(0.0));
    let wa = if form.whatsapp_contact.trim().is_empty() {
        None
    } else {
        Some(form.whatsapp_contact.trim().to_string())
    };

    let _ = crate::db::pg_query(
        "UPDATE catalog_regions
         SET name = ?, slug = ?, shipping_rate_per_kg = ?, default_handling_fee = ?,
             default_inbound_shipping_fee = ?, default_inbound_handling_fee = ?,
             whatsapp_contact = ?, updated_at = CURRENT_TIMESTAMP
         WHERE id = ?",
    )
    .bind(name)
    .bind(&slug)
    .bind(ship)
    .bind(hand)
    .bind(in_ship)
    .bind(in_hand)
    .bind(&wa)
    .bind(pk)
    .execute(&state.db)
    .await;

    session.push_flash("success", "Data wilayah & tarif logistik berhasil diperbarui.");
    redirect_with_session(&state, &session.payload, "/inventory/katalog/regions/")
}

pub async fn region_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let _ = crate::db::pg_query(
        "UPDATE catalog_regions SET is_active = 0, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
    )
    .bind(pk)
    .execute(&state.db)
    .await;
    session.push_flash("success", "Wilayah dinonaktifkan.");
    redirect_with_session(&state, &session.payload, "/inventory/katalog/regions/")
}

// =========================================================================
// 4. INTERNAL ADMIN: GENERATOR KATALOG PDF & PUBLIKASI URL PUBLIK
// =========================================================================

pub async fn generator_page(
    State(state): State<AppState>,
    session: SessionContext,
    Query(q): Query<GeneratorPageQuery>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let regions = fetch_regions(&state, eid.as_deref()).await;
    let publications = fetch_publications(&state, eid.as_deref()).await;

    let edit_pub = q
        .edit_id
        .and_then(|id| publications.iter().find(|p| p.id == id).cloned());

    let selected_region = edit_pub
        .as_ref()
        .and_then(|p| regions.iter().find(|r| r.id == p.region_id).cloned())
        .or_else(|| {
            q.region_id
                .and_then(|rid| regions.iter().find(|r| r.id == rid).cloned())
        })
        .or_else(|| regions.first().cloned());

    let products = fetch_products_with_suppliers(&state, eid.as_deref()).await;
    let projections = if let Some(ref reg) = selected_region {
        let rules = fetch_pricing_rules_for_region(&state, reg.id).await;
        build_projection_rows(&products, reg, &rules)
    } else {
        Vec::new()
    };

    let mut ctx = Context::new();
    ctx.insert("regions", &regions);
    ctx.insert("selected_region", &selected_region);
    ctx.insert("projections", &projections);
    ctx.insert("publications", &publications);
    ctx.insert("edit_pub", &edit_pub);
    render_page(&state, &session, "inventory/katalog/admin_generator.html", ctx)
}

pub async fn publication_save_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    RawForm(raw): RawForm,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let eid = session.entity_filter_id();
    let form = parse_multi_form(&raw);
    let action = first_val(&form, "action"); // "save", "preview", or "pdf"

    let Ok(region_id) = first_val(&form, "region_id").parse::<i64>() else {
        session.push_flash("error", "Pilih Daerah Tujuan terlebih dahulu.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/generator/");
    };
    let Some(region) = fetch_one_region(&state, region_id).await else {
        session.push_flash("error", "Daerah Tujuan tidak ditemukan.");
        return redirect_with_session(&state, &session.payload, "/inventory/katalog/generator/");
    };

    let selected_ids: Vec<i64> = form
        .get("product_ids")
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| s.trim().parse::<i64>().ok())
        .collect();

    if selected_ids.is_empty() {
        session.push_flash("error", "Centang minimal 1 produk untuk dimasukkan ke katalog.");
        return redirect_with_session(
            &state,
            &session.payload,
            &format!("/inventory/katalog/generator/?region_id={}", region_id),
        );
    }

    let title_raw = first_val(&form, "title");
    let title = if title_raw.is_empty() {
        format!("Katalog Harga {}", region.name)
    } else {
        title_raw
    };
    let valid_until_text = first_val(&form, "valid_until_text");
    let wa_contact = first_val(&form, "whatsapp_contact");

    // Instant ad-hoc Preview or PDF download without modifying saved publications
    if action == "preview" || action == "pdf" {
        let Some(view) = build_ad_hoc_public_catalog(
            &state,
            eid.as_deref(),
            region_id,
            &title,
            &valid_until_text,
            &wa_contact,
            &selected_ids,
        )
        .await
        else {
            session.push_flash("error", "Gagal menyiapkan katalog.");
            return redirect_with_session(&state, &session.payload, "/inventory/katalog/generator/");
        };

        if action == "pdf" {
            return build_pdf_response(&state, &view);
        }
        let mut ctx = Context::new();
        ctx.insert("catalog", &view);
        ctx.insert("is_preview_mode", &true);
        return render_page(&state, &session, "inventory/katalog/katalog.html", ctx);
    }

    // Save or update publication with unique public URL slug
    let edit_id: Option<i64> = first_val(&form, "publication_id").parse().ok();
    let slug_raw = first_val(&form, "slug");
    let mut slug = if slug_raw.is_empty() {
        let ts = chrono::Utc::now().format("%Y%m").to_string();
        slugify(&format!("{}-{}", region.name, ts))
    } else {
        slugify(&slug_raw)
    };
    if slug.is_empty() {
        slug = format!("katalog-{}", &uuid::Uuid::new_v4().simple().to_string()[..6]);
    }
    let is_public = form.contains_key("is_public");
    let wa_opt = if wa_contact.is_empty() {
        None
    } else {
        Some(wa_contact)
    };

    let pub_id_res = if let Some(pid) = edit_id {
        let _ = crate::db::pg_query(
            "UPDATE catalog_publications
             SET region_id = ?, slug = ?, title = ?, valid_until_text = ?,
                 whatsapp_contact = ?, is_public = ?, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?",
        )
        .bind(region_id)
        .bind(&slug)
        .bind(&title)
        .bind(&valid_until_text)
        .bind(&wa_opt)
        .bind(is_public)
        .bind(pid)
        .execute(&state.db)
        .await;
        Ok(pid)
    } else {
        // Ensure slug uniqueness when creating a new publication
        let exists: Option<i64> = crate::db::pg_query_scalar(
            "SELECT id FROM catalog_publications WHERE slug = ? LIMIT 1",
        )
        .bind(&slug)
        .fetch_optional(&state.db)
        .await
        .unwrap_or(None);
        if exists.is_some() {
            slug = format!(
                "{}-{}",
                slug,
                &uuid::Uuid::new_v4().simple().to_string()[..4]
            );
        }

        crate::db::pg_query(
            "INSERT INTO catalog_publications
             (entity_id, region_id, slug, title, valid_until_text, whatsapp_contact, is_public, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
             RETURNING id",
        )
        .bind(&eid)
        .bind(region_id)
        .bind(&slug)
        .bind(&title)
        .bind(&valid_until_text)
        .bind(&wa_opt)
        .bind(is_public)
        .fetch_one(&state.db)
        .await
        .map(|r| r.get::<i64, _>("id"))
    };

    match pub_id_res {
        Ok(pub_id) => {
            let _ = crate::db::pg_query(
                "DELETE FROM catalog_publication_items WHERE publication_id = ?",
            )
            .bind(pub_id)
            .execute(&state.db)
            .await;

            for (idx, prod_id) in selected_ids.iter().enumerate() {
                let _ = crate::db::pg_query(
                    "INSERT INTO catalog_publication_items (publication_id, product_id, sort_order)
                     VALUES (?, ?, ?) ON CONFLICT DO NOTHING",
                )
                .bind(pub_id)
                .bind(*prod_id)
                .bind(idx as i32)
                .execute(&state.db)
                .await;
            }
            session.push_flash(
                "success",
                format!("Katalog '{}' berhasil disimpan (/katalog/{}/).", title, slug),
            );
        }
        Err(e) => {
            session.push_flash("error", format!("Gagal menyimpan publikasi katalog: {}", e));
        }
    }

    redirect_with_session(
        &state,
        &session.payload,
        &format!("/inventory/katalog/generator/?region_id={}", region_id),
    )
}

pub async fn publication_toggle_public_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let cur: Option<bool> = crate::db::pg_query_scalar(
        "SELECT is_public FROM catalog_publications WHERE id = ? LIMIT 1",
    )
    .bind(pk)
    .fetch_optional(&state.db)
    .await
    .unwrap_or(None);

    if let Some(is_pub) = cur {
        let next = !is_pub;
        let _ = crate::db::pg_query(
            "UPDATE catalog_publications SET is_public = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ?",
        )
        .bind(next)
        .bind(pk)
        .execute(&state.db)
        .await;
        if next {
            session.push_flash("success", "Katalog diaktifkan sebagai PUBLIK (bisa dibuka & download PDF tanpa login).");
        } else {
            session.push_flash("info", "Katalog diubah menjadi PRIVAT (hanya bisa diakses setelah login).");
        }
    }
    redirect_with_session(&state, &session.payload, "/inventory/katalog/generator/")
}

pub async fn publication_delete_post(
    State(state): State<AppState>,
    mut session: SessionContext,
    AxumPath(pk): AxumPath<i64>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let _ = crate::db::pg_query("DELETE FROM catalog_publications WHERE id = ?")
        .bind(pk)
        .execute(&state.db)
        .await;
    session.push_flash("success", "Publikasi katalog dihapus.");
    redirect_with_session(&state, &session.payload, "/inventory/katalog/generator/")
}

// =========================================================================
// 5. PUBLIC ROUTES (TANPA LOGIN JIKA is_public = TRUE)
// =========================================================================

fn build_pdf_response(state: &AppState, view: &types::PublicCatalogView) -> Response {
    match generate_catalog_pdf(view, &state.config.media_root) {
        Ok(pdf_bytes) => {
            let safe_slug = slugify(&view.slug);
            let filename = if safe_slug.is_empty() {
                "katalog-harga.pdf".to_string()
            } else {
                format!("katalog-{}.pdf", safe_slug)
            };
            let mut headers = HeaderMap::new();
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/pdf"));
            if let Ok(cd) = HeaderValue::from_str(&format!(
                "attachment; filename=\"{}\"",
                filename
            )) {
                headers.insert(CONTENT_DISPOSITION, cd);
            }
            (headers, pdf_bytes).into_response()
        }
        Err(e) => {
            tracing::error!("PDF generation error: {:?}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Html(format!("<h1>Gagal membuat PDF katalog</h1><pre>{}</pre>", e)),
            )
                .into_response()
        }
    }
}

fn can_view_publication(session: &SessionContext, is_public: bool) -> bool {
    if is_public {
        return true;
    }
    session.is_authenticated() && session.has_app_access("inventory")
}

pub async fn public_catalog_view(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(slug): AxumPath<String>,
) -> Response {
    let Some(view) = fetch_public_catalog_by_slug(&state, &slug).await else {
        return (
            StatusCode::NOT_FOUND,
            Html("<h1>404 - Katalog Tidak Ditemukan</h1><p>Tautan katalog tidak valid atau sudah dihapus.</p>"),
        )
            .into_response();
    };

    if !can_view_publication(&session, view.is_public) {
        return (
            StatusCode::FORBIDDEN,
            Html("<h1>Katalog Bersifat Privat</h1><p>Katalog ini saat ini tidak dibuka untuk umum. Silakan login atau hubungi admin.</p>"),
        )
            .into_response();
    }

    let mut ctx = Context::new();
    ctx.insert("catalog", &view);
    ctx.insert("is_preview_mode", &false);
    render_page(&state, &session, "inventory/katalog/katalog.html", ctx)
}

pub async fn public_catalog_pdf(
    State(state): State<AppState>,
    session: SessionContext,
    AxumPath(slug): AxumPath<String>,
) -> Response {
    let Some(view) = fetch_public_catalog_by_slug(&state, &slug).await else {
        return (StatusCode::NOT_FOUND, "Katalog tidak ditemukan").into_response();
    };

    if !can_view_publication(&session, view.is_public) {
        return (
            StatusCode::FORBIDDEN,
            "Katalog ini bersifat privat. Login diperlukan untuk mengunduh PDF.",
        )
            .into_response();
    }

    build_pdf_response(&state, &view)
}

