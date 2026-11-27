use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use pbkdf2::pbkdf2_hmac;
use rand::distributions::Alphanumeric;
use rand::Rng;
use sha2::Sha256;

const DEFAULT_PBKDF2_ITERATIONS: u32 = 100_000;

pub fn hash_django_password(password: &str) -> String {
    let salt: String = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(22)
        .map(char::from)
        .collect();
    hash_django_password_with_salt(password, &salt, DEFAULT_PBKDF2_ITERATIONS)
}

pub fn hash_django_password_with_salt(password: &str, salt: &str, iterations: u32) -> String {
    let mut dk = [0u8; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), iterations, &mut dk);
    let encoded_hash = B64.encode(dk);
    format!("pbkdf2_sha256${}${}${}", iterations, salt, encoded_hash)
}

pub fn verify_django_password(password: &str, encoded: &str) -> bool {
    let parts: Vec<&str> = encoded.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2_sha256" {
        return false;
    }
    let iterations: u32 = match parts[1].parse() {
        Ok(v) if v > 0 => v,
        _ => return false,
    };
    let salt = parts[2];
    let expected_bytes = match B64.decode(parts[3]) {
        Ok(b) => b,
        Err(_) => return false,
    };
    let mut dk = vec![0u8; expected_bytes.len()];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), iterations, &mut dk);
    constant_time_eq(&dk, &expected_bytes)
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_django_pbkdf2_hash_and_verify() {
        let encoded = hash_django_password("SecretPass123!");
        assert!(encoded.starts_with("pbkdf2_sha256$100000$"));
        assert!(verify_django_password("SecretPass123!", &encoded));
        assert!(!verify_django_password("WrongPass", &encoded));
    }

    #[test]
    fn test_django_known_format_verify() {
        let encoded = hash_django_password_with_salt("admin123", "testSalt1234", 1000);
        assert!(verify_django_password("admin123", &encoded));
        assert!(!verify_django_password("admin124", &encoded));
    }
}

