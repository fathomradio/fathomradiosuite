//! The 50 bits of a message: a call, a square and a power.

/// Bits of a message.
pub const MESSAGE_BITS: usize = 50;

/// One more than the largest number a call makes.
pub(crate) const CALLS: u32 = 37 * 36 * 10 * 27 * 27 * 27;
/// One more than the largest number a square makes.
pub(crate) const SQUARES: u32 = 180 * 180;
/// The highest power there is a number for, in dBm.
const MOST_DBM: u32 = 60;

/// Why a text is not a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    #[error("a WSPR message is a call, a square and a power in dBm, such as K1ABC FN31 37")]
    Layout,
    #[error("this call does not fit in a WSPR message")]
    Call,
    #[error("the square has two letters from A to R and two digits, such as FN31")]
    Square,
    #[error("the power is 0 to 60 dBm and ends in 0, 3 or 7")]
    Power,
}

/// The bits of `CALL SQUARE DBM`, the first one highest.
///
/// # Errors
///
/// The text is something else, or a part of it has no number.
pub fn pack(text: &str) -> Result<u64, MessageError> {
    let text = text.to_ascii_uppercase();
    let mut words = text.split_whitespace();
    let (Some(call), Some(square), Some(power), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return Err(MessageError::Layout);
    };
    let call = pack_call(call).ok_or(MessageError::Call)?;
    let square = pack_square(square).ok_or(MessageError::Square)?;
    let power: u32 = power.parse().map_err(|_| MessageError::Power)?;
    if !usual_power(power) {
        return Err(MessageError::Power);
    }
    Ok(u64::from(call) << 22 | u64::from(square * 128 + power + 64))
}

/// The text of a message, or `None` when the bits are not one of this kind.
///
/// Calls with an addition and squares of six characters are sent in other
/// ways, which the description leaves out. They are not read.
#[must_use]
pub fn unpack(bits: u64) -> Option<String> {
    let call = unpack_call((bits >> 22) as u32)?;
    let rest = (bits & 0x3f_ffff) as u32;
    let square = unpack_square(rest >> 7)?;
    let power = (rest & 127).checked_sub(64)?;
    usual_power(power).then(|| format!("{call} {square} {power}"))
}

fn usual_power(dbm: u32) -> bool {
    dbm <= MOST_DBM && [0, 3, 7].contains(&(dbm % 10))
}

/// The number of a letter, digit or space.
fn value(ch: u8) -> Option<u32> {
    match ch {
        b'0'..=b'9' => Some(u32::from(ch - b'0')),
        b'A'..=b'Z' => Some(u32::from(ch - b'A') + 10),
        b' ' => Some(36),
        _ => None,
    }
}

pub(crate) fn sign(value: u32) -> char {
    char::from(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ "[value as usize])
}

pub(crate) fn pack_call(call: &str) -> Option<u32> {
    let call = call.as_bytes();
    // The third place is always a digit.
    let ahead = usize::from(!call.get(2).is_some_and(u8::is_ascii_digit));
    let mut places = [b' '; 6];
    places
        .get_mut(ahead..ahead + call.len())?
        .copy_from_slice(call);
    let [a, b, c, rest @ ..] = places.map(value);
    let (a, b, c) = (a?, b?, c?);
    if b == 36 || c > 9 {
        return None;
    }
    let mut number = (a * 36 + b) * 10 + c;
    let mut ended = false;
    for place in rest {
        let letter = place?.checked_sub(10)?;
        // Nothing follows a space.
        if ended && letter != 26 {
            return None;
        }
        ended = letter == 26;
        number = number * 27 + letter;
    }
    Some(number)
}

pub(crate) fn unpack_call(mut number: u32) -> Option<String> {
    if number >= CALLS {
        return None;
    }
    let mut places = [' '; 6];
    for place in places[3..].iter_mut().rev() {
        *place = sign(number % 27 + 10);
        number /= 27;
    }
    places[2] = sign(number % 10);
    places[1] = sign(number / 10 % 36);
    places[0] = sign(number / 360);
    let call: String = places.iter().collect();
    // Packing refuses what no call looks like, such as a space in the middle.
    let call = call.trim();
    let has_letter = places[..2].iter().any(char::is_ascii_uppercase);
    (has_letter && pack_call(call).is_some()).then(|| call.to_string())
}

pub(crate) fn pack_square(square: &str) -> Option<u32> {
    let &[a, b, c, d] = square.as_bytes() else {
        return None;
    };
    let letter = |ch: u8| (b'A'..=b'R').contains(&ch).then(|| u32::from(ch - b'A'));
    let digit = |ch: u8| ch.is_ascii_digit().then(|| u32::from(ch - b'0'));
    let (a, b, c, d) = (letter(a)?, letter(b)?, digit(c)?, digit(d)?);
    Some((179 - 10 * a - c) * 180 + 10 * b + d)
}

pub(crate) fn unpack_square(number: u32) -> Option<String> {
    if number >= SQUARES {
        return None;
    }
    let (east, north) = (179 - number / 180, number % 180);
    let letter = |n: u32| char::from(b'A' + (n / 10) as u8);
    Some(format!(
        "{}{}{}{}",
        letter(east),
        letter(north),
        east % 10,
        north % 10
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_those_of_the_description() {
        assert_eq!(pack_square("AA00"), Some(32_220));
        assert_eq!(pack_square("RR99"), Some(179));
        // The largest call, and one that gets a space in front.
        assert_eq!(pack_call("  0"), None);
        assert_eq!(
            pack_call("ZZ9ZZZ"),
            Some(((35 * 36 + 35) * 10 + 9) * 19_683 + 25 * 757)
        );
        let spaced = ((36 * 36 + 20) * 10 + 1) * 19_683 + 27 + 2;
        assert_eq!(pack_call("K1ABC"), Some(spaced));
    }

    #[test]
    fn messages_come_back() {
        for text in [
            "K1ABC FN31 37",
            "K1A AA00 0",
            "KA1ABC RR99 60",
            "3A0A JN33 23",
            "K1ABD FN31 3",
        ] {
            let bits = pack(text).unwrap();
            assert!(bits < 1 << MESSAGE_BITS);
            assert_eq!(unpack(bits).as_deref(), Some(text));
        }
        assert_eq!(
            unpack(pack("k1abc  fn31 37").unwrap()).unwrap(),
            "K1ABC FN31 37"
        );
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        for (text, why) in [
            ("K1ABC FN31", MessageError::Layout),
            ("K1ABC FN31 37 W", MessageError::Layout),
            ("N0CALL FN31 37", MessageError::Call),
            ("K1ABC/P FN31 37", MessageError::Call),
            ("KABC FN31 37", MessageError::Call),
            ("é1ABC FN31 37", MessageError::Call),
            ("K1ABC FN31AA 37", MessageError::Square),
            ("K1ABC SN31 37", MessageError::Square),
            ("K1ABC FN31 35", MessageError::Power),
            ("K1ABC FN31 63", MessageError::Power),
            ("K1ABC FN31 -3", MessageError::Power),
        ] {
            assert_eq!(pack(text), Err(why), "{text}");
        }
    }

    #[test]
    fn bits_of_another_kind_are_not_read() {
        let good = pack("K1ABC FN31 37").unwrap();
        let rest = good & !0x7f;
        // Powers that no message has mark the other kinds.
        for power in [0, 63, 64 + 1, 64 + 38, 127] {
            assert_eq!(unpack(rest | power), None);
        }
        assert_eq!(unpack(u64::from(CALLS) << 22 | good & 0x3f_ffff), None);
        assert_eq!(unpack((1 << MESSAGE_BITS) - 1), None);
    }
}
