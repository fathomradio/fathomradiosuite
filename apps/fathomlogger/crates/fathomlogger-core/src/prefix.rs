//! The prefix a call counts for, by the CQ WPX rules.

/// What follows a call and says nothing about where it is: the ways of
/// operating and the US licence classes.
const NOT_PLACES: &[&str] = &["QRP", "QRPP", "MM", "AM", "LH", "LGT", "AE", "AG", "KT"];

/// `K1` for `K1ABC`, `KH9` for `K1ABC/KH9` and `KH9/K1ABC`, `K4` for
/// `K1ABC/4`. A designator or call with no number gets a zero, as `XE0`.
pub fn wpx_prefix(call: &str) -> Option<String> {
    let call = call.trim().to_ascii_uppercase();
    let base = fathom_callsign::base_call(&call);
    let own = first_part(base)?;
    let mut parts = call.split('/');
    let before: Vec<&str> = parts.by_ref().take_while(|part| *part != base).collect();
    if let Some(place) = before.last() {
        return first_part(place);
    }
    for part in parts {
        if part.len() == 1 && part.as_bytes()[0].is_ascii_digit() {
            let letters = own.trim_end_matches(|c: char| c.is_ascii_digit());
            return Some(format!("{letters}{part}"));
        }
        if part.len() > 1 && !NOT_PLACES.contains(&part) {
            return first_part(part);
        }
    }
    Some(own)
}

/// Everything through the first number that follows a letter.
fn first_part(part: &str) -> Option<String> {
    let letter = part.find(|c: char| c.is_ascii_alphabetic())?;
    match part[letter..].find(|c: char| c.is_ascii_digit()) {
        Some(digit) => {
            let digit = letter + digit;
            let rest = part[digit..].find(|c: char| !c.is_ascii_digit());
            Some(part[..rest.map_or(part.len(), |n| digit + n)].to_string())
        }
        None => Some(format!("{}0", part.get(..2).unwrap_or(part))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_follow_the_wpx_rules() {
        for (call, prefix) in [
            ("K1ABC", "K1"),
            ("n0call", "N0"),
            ("K1ABC/P", "K1"),
            ("K1ABC/MM", "K1"),
            ("K1ABC/QRP", "K1"),
            ("K1ABC/AG", "K1"),
            ("K1ABC/4", "K4"),
            ("K1ABC/4/P", "K4"),
            ("K1ABC/P/4", "K4"),
            ("K1ABC/KH9", "KH9"),
            ("KH6/N0CALL", "KH6"),
            ("KH6/N0CALL/P", "KH6"),
            ("PA/K1ABC", "PA0"),
            ("F/K1ABC", "F0"),
            ("9A/K1ABC", "9A0"),
            ("9A1/K1ABC", "9A1"),
            ("3DA0/K1ABC", "3DA0"),
            ("S51/K1ABC", "S51"),
            ("VP2E/K1AMXT", "VP2"),
        ] {
            assert_eq!(wpx_prefix(call).as_deref(), Some(prefix), "{call}");
        }
        // A call with no number, and one with more than one digit.
        assert_eq!(first_part("XEABCD").as_deref(), Some("XE0"));
        assert_eq!(first_part("LY1000A").as_deref(), Some("LY1000"));
        assert_eq!(first_part("599"), None);
    }
}
