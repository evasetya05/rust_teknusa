use axum::extract::State;
use axum::response::Response;
use axum::Form;
use chrono::NaiveDateTime;
use sqlx::Row;
use tera::Context;

use crate::agent::providers::get_config;
use crate::auth::{redirect_with_session, render_page, SessionContext};
use crate::state::AppState;
use super::types::IdeGenerateForm;

pub async fn ide_konten_list(State(state): State<AppState>, session: SessionContext) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let rows = crate::db::pg_query(
        "SELECT id, teks, terkirim_telegram, created_at FROM post_media_idekonten ORDER BY created_at DESC LIMIT 30",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();

    let ide_list: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|r| {
            let dt: NaiveDateTime = r.get("created_at");
            serde_json::json!({
                "id": r.get::<i64, _>("id"),
                "teks": r.get::<String, _>("teks"),
                "terkirim_telegram": r.get::<bool, _>("terkirim_telegram"),
                "created_at": dt.format("%d %b %Y %H:%M").to_string(),
            })
        })
        .collect();

    let mut ctx = Context::new();
    ctx.insert("ide_list", &ide_list);
    render_page(&state, &session, "post_media/ide_konten.html", ctx)
}

pub async fn ide_konten_generate(
    State(state): State<AppState>,
    mut session: SessionContext,
    Form(form): Form<IdeGenerateForm>,
) -> Response {
    if let Err(resp) = session.require_auth_redirect() {
        return resp;
    }
    let kirim = form.kirim_telegram.as_deref() == Some("on");

    let histori_rows: Vec<String> = crate::db::pg_query_scalar(
        "SELECT teks FROM post_media_idekonten ORDER BY created_at DESC LIMIT 30",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    let histori = if histori_rows.is_empty() {
        "Belum ada histori".to_string()
    } else {
        histori_rows.into_iter().rev().collect::<Vec<_>>().join(", ")
    };

    let cfg = get_config(&state.config);
    let api_key = cfg.gemini.api_key;
    if api_key.is_empty() {
        session.push_flash("error", "Gagal generate ide: GEMINI_API_KEY belum diset.");
        return redirect_with_session(&state, &session.payload, "/post_media/ide-konten/");
    }

    let prompt = format!(
        "Buat 1 saja ide konten Instagram untuk edukasi petani sawit swadaya.\n\n\
         Aturan mutlak:\n\
         1. JANGAN gunakan ide yang mirip dengan daftar ini: {}\n\
         2. Hasilkan 1 kalimat pendek yang catchy (maks 10 kata) agar pas dijadikan gambar tipografi.\n\
         3. Langsung berikan teksnya, tanpa tanda kutip, tanpa penjelasan.",
        histori
    );

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        cfg.gemini.model
    );
    let resp = state
        .http_client
        .post(url)
        .header("x-goog-api-key", &api_key)
        .json(&serde_json::json!({
            "contents": [{"parts": [{"text": prompt}]}],
            "generationConfig": {"temperature": 1.2, "topP": 0.95}
        }))
        .timeout(std::time::Duration::from_secs(60))
        .send()
        .await;

    let ide_teks = match resp {
        Ok(r) if r.status().is_success() => {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            body["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_string()
        }
        Ok(r) => {
            session.push_flash("error", format!("Gagal generate ide: HTTP {}", r.status()));
            return redirect_with_session(&state, &session.payload, "/post_media/ide-konten/");
        }
        Err(e) => {
            session.push_flash("error", format!("Gagal generate ide: {}", e));
            return redirect_with_session(&state, &session.payload, "/post_media/ide-konten/");
        }
    };

    if ide_teks.is_empty() {
        session.push_flash("error", "Gagal generate ide: respon Gemini kosong.");
        return redirect_with_session(&state, &session.payload, "/post_media/ide-konten/");
    }

    let truncated: String = ide_teks.chars().take(255).collect();
    let inserted = crate::db::pg_query(
        "INSERT INTO post_media_idekonten (teks, terkirim_telegram, created_at) VALUES (?, FALSE, CURRENT_TIMESTAMP) RETURNING id",
    )
    .bind(&truncated)
    .fetch_one(&state.db)
    .await;

    // Keep max 30 entries
    let keep_ids: Vec<i64> = crate::db::pg_query_scalar(
        "SELECT id FROM post_media_idekonten ORDER BY created_at DESC LIMIT 30",
    )
    .fetch_all(&state.db)
    .await
    .unwrap_or_default();
    if keep_ids.len() == 30 {
        let min_keep = *keep_ids.iter().min().unwrap_or(&0);
        let _ = crate::db::pg_query("DELETE FROM post_media_idekonten WHERE id < ?")
            .bind(min_keep)
            .execute(&state.db)
            .await;
    }

    if kirim {
        let token = &state.config.telegram_bot_token;
        let chat_id = &state.config.telegram_chat_id;
        if token.is_empty() || chat_id.is_empty() {
            session.push_flash(
                "error",
                "Ide dibuat, namun TELEGRAM_BOT_TOKEN / TELEGRAM_CHAT_ID belum diset.",
            );
            return redirect_with_session(&state, &session.payload, "/post_media/ide-konten/");
        }
        let tg_url = format!("https://api.telegram.org/bot{}/sendMessage", token);
        let msg = format!("Ide Instagram Nusasawit hari ini:\n\n{}", truncated);
        let tg_res = state
            .http_client
            .post(tg_url)
            .json(&serde_json::json!({ "chat_id": chat_id, "text": msg }))
            .send()
            .await;
        if let Ok(r) = tg_res {
            if r.status().is_success() {
                if let Ok(ok) = inserted {
                    let _ = crate::db::pg_query(
                        "UPDATE post_media_idekonten SET terkirim_telegram = 1 WHERE id = ?",
                    )
                    .bind(ok.get::<i64, _>("id"))
                    .execute(&state.db)
                    .await;
                }
            }
        }
        session.push_flash(
            "success",
            format!("Ide baru dibuat dan dikirim ke Telegram: {}", truncated),
        );
    } else {
        session.push_flash("success", format!("Ide baru dibuat: {}", truncated));
    }

    redirect_with_session(&state, &session.payload, "/post_media/ide-konten/")
}

