#!/usr/bin/env python3
"""
Import Katalog Pupuk PT. Agrindo Nusantara Fertilizer (Desember 2026) ke PostgreSQL
tanpa perlu build/restart aplikasi Rust terlebih dahulu.

Fitur:
- Pure Python standard library (tanpa pip install) — otomatis menggunakan:
  1) psycopg / psycopg2 jika tersedia dan --database-url / DATABASE_URL diberikan, ATAU
  2) `docker exec -i <container> psql ...` (default: teknusa_rust_postgres), ATAU
  3) `psql` lokal jika --mode psql dipilih.
- Otomatis memastikan kolom & tabel katalog sudah ada (idempoten, aman dijalankan berulang kali).
- Otomatis mencari entity "Nusa Sawit" di tabel `entity_entity`.

Contoh pemakaian di server (eva-server):
    python3 scripts/import_katalog_agrindo.py

Opsi lain:
    python3 scripts/import_katalog_agrindo.py --dry-run
    python3 scripts/import_katalog_agrindo.py --container teknusa_rust_postgres --db-user teknusas_teknusa --db-name teknusas_teknusa
    python3 scripts/import_katalog_agrindo.py --database-url postgres://user:pass@127.0.0.1:5432/dbname
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Any, Dict, List, Optional

SUPPLIER = {
    "code": "SUP-AGRINDO",
    "name": "PT. Agrindo Nusantara Fertilizer",
    "partner_type": "vendor",
    "phone": "",
    "address": "Gudang Sakura Biz's",
}

PRODUCTS: List[Dict[str, Any]] = [
    {
        "code": "PPK-MOP-BELARUS",
        "name": "MOP Belarus Nusantara Agro Tama",
        "description": "Pupuk Kalium Klorida (K2O 60%) asal Belarus",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/mop-belarus-nat.jpg",
        "badge": "Best Seller",
        "buy_price": 460000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BORATE-UNIBOR",
        "name": "BORATE Original Turkey UNIBOR B2O3 46%",
        "description": "Pupuk Boron B2O3 46% Original Turkey",
        "unit": "Sak 25kg",
        "weight_kg": 25.0,
        "image_path": None,
        "badge": None,
        "buy_price": 1200000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BUAMAX-136274B",
        "name": "Buamax NPK 13.6.27.4+B",
        "description": "Pupuk Majemuk Premium NPK 13/6/27/4 + Boron",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/buamax-13-6-27-4-b.jpg",
        "badge": "Best Seller",
        "buy_price": 475000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BUAMAX-1212172TE",
        "name": "Buamax NPK 12.12.17.2+TE",
        "description": "Pupuk Majemuk Premium NPK 12/12/17/2 + Trace Element",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/buamax-12-12-17-2-te.jpg",
        "badge": "Best Seller",
        "buy_price": 440000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BUAMAX-151564",
        "name": "Buamax NPK 15.15.6.4",
        "description": "Pupuk Majemuk Premium NPK 15/15/6/4",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/buamax-15-15-6-4.jpg",
        "badge": "Best Seller",
        "buy_price": 415000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BUAMAX-7634",
        "name": "Buamax NPK 7.6.34+ZnCuB",
        "description": "Pupuk Majemuk Premium NPK 7/6/34 + ZnCuB",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/buamax-7-6-34-zncub.jpg",
        "badge": None,
        "buy_price": 475000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BUAMAX-151515",
        "name": "Buamax NPK 15.15.15",
        "description": "Pupuk Majemuk Premium Lite NPK 15/15/15",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/buamax-15-15-15.jpg",
        "badge": None,
        "buy_price": 525000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-BUAMAX-161616",
        "name": "Buamax NPK 16.16.16",
        "description": "Pupuk Majemuk Premium NPK 16/16/16",
        "unit": "Sak 50kg",
        "weight_kg": 50.0,
        "image_path": "inventory/products/buamax-16-16-16.jpg",
        "badge": None,
        "buy_price": 595000,
        "ppn_mode": "include_ppn",
        "notes": "FOT Gudang Sakura Biz's | Payment CASH | Des 2026",
    },
    {
        "code": "PPK-MIKROZIBOR",
        "name": "Mikrozibor Micro Zinc Copper (ZnCu)",
        "description": "Pupuk Mikro Premium ZnCu 10/12 & ZnCu 4/8",
        "unit": "Sak 25kg",
        "weight_kg": 25.0,
        "image_path": "inventory/products/mikrozibor-zncu.jpg",
        "badge": None,
        "buy_price": 0,
        "ppn_mode": "include_ppn",
        "notes": "Konfirmasi harga via telp/WA ke supplier",
        "keep_existing_price_if_set": True,
    },
]

SCHEMA_DDL = """
-- 1. Pastikan kolom & tabel modul Katalog Harga sudah tersedia (idempoten)
ALTER TABLE ledger_product ADD COLUMN IF NOT EXISTS unit varchar(50) NOT NULL DEFAULT 'Pcs';
ALTER TABLE ledger_product ADD COLUMN IF NOT EXISTS weight_kg DECIMAL(10,3) NOT NULL DEFAULT 1.000;
ALTER TABLE ledger_product ADD COLUMN IF NOT EXISTS image_path varchar(255) DEFAULT NULL;
ALTER TABLE ledger_product ADD COLUMN IF NOT EXISTS badge varchar(50) DEFAULT NULL;

CREATE TABLE IF NOT EXISTS inventory_product_supplier_prices (
    id BIGSERIAL PRIMARY KEY,
    entity_id char(32) DEFAULT NULL,
    product_id BIGINT NOT NULL,
    supplier_id BIGINT NOT NULL,
    buy_price DECIMAL(14,2) NOT NULL DEFAULT 0,
    ppn_mode varchar(20) NOT NULL DEFAULT 'non_ppn',
    notes varchar(255) NOT NULL DEFAULT '',
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    CONSTRAINT inv_psp_entity_fk FOREIGN KEY (entity_id) REFERENCES entity_entity (id) ON DELETE CASCADE,
    CONSTRAINT inv_psp_product_fk FOREIGN KEY (product_id) REFERENCES ledger_product (id) ON DELETE CASCADE,
    CONSTRAINT inv_psp_supplier_fk FOREIGN KEY (supplier_id) REFERENCES ledger_partner (id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS catalog_regions (
    id BIGSERIAL PRIMARY KEY,
    entity_id char(32) DEFAULT NULL,
    name varchar(150) NOT NULL,
    slug varchar(150) NOT NULL,
    shipping_rate_per_kg DECIMAL(12,2) NOT NULL DEFAULT 0,
    default_handling_fee DECIMAL(12,2) NOT NULL DEFAULT 0,
    whatsapp_contact varchar(50) DEFAULT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    CONSTRAINT catalog_regions_entity_fk FOREIGN KEY (entity_id) REFERENCES entity_entity (id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS catalog_pricing_rules (
    id BIGSERIAL PRIMARY KEY,
    entity_id char(32) DEFAULT NULL,
    product_id BIGINT NOT NULL,
    region_id BIGINT NOT NULL,
    shipping_override_flat DECIMAL(12,2) DEFAULT NULL,
    handling_fee_override DECIMAL(12,2) DEFAULT NULL,
    other_cost DECIMAL(12,2) NOT NULL DEFAULT 0,
    margin_type varchar(20) NOT NULL DEFAULT 'PERCENT',
    margin_value DECIMAL(12,2) NOT NULL DEFAULT 0,
    rounding_multiple INTEGER NOT NULL DEFAULT 1000,
    apply_pph_final BOOLEAN NOT NULL DEFAULT FALSE,
    pph_rate_percent DECIMAL(5,3) NOT NULL DEFAULT 0.500,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    updated_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    CONSTRAINT catalog_pricing_rules_uniq UNIQUE (product_id, region_id),
    CONSTRAINT catalog_pr_entity_fk FOREIGN KEY (entity_id) REFERENCES entity_entity (id) ON DELETE CASCADE,
    CONSTRAINT catalog_pr_product_fk FOREIGN KEY (product_id) REFERENCES ledger_product (id) ON DELETE CASCADE,
    CONSTRAINT catalog_pr_region_fk FOREIGN KEY (region_id) REFERENCES catalog_regions (id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS catalog_publications (
    id BIGSERIAL PRIMARY KEY,
    entity_id char(32) DEFAULT NULL,
    region_id BIGINT NOT NULL,
    slug varchar(160) NOT NULL UNIQUE,
    title varchar(200) NOT NULL,
    valid_until_text varchar(160) NOT NULL DEFAULT '',
    whatsapp_contact varchar(50) DEFAULT NULL,
    is_public BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    updated_at TIMESTAMP(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
    CONSTRAINT catalog_pub_entity_fk FOREIGN KEY (entity_id) REFERENCES entity_entity (id) ON DELETE CASCADE,
    CONSTRAINT catalog_pub_region_fk FOREIGN KEY (region_id) REFERENCES catalog_regions (id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS catalog_publication_items (
    id BIGSERIAL PRIMARY KEY,
    publication_id BIGINT NOT NULL,
    product_id BIGINT NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0,
    CONSTRAINT catalog_pub_items_uniq UNIQUE (publication_id, product_id),
    CONSTRAINT catalog_pi_pub_fk FOREIGN KEY (publication_id) REFERENCES catalog_publications (id) ON DELETE CASCADE,
    CONSTRAINT catalog_pi_prod_fk FOREIGN KEY (product_id) REFERENCES ledger_product (id) ON DELETE CASCADE
);
"""


def sql_lit(val: Optional[Any]) -> str:
    if val is None:
        return "NULL"
    if isinstance(val, bool):
        return "TRUE" if val else "FALSE"
    if isinstance(val, (int, float)):
        return str(val)
    return "'" + str(val).replace("'", "''") + "'"


def build_sql(entity_keyword: str) -> str:
    kw_clean = entity_keyword.lower().replace(" ", "")
    lines: List[str] = [
        "BEGIN;",
        SCHEMA_DDL.strip(),
        "",
        "DO $$",
        "DECLARE",
        "    v_entity_id char(32);",
        "    v_supplier_id BIGINT;",
        "    v_prod_id BIGINT;",
        "BEGIN",
        f"    SELECT id INTO v_entity_id",
        f"    FROM entity_entity",
        f"    WHERE LOWER(REPLACE(name, ' ', '')) LIKE {sql_lit('%' + kw_clean + '%')}",
        f"       OR LOWER(code) LIKE {sql_lit('%' + kw_clean[:4] + '%')}",
        f"    ORDER BY created_at ASC",
        f"    LIMIT 1;",
        "",
        f"    SELECT id INTO v_supplier_id",
        f"    FROM ledger_partner",
        f"    WHERE code = {sql_lit(SUPPLIER['code'])}",
        f"       OR LOWER(name) = LOWER({sql_lit(SUPPLIER['name'])})",
        f"    LIMIT 1;",
        "",
        "    IF v_supplier_id IS NULL THEN",
        "        INSERT INTO ledger_partner (entity_id, partner_type, code, name, phone, address, is_active, created_at, updated_at)",
        f"        VALUES (v_entity_id, {sql_lit(SUPPLIER['partner_type'])}, {sql_lit(SUPPLIER['code'])}, {sql_lit(SUPPLIER['name'])}, {sql_lit(SUPPLIER['phone'])}, {sql_lit(SUPPLIER['address'])}, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
        "        RETURNING id INTO v_supplier_id;",
        "    ELSE",
        "        UPDATE ledger_partner",
        f"        SET entity_id = COALESCE(v_entity_id, entity_id), partner_type = {sql_lit(SUPPLIER['partner_type'])}, address = {sql_lit(SUPPLIER['address'])}, is_active = TRUE, updated_at = CURRENT_TIMESTAMP",
        "        WHERE id = v_supplier_id;",
        "    END IF;",
    ]

    for idx, p in enumerate(PRODUCTS, start=1):
        code = sql_lit(p["code"])
        name = sql_lit(p["name"])
        desc = sql_lit(p["description"])
        unit = sql_lit(p["unit"])
        weight = f"{p['weight_kg']:.3f}"
        img = sql_lit(p["image_path"])
        badge = sql_lit(p["badge"])
        price = p["buy_price"]
        ppn_mode = sql_lit(p["ppn_mode"])
        notes = sql_lit(p["notes"])

        lines.append("")
        lines.append(f"    -- {idx}) {p['name']}")
        lines.append(f"    SELECT id INTO v_prod_id FROM ledger_product WHERE code = {code} LIMIT 1;")
        lines.append("    IF v_prod_id IS NULL THEN")
        lines.append("        INSERT INTO ledger_product (entity_id, product_type, code, name, description, unit, weight_kg, image_path, badge, is_active, created_at, updated_at)")
        lines.append(f"        VALUES (v_entity_id, 'goods', {code}, {name}, {desc}, {unit}, {weight}, {img}, {badge}, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)")
        lines.append("        RETURNING id INTO v_prod_id;")
        lines.append("    ELSE")
        img_update = f"image_path = {img}, " if p["image_path"] is not None else ""
        badge_update = f"badge = {badge}, " if p["badge"] is not None else ""
        lines.append("        UPDATE ledger_product")
        lines.append(f"        SET entity_id = COALESCE(v_entity_id, entity_id), name = {name}, description = {desc}, unit = {unit}, weight_kg = {weight}, {img_update}{badge_update}is_active = TRUE, updated_at = CURRENT_TIMESTAMP")
        lines.append("        WHERE id = v_prod_id;")
        lines.append("    END IF;")
        lines.append("    UPDATE inventory_product_supplier_prices SET is_active = FALSE WHERE product_id = v_prod_id AND supplier_id <> v_supplier_id;")

        if p.get("keep_existing_price_if_set"):
            lines.append("    IF NOT EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN")
            lines.append("        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)")
            lines.append(f"        VALUES (v_entity_id, v_prod_id, v_supplier_id, {price}, {ppn_mode}, {notes}, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);")
            lines.append("    END IF;")
        else:
            lines.append("    IF EXISTS (SELECT 1 FROM inventory_product_supplier_prices WHERE product_id = v_prod_id AND supplier_id = v_supplier_id) THEN")
            lines.append(f"        UPDATE inventory_product_supplier_prices SET buy_price = {price}, ppn_mode = {ppn_mode}, notes = {notes}, is_active = TRUE, updated_at = CURRENT_TIMESTAMP WHERE product_id = v_prod_id AND supplier_id = v_supplier_id;")
            lines.append("    ELSE")
            lines.append("        INSERT INTO inventory_product_supplier_prices (entity_id, product_id, supplier_id, buy_price, ppn_mode, notes, is_active, created_at, updated_at)")
            lines.append(f"        VALUES (v_entity_id, v_prod_id, v_supplier_id, {price}, {ppn_mode}, {notes}, TRUE, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP);")
            lines.append("    END IF;")

    lines.extend(
        [
            "",
            "    RAISE NOTICE 'Import selesai! entity_id=%, supplier_id=%', COALESCE(v_entity_id, 'NULL'), v_supplier_id;",
            "END $$;",
            "COMMIT;",
            "",
            "-- Ringkasan hasil import",
            "SELECT p.code, p.name, p.unit, p.weight_kg, sp.buy_price, sp.ppn_mode, COALESCE(p.badge, '-') AS badge, COALESCE(p.image_path, '-') AS image_path",
            "FROM ledger_product p",
            "JOIN inventory_product_supplier_prices sp ON sp.product_id = p.id AND sp.is_active = TRUE",
            f"WHERE p.code IN ({', '.join(sql_lit(p['code']) for p in PRODUCTS)})",
            "ORDER BY p.id ASC;",
        ]
    )
    return "\n".join(lines) + "\n"


def load_dotenv_database_url() -> Optional[str]:
    env_path = Path(__file__).resolve().parent.parent / ".env"
    if not env_path.is_file():
        return None
    for raw in env_path.read_text(encoding="utf-8", errors="ignore").splitlines():
        line = raw.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        if k.strip() == "DATABASE_URL":
            return v.strip().strip('"').strip("'")
    return None


def run_via_psycopg(database_url: str, sql_text: str) -> bool:
    driver = None
    try:
        import psycopg  # type: ignore
        driver = ("psycopg", psycopg)
    except ImportError:
        try:
            import psycopg2  # type: ignore
            driver = ("psycopg2", psycopg2)
        except ImportError:
            return False

    name, mod = driver
    print(f"[INFO] Menggunakan driver Python `{name}`...")
    with mod.connect(database_url) as conn:
        with conn.cursor() as cur:
            # Pisahkan query ringkasan di akhir agar bisa dicetak rapi
            main_sql, summary_sql = sql_text.split("-- Ringkasan hasil import", 1)
            cur.execute(main_sql)
            cur.execute(summary_sql)
            rows = cur.fetchall()
            cols = [desc[0] for desc in cur.description] if cur.description else []
            print("\n=== HASIL IMPORT KATALOG PT. AGRINDO ===")
            if cols:
                print(" | ".join(cols))
                print("-" * 100)
            for row in rows:
                print(" | ".join(str(x) for x in row))
        conn.commit()
    return True


def run_via_docker(container: str, db_user: str, db_name: str, sql_text: str) -> None:
    if not shutil.which("docker"):
        sys.exit("[ERROR] Perintah `docker` tidak ditemukan. Gunakan --mode psql atau install psycopg2.")
    cmd = [
        "docker",
        "exec",
        "-i",
        container,
        "psql",
        "-v",
        "ON_ERROR_STOP=1",
        "-U",
        db_user,
        "-d",
        db_name,
    ]
    print(f"[INFO] Menjalankan import via container Docker `{container}` (db={db_name}, user={db_user})...")
    proc = subprocess.run(cmd, input=sql_text, text=True)
    if proc.returncode != 0:
        sys.exit(proc.returncode)


def run_via_psql(database_url: str, sql_text: str) -> None:
    if not shutil.which("psql"):
        sys.exit("[ERROR] Perintah `psql` tidak ditemukan.")
    cmd = ["psql", "-v", "ON_ERROR_STOP=1", database_url]
    print("[INFO] Menjalankan import via `psql` lokal...")
    proc = subprocess.run(cmd, input=sql_text, text=True)
    if proc.returncode != 0:
        sys.exit(proc.returncode)


def main() -> None:
    parser = argparse.ArgumentParser(
        description="Import katalog pupuk PT. Agrindo Nusantara Fertilizer ke PostgreSQL tanpa build Rust."
    )
    parser.add_argument(
        "--mode",
        choices=["auto", "docker", "psycopg", "psql"],
        default="auto",
        help="Metode koneksi database (default: auto)",
    )
    parser.add_argument("--entity", default="nusasawit", help="Kata kunci nama entity (default: nusasawit)")
    parser.add_argument("--container", default="teknusa_rust_postgres", help="Nama container Postgres Docker")
    parser.add_argument("--db-user", default="teknusas_teknusa", help="User PostgreSQL")
    parser.add_argument("--db-name", default="teknusas_teknusa", help="Nama database PostgreSQL")
    parser.add_argument("--database-url", default=None, help="PostgreSQL URL (opsional; fallback ke env/.env)")
    parser.add_argument("--dry-run", action="store_true", help="Cetak SQL saja tanpa eksekusi ke database")
    args = parser.parse_args()

    sql_text = build_sql(args.entity)
    if args.dry_run:
        print(sql_text)
        return

    db_url = args.database_url or os.environ.get("DATABASE_URL") or load_dotenv_database_url()

    if args.mode == "docker":
        run_via_docker(args.container, args.db_user, args.db_name, sql_text)
    elif args.mode == "psycopg":
        if not db_url:
            sys.exit("[ERROR] --database-url atau DATABASE_URL wajib diisi untuk --mode psycopg.")
        if not run_via_psycopg(db_url, sql_text):
            sys.exit("[ERROR] Modul psycopg / psycopg2 belum terpasang.")
    elif args.mode == "psql":
        if not db_url:
            sys.exit("[ERROR] --database-url atau DATABASE_URL wajib diisi untuk --mode psql.")
        run_via_psql(db_url, sql_text)
    else:
        # auto: coba psycopg jika DATABASE_URL ada & driver terpasang, jika tidak langsung pakai docker exec psql
        if db_url and run_via_psycopg(db_url, sql_text):
            return
        run_via_docker(args.container, args.db_user, args.db_name, sql_text)


if __name__ == "__main__":
    main()

