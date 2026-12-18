-- Seed Katalog Pupuk PT. Agrindo Nusantara Fertilizer (Desember 2026)
-- Entity: Nusa Sawit
-- Idempoten: aman dijalankan berulang kali di PostgreSQL produksi (teknusa_rust_postgres)

DO $$
DECLARE
    v_entity_id char(32);
    v_supplier_id BIGINT;
    v_prod_id BIGINT;
BEGIN
    -- Cari entity Nusa Sawit secara otomatis (case-insensitive, abaikan spasi)
    SELECT id INTO v_entity_id
    FROM entity_entity
    WHERE LOWER(REPLACE(name, ' ', '')) LIKE '%nusasawit%'
       OR LOWER(code) LIKE '%nusa%'
    ORDER BY created_at ASC
    LIMIT 1;

    -- 1. Upsert Supplier: PT. Agrindo Nusantara Fertilizer
    SELECT id INTO v_supplier_id
    FROM ledger_partner
    WHERE code = 'SUP-AGRINDO'
       OR LOWER(name) = LOWER('PT. Agrindo Nusantara Fertilizer')
    LIMIT 1;

    IF v_supplier_id IS NULL THEN
        INSERT INTO ledger_partner (
            entity_id, partner_type, code, name, phone, address, is_active, created_at, updated_at
        )
        VALUES (
            v_entity_id,
            'vendor',
            'SUP-AGRINDO',
            'PT. Agrindo Nusantara Fertilizer',
            '',
            'Gudang Sakura Biz''s',
            TRUE,
            CURRENT_TIMESTAMP,
            CURRENT_TIMESTAMP
        )
        RETURNING id INTO v_supplier_id;
    ELSE
        UPDATE ledger_partner
        SET entity_id = COALESCE(v_entity_id, entity_id),
            partner_type = 'vendor',
            address = 'Gudang Sakura Biz''s',
            is_active = TRUE,
            updated_at = CURRENT_TIMESTAMP
        WHERE id = v_supplier_id;
    END IF;

    -- Helper daftar produk + harga beli supplier (include PPN 11%)
    -- 1) MOP Belarus Nusantara Agro Tama (50 kg, Rp 460.000, Best Seller)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-MOP-BELARUS' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-MOP-BELARUS', 'MOP Belarus Nusantara Agro Tama', 'Pupuk Kalium Klorida (K2O 60%) asal Belarus', 'Sak 50kg', 50.000, 'inventory/products/mop-belarus-nat.jpg', 'Best Seller', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'MOP Belarus Nusantara Agro Tama', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/mop-belarus-nat.jpg', badge = 'Best Seller', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 460000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 460000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 2) BORATE Original Turkey UNIBOR B2O3 46% (25 kg, Rp 1.200.000)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BORATE-UNIBOR' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BORATE-UNIBOR', 'BORATE Original Turkey UNIBOR B2O3 46%', 'Pupuk Boron B2O3 46% Original Turkey', 'Sak 25kg', 25.000, NULL, NULL, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'BORATE Original Turkey UNIBOR B2O3 46%', unit = 'Sak 25kg', weight_kg = 25.000, is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 1200000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 1200000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 3) Buamax NPK 13.6.27.4+B (50 kg, Rp 475.000, Best Seller)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BUAMAX-136274B' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BUAMAX-136274B', 'Buamax NPK 13.6.27.4+B', 'Pupuk Majemuk Premium NPK 13/6/27/4 + Boron', 'Sak 50kg', 50.000, 'inventory/products/buamax-13-6-27-4-b.jpg', 'Best Seller', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Buamax NPK 13.6.27.4+B', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/buamax-13-6-27-4-b.jpg', badge = 'Best Seller', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 475000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 475000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 4) Buamax NPK 12.12.17.2+TE (50 kg, Rp 440.000, Best Seller)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BUAMAX-1212172TE' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BUAMAX-1212172TE', 'Buamax NPK 12.12.17.2+TE', 'Pupuk Majemuk Premium NPK 12/12/17/2 + Trace Element', 'Sak 50kg', 50.000, 'inventory/products/buamax-12-12-17-2-te.jpg', 'Best Seller', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Buamax NPK 12.12.17.2+TE', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/buamax-12-12-17-2-te.jpg', badge = 'Best Seller', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 440000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 440000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 5) Buamax NPK 15.15.6.4 (50 kg, Rp 415.000, Best Seller)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BUAMAX-151564' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BUAMAX-151564', 'Buamax NPK 15.15.6.4', 'Pupuk Majemuk Premium NPK 15/15/6/4', 'Sak 50kg', 50.000, 'inventory/products/buamax-15-15-6-4.jpg', 'Best Seller', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Buamax NPK 15.15.6.4', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/buamax-15-15-6-4.jpg', badge = 'Best Seller', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 415000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 415000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 6) Buamax NPK 7.6.34+ZnCuB (50 kg, Rp 475.000)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BUAMAX-7634' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BUAMAX-7634', 'Buamax NPK 7.6.34+ZnCuB', 'Pupuk Majemuk Premium NPK 7/6/34 + ZnCuB', 'Sak 50kg', 50.000, 'inventory/products/buamax-7-6-34-zncub.jpg', NULL, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Buamax NPK 7.6.34+ZnCuB', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/buamax-7-6-34-zncub.jpg', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 475000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 475000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 7) Buamax NPK 15.15.15 (Lite) (50 kg, Rp 525.000)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BUAMAX-151515' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BUAMAX-151515', 'Buamax NPK 15.15.15', 'Pupuk Majemuk Premium Lite NPK 15/15/15', 'Sak 50kg', 50.000, 'inventory/products/buamax-15-15-15.jpg', NULL, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Buamax NPK 15.15.15', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/buamax-15-15-15.jpg', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 525000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 525000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 8) Buamax NPK 16.16.16 (50 kg, Rp 595.000)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-BUAMAX-161616' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-BUAMAX-161616', 'Buamax NPK 16.16.16', 'Pupuk Majemuk Premium NPK 16/16/16', 'Sak 50kg', 50.000, 'inventory/products/buamax-16-16-16.jpg', NULL, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Buamax NPK 16.16.16', unit = 'Sak 50kg', weight_kg = 50.000, image_path = 'inventory/products/buamax-16-16-16.jpg', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        UPDATE inventory_product_supplier_prices SET buy_price = 595000, ppn_mode = 'include_ppn', notes = 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;
    ELSE
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 595000, 'include_ppn', 'FOT Gudang Sakura Biz''s | Payment CASH | Des 2026', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    -- 9) Mikrozibor Micro Zinc Copper (25 kg, Harga 0 -> tampil "Konfirmasi Harga (WA/Telp)" di katalog publik & PDF)
    SELECT id INTO v_prod_id FROM ledger_product WHERE code = 'PPK-MIKROZIBOR' LIMIT 1;
    IF v_prod_id IS NULL THEN
        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)
        VALUES (v_entity_id, 'goods', 'PPK-MIKROZIBOR', 'Mikrozibor Micro Zinc Copper (ZnCu)', 'Pupuk Mikro Premium ZnCu 10/12 & ZnCu 4/8', 'Sak 25kg', 25.000, 'inventory/products/mikrozibor-zncu.jpg', NULL, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
        RETURNING id INTO v_prod_id;
    ELSE
        UPDATE ledger_product
        SET entity_id = COALESCE(v_entity_id, entity_id), name = 'Mikrozibor Micro Zinc Copper (ZnCu)', unit = 'Sak 25kg', weight_kg = 25.000, image_path = 'inventory/products/mikrozibor-zncu.jpg', is_active = TRUE, updated_at = CURRENT_TIMESTAMP
        WHERE id = v_prod_id;
    END IF;
    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;
    IF NOT EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN
        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)
        VALUES (v_entity_id, v_prod_id, v_supplier_id, 0, 'include_ppn', 'Konfirmasi harga via telp/WA ke supplier', TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);
    END IF;

    RAISE NOTICE 'Seed katalog PT. Agrindo selesai (entity_id=%, supplier_id=%)', COALESCE(v_entity_id, 'NULL'), v_supplier_id;
END $$;

