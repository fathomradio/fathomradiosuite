//! The 72 bits of a message, which JT65, JT9 and JT4 share: two calls and a
//! square or report, or 13 characters of any text.

use crate::wspr::message::{
    pack_call, pack_square, sign, unpack_call, unpack_square, CALLS, SQUARES,
};

/// Bits of a message.
pub const MESSAGE_BITS: usize = 72;

/// What a text can be made of, and how much of it fits.
const CHARACTERS: &[u8; 42] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ +-./?";
const LETTERS: usize = 13;

/// The numbers past the last call. After CQ and QRZ come CQ with three
/// digits, and then CQ, QRZ and DE with four characters that go before the
/// second call, and with three that go after it.
const CQ: u32 = CALLS + 1;
const QRZ: u32 = CALLS + 2;
const CQ_ON: u32 = CALLS + 3;
const BEFORE: u32 = CQ_ON + 1_000;
const BEFORE_EACH: u32 = 36 * 37 * 37 * 37 + 1;
const AFTER: u32 = BEFORE + 3 * BEFORE_EACH;
const AFTER_EACH: u32 = 36 * 37 * 37 + 1;
const DE: u32 = AFTER + 3 * AFTER_EACH;

/// The numbers past the last square.
const NOTHING: u32 = SQUARES + 1;
const ROGER: u32 = SQUARES + 31;
const WORDS: [&str; 3] = ["RO", "RRR", "73"];
/// The highest report there is a number for, below zero.
const MOST: u32 = 30;
/// Squares from 85 degrees north have other meanings, which vary.
const NORTHMOST: u32 = 175;

/// Why a text is not a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    #[error("this is no message of two calls, and a text has up to 13 characters")]
    Length,
    #[error("a text has only letters, digits, spaces and + - . / ?")]
    Character,
}

/// The bits of a message, the first one highest. What is not two calls with a
/// square or report is sent as a text.
///
/// # Errors
///
/// The text is too long or has other characters.
pub fn pack(text: &str) -> Result<u128, MessageError> {
    let text = text.to_ascii_uppercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    if let Some([a, b, c]) = pack_calls(&words) {
        return Ok(join(a, b, c));
    }
    let text = words.join(" ");
    let codes: Option<Vec<u32>> = text
        .bytes()
        .map(|ch| Some(CHARACTERS.iter().position(|&known| known == ch)? as u32))
        .collect();
    let mut codes = codes.ok_or(MessageError::Character)?;
    if codes.len() > LETTERS {
        return Err(MessageError::Length);
    }
    codes.resize(LETTERS, 36);
    let number = |codes: &[u32]| codes.iter().fold(0, |all, code| all * 42 + code);
    let last = number(&codes[10..]);
    Ok(join(
        number(&codes[..5]) << 1 | last >> 15 & 1,
        number(&codes[5..10]) << 1 | last >> 16,
        last & 0x7fff | 0x8000,
    ))
}

fn join(first: u32, second: u32, last: u32) -> u128 {
    u128::from(first) << 44 | u128::from(second) << 16 | u128::from(last)
}

/// The text of a message, or `None` when the bits are none.
#[must_use]
pub fn unpack(bits: u128) -> Option<String> {
    let first = (bits >> 44) as u32 & 0xfff_ffff;
    let second = (bits >> 16) as u32 & 0xfff_ffff;
    let last = bits as u32 & 0xffff;
    if last & 0x8000 != 0 {
        return unpack_text(first, second, last & 0x7fff);
    }
    let end = unpack_end(last)?;
    let second = unpack_call(second)?;
    let (start, second) = match first {
        CQ => ("CQ".into(), second),
        QRZ => ("QRZ".into(), second),
        DE => ("DE".into(), second),
        CQ_ON..BEFORE => (format!("CQ {:03}", first - CQ_ON), second),
        BEFORE..AFTER => {
            let (word, added) = addition(first - BEFORE, BEFORE_EACH, 4)?;
            (word.into(), format!("{added}/{second}"))
        }
        AFTER..DE => {
            let (word, added) = addition(first - AFTER, AFTER_EACH, 3)?;
            (word.into(), format!("{second}/{added}"))
        }
        _ => {
            let call = unpack_call(first)?;
            // Calls nobody has stand for a CQ to a continent or an area.
            let start = match call.strip_prefix("E9") {
                _ if call == "CQ9DX" => "CQ DX".into(),
                Some(area) if area.len() == 2 => format!("CQ {area}"),
                _ => call,
            };
            (start, second)
        }
    };
    let mut out = format!("{start} {second}");
    if !end.is_empty() {
        out = format!("{out} {end}");
    }
    Some(out)
}

/// The first word and the addition to the second call.
fn addition(number: u32, each: u32, size: usize) -> Option<(&'static str, String)> {
    let word = ["CQ", "QRZ", "DE"][(number / each) as usize];
    let mut rest = number % each;
    let mut places = vec![' '; size];
    for place in places.iter_mut().rev() {
        *place = sign(rest % 37);
        rest /= 37;
    }
    let text: String = places.iter().collect();
    let text = text.trim();
    (!text.is_empty() && !text.contains(' ')).then(|| (word, text.into()))
}

fn unpack_end(number: u32) -> Option<String> {
    if number < SQUARES {
        return if number % 180 < NORTHMOST {
            unpack_square(number)
        } else {
            // Something is there, but nothing that is known.
            Some("(?)".into())
        };
    }
    let past = number - NOTHING;
    match past {
        0 => Some(String::new()),
        1..=MOST => Some(format!("-{past:02}")),
        31..=60 => Some(format!("R-{:02}", past - 30)),
        61..=63 => Some(WORDS[past as usize - 61].into()),
        _ => None,
    }
}

fn unpack_text(first: u32, second: u32, last: u32) -> Option<String> {
    let last = last | (first & 1) << 15 | (second & 1) << 16;
    let mut out = [' '; LETTERS];
    for (number, places) in
        [first >> 1, second >> 1, last]
            .into_iter()
            .zip([0..5, 5..10, 10..LETTERS])
    {
        let mut number = number;
        for place in out[places].iter_mut().rev() {
            *place = char::from(CHARACTERS[(number % 42) as usize]);
            number /= 42;
        }
        if number > 0 {
            return None;
        }
    }
    let text: String = out.iter().collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.into())
}

/// The three numbers of a message with two calls.
fn pack_calls(words: &[&str]) -> Option<[u32; 3]> {
    let (first, rest) = match words {
        ["CQ", "DX", rest @ ..] => (pack_call("CQ9DX")?, rest),
        ["CQ", on, rest @ ..] if on.len() == 3 && on.bytes().all(|b| b.is_ascii_digit()) => {
            (CQ_ON + on.parse::<u32>().ok()?, rest)
        }
        ["CQ", area, rest @ ..]
            if area.len() == 2 && area.bytes().all(|b| b.is_ascii_uppercase()) =>
        {
            (pack_call(&format!("E9{area}"))?, rest)
        }
        ["CQ", rest @ ..] => (CQ, rest),
        ["QRZ", rest @ ..] => (QRZ, rest),
        ["DE", rest @ ..] => (DE, rest),
        [call, rest @ ..] => (pack_call(call)?, rest),
        [] => return None,
    };
    let (second, end) = match rest {
        [call] => (call, NOTHING),
        [call, end] => (call, pack_end(end)?),
        _ => return None,
    };
    Some([first, pack_call(second)?, end])
}

fn pack_end(end: &str) -> Option<u32> {
    if let Some(at) = WORDS.iter().position(|word| *word == end) {
        return Some(ROGER + MOST + 1 + at as u32);
    }
    let (from, digits) = match end.strip_prefix('R') {
        Some(rest) if rest.starts_with('-') => (ROGER, &rest[1..]),
        _ if end.starts_with('-') => (NOTHING, &end[1..]),
        _ => return pack_square(end).filter(|number| number % 180 < NORTHMOST),
    };
    let plain = digits.len() == 2 && digits.bytes().all(|b| b.is_ascii_digit());
    let number: u32 = digits.parse().ok().filter(|_| plain)?;
    (1..=MOST).contains(&number).then_some(from + number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_those_that_others_use() {
        assert_eq!(CQ, 262_177_561);
        assert_eq!(AFTER, 267_649_090);
        assert_eq!(DE, 267_796_945);
        assert_eq!(pack_end("RRR"), Some(32_463));
        assert_eq!(pack_end("-01"), Some(32_402));
        assert_eq!(pack_end("R-30"), Some(32_461));
    }

    #[test]
    fn messages_come_back() {
        for text in [
            "CQ K1ABC FN31",
            "CQ DX K1ABC FN31",
            "CQ NA K1ABC FN31",
            "CQ 113 K1ABC FN31",
            "QRZ K1ABC",
            "DE K1ABD FN31",
            "K1ABC K1ABD FN31",
            "K1ABC K1ABD -01",
            "K1ABC K1ABD -30",
            "K1ABC K1ABD R-01",
            "K1ABC K1ABD R-30",
            "K1ABC K1ABD RO",
            "K1ABC K1ABD RRR",
            "K1ABC K1ABD RR73",
            "K1ABC K1ABD 73",
            "N0CALL FN31",
            "TU 73 + - ./?",
            "?????????????",
            "0",
        ] {
            let bits = pack(text).unwrap();
            assert!(bits < 1 << MESSAGE_BITS);
            assert_eq!(unpack(bits).as_deref(), Some(text));
        }
        assert_eq!(pack("tu  k1abc"), pack("TU K1ABC"));
    }

    #[test]
    fn additions_belong_to_the_second_call() {
        let second = pack_call("K1ABC").unwrap();
        let end = pack_square("FN31").unwrap();
        let code = |text: &str| {
            let at = |ch: u8| (0..37).find(|&n| sign(n) == char::from(ch)).unwrap();
            text.bytes().fold(0, |all, ch| all * 37 + at(ch))
        };
        for (first, text) in [
            (BEFORE + code("VP9 "), "CQ VP9/K1ABC FN31"),
            (BEFORE + BEFORE_EACH + code("VP9 "), "QRZ VP9/K1ABC FN31"),
            (AFTER + code("P  "), "CQ K1ABC/P FN31"),
            (AFTER + 2 * AFTER_EACH + code("QRP"), "DE K1ABC/QRP FN31"),
        ] {
            assert_eq!(unpack(join(first, second, end)).as_deref(), Some(text));
        }
        assert_eq!(unpack(join(BEFORE + code("V 9 "), second, end)), None);
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        assert_eq!(pack("K1ABC K1ABD FN31 73"), Err(MessageError::Length));
        assert_eq!(pack("K1ABC K1ABD -31"), Err(MessageError::Length));
        assert_eq!(pack("73!"), Err(MessageError::Character));
        assert_eq!(pack("é"), Err(MessageError::Character));
        let calls = pack("K1ABC K1ABD FN31").unwrap();
        // Numbers past the last word, and a square with another meaning.
        assert_eq!(unpack(calls & !0xffff | 32_465), None);
        assert_eq!(
            unpack(calls & !0xffff | 179).as_deref(),
            Some("K1ABC K1ABD (?)")
        );
        assert_eq!(unpack((1 << MESSAGE_BITS) - 1), None);
    }
}
