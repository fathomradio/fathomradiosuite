// SPDX-License-Identifier: MIT

//! Random keys, join codes, and what is stored in place of a secret.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};

/// 32 characters that are hard to mistake for each other.
const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
pub(crate) const CODE_LENGTH: usize = 8;

/// `N` bytes from the system's generator.
///
/// # Errors
///
/// The system has none. Nothing may be handed out then.
fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "this computer gave no random numbers".to_string())?;
    Ok(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

/// A new 256-bit key, as text.
pub(crate) fn key() -> Result<String, String> {
    random::<32>().map(|bytes| hex(&bytes))
}

/// A short random name for a device, which is not a secret.
pub(crate) fn id() -> Result<String, String> {
    random::<8>().map(|bytes| hex(&bytes))
}

/// What is kept of a key. A key is random, so a plain hash cannot be guessed.
pub(crate) fn hash(key: &str) -> String {
    hex(digest(&SHA256, key.as_bytes()).as_ref())
}

/// A new join code of 40 random bits.
pub(crate) fn code() -> Result<String, String> {
    let bytes = random::<CODE_LENGTH>()?;
    Ok(bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(b & 31)]))
        .collect())
}

/// A code as typed, without the spaces, dashes and small letters.
pub(crate) fn tidy(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// The SHA-256 of a certificate in groups of four, as a person compares it.
pub(crate) fn fingerprint(der: &[u8]) -> String {
    let text = hex(digest(&SHA256, der).as_ref()).to_uppercase();
    let groups: Vec<&str> = (0..text.len())
        .step_by(4)
        .map(|at| &text[at..at + 4])
        .collect();
    groups.join(" ")
}

/// A password can be guessed, so it is stored with Argon2id.
pub(crate) fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::encode_b64(&random::<16>()?).map_err(|e| e.to_string())?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|e| e.to_string())
}

/// Slow on purpose. Call it without holding a lock others need.
pub(crate) fn password_fits(password: &str, stored: &str) -> bool {
    PasswordHash::new(stored).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_and_keys_have_their_shape() {
        let code = code().unwrap();
        assert_eq!(code.len(), CODE_LENGTH);
        assert!(code.bytes().all(|b| ALPHABET.contains(&b)));
        assert_eq!(tidy("ab2c-d3 e4\n"), "AB2CD3E4");
        let key = key().unwrap();
        assert_eq!(key.len(), 64);
        assert_ne!(key, super::key().unwrap());
        assert_eq!(hex(&from_hex(&key).unwrap()), key);
        assert_eq!(from_hex("0g"), None);
        assert_eq!(from_hex("é1"), None);
        let print = fingerprint(b"x");
        assert_eq!(print.split(' ').count(), 16);
        assert!(print.starts_with("2D71 1642 "), "{print}");
    }

    #[test]
    fn a_stored_password_fits_only_itself() {
        let stored = hash_password("correct horse battery").unwrap();
        assert!(stored.starts_with("$argon2id$"));
        assert!(password_fits("correct horse battery", &stored));
        assert!(!password_fits("correct horse batterz", &stored));
        assert!(!password_fits("", "not a hash"));
    }
}
