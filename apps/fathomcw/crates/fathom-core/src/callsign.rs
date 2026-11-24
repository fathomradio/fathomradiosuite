//! Amateur callsign extraction.
//!
//! The sender in a CW exchange is the call after `DE`. Other callsigns in the
//! same transmission are usually the station being answered, so they are not
//! spotted from that carrier.

/// True for ordinary amateur calls: `W1AW`, `N0CALL`, `KH6AABC`, `5B4AXAG`, `9A1A`.
#[must_use]
pub fn is_callsign(token: &str) -> bool {
    let s = token.trim().to_ascii_uppercase();
    let s = s.split('/').next().unwrap_or("");
    let b = s.as_bytes();
    style_a(b) || style_b(b)
}

/// A callsign shape that is worth spotting.
///
/// [`is_callsign`] accepts anything with a prefix, a digit, and a suffix.
/// Noise often decodes as that shape too (`E1EEEE`, `T1TTTT`). Those are
/// dropped before a spot is confirmed.
#[must_use]
pub fn is_plausible_callsign(token: &str) -> bool {
    let s = token.trim().to_ascii_uppercase();
    let base = s.split('/').next().unwrap_or("");
    if !is_callsign(base) {
        return false;
    }
    let mut counts = [0u8; 26];
    let mut letters = 0u8;
    for ch in base.bytes() {
        if ch.is_ascii_alphabetic() {
            letters += 1;
            counts[(ch - b'A') as usize] += 1;
        }
    }
    let most = counts.iter().copied().max().unwrap_or(0);
    if most >= 4 {
        return false;
    }
    if letters >= 5 && usize::from(most) * 2 > usize::from(letters) {
        return false;
    }
    true
}

/// How many times `call` is spelled in `text`, including a repeated call.
#[must_use]
pub fn call_occurrences(text: &str, call: &str) -> u32 {
    let want = call.split('/').next().unwrap_or(call).to_ascii_uppercase();
    tokenize(text)
        .into_iter()
        .filter(|token| {
            token
                .split('/')
                .next()
                .unwrap_or("")
                .eq_ignore_ascii_case(&want)
        })
        .count() as u32
}

/// Calls the station is sending, in order of appearance.
#[must_use]
pub fn extract_sending_calls(text: &str) -> Vec<String> {
    let tokens = tokenize(text);
    let mut after_de = Vec::new();
    for pair in tokens.windows(2) {
        if pair[0] == "DE" {
            if let Some(call) = normalize_call(pair[1]) {
                push_unique(&mut after_de, call);
            }
        }
    }
    if !after_de.is_empty() {
        return after_de;
    }
    let mut all = Vec::new();
    for token in tokens {
        if let Some(call) = normalize_call(token) {
            push_unique(&mut all, call);
        }
    }
    all
}

fn tokenize(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '/')
        .filter(|t| !t.is_empty())
        .collect()
}

fn normalize_call(token: &str) -> Option<String> {
    let up = token.to_ascii_uppercase();
    let base = up.split('/').next().unwrap_or("");
    if is_callsign(base) {
        Some(base.to_string())
    } else {
        None
    }
}

fn push_unique(out: &mut Vec<String>, call: String) {
    if !out.iter().any(|c| c == &call) {
        out.push(call);
    }
}

fn style_a(b: &[u8]) -> bool {
    // [A-Z]{1,2}[0-9][A-Z]{1,4}
    if !(3..=6).contains(&b.len()) {
        return false;
    }
    let prefix = if b.len() >= 4 && b[1].is_ascii_alphabetic() && b[0].is_ascii_alphabetic() {
        2
    } else if b[0].is_ascii_alphabetic() {
        1
    } else {
        return false;
    };
    let rest = &b[prefix..];
    if rest.len() < 2 || !rest[0].is_ascii_digit() {
        return false;
    }
    rest[1..].iter().all(|c| c.is_ascii_alphabetic()) && rest[1..].len() <= 4
}

fn style_b(b: &[u8]) -> bool {
    // [0-9][A-Z][0-9][A-Z]{1,4}   e.g. 5B4AXAG, 9A1A
    if !(4..=6).contains(&b.len()) {
        return false;
    }
    b[0].is_ascii_digit()
        && b[1].is_ascii_alphabetic()
        && b[2].is_ascii_digit()
        && b[3..].iter().all(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_common_calls() {
        for call in [
            "W1AW", "K1JT", "N4AXZR", "NQ4AXZI", "K3AXLR", "N0CALL", "KH6AABC", "AA1AXZAXZA", "5B4AXAG", "9A1A",
        ] {
            assert!(is_callsign(call), "{call}");
        }
    }

    #[test]
    fn rejects_reports_and_prosigns() {
        for token in ["CQ", "DE", "K", "599", "5NN", "73", "QRZ", "100W", "TEST"] {
            assert!(!is_callsign(token), "{token}");
        }
    }

    #[test]
    fn sender_is_the_call_after_de() {
        assert_eq!(
            extract_sending_calls("CQ CQ DE W1AW W1AW K"),
            vec!["W1AW".to_string()]
        );
        assert_eq!(
            extract_sending_calls("K1JT DE NQ4AXZI 599 14 K"),
            vec!["NQ4AXZI".to_string()]
        );
        assert_eq!(extract_sending_calls("W1AW/P"), vec!["W1AW".to_string()]);
    }

    #[test]
    fn garbage_that_looks_like_a_call_is_not_plausible() {
        assert!(is_plausible_callsign("W1AW"));
        assert!(is_plausible_callsign("N0CALL"));
        assert!(is_plausible_callsign("5B4AXAG"));
        assert!(!is_plausible_callsign("E1EEEE"));
        assert!(!is_plausible_callsign("T1TTTT"));
        assert!(!is_plausible_callsign("A1AAAA"));
        assert!(!is_plausible_callsign("CQ"));
        assert_eq!(call_occurrences("CQ DE W1AW W1AW K", "W1AW"), 2);
        assert_eq!(call_occurrences("K1JT DE NQ4AXZI", "NQ4AXZI"), 1);
    }
}
