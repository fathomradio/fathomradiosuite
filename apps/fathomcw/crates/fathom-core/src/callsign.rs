//! Amateur callsign extraction.
//!
//! The sender in a CW exchange is the call after `DE`. Other callsigns in the
//! same transmission are usually the station being answered, so they are not
//! spotted from that carrier.

/// True for ordinary amateur calls: `W1AMXY`, `N0CALL`, `K6ABCD`, `5B4XG`, `9A1X`.
/// A portable call (`W1AMXY/4`, `DL/W1AMXY`) counts by its home call.
#[must_use]
pub fn is_callsign(token: &str) -> bool {
    let s = token.trim().to_ascii_uppercase();
    let b = base_call(&s).as_bytes();
    call_shape(b)
}

/// Every shape a home call can take.
fn call_shape(b: &[u8]) -> bool {
    style_a(b) || style_b(b) || style_c(b) || style_event(b)
}

/// The home call inside a portable call: `W1AMXY` from `W1AMXY/4`, `DL/W1AMXY`,
/// or `W1AMXY/P`. A token with no `/` is returned as it is.
#[must_use]
pub fn base_call(call: &str) -> &str {
    let call = call.trim();
    if !call.contains('/') {
        return call;
    }
    let parts: Vec<&str> = call.split('/').collect();
    let is_home = |part: &str| {
        let up = part.to_ascii_uppercase();
        call_shape(up.as_bytes())
    };
    // `KH6/W1AMXY`: both halves are call-shaped. The home call is the longer.
    parts
        .iter()
        .copied()
        .filter(|part| is_home(part))
        .max_by_key(|part| part.len())
        .unwrap_or(parts[0])
}

/// The call as it is sent, portable designator kept: `W1AMXY/4`, `DL/W1AMXY`,
/// `W1AMXY/P`, `W1AMXY/QRP`. A part after `/` that is no known designator (noise
/// such as `W1AMXY/E`) is dropped, leaving the home call. `None` when there is
/// no call at all.
#[must_use]
pub fn full_call(token: &str) -> Option<String> {
    let up = token.trim().trim_matches('/').to_ascii_uppercase();
    let home = base_call(&up).to_string();
    if !is_callsign(&home) {
        return None;
    }
    let parts: Vec<&str> = up.split('/').filter(|p| !p.is_empty()).collect();
    let Some(at) = parts.iter().position(|part| *part == home) else {
        return Some(home);
    };
    let mut out = String::new();
    if at > 0 && is_prefix_designator(parts[at - 1]) {
        out.push_str(parts[at - 1]);
        out.push('/');
    }
    out.push_str(&home);
    if let Some(after) = parts.get(at + 1) {
        if is_suffix_designator(after) {
            out.push('/');
            out.push_str(after);
        }
    }
    Some(out)
}

/// `/4`, `/P`, `/M`, `/MM`, `/AM`, `/QRP`, `/A`, or a country prefix (`/VE3`, `/KH6`).
fn is_suffix_designator(part: &str) -> bool {
    let b = part.as_bytes();
    if b.len() == 1 && b[0].is_ascii_digit() {
        return true;
    }
    matches!(part, "P" | "M" | "MM" | "AM" | "QRP" | "A")
        || (part.len() >= 2 && is_prefix_designator(part))
}

/// A country or call-area prefix in front of a call: `DL/`, `VE3/`, `KH6/`, `F/`, `3D2/`.
/// A lone letter is accepted only before the call, where noise rarely lands.
fn is_prefix_designator(part: &str) -> bool {
    let b = part.as_bytes();
    if b.is_empty() || b.len() > 4 || !b.iter().all(u8::is_ascii_alphanumeric) {
        return false;
    }
    let letters = b.iter().filter(|c| c.is_ascii_alphabetic()).count();
    let digits = b.len() - letters;
    match b.len() {
        1 => b[0].is_ascii_alphabetic(),
        // `DL`, `VE`, `K6`, `4X`, `9A`
        2 => letters >= 1,
        // `VE3`, `KH6`, `3D2`, `VP2`
        _ => letters >= 1 && (1..=2).contains(&digits) && b.last().is_some_and(u8::is_ascii_digit),
    }
}

/// A callsign shape that is worth spotting.
///
/// [`is_callsign`] accepts anything with a prefix, a digit, and a suffix.
/// Noise often decodes as that shape too (`E1EEEE`, `T1TTTT`). Those are
/// dropped before a spot is confirmed.
#[must_use]
pub fn is_plausible_callsign(token: &str) -> bool {
    let s = token.trim().to_ascii_uppercase();
    let base = base_call(&s);
    if !is_callsign(base) || !allocated_prefix(base) {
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

/// False for a call whose prefix the ITU has not given to anyone, such as
/// `D1ADC` (a bust of `K1ABC`), `Q2ABC` or `0A1B`. Every two-letter block
/// is allocated, so only these are checked: a `Q` start, a `0` or `1` start
/// (except `1A` and `1S`, which are DXCC entities), and the letter-digit
/// blocks below that no country holds.
fn allocated_prefix(base: &str) -> bool {
    let b = base.as_bytes();
    let (Some(&first), Some(&second)) = (b.first(), b.get(1)) else {
        return false;
    };
    match first {
        b'Q' => false,
        b'0' => false,
        b'1' => matches!(second, b'A' | b'S'),
        _ if first.is_ascii_alphabetic() && second.is_ascii_digit() => {
            const UNALLOCATED: &[&str] = &[
                "A01",
                "C01",
                "D01",
                "E0189",
                "H015",
                "J019",
                "P01",
                "S14",
                "T01",
                "V019",
                "Z014579",
                // OAA-OZZ, UAA-UZZ and XAA-XZZ are all letter-letter series:
                // no country holds O, U or X followed by a digit.
                "O0123456789",
                "U0123456789",
                "X0123456789",
            ];
            !UNALLOCATED
                .iter()
                .any(|row| row.as_bytes()[0] == first && row.as_bytes()[1..].contains(&second))
        }
        _ => true,
    }
}

/// How many times `call` is spelled in `text`, including a repeated call.
#[must_use]
pub fn call_occurrences(text: &str, call: &str) -> u32 {
    let want = base_call(call).to_ascii_uppercase();
    tokenize(text)
        .into_iter()
        .filter(|token| base_call(token).eq_ignore_ascii_case(&want))
        .count() as u32
}

/// Calls the station is sending, in order of appearance, portable
/// designators kept (`W1AMXY/4`).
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
    full_call(token)
}

/// One entry per home call. A later copy that carries the designator
/// (`W1AMXY/4` after `W1AMXY`) replaces the bare one.
fn push_unique(out: &mut Vec<String>, call: String) {
    let home = base_call(&call).to_string();
    if let Some(slot) = out.iter_mut().find(|c| base_call(c) == home) {
        if call.len() > slot.len() {
            *slot = call;
        }
        return;
    }
    out.push(call);
}

/// The call `sender` is answering, from `K1AMXT DE N7AMQX`: the call just before
/// `DE` when the sender is the call after it. `None` for a CQ or a bare call.
#[must_use]
pub fn answering(text: &str, sender: &str) -> Option<String> {
    let tokens = tokenize(text);
    let home = base_call(sender).to_ascii_uppercase();
    let mut found = None;
    for window in tokens.windows(3) {
        let [them, de, me] = window else { continue };
        if !de.eq_ignore_ascii_case("DE") || !base_call(me).eq_ignore_ascii_case(&home) {
            continue;
        }
        if let Some(call) = full_call(them) {
            if !base_call(&call).eq_ignore_ascii_case(&home) {
                found = Some(call);
            }
        }
    }
    found
}

fn style_a(b: &[u8]) -> bool {
    // [A-Z]{1,2}[0-9][A-Z]{1,4}
    if !(3..=7).contains(&b.len()) {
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

fn style_c(b: &[u8]) -> bool {
    // [A-Z][0-9][0-9][A-Z]{1,4}   e.g. S50X, T88XB, E77XA, V51XB, P29XY, S52AMXB.
    // Only where a letter-digit block is its own country (S5 Slovenia, T8
    // Palau); a `K12ABC` or `W10X` is noise, not a call.
    if !(4..=7).contains(&b.len()) {
        return false;
    }
    b"ACDEHJPSTVZ".contains(&b[0])
        && b[1].is_ascii_digit()
        && b[2].is_ascii_digit()
        && b[3..].iter().all(u8::is_ascii_alphabetic)
        && allocated_prefix(std::str::from_utf8(&b[..2]).unwrap_or(""))
}

fn style_b(b: &[u8]) -> bool {
    // [0-9][A-Z][0-9][A-Z]{1,4}   e.g. 5B4XG, 9A1X
    if !(4..=7).contains(&b.len()) {
        return false;
    }
    b[0].is_ascii_digit()
        && b[1].is_ascii_alphabetic()
        && b[2].is_ascii_digit()
        && b[3..].iter().all(|c| c.is_ascii_alphabetic())
}

/// Canadian prefix blocks: CF-CK, CY, CZ, VA-VG, VO, VX, VY and XJ-XO.
/// Their special-event calls can carry a whole word as the suffix.
fn canadian_block(first: u8, second: u8) -> bool {
    match first {
        b'C' => matches!(second, b'F'..=b'K' | b'Y' | b'Z'),
        b'V' => matches!(second, b'A'..=b'G' | b'O' | b'X' | b'Y'),
        b'X' => matches!(second, b'J'..=b'O'),
        _ => false,
    }
}

/// Special-event shapes outside the ordinary ones:
/// - an anniversary or year number in place of the call-area digit, three
///   or four digits after a one- or two-character prefix, then one to four
///   letters (`W100AMX`, `CF150AMX`, `GB1000AMX`, `8J150AMX`);
/// - a Canadian block, one digit, and a five- to eight-letter word
///   (`VX3AMXTEST`).
///
/// Two digits after a letter stay noise (`K12ABC`) unless the letter and
/// first digit are a country block on their own, which [`style_c`] covers.
fn style_event(b: &[u8]) -> bool {
    if !(5..=11).contains(&b.len()) || !b[0].is_ascii_alphanumeric() {
        return false;
    }
    let prefix = match (b[0].is_ascii_digit(), b[1].is_ascii_alphabetic()) {
        // `8J`
        (true, true) => 2,
        (true, false) => return false,
        (false, true) => 2,
        (false, false) => 1,
    };
    let rest = &b[prefix..];
    let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
    let suffix = &rest[digits..];
    if suffix.is_empty() || !suffix.iter().all(u8::is_ascii_alphabetic) {
        return false;
    }
    // A signal report run into a letter (`K599K`) is not an anniversary.
    let report = digits == 3 && rest[0] == b'5' && rest[2] == b'9';
    match digits {
        3 | 4 => suffix.len() <= 4 && !report,
        1 => prefix == 2 && canadian_block(b[0], b[1]) && (5..=8).contains(&suffix.len()),
        _ => false,
    }
}

/// A special-event call in one of the [`style_event`] shapes. Fewer real
/// stations use these than noise produces them, so, like a one-by-one, one
/// needs a copy more before it is spotted.
#[must_use]
pub fn is_event_shape(call: &str) -> bool {
    let up = base_call(call).to_ascii_uppercase();
    let b = up.as_bytes();
    style_event(b) && !(style_a(b) || style_b(b) || style_c(b))
}

/// A one-by-one call (`K1A`: one letter, one digit, one letter). Real ones
/// are rare special-event calls, and a fade or a slip makes one out of the
/// tail of almost any call (`NQ7X` heard as `NTE T7X`), so one needs a copy
/// more than other calls before it is spotted.
#[must_use]
pub fn is_one_by_one(call: &str) -> bool {
    let base = base_call(call).as_bytes();
    base.len() == 3
        && base[0].is_ascii_alphabetic()
        && base[1].is_ascii_digit()
        && base[2].is_ascii_alphabetic()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_digit_digit_calls_count() {
        for call in [
            "S50X", "T88XB", "E77XA", "V51XB", "P29XY", "A61X", "Z81X", "S01XS", "T77X/P",
        ] {
            assert!(is_plausible_callsign(call), "{call}");
        }
        assert_eq!(full_call("S50X/P").as_deref(), Some("S50X/P"));
        assert_eq!(
            extract_sending_calls("CQ TEST DE T88XB T88XB"),
            vec!["T88XB".to_string()]
        );
        // Not a country block on its own, or no country at all.
        for noise in ["K12ABC", "W10X", "N55AA", "D12AB", "E90X", "Q22AB"] {
            assert!(!is_plausible_callsign(noise), "{noise}");
        }
    }

    #[test]
    fn unallocated_prefixes_are_not_plausible() {
        for bust in [
            "D1ADC", "Q1ABC", "QA1B", "0A1B", "1B1AB", "E9XY", "H5AB", "V1ABC", "Z9AA", "O1XY",
            "U5AB", "X4AA",
        ] {
            assert!(!is_plausible_callsign(bust), "{bust}");
        }
        for call in [
            "K1ABC", "DL1AMXT", "D2AB", "E7AA", "H4XY", "J8AB", "P4AB", "S5AB", "T8AB", "V5AB",
            "Z8AB", "1A0XM", "1S1A", "4U1X", "3D2AB", "9A1X", "S0AB", "W1AMXY/4", "DL/K1ABC",
            "OH1XY", "UA9AMXT", "XE1AB",
        ] {
            assert!(is_plausible_callsign(call), "{call}");
        }
    }

    #[test]
    fn accepts_common_calls() {
        for call in [
            "W1AMXY", "K1AMXT", "N7AXZR", "N7AMQX", "K8AXLR", "N0CALL", "K6ABCD", "AA1X", "5B4XG",
            "9A1X",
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
            extract_sending_calls("CQ CQ DE W1AMXY W1AMXY K"),
            vec!["W1AMXY".to_string()]
        );
        assert_eq!(
            extract_sending_calls("K1AMXT DE N7AMQX 599 14 K"),
            vec!["N7AMQX".to_string()]
        );
        assert_eq!(
            extract_sending_calls("W1AMXY/P"),
            vec!["W1AMXY/P".to_string()]
        );
    }

    #[test]
    fn portable_designators_are_kept() {
        assert_eq!(
            extract_sending_calls("CQ DE K1AMXT/4 K1AMXT/4 K"),
            vec!["K1AMXT/4"]
        );
        assert_eq!(
            extract_sending_calls("CQ DE DL/W1AMXY K"),
            vec!["DL/W1AMXY"]
        );
        assert_eq!(
            extract_sending_calls("CQ DE VE3/W1AMXY K"),
            vec!["VE3/W1AMXY"]
        );
        assert_eq!(extract_sending_calls("DE W1AMXY/QRP K"), vec!["W1AMXY/QRP"]);
        assert_eq!(extract_sending_calls("DE W1AMXY/MM"), vec!["W1AMXY/MM"]);
        assert_eq!(extract_sending_calls("DE W1AMXY/KH6"), vec!["W1AMXY/KH6"]);
        // Noise after the slash is not a designator.
        assert_eq!(extract_sending_calls("DE W1AMXY/EEE K"), vec!["W1AMXY"]);
        assert_eq!(extract_sending_calls("DE W1AMXY/E K"), vec!["W1AMXY"]);
        // The first copy was bare, the second carried the /4.
        assert_eq!(
            extract_sending_calls("DE W1AMXY DE W1AMXY/4"),
            vec!["W1AMXY/4"]
        );
        assert_eq!(base_call("DL/W1AMXY"), "W1AMXY");
        assert_eq!(base_call("KH6/W1AMXY"), "W1AMXY");
        assert_eq!(base_call("W1AMXY/4"), "W1AMXY");
        assert!(is_plausible_callsign("DL/W1AMXY"));
        assert_eq!(call_occurrences("CQ DE W1AMXY/4 W1AMXY", "W1AMXY/4"), 2);
    }

    #[test]
    fn who_is_being_answered() {
        assert_eq!(
            answering("K1AMXT DE N7AMQX 599 K", "N7AMQX").as_deref(),
            Some("K1AMXT")
        );
        assert_eq!(
            answering("K1AMXT/4 DE N7AMQX", "N7AMQX").as_deref(),
            Some("K1AMXT/4")
        );
        assert_eq!(answering("CQ CQ DE N7AMQX K", "N7AMQX"), None);
        assert_eq!(answering("N7AMQX DE K1AMXT", "N7AMQX"), None);
        assert_eq!(answering("N7AMQX", "N7AMQX"), None);
    }

    #[test]
    fn garbage_that_looks_like_a_call_is_not_plausible() {
        assert!(is_plausible_callsign("W1AMXY"));
        assert!(is_plausible_callsign("N0CALL"));
        assert!(is_plausible_callsign("5B4XG"));
        assert!(!is_plausible_callsign("E1EEEE"));
        assert!(!is_plausible_callsign("T1TTTT"));
        assert!(!is_plausible_callsign("A1AAAA"));
        assert!(!is_plausible_callsign("CQ"));
        assert_eq!(call_occurrences("CQ DE W1AMXY W1AMXY K", "W1AMXY"), 2);
        assert_eq!(call_occurrences("K1AMXT DE N7AMQX", "N7AMQX"), 1);
    }
}
