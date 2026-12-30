// SPDX-License-Identifier: GPL-2.0-or-later

//! Random keys, join codes, and what is stored in place of a secret.

use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};

/// 32 characters that are hard to mistake for each other.
const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
/// Characters in a join code.
pub const CODE_LENGTH: usize = 8;

/// `N` bytes from the system's generator.
///
/// # Errors
///
/// The system has none. Nothing may be handed out then.
pub fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "this computer gave no random numbers".to_string())?;
    Ok(bytes)
}

/// Bytes as hexadecimal text.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The bytes of hexadecimal text, or none when it is not that.
#[must_use]
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

/// A new 256-bit key, as text.
///
/// # Errors
///
/// See [`random`].
pub fn key() -> Result<String, String> {
    random::<32>().map(|bytes| hex(&bytes))
}

/// A short random name for a device, which is not a secret.
///
/// # Errors
///
/// See [`random`].
pub fn id() -> Result<String, String> {
    random::<8>().map(|bytes| hex(&bytes))
}

/// What is kept of a key. A key is random, so a plain hash cannot be guessed.
#[must_use]
pub fn hash(key: &str) -> String {
    hex(digest(&SHA256, key.as_bytes()).as_ref())
}

/// A new join code of 40 random bits.
///
/// # Errors
///
/// See [`random`].
pub fn code() -> Result<String, String> {
    let bytes = random::<CODE_LENGTH>()?;
    Ok(bytes
        .iter()
        .map(|b| char::from(ALPHABET[usize::from(b & 31)]))
        .collect())
}

/// A code as typed, without the spaces, dashes and small letters.
#[must_use]
pub fn tidy(code: &str) -> String {
    code.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// The SHA-256 of a certificate in groups of four, as a person compares it.
#[must_use]
pub fn fingerprint(der: &[u8]) -> String {
    let text = hex(digest(&SHA256, der).as_ref()).to_uppercase();
    let groups: Vec<&str> = (0..text.len())
        .step_by(4)
        .map(|at| &text[at..at + 4])
        .collect();
    groups.join(" ")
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
}
