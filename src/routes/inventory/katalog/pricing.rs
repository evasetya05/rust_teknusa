pub struct PricingInput {
    pub buy_price: f64,
    pub ppn_mode: String,
    pub weight_kg: f64,
    pub region_shipping_rate_per_kg: f64,
    pub region_default_handling_fee: f64,
    pub region_default_inbound_shipping: f64,
    pub region_default_inbound_handling: f64,
    pub is_double_handling: bool,
    pub inbound_shipping_override: Option<f64>,
    pub inbound_handling_override: Option<f64>,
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
}

#[derive(Clone, Debug)]
pub struct PricingOutput {
    pub hpp: f64,
    pub inbound_shipping_cost: f64,
    pub inbound_handling_cost: f64,
    pub inbound_total: f64,
    pub warehouse_cost: f64,
    pub shipping_cost: f64,
    pub handling_cost: f64,
    pub other_cost: f64,
    pub outbound_total: f64,
    pub logistics_total: f64,
    pub landed_cost: f64,
    pub raw_selling_price: f64,
    pub final_price: i64,
    pub pph_amount: f64,
    pub net_profit_rp: f64,
    pub net_profit_pct: f64,
    pub retailer_final_price: i64,
    pub retailer_profit_rp: f64,
    pub retailer_profit_pct: f64,
}

/// Computes pure HPP for a Non-PKP business where input VAT (PPN 11%) cannot be credited
/// and is absorbed directly into HPP.
pub fn compute_hpp(buy_price: f64, ppn_mode: &str) -> f64 {
    let base = buy_price.max(0.0);
    match ppn_mode {
        "exclude_ppn" => base * 1.11,
        // Both "include_ppn" and "non_ppn" already represent the final outlay for Non-PKP
        _ => base,
    }
}

/// Rounds an amount UP to the nearest positive multiple (e.g. Rp1.000 or Rp5.000).
pub fn round_up_to_multiple(amount: f64, multiple: i64) -> i64 {
    if !amount.is_finite() || amount <= 0.0 {
        return 0;
    }
    let m = multiple.max(1) as f64;
    ((amount / m).ceil() as i64) * multiple.max(1)
}

pub fn compute_projection(input: &PricingInput) -> PricingOutput {
    let hpp = compute_hpp(input.buy_price, &input.ppn_mode);

    // Stage 1 (Inbound: Supplier -> Gudang Saya). Active only when double handling is enabled.
    let (inbound_shipping_cost, inbound_handling_cost) = if input.is_double_handling {
        (
            input
                .inbound_shipping_override
                .unwrap_or_else(|| input.region_default_inbound_shipping.max(0.0))
                .max(0.0),
            input
                .inbound_handling_override
                .unwrap_or_else(|| input.region_default_inbound_handling.max(0.0))
                .max(0.0),
        )
    } else {
        (0.0, 0.0)
    };
    let inbound_total = inbound_shipping_cost + inbound_handling_cost;
    let warehouse_cost = hpp + inbound_total;

    // Stage 2 (Outbound: Gudang Saya -> Wilayah/Desa)
    let shipping_cost = input
        .shipping_override_flat
        .unwrap_or_else(|| input.weight_kg.max(0.0) * input.region_shipping_rate_per_kg.max(0.0))
        .max(0.0);
    let handling_cost = input
        .handling_fee_override
        .unwrap_or_else(|| input.region_default_handling_fee.max(0.0))
        .max(0.0);
    let other_cost = input.other_cost.max(0.0);
    let outbound_total = shipping_cost + handling_cost + other_cost;

    let logistics_total = inbound_total + outbound_total;
    let landed_cost = hpp + logistics_total;

    let raw_selling_price = if input.margin_type.eq_ignore_ascii_case("FIXED_RP") {
        landed_cost + input.margin_value
    } else {
        landed_cost * (1.0 + (input.margin_value / 100.0))
    };

    let final_price = round_up_to_multiple(raw_selling_price, input.rounding_multiple);

    let pph_amount = if input.apply_pph_final && final_price > 0 {
        (final_price as f64) * (input.pph_rate_percent.max(0.0) / 100.0)
    } else {
        0.0
    };

    let net_profit_rp = (final_price as f64) - landed_cost - pph_amount;
    let net_profit_pct = if final_price > 0 {
        (net_profit_rp / (final_price as f64)) * 100.0
    } else {
        0.0
    };

    // Stage 3 (Simulation: Pengecer Desa -> Konsumen/Petani)
    let retailer_cost = final_price as f64;
    let retailer_raw_price = if final_price > 0 {
        if input.retailer_margin_type.eq_ignore_ascii_case("PERCENT") {
            retailer_cost * (1.0 + (input.retailer_margin_value.max(0.0) / 100.0))
        } else {
            retailer_cost + input.retailer_margin_value.max(0.0)
        }
    } else {
        0.0
    };
    let retailer_final_price = if final_price > 0 && input.retailer_margin_value > 0.0 {
        round_up_to_multiple(retailer_raw_price, input.retailer_rounding_multiple)
    } else {
        final_price
    };
    let retailer_profit_rp = (retailer_final_price as f64) - retailer_cost;
    let retailer_profit_pct = if retailer_final_price > 0 {
        (retailer_profit_rp / (retailer_final_price as f64)) * 100.0
    } else {
        0.0
    };

    PricingOutput {
        hpp,
        inbound_shipping_cost,
        inbound_handling_cost,
        inbound_total,
        warehouse_cost,
        shipping_cost,
        handling_cost,
        other_cost,
        outbound_total,
        logistics_total,
        landed_cost,
        raw_selling_price,
        final_price,
        pph_amount,
        net_profit_rp,
        net_profit_pct,
        retailer_final_price,
        retailer_profit_rp,
        retailer_profit_pct,
    }
}

/// Formats integer amount in Rupiah with Indonesian dot thousand separators (e.g. "Rp 125.000").
pub fn format_rupiah_id(amount: i64) -> String {
    let neg = amount < 0;
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 4);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    let formatted: String = out.chars().rev().collect();
    if neg {
        format!("-Rp {}", formatted)
    } else {
        format!("Rp {}", formatted)
    }
}

pub fn slugify(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in raw.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

pub fn build_whatsapp_url(phone: &str, catalog_title: &str, region_name: &str) -> String {
    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return String::new();
    }
    let normalized = if let Some(rest) = digits.strip_prefix('0') {
        format!("62{}", rest)
    } else {
        digits
    };
    let msg = format!(
        "Halo, saya tertarik memesan produk dari {} (Wilayah {}).",
        catalog_title, region_name
    );
    format!("https://wa.me/{}?text={}", normalized, urlencoding::encode(&msg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hpp_ppn_modes() {
        assert_eq!(compute_hpp(100_000.0, "non_ppn").round() as i64, 100_000);
        assert_eq!(compute_hpp(100_000.0, "include_ppn").round() as i64, 100_000);
        assert_eq!(compute_hpp(100_000.0, "exclude_ppn").round() as i64, 111_000);
    }

    #[test]
    fn test_round_up_to_multiple() {
        assert_eq!(round_up_to_multiple(120_001.0, 1000), 121_000);
        assert_eq!(round_up_to_multiple(120_000.0, 1000), 120_000);
        assert_eq!(round_up_to_multiple(121_000.0, 5000), 125_000);
    }

    #[test]
    fn test_projection_with_and_without_pph_final() {
        let base_input = PricingInput {
            buy_price: 100_000.0,
            ppn_mode: "exclude_ppn".to_string(),
            weight_kg: 50.0,
            region_shipping_rate_per_kg: 500.0, // 25,000
            region_default_handling_fee: 4_000.0,
            region_default_inbound_shipping: 0.0,
            region_default_inbound_handling: 0.0,
            is_double_handling: false,
            inbound_shipping_override: None,
            inbound_handling_override: None,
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
        };

        // HPP = 111,000; Logistics = 29,000; Landed = 140,000; +10% = 154,000
        let out_no_tax = compute_projection(&base_input);
        assert_eq!(out_no_tax.hpp.round() as i64, 111_000);
        assert_eq!(out_no_tax.landed_cost.round() as i64, 140_000);
        assert_eq!(out_no_tax.final_price, 154_000);
        assert_eq!(out_no_tax.pph_amount.round() as i64, 0);
        assert_eq!(out_no_tax.net_profit_rp.round() as i64, 14_000);

        let with_tax = PricingInput {
            apply_pph_final: true,
            ..base_input
        };
        let out_tax = compute_projection(&with_tax);
        // PPh = 0.5% * 154,000 = 770; Net profit = 14,000 - 770 = 13,230
        assert_eq!(out_tax.pph_amount.round() as i64, 770);
        assert_eq!(out_tax.net_profit_rp.round() as i64, 13_230);
    }

    #[test]
    fn test_projection_flat_override_and_fixed_margin() {
        let input = PricingInput {
            buy_price: 80_000.0,
            ppn_mode: "include_ppn".to_string(),
            weight_kg: 25.0,
            region_shipping_rate_per_kg: 1_000.0,
            region_default_handling_fee: 3_000.0,
            region_default_inbound_shipping: 5_000.0,
            region_default_inbound_handling: 2_000.0,
            is_double_handling: false,
            inbound_shipping_override: None,
            inbound_handling_override: None,
            shipping_override_flat: Some(15_000.0),
            handling_fee_override: Some(2_000.0),
            other_cost: 1_000.0,
            margin_type: "FIXED_RP".to_string(),
            margin_value: 10_500.0,
            rounding_multiple: 5000,
            apply_pph_final: false,
            pph_rate_percent: 0.5,
            retailer_margin_type: "FIXED_RP".to_string(),
            retailer_margin_value: 15_000.0,
            retailer_rounding_multiple: 1000,
        };
        // Direct drop ignores inbound fees: Landed = 80k + 15k + 2k + 1k = 98k; raw = 108,500 -> ceil to 5k = 110,000
        // Retailer: 110k + 15k = 125,000
        let out = compute_projection(&input);
        assert_eq!(out.inbound_total.round() as i64, 0);
        assert_eq!(out.landed_cost.round() as i64, 98_000);
        assert_eq!(out.final_price, 110_000);
        assert_eq!(out.net_profit_rp.round() as i64, 12_000);
        assert_eq!(out.retailer_final_price, 125_000);
        assert_eq!(out.retailer_profit_rp.round() as i64, 15_000);
    }

    #[test]
    fn test_projection_double_handling_and_retailer_chain() {
        let input = PricingInput {
            buy_price: 460_000.0,
            ppn_mode: "include_ppn".to_string(),
            weight_kg: 50.0,
            region_shipping_rate_per_kg: 600.0, // outbound 30,000
            region_default_handling_fee: 4_000.0, // outbound BM2 4,000
            region_default_inbound_shipping: 10_000.0, // inbound ongkir 1
            region_default_inbound_handling: 3_000.0, // inbound BM1
            is_double_handling: true,
            inbound_shipping_override: None,
            inbound_handling_override: Some(4_000.0), // override BM1 -> 4,000
            shipping_override_flat: None,
            handling_fee_override: None,
            other_cost: 0.0,
            margin_type: "FIXED_RP".to_string(),
            margin_value: 20_000.0,
            rounding_multiple: 1000,
            apply_pph_final: false,
            pph_rate_percent: 0.5,
            retailer_margin_type: "PERCENT".to_string(),
            retailer_margin_value: 5.0,
            retailer_rounding_multiple: 5000,
        };
        // HPP = 460k; Inbound = 10k + 4k = 14k -> Warehouse = 474k
        // Outbound = 30k + 4k = 34k -> Landed = 508k; +20k = 528k
        // Retailer = 528k * 1.05 = 554,400 -> ceil 5k = 555,000; profit = 27,000
        let out = compute_projection(&input);
        assert_eq!(out.inbound_total.round() as i64, 14_000);
        assert_eq!(out.warehouse_cost.round() as i64, 474_000);
        assert_eq!(out.outbound_total.round() as i64, 34_000);
        assert_eq!(out.logistics_total.round() as i64, 48_000);
        assert_eq!(out.landed_cost.round() as i64, 508_000);
        assert_eq!(out.final_price, 528_000);
        assert_eq!(out.retailer_final_price, 555_000);
        assert_eq!(out.retailer_profit_rp.round() as i64, 27_000);
    }

    #[test]
    fn test_format_rupiah_id() {
        assert_eq!(format_rupiah_id(154_000), "Rp 154.000");
        assert_eq!(format_rupiah_id(1_250_000), "Rp 1.250.000");
        assert_eq!(format_rupiah_id(-5000), "-Rp 5.000");
    }
}

