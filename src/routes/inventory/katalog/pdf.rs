use std::io::Cursor;
use std::path::Path;

use anyhow::Result;
use image::codecs::jpeg::JpegEncoder;
use image::ColorType;
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};
use uuid::Uuid;

use super::types::PublicCatalogView;

/// Resizes uploaded product photo to fit inside 600x600px and compresses as JPEG (quality 78)
/// so generated WhatsApp catalog PDFs stay lightweight.
pub fn compress_and_save_product_image(media_root: &Path, raw_bytes: &[u8]) -> Result<String> {
    let img = image::load_from_memory(raw_bytes)?;
    let resized = img.thumbnail(600, 600);
    let rgb = resized.to_rgb8();

    let mut jpeg_buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg_buf, 78);
    encoder.encode(
        rgb.as_raw(),
        rgb.width(),
        rgb.height(),
        ColorType::Rgb8.into(),
    )?;

    let rel = format!("inventory/products/{}.jpg", Uuid::new_v4().simple());
    let dest = media_root.join(&rel);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&dest, &jpeg_buf)?;
    Ok(rel)
}

struct PreparedJpeg {
    bytes: Vec<u8>,
    width: u32,
    height: u32,
}

fn load_image_as_jpeg(path: &Path) -> Option<PreparedJpeg> {
    let raw = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&raw).ok()?;
    let resized = img.thumbnail(480, 480);
    let rgb = resized.to_rgb8();
    let w = rgb.width();
    let h = rgb.height();
    let mut out = Cursor::new(Vec::new());
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 76);
    encoder
        .encode(rgb.as_raw(), w, h, ColorType::Rgb8.into())
        .ok()?;
    Some(PreparedJpeg {
        bytes: out.into_inner(),
        width: w,
        height: h,
    })
}

/// Sanitizes UTF-8 text to WinAnsi-safe ASCII/Latin-1 bytes for built-in PDF Helvetica fonts.
fn pdf_text_bytes(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| {
            if c.is_ascii() && !c.is_control() {
                c as u8
            } else {
                match c {
                    '–' | '—' => b'-',
                    '“' | '”' => b'"',
                    '‘' | '’' => b'\'',
                    '•' => b'-',
                    '×' => b'x',
                    _ => b' ',
                }
            }
        })
        .collect()
}

fn wrap_text(s: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();

    for word in s.split_whitespace() {
        if current.is_empty() {
            if word.len() > max_chars {
                current.push_str(&word[..max_chars.min(word.len())]);
            } else {
                current.push_str(word);
            }
        } else if current.len() + 1 + word.len() <= max_chars {
            current.push(' ');
            current.push_str(word);
        } else {
            lines.push(current);
            if lines.len() >= max_lines {
                return lines;
            }
            current = if word.len() > max_chars {
                word[..max_chars.min(word.len())].to_string()
            } else {
                word.to_string()
            };
        }
    }
    if !current.is_empty() && lines.len() < max_lines {
        lines.push(current);
    }
    lines
}

fn draw_rect_fill(content: &mut Content, x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32) {
    content.save_state();
    content.set_fill_rgb(r, g, b);
    content.rect(x, y, w, h);
    content.fill_nonzero();
    content.restore_state();
}

fn draw_rect_stroke(
    content: &mut Content,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    g: f32,
    b: f32,
    line_width: f32,
) {
    content.save_state();
    content.set_stroke_rgb(r, g, b);
    content.set_line_width(line_width);
    content.rect(x, y, w, h);
    content.stroke();
    content.restore_state();
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    content: &mut Content,
    font_name: &[u8],
    size: f32,
    x: f32,
    y: f32,
    r: f32,
    g: f32,
    b: f32,
    text: &str,
) {
    let bytes = pdf_text_bytes(text);
    content.save_state();
    content.set_fill_rgb(r, g, b);
    content.begin_text();
    content.set_font(Name(font_name), size);
    content.next_line(x, y);
    content.show(Str(&bytes));
    content.end_text();
    content.restore_state();
}

/// Generates a lightweight A4 catalog PDF strictly from `PublicCatalogView`.
/// Privacy guarantee: supplier, warehouse, HPP, shipping, handling, tax, and margin
/// are structurally absent from `PublicCatalogView` and can never appear in the PDF.
pub fn generate_catalog_pdf(catalog: &PublicCatalogView, media_root: &Path) -> Result<Vec<u8>> {
    let page_w: f32 = 595.28;
    let page_h: f32 = 841.89;
    let margin_x: f32 = 30.0;
    let header_h: f32 = 90.0;
    let footer_h: f32 = 36.0;

    let cols: usize = 3;
    let rows: usize = 3;
    let per_page: usize = cols * rows;
    let gap_x: f32 = 14.0;
    let gap_y: f32 = 14.0;
    let card_w: f32 = (page_w - margin_x * 2.0 - gap_x * (cols as f32 - 1.0)) / cols as f32;
    let card_h: f32 = 216.0;

    let mut pdf = Pdf::new();
    let mut next_id: i32 = 1;
    let mut alloc = || -> Ref {
        let r = Ref::new(next_id);
        next_id += 1;
        r
    };

    let catalog_id = alloc();
    let page_tree_id = alloc();
    let font_regular_id = alloc();
    let font_bold_id = alloc();

    // Preload and embed JPEG images once for items that have photos
    let mut image_refs: Vec<Option<(Ref, String, u32, u32)>> = Vec::with_capacity(catalog.items.len());
    for (idx, item) in catalog.items.iter().enumerate() {
        let prepared = item
            .image_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .and_then(|rel| load_image_as_jpeg(&media_root.join(rel)));

        if let Some(jpeg) = prepared {
            let img_ref = alloc();
            let img_name = format!("Im{}", idx);
            let mut xobj = pdf.image_xobject(img_ref, &jpeg.bytes);
            xobj.filter(Filter::DctDecode);
            xobj.width(jpeg.width as i32);
            xobj.height(jpeg.height as i32);
            xobj.color_space().device_rgb();
            xobj.bits_per_component(8);
            xobj.finish();
            image_refs.push(Some((img_ref, img_name, jpeg.width, jpeg.height)));
        } else {
            image_refs.push(None);
        }
    }

    let total_pages = catalog.items.len().max(1).div_ceil(per_page);
    let mut page_ids: Vec<Ref> = Vec::with_capacity(total_pages);

    for page_idx in 0..total_pages {
        let page_id = alloc();
        let content_id = alloc();
        page_ids.push(page_id);

        let start = page_idx * per_page;
        let end = (start + per_page).min(catalog.items.len());
        let page_items = if start < catalog.items.len() {
            &catalog.items[start..end]
        } else {
            &[]
        };

        let mut content = Content::new();

        // Page background (clean subtle off-white)
        draw_rect_fill(&mut content, 0.0, 0.0, page_w, page_h, 0.975, 0.98, 0.99);

        // Header banner
        let header_y = page_h - header_h;
        draw_rect_fill(&mut content, 0.0, header_y, page_w, header_h, 0.09, 0.24, 0.49);
        draw_rect_fill(&mut content, 0.0, header_y, page_w, 4.0, 0.96, 0.62, 0.04);

        let title_str = if catalog.title.trim().is_empty() {
            format!("KATALOG HARGA - {}", catalog.region_name)
        } else {
            catalog.title.clone()
        };
        draw_text(
            &mut content,
            b"F2",
            17.0,
            margin_x,
            page_h - 32.0,
            1.0,
            1.0,
            1.0,
            &title_str,
        );

        let subtitle = if !catalog.entity_name.trim().is_empty() {
            format!("{}  |  Wilayah Tujuan: {}", catalog.entity_name, catalog.region_name)
        } else {
            format!("Wilayah Tujuan: {}", catalog.region_name)
        };
        draw_text(
            &mut content,
            b"F1",
            10.0,
            margin_x,
            page_h - 52.0,
            0.86,
            0.92,
            1.0,
            &subtitle,
        );

        let valid_text = if catalog.valid_until_text.trim().is_empty() {
            "Harga dapat berubah sewaktu-waktu".to_string()
        } else {
            catalog.valid_until_text.clone()
        };
        draw_text(
            &mut content,
            b"F2",
            9.5,
            margin_x,
            page_h - 70.0,
            1.0,
            0.91,
            0.55,
            &valid_text,
        );

        // Draw product cards grid
        let grid_top = header_y - 16.0;
        let mut page_xobjects: Vec<(String, Ref)> = Vec::new();

        if page_items.is_empty() {
            draw_text(
                &mut content,
                b"F1",
                12.0,
                margin_x,
                grid_top - 40.0,
                0.35,
                0.40,
                0.48,
                "Belum ada produk yang dipilih pada katalog ini.",
            );
        }

        for (slot, item) in page_items.iter().enumerate() {
            let global_idx = start + slot;
            let col = slot % cols;
            let row = slot / cols;

            let cx = margin_x + (col as f32) * (card_w + gap_x);
            let cy = grid_top - ((row + 1) as f32) * card_h - (row as f32) * gap_y;

            // Card white surface & border
            draw_rect_fill(&mut content, cx, cy, card_w, card_h, 1.0, 1.0, 1.0);
            draw_rect_stroke(&mut content, cx, cy, card_w, card_h, 0.85, 0.88, 0.92, 0.8);

            // Image frame area at top of card
            let img_pad = 8.0;
            let img_box_x = cx + img_pad;
            let img_box_w = card_w - img_pad * 2.0;
            let img_box_h = 114.0;
            let img_box_y = cy + card_h - img_pad - img_box_h;

            draw_rect_fill(
                &mut content,
                img_box_x,
                img_box_y,
                img_box_w,
                img_box_h,
                0.96,
                0.97,
                0.985,
            );

            if let Some((img_ref, ref img_name, iw, ih)) = image_refs[global_idx] {
                page_xobjects.push((img_name.clone(), img_ref));
                let scale = (img_box_w / iw as f32).min(img_box_h / ih as f32);
                let draw_w = iw as f32 * scale;
                let draw_h = ih as f32 * scale;
                let draw_x = img_box_x + (img_box_w - draw_w) / 2.0;
                let draw_y = img_box_y + (img_box_h - draw_h) / 2.0;

                content.save_state();
                content.transform([draw_w, 0.0, 0.0, draw_h, draw_x, draw_y]);
                content.x_object(Name(img_name.as_bytes()));
                content.restore_state();
            } else {
                draw_text(
                    &mut content,
                    b"F1",
                    8.5,
                    img_box_x + img_box_w / 2.0 - 26.0,
                    img_box_y + img_box_h / 2.0 - 3.0,
                    0.58,
                    0.63,
                    0.70,
                    "Foto Produk",
                );
            }

            // Optional Badge pill
            if !item.badge.trim().is_empty() {
                let badge_label: String = item.badge.trim().chars().take(16).collect();
                let badge_w = (badge_label.len() as f32 * 4.8 + 12.0).min(img_box_w - 6.0);
                let badge_h = 15.0;
                let bx = img_box_x + 4.0;
                let by = img_box_y + img_box_h - badge_h - 4.0;
                draw_rect_fill(&mut content, bx, by, badge_w, badge_h, 0.88, 0.25, 0.25);
                draw_text(
                    &mut content,
                    b"F2",
                    7.5,
                    bx + 5.0,
                    by + 4.5,
                    1.0,
                    1.0,
                    1.0,
                    &badge_label,
                );
            }

            // Product name (up to 2 lines)
            let name_lines = wrap_text(&item.name, 26, 2);
            let mut text_y = img_box_y - 15.0;
            for line in &name_lines {
                draw_text(
                    &mut content,
                    b"F2",
                    9.5,
                    cx + img_pad,
                    text_y,
                    0.10,
                    0.14,
                    0.22,
                    line,
                );
                text_y -= 12.0;
            }

            // Packaging / Unit
            let unit_line = format!("Kemasan: {}", item.unit);
            let unit_trimmed: String = unit_line.chars().take(30).collect();
            draw_text(
                &mut content,
                b"F1",
                8.0,
                cx + img_pad,
                cy + 40.0,
                0.42,
                0.47,
                0.55,
                &unit_trimmed,
            );

            // Price strip at card bottom
            draw_rect_fill(&mut content, cx + 1.0, cy + 1.0, card_w - 2.0, 33.0, 0.93, 0.96, 1.0);
            if item.is_call_for_price {
                draw_text(
                    &mut content,
                    b"F2",
                    9.0,
                    cx + img_pad,
                    cy + 14.0,
                    0.75,
                    0.35,
                    0.05,
                    &item.final_price_fmt,
                );
            } else {
                let price_y = if item.price_per_kg_fmt.is_empty() {
                    cy + 13.0
                } else {
                    cy + 19.0
                };
                draw_text(
                    &mut content,
                    b"F2",
                    11.5,
                    cx + img_pad,
                    price_y,
                    0.09,
                    0.24,
                    0.56,
                    &item.final_price_fmt,
                );
                if !item.price_per_kg_fmt.is_empty() {
                    draw_text(
                        &mut content,
                        b"F1",
                        7.8,
                        cx + img_pad,
                        cy + 7.5,
                        0.32,
                        0.40,
                        0.52,
                        &item.price_per_kg_fmt,
                    );
                }
            }
        }

        // Footer bar
        draw_rect_fill(&mut content, 0.0, 0.0, page_w, footer_h, 0.94, 0.955, 0.975);
        draw_rect_fill(&mut content, 0.0, footer_h, page_w, 1.0, 0.84, 0.87, 0.91);

        let wa_footer = if !catalog.whatsapp_contact.trim().is_empty() {
            format!("Pemesanan via WhatsApp: {}", catalog.whatsapp_contact.trim())
        } else {
            format!("Katalog Wilayah {}", catalog.region_name)
        };
        draw_text(
            &mut content,
            b"F2",
            9.0,
            margin_x,
            14.0,
            0.12,
            0.20,
            0.35,
            &wa_footer,
        );

        let page_num_str = format!("Halaman {} / {}", page_idx + 1, total_pages);
        draw_text(
            &mut content,
            b"F1",
            8.5,
            page_w - margin_x - 65.0,
            14.0,
            0.40,
            0.46,
            0.54,
            &page_num_str,
        );

        let stream_bytes = content.finish();
        pdf.stream(content_id, &stream_bytes);

        let mut page = pdf.page(page_id);
        page.parent(page_tree_id);
        page.media_box(Rect::new(0.0, 0.0, page_w, page_h));
        page.contents(content_id);
        {
            let mut resources = page.resources();
            {
                let mut fonts = resources.fonts();
                fonts.pair(Name(b"F1"), font_regular_id);
                fonts.pair(Name(b"F2"), font_bold_id);
            }
            if !page_xobjects.is_empty() {
                let mut xobjs = resources.x_objects();
                for (name, r) in page_xobjects {
                    xobjs.pair(Name(name.as_bytes()), r);
                }
            }
        }
        page.finish();
    }

    pdf.type1_font(font_regular_id).base_font(Name(b"Helvetica"));
    pdf.type1_font(font_bold_id)
        .base_font(Name(b"Helvetica-Bold"));

    pdf.pages(page_tree_id)
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);
    pdf.catalog(catalog_id).pages(page_tree_id);

    Ok(pdf.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::inventory::katalog::types::PublicCatalogItem;

    #[test]
    fn test_generate_catalog_pdf_produces_valid_pdf() {
        let view = PublicCatalogView {
            publication_id: 1,
            slug: "sandai-des-2026".to_string(),
            title: "Katalog Harga Sandai".to_string(),
            region_name: "Sandai".to_string(),
            valid_until_text: "Berlaku s/d 31 Desember 2026".to_string(),
            whatsapp_contact: "08123456789".to_string(),
            whatsapp_url: "https://wa.me/628123456789".to_string(),
            entity_name: "Teknusa".to_string(),
            entity_logo_url: None,
            is_public: true,
            items: vec![
                PublicCatalogItem {
                    product_id: 1,
                    name: "Beras Premium Wangi 25kg".to_string(),
                    unit: "Karung 25kg".to_string(),
                    weight_kg: 25.0,
                    badge: "Best Seller".to_string(),
                    image_path: None,
                    image_url: None,
                    final_price_rp: 345_000,
                    final_price_fmt: "Rp 345.000".to_string(),
                    price_per_kg_fmt: "~ Rp 13.800 / kg".to_string(),
                    is_call_for_price: false,
                },
                PublicCatalogItem {
                    product_id: 2,
                    name: "Mikrozibor Micro Zinc Copper".to_string(),
                    unit: "Sak 25kg".to_string(),
                    weight_kg: 25.0,
                    badge: "PO".to_string(),
                    image_path: None,
                    image_url: None,
                    final_price_rp: 0,
                    final_price_fmt: "Konfirmasi Harga (WA/Telp)".to_string(),
                    price_per_kg_fmt: String::new(),
                    is_call_for_price: true,
                },
            ],
        };

        let bytes = generate_catalog_pdf(&view, Path::new("media")).expect("pdf should generate");
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.len() > 500);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Sandai"));
        assert!(text.contains("Rp 345.000"));
        assert!(!text.contains("HPP"));
        assert!(!text.contains("Supplier"));
    }
}

