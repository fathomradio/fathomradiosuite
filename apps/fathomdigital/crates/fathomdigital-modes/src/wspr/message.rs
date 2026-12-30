//! The 50 bits of a message: a call, a square and a power, or what stands for
//! them when they are longer.
//!
//! The numbers of additions ahead of a call and of one character after it are
//! those of `packpfx.f90` and `unpackpfx.f90` in WSJT 9.7 by Joe Taylor
//! (GPL-2.0-or-later). The rest of the longer messages is written from the
//! facts in `wspr.py` of weakmon by Robert Morris (MIT).

use std::collections::HashMap;

/// Bits of a message.
pub const MESSAGE_BITS: usize = 50;

/// One more than the largest number a call makes.
pub(crate) const CALLS: u32 = 37 * 36 * 10 * 27 * 27 * 27;
/// One more than the largest number a square makes.
pub(crate) const SQUARES: u32 = 180 * 180;
/// The highest power there is a number for, in dBm.
const MOST_DBM: u32 = 60;

/// Numbers of additions below this one are ahead of the call.
const AFTER: u32 = 60_000;
/// How many numbers of additions fit in one kind of message.
const HALF: u32 = 1 << 15;

/// Why a text is not a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    #[error("a WSPR message is a call, a square and a power in dBm, such as K1ABC FN31 37. A call with an addition goes without the square, such as K1ABC/P 37")]
    Layout,
    #[error("this call does not fit in a WSPR message")]
    Call,
    #[error("a call can have up to three letters and digits ahead of it, such as PJ4/K1ABC, or one letter or digit or a number from 10 to 99 after it, such as K1ABC/P")]
    Addition,
    #[error("the square has two letters from A to R and two digits, such as FN31, and can end in two letters from A to X")]
    Square,
    #[error("the power is 0 to 60 dBm and ends in 0, 3 or 7")]
    Power,
}

/// What the bits of a transmission say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// `K1ABC FN31 37`
    Usual {
        call: String,
        square: String,
        dbm: u32,
    },
    /// `PJ4/K1ABC 37`, a call with an addition, which has no room for a square.
    Added { call: String, dbm: u32 },
    /// `<PJ4/K1ABC> FN31AB 37`, a square of six characters and a number made
    /// from the call. Who heard the call before knows the number.
    Fine {
        number: u16,
        square: String,
        dbm: u32,
    },
}

impl Message {
    /// Read the bits, the first one highest. `None` when they are of no kind.
    #[must_use]
    pub fn of(bits: u64) -> Option<Self> {
        let first = (bits >> 22) as u32;
        let middle = (bits >> 7) as u32 & (HALF - 1);
        let last = (bits & 127) as u32;
        let Some(dbm) = last.checked_sub(64) else {
            let dbm = 63 - last;
            let turned = unpack_call(first)?;
            // Its first letter was sent last.
            let (rest, first) = turned.split_at_checked(5)?;
            let square = format!("{first}{rest}");
            pack_fine_square(&square)?;
            return usual_power(dbm).then_some(Self::Fine {
                number: middle as u16,
                square,
                dbm,
            });
        };
        let call = unpack_call(first)?;
        if usual_power(dbm) {
            let square = unpack_square(middle)?;
            return Some(Self::Usual { call, square, dbm });
        }
        // One or two more than a power that there is.
        let more = [1, 2]
            .into_iter()
            .find(|more| dbm.checked_sub(*more).is_some_and(usual_power))?;
        let call = add(&call, middle + HALF * (more - 1))?;
        Some(Self::Added {
            call,
            dbm: dbm - more,
        })
    }

    /// The call, when it was sent in full.
    #[must_use]
    pub fn call(&self) -> Option<&str> {
        match self {
            Self::Usual { call, .. } | Self::Added { call, .. } => Some(call),
            Self::Fine { .. } => None,
        }
    }

    /// The message as text. A call that only `calls` can name is in `<>`.
    #[must_use]
    pub fn text(&self, calls: &Calls) -> String {
        match self {
            Self::Usual { call, square, dbm } => format!("{call} {square} {dbm}"),
            Self::Added { call, dbm } => format!("{call} {dbm}"),
            Self::Fine {
                number,
                square,
                dbm,
            } => {
                let call = calls.0.get(number).map_or("...", String::as_str);
                format!("<{call}> {square} {dbm}")
            }
        }
    }
}

/// The calls that were read in full, by their numbers.
#[derive(Clone, Debug, Default)]
pub struct Calls(HashMap<u16, String>);

impl Calls {
    pub fn hear(&mut self, message: &Message) {
        if let Some(call) = message.call() {
            self.0.insert(call_number(call), call.to_owned());
        }
    }
}

/// The bits of `CALL SQUARE DBM`, of `CALL/ADDITION DBM`, or of
/// `<CALL> SQUARE DBM` with a square of six characters. The first is highest.
///
/// # Errors
///
/// The text is something else, or a part of it has no number.
pub fn pack(text: &str) -> Result<u64, MessageError> {
    let text = text.to_ascii_uppercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let (call, square, power) = match words[..] {
        [call, power] if call.contains('/') => (call, None, power),
        [call, square, power] => (call, Some(square), power),
        _ => return Err(MessageError::Layout),
    };
    // A wrong call is named before a wrong power.
    let power = power
        .parse()
        .ok()
        .filter(|dbm| usual_power(*dbm))
        .ok_or(MessageError::Power);
    let bits = |first: u32, middle: u32, last: u32| {
        u64::from(first) << 22 | u64::from(middle) << 7 | u64::from(last)
    };
    match square {
        None => {
            let (first, addition) = pack_added(call)?;
            let (more, dbm) = (1 + addition / HALF, power?);
            Ok(bits(first, addition % HALF, 64 + dbm + more))
        }
        Some(square) if square.len() == 6 => {
            let call = call
                .strip_prefix('<')
                .and_then(|call| call.strip_suffix('>'))
                .unwrap_or(call);
            if call.contains('/') {
                pack_added(call)?;
            } else {
                pack_call(call).ok_or(MessageError::Call)?;
            }
            let first = pack_fine_square(square).ok_or(MessageError::Square)?;
            Ok(bits(first, u32::from(call_number(call)), 63 - power?))
        }
        // Such as K1ABC/P FN31 37.
        Some(_) if call.contains('/') => Err(MessageError::Layout),
        Some(square) => {
            let call = pack_call(call).ok_or(MessageError::Call)?;
            let square = pack_square(square).ok_or(MessageError::Square)?;
            Ok(bits(call, square, 64 + power?))
        }
    }
}

/// The numbers of a call and of its addition.
fn pack_added(call: &str) -> Result<(u32, u32), MessageError> {
    let (ahead, after) = call.split_once('/').ok_or(MessageError::Addition)?;
    let (call, addition) = match after.as_bytes() {
        [one] => (ahead, value(*one).map(|n| AFTER + n)),
        [b'1'..=b'9', b'0'..=b'9'] => {
            let number: u32 = after.parse().map_err(|_| MessageError::Addition)?;
            (ahead, Some(AFTER + 26 + number))
        }
        _ => {
            let fits = (1..=3).contains(&ahead.len()) && !ahead.contains(' ');
            // Spaces in front fill up what is short.
            let number = format!("{ahead:>3}")
                .bytes()
                .try_fold(0, |sum, ch| Some(sum * 37 + value(ch)?));
            (after, number.filter(|_| fits))
        }
    };
    let addition = addition.ok_or(MessageError::Addition)?;
    let call = pack_call(call).ok_or(MessageError::Call)?;
    Ok((call, addition))
}

/// The call with the addition of this number.
fn add(call: &str, number: u32) -> Option<String> {
    match number.checked_sub(AFTER) {
        Some(n @ 0..=35) => Some(format!("{call}/{}", sign(n))),
        Some(n @ 36..=125) => Some(format!("{call}/{}", n - 26)),
        Some(_) => None,
        None => {
            let places = [number / 1_369, number / 37 % 37, number % 37];
            if places[0] > 36 {
                return None;
            }
            let ahead: String = places.map(sign).iter().collect();
            let ahead = ahead.trim_start();
            (!ahead.is_empty() && !ahead.contains(' ')).then(|| format!("{ahead}/{call}"))
        }
    }
}

/// A square of six characters takes the place of a call, first letter last.
fn pack_fine_square(square: &str) -> Option<u32> {
    let (wide, fine) = square.split_at_checked(4)?;
    pack_square(wide)?;
    if fine.len() != 2 || !fine.bytes().all(|ch| (b'A'..=b'X').contains(&ch)) {
        return None;
    }
    pack_call(&format!("{}{}", &square[1..], &square[..1]))
}

/// The 15 bits that stand for a call.
///
/// They are the end of "lookup3" by Bob Jenkins (2006, public domain),
/// started with 146.
fn call_number(call: &str) -> u16 {
    (lookup3(call.as_bytes(), 146) & 0x7fff) as u16
}

fn lookup3(key: &[u8], start: u32) -> u32 {
    let [mut a, mut b, mut c] = [0xdead_beef_u32
        .wrapping_add(key.len() as u32)
        .wrapping_add(start); 3];
    let mut rest = key;
    loop {
        let (now, later) = rest.split_at(rest.len().min(12));
        let mut twelve = [0; 12];
        twelve[..now.len()].copy_from_slice(now);
        let word = |n: usize| u32::from_le_bytes(std::array::from_fn(|k| twelve[4 * n + k]));
        if now.is_empty() {
            return c;
        }
        a = a.wrapping_add(word(0));
        b = b.wrapping_add(word(1));
        c = c.wrapping_add(word(2));
        rest = later;
        if rest.is_empty() {
            break;
        }
        for turns in [[4, 6, 8], [16, 19, 4]] {
            a = a.wrapping_sub(c) ^ c.rotate_left(turns[0]);
            c = c.wrapping_add(b);
            b = b.wrapping_sub(a) ^ a.rotate_left(turns[1]);
            a = a.wrapping_add(c);
            c = c.wrapping_sub(b) ^ b.rotate_left(turns[2]);
            b = b.wrapping_add(a);
        }
    }
    c = (c ^ b).wrapping_sub(b.rotate_left(14));
    a = (a ^ c).wrapping_sub(c.rotate_left(11));
    b = (b ^ a).wrapping_sub(a.rotate_left(25));
    c = (c ^ b).wrapping_sub(b.rotate_left(16));
    a = (a ^ c).wrapping_sub(c.rotate_left(4));
    b = (b ^ a).wrapping_sub(a.rotate_left(14));
    (c ^ b).wrapping_sub(b.rotate_left(24))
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

    fn unpack(bits: u64) -> Option<String> {
        Message::of(bits).map(|message| message.text(&Calls::default()))
    }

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
    fn calls_with_an_addition_come_back() {
        for power in (0..=60).filter(|dbm| usual_power(*dbm)) {
            for call in [
                "PJ4/K1ABC",
                "F/K1ABC",
                "0/K1ABC",
                "ZZZ/KA1ABC",
                "VE/K1ABD",
                "K1ABC/P",
                "K1ABC/0",
                "K1A/Z",
                "K1ABC/10",
                "KA1ABC/99",
            ] {
                let text = format!("{call} {power}");
                let bits = pack(&text).unwrap();
                assert!(bits < 1 << MESSAGE_BITS);
                assert_eq!(unpack(bits), Some(text));
            }
        }
        // " P4" is below half of all numbers, "PJ4" is above.
        assert_eq!(pack_added("P4/K1ABC").unwrap().1, (36 * 37 + 25) * 37 + 4);
        assert_eq!(pack_added("PJ4/K1ABC").unwrap().1, (25 * 37 + 19) * 37 + 4);
        assert_eq!(pack_added("K1ABC/P").unwrap().1, 60_025);
        assert_eq!(pack_added("K1ABC/12").unwrap().1, 60_038);
    }

    #[test]
    fn fine_squares_need_a_call_that_was_heard() {
        let mut calls = Calls::default();
        for call in ["K1ABC", "PJ4/K1ABC", "K1ABC/P"] {
            let text = format!("<{call}> FN31AX 37");
            let bits = pack(&text).unwrap();
            assert!(bits < 1 << MESSAGE_BITS);
            assert_eq!(pack(&format!("{call} fn31ax 37")), Ok(bits));
            let fine = Message::of(bits).unwrap();
            assert_eq!(fine.text(&calls), "<...> FN31AX 37");
            let full = match call.contains('/') {
                true => format!("{call} 37"),
                false => format!("{call} FN31 37"),
            };
            calls.hear(&Message::of(pack(&full).unwrap()).unwrap());
            assert_eq!(fine.text(&calls), text);
        }
        for square in ["AA00AA", "RR99XX"] {
            for dbm in [0, 60] {
                let text = format!("<...> {square} {dbm}");
                let bits = pack(&text.replace("...", "K1ABD")).unwrap();
                assert_eq!(unpack(bits), Some(text));
            }
        }
    }

    /// The first two are given with the published function.
    #[test]
    fn numbers_of_calls_are_those_of_the_published_function() {
        let text = b"Four score and seven years ago";
        assert_eq!(lookup3(text, 0), 0x1777_0551);
        assert_eq!(lookup3(text, 1), 0xcd62_8161);
        assert_eq!(lookup3(b"", 0), 0xdead_beef);
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        for (text, why) in [
            ("K1ABC FN31", MessageError::Layout),
            ("K1ABC FN31 37 W", MessageError::Layout),
            ("N0CALL FN31 37", MessageError::Call),
            ("K1ABC/P FN31 37", MessageError::Layout),
            ("K1ABC 37", MessageError::Layout),
            ("K1ABC/PP 37", MessageError::Addition),
            ("K1ABC/01 37", MessageError::Addition),
            ("PJ44/K1ABC 37", MessageError::Addition),
            ("/K1ABC 37", MessageError::Addition),
            ("PJ4/K1ABC/P 37", MessageError::Call),
            ("PJ-/K1ABC 37", MessageError::Addition),
            ("<K1ABC> FN31 37", MessageError::Call),
            ("<...> FN31AA 37", MessageError::Call),
            ("KABC FN31 37", MessageError::Call),
            ("é1ABC FN31 37", MessageError::Call),
            ("K1ABC FN31AY 37", MessageError::Square),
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
        // The call is no square, and the powers are of no kind.
        for power in [0, 63, 64 + 6, 64 + 36, 127] {
            assert_eq!(unpack(rest | power), None);
        }
        assert_eq!(unpack(u64::from(CALLS) << 22 | good & 0x3f_ffff), None);
        assert_eq!(unpack((1 << MESSAGE_BITS) - 1), None);
    }
}
