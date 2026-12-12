//! Bearer tokens. The server keeps a SHA-256 hash and the environment-variable name a client
//! reads the token from, never the token itself.

use base64::Engine;
use rand::Rng;
use sha2::{Digest, Sha256};

/// The variable the CLI reads the operator token from.
pub const OPERATOR_ENV: &str = "FORGE_TOKEN";

pub fn new_operator_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!(
        "forge_op_{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

/// The variable `forge agent` reads its runner token from.
pub const RUNNER_ENV: &str = "FORGE_RUNNER_TOKEN";

pub fn new_runner_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!(
        "forge_rn_{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

/// Forge's own service credential, made fresh for each `forge serve` process and never shown.
pub fn service() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!(
        "forge_sv_{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
}

pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Compares two hashes without an early exit.
pub fn hashes_equal(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique_and_hash_stably() {
        let a = new_operator_token();
        let b = new_operator_token();
        assert_ne!(a, b);
        assert!(a.starts_with("forge_op_") && a.len() > 40);
        assert_eq!(hash(&a), hash(&a));
        assert!(hashes_equal(&hash(&a), &hash(&a)));
        assert!(!hashes_equal(&hash(&a), &hash(&b)));
    }
}
