use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use base64::Engine;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::models::FlashMessage;
use super::password::constant_time_eq;

type HmacSha256 = Hmac<Sha256>;

pub const SESSION_COOKIE_NAME: &str = "teknusa_session";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionPayload {
    pub user_id: Option<i32>,
    pub current_entity_id: String,
    #[serde(default)]
    pub flashes: Vec<FlashMessage>,
}

impl Default for SessionPayload {
    fn default() -> Self {
        Self {
            user_id: None,
            current_entity_id: "all".to_string(),
            flashes: Vec::new(),
        }
    }
}

fn sign_data(secret: &str, payload_b64: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(payload_b64.as_bytes());
    B64URL.encode(mac.finalize().into_bytes())
}

pub fn encode_session_cookie(secret: &str, payload: &SessionPayload) -> String {
    let json = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let payload_b64 = B64URL.encode(json);
    let sig = sign_data(secret, &payload_b64);
    format!("{}.{}", payload_b64, sig)
}

pub fn decode_session_cookie(secret: &str, raw: &str) -> Option<SessionPayload> {
    let (payload_b64, sig_b64) = raw.split_once('.')?;
    let expected_sig = sign_data(secret, payload_b64);
    if !constant_time_eq(sig_b64.as_bytes(), expected_sig.as_bytes()) {
        return None;
    }
    let json_bytes = B64URL.decode(payload_b64).ok()?;
    serde_json::from_slice::<SessionPayload>(&json_bytes).ok()
}

pub fn build_session_cookie_header(secret: &str, payload: &SessionPayload) -> HeaderValue {
    let val = encode_session_cookie(secret, payload);
    let cookie = format!(
        "{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=1209600",
        SESSION_COOKIE_NAME, val
    );
    HeaderValue::from_str(&cookie)
        .unwrap_or_else(|_| HeaderValue::from_static("teknusa_session=; Path=/"))
}

pub fn clear_session_cookie_header() -> HeaderValue {
    HeaderValue::from_static("teknusa_session=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

pub(crate) fn extract_cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_cookie_roundtrip_and_tamper() {
        let secret = "test-secret-key";
        let payload = SessionPayload {
            user_id: Some(42),
            current_entity_id: "abc123".to_string(),
            flashes: vec![FlashMessage {
                level: "success".to_string(),
                text: "Saved!".to_string(),
            }],
        };
        let encoded = encode_session_cookie(secret, &payload);
        let decoded = decode_session_cookie(secret, &encoded).expect("should decode");
        assert_eq!(decoded.user_id, Some(42));
        assert_eq!(decoded.current_entity_id, "abc123");
        assert_eq!(decoded.flashes.len(), 1);
        assert!(decode_session_cookie("wrong-secret", &encoded).is_none());
    }
}

