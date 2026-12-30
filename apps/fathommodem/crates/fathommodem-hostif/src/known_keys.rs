// SPDX-License-Identifier: GPL-2.0-or-later

//! The operator's list of signing keys and whose they are.
//!
//! One key on each line: the 64 hexadecimal digits of an ed25519 public
//! key, a space, and a name. Blank lines and lines starting with `#` are
//! skipped. The list only labels what was received; it never decides
//! whether a file is received or kept.

use std::collections::BTreeMap;

use fathommodem_broadcast::SignatureStatus;

/// Longest name, in characters.
const MAX_NAME: usize = 64;

/// Public keys with the names the operator gave them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownKeys {
    names: BTreeMap<[u8; 32], String>,
}

/// Who signed a received file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signer<'a> {
    /// A key on the list, with its name. The signature is valid.
    Known(&'a str),
    /// A key that is not on the list. The signature is valid.
    Unknown,
    /// Nobody can be named: the signature is missing or does not match.
    /// An invalid signature that carries a listed key ends up here too.
    None,
}

impl KnownKeys {
    /// Read a list.
    ///
    /// # Errors
    ///
    /// A message with the line number for a line that is not a key and a
    /// name, or that repeats a key. No part of the list is then used.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut names = BTreeMap::new();
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fail = |why: &str| format!("line {}: {why}", i + 1);
            let (key, name) = line
                .split_once(char::is_whitespace)
                .ok_or_else(|| fail("expected a key and a name"))?;
            let key = parse_key(key).ok_or_else(|| fail("a key is 64 hexadecimal digits"))?;
            let name = name.trim();
            if name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
                return Err(fail("a name is up to 64 printable characters"));
            }
            if names.insert(key, name.to_string()).is_some() {
                return Err(fail("this key is already listed"));
            }
        }
        Ok(Self { names })
    }

    /// Number of keys.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Whether the list has no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Who made this signature.
    #[must_use]
    pub fn signer(&self, status: &SignatureStatus) -> Signer<'_> {
        match status {
            SignatureStatus::Valid(key) => self
                .names
                .get(key)
                .map_or(Signer::Unknown, |n| Signer::Known(n)),
            SignatureStatus::Invalid(_) | SignatureStatus::Unsigned => Signer::None,
        }
    }
}

fn parse_key(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::{KnownKeys, Signer};
    use fathommodem_broadcast::SignatureStatus::{Invalid, Unsigned, Valid};

    #[test]
    fn names_only_valid_signatures_by_listed_keys() {
        let text = format!(
            "\u{feff}# the net\r\n\r\n{} Net control, K1AMXT\r\n  {}\tClub\n",
            "0a".repeat(32),
            "FF".repeat(32)
        );
        let keys = KnownKeys::parse(&text).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(
            keys.signer(&Valid([10; 32])),
            Signer::Known("Net control, K1AMXT")
        );
        assert_eq!(keys.signer(&Valid([255; 32])), Signer::Known("Club"));
        assert_eq!(keys.signer(&Valid([1; 32])), Signer::Unknown);
        // Anyone can put a listed key on a file they did not sign.
        assert_eq!(keys.signer(&Invalid([10; 32])), Signer::None);
        assert_eq!(keys.signer(&Unsigned), Signer::None);
        assert!(KnownKeys::parse("# none yet\n").unwrap().is_empty());
    }

    #[test]
    fn a_bad_line_is_refused_by_number() {
        let good = "0a".repeat(32);
        for (line, why) in [
            (good.clone(), "expected a key and a name"),
            (format!("{} A", &good[2..]), "64 hexadecimal"),
            (format!("{}é A", &good[2..]), "64 hexadecimal"),
            (format!("+{} A", &good[1..]), "64 hexadecimal"),
            (
                format!("{} {}", "0b".repeat(32), "n".repeat(65)),
                "up to 64",
            ),
            (format!("{} a\u{1b}[2J", "0b".repeat(32)), "printable"),
            (format!("{} Again", good.to_uppercase()), "already listed"),
        ] {
            let err = KnownKeys::parse(&format!("{good} One\n{line}\n")).unwrap_err();
            assert!(err.starts_with("line 2: ") && err.contains(why), "{err}");
        }
    }
}
