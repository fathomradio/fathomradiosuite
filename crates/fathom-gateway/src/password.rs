// SPDX-License-Identifier: GPL-2.0-or-later

//! The shared password, as it is stored.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use fathom_pairing::secret::random;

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
    fn a_stored_password_fits_only_itself() {
        let stored = hash_password("correct horse battery").unwrap();
        assert!(stored.starts_with("$argon2id$"));
        assert!(password_fits("correct horse battery", &stored));
        assert!(!password_fits("correct horse batterz", &stored));
        assert!(!password_fits("", "not a hash"));
    }
}
