//! The 77 bits of a message, and the text they stand for.
//!
//! Tables 1, 2 and 7 and Appendix A of the QEX article, and the public domain
//! programs that belong to it. Bits are kept in a `u128`, the first one sent
//! being the highest of the 77.

use std::collections::VecDeque;

use thiserror::Error;

/// Bits of one message.
pub(super) const MESSAGE_BITS: u32 = 77;

const TOKENS: u32 = 2_063_592;
const HASHES: u32 = 4_194_304;
const GRIDS: u32 = 32_400;
const CALL_CHARS: &str = " 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ/";
const TEXT_CHARS: &str = " 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ+-./?";

/// The sections in the order of their numbers, which begin at 1. GH, NS and TER
/// have the places of the former GTA, MAR and NT, and PE and NB came last.
const SECTIONS: &str = "AB AK AL AR AZ BC CO CT DE EB EMA ENY EPA EWA GA GH IA ID IL IN \
KS KY LA LAX NS MB MDC ME MI MN MO MS MT NC ND NE NFL NH NL NLI \
NM NNJ NNY TER NTX NV OH OK ONE ONN ONS OR ORG PAC PR QC RI SB SC SCV \
SD SDG SF SFL SJV SK SNJ STX SV TN UT VA VI VT WCF WI WMA WNY WPA WTX WV WWA WY DX PE NB";

const STATES: &str = "AL AK AZ AR CA CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD \
MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK OR PA RI SC \
SD TN TX UT VT VA WA WV WI WY NB NS QC ON MB SK AB BC NWT NF LB NU YT PEI DC";

/// Why a text cannot be sent.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum MessageError {
    #[error("there is nothing to send")]
    Empty,
    #[error("a call of more than 11 characters does not fit")]
    LongCall,
    #[error("a message can hold only one call that is long or unusual, and nothing after it but RRR, RR73 or 73")]
    NoRoom,
    #[error("text that is not a usual exchange can have 13 characters: letters, digits, space and + - . / ?")]
    FreeText,
}

/// The calls heard lately, to put a name to the short code of one.
#[derive(Clone, Debug, Default)]
pub struct CallBook {
    recent: VecDeque<(u32, String)>,
}

/// Calls remembered.
const REMEMBERED: usize = 2_000;

impl CallBook {
    /// Remember `call`, as the most recent one.
    pub fn hear(&mut self, call: &str) {
        let Some(code) = hash22(call) else { return };
        self.recent.retain(|(_, known)| known != call);
        self.recent.push_front((code, call.to_string()));
        self.recent.truncate(REMEMBERED);
    }

    /// The call heard last whose code starts with these `bits` bits.
    fn find(&self, code: u32, bits: u32) -> Option<&str> {
        let same = |(known, _): &&(u32, String)| known >> (22 - bits) == code;
        self.recent.iter().find(same).map(|(_, call)| call.as_str())
    }

    fn named(&self, code: u32, bits: u32) -> String {
        format!("<{}>", self.find(code, bits).unwrap_or("..."))
    }
}

/// The 22 bit code of a call. The shorter codes are its first bits.
fn hash22(call: &str) -> Option<u32> {
    let value = call58(call)?;
    Some((value.wrapping_mul(47_055_833_459) >> (64 - 22)) as u32)
}

/// A call of up to 11 characters as a number, padded with spaces at the end.
fn call58(call: &str) -> Option<u64> {
    if call.is_empty() || call.len() > 11 {
        return None;
    }
    let mut padded = call.chars().chain(std::iter::repeat(' '));
    let mut value = 0;
    for _ in 0..11 {
        value = value * 38 + CALL_CHARS.find(padded.next()?)? as u64;
    }
    Some(value)
}

fn call_of58(mut value: u64) -> Option<String> {
    let mut chars = [b' '; 11];
    for slot in chars.iter_mut().rev() {
        *slot = CALL_CHARS.as_bytes()[(value % 38) as usize];
        value /= 38;
    }
    let text = std::str::from_utf8(&chars).ok()?.trim();
    (value == 0 && looks_like_call(text)).then(|| text.to_string())
}

/// Letters, digits and strokes, with at least one letter and one digit.
fn looks_like_call(text: &str) -> bool {
    text.len() >= 3
        && !text.starts_with('/')
        && !text.ends_with('/')
        && text.chars().all(|c| c != ' ' && CALL_CHARS.contains(c))
        && text.contains(|c: char| c.is_ascii_uppercase())
        && text.contains(|c: char| c.is_ascii_digit())
}

/// One or two characters with a letter among them, a digit, and up to three
/// letters.
fn standard28(call: &str) -> Option<u32> {
    let chars = call.as_bytes();
    if !call.is_ascii() || !(2..=6).contains(&chars.len()) {
        return None;
    }
    let digit_at = |at: usize| chars.get(at).is_some_and(u8::is_ascii_digit);
    let letter = |c: &u8| c.is_ascii_uppercase();
    let at = [2, 1]
        .into_iter()
        .find(|&at| digit_at(at) && chars[..at].iter().any(letter))?;
    let (prefix, suffix) = (&chars[..at], &chars[at + 1..]);
    let known = prefix.iter().all(|c| letter(c) || c.is_ascii_digit());
    if !known || suffix.len() > 3 || !suffix.iter().all(letter) {
        return None;
    }
    let alnum = |c: u8| match c {
        b'0'..=b'9' => u32::from(c - b'0'),
        c => u32::from(c - b'A') + 10,
    };
    let first = if at == 2 { alnum(prefix[0]) + 1 } else { 0 };
    let mut value = first * 36 + alnum(prefix[at - 1]);
    value = value * 10 + u32::from(chars[at] - b'0');
    for n in 0..3 {
        value = value * 27 + suffix.get(n).map_or(0, |c| u32::from(c - b'A') + 1);
    }
    Some(TOKENS + HASHES + value)
}

fn call_of_standard(mut value: u32) -> Option<String> {
    let mut chars = [b' '; 6];
    for slot in chars[3..].iter_mut().rev() {
        *slot = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ"[(value % 27) as usize];
        value /= 27;
    }
    chars[2] = b'0' + (value % 10) as u8;
    value /= 10;
    let alnum = |n: u32| CALL_CHARS.as_bytes()[n as usize];
    chars[1] = alnum(value % 36 + 1);
    chars[0] = alnum(value / 36);
    let text = std::str::from_utf8(&chars).ok()?.trim().to_string();
    // A gap in the letters or a prefix of digits is no call.
    standard28(&text).map(|_| text)
}

/// What follows CQ: three digits, or one to four letters.
fn directed_cq(word: &str) -> Option<u32> {
    let all = |test: fn(&u8) -> bool| word.as_bytes().iter().all(test);
    if word.len() == 3 && all(u8::is_ascii_digit) {
        return Some(3 + word.parse::<u32>().ok()?);
    }
    if !(1..=4).contains(&word.len()) || !all(u8::is_ascii_uppercase) {
        return None;
    }
    let letters = word
        .bytes()
        .fold(0, |n, c| n * 27 + u32::from(c - b'A') + 1);
    Some(1003 + letters)
}

/// The 28 bit field of a call: a token, the code of a call in brackets, or a
/// standard call.
fn field28(word: &str) -> Option<u32> {
    match word {
        "DE" => Some(0),
        "QRZ" => Some(1),
        "CQ" => Some(2),
        _ => match bracketed(word) {
            Some(call) => Some(TOKENS + hash22(call)?),
            None => standard28(word),
        },
    }
}

fn word_of28(value: u32, calls: &CallBook) -> Option<String> {
    match value {
        0 => Some("DE".into()),
        1 => Some("QRZ".into()),
        2 => Some("CQ".into()),
        3..=1002 => Some(format!("CQ {:03}", value - 3)),
        1003..=532_443 => {
            let (mut rest, mut letters) = (value - 1003, Vec::new());
            while rest > 0 {
                letters.push(b" ABCDEFGHIJKLMNOPQRSTUVWXYZ"[(rest % 27) as usize]);
                rest /= 27;
            }
            letters.reverse();
            let word = String::from_utf8(letters).ok()?;
            (!word.is_empty() && !word.contains(' ')).then(|| format!("CQ {word}"))
        }
        532_444..TOKENS => None,
        _ if value < TOKENS + HASHES => Some(calls.named(value - TOKENS, 22)),
        _ => call_of_standard(value - TOKENS - HASHES),
    }
}

fn bracketed(word: &str) -> Option<&str> {
    let call = word.strip_prefix('<')?.strip_suffix('>')?;
    looks_like_call(call).then_some(call)
}

pub(super) fn is_grid(word: &str, len: usize) -> bool {
    let class = |(at, c): (usize, u8)| match at {
        0 | 1 => (b'A'..=b'R').contains(&c),
        2 | 3 => c.is_ascii_digit(),
        _ => (b'A'..=b'X').contains(&c),
    };
    word.len() == len && word.bytes().enumerate().all(class)
}

/// A report such as -07 or +12.
fn report(word: &str) -> Option<i32> {
    let known = word.len() == 3 && word.starts_with(['+', '-']);
    let value = known.then(|| word.parse::<i32>().ok())??;
    (-30..=99).contains(&value).then_some(value)
}

/// The 15 bits after the calls: a grid, a report, or a closing word.
fn field15(word: &str) -> Option<u32> {
    let more = match word {
        "" => 1,
        "RRR" => 2,
        "RR73" => 3,
        "73" => 4,
        _ if is_grid(word, 4) => {
            let c: Vec<u32> = word.bytes().map(u32::from).collect();
            let field = (c[0] - 65) * 18 + c[1] - 65;
            return Some(field * 100 + (c[2] - 48) * 10 + c[3] - 48);
        }
        _ => u32::try_from(report(word)? + 35).ok()?,
    };
    Some(GRIDS + more)
}

fn word_of15(value: u32) -> Option<String> {
    let letter = |n: u32| char::from(b'A' + n as u8);
    Some(match value.checked_sub(GRIDS) {
        None => format!(
            "{}{}{:02}",
            letter(value / 1800),
            letter(value / 100 % 18),
            value % 100
        ),
        Some(1) => String::new(),
        Some(2) => "RRR".into(),
        Some(3) => "RR73".into(),
        Some(4) => "73".into(),
        Some(n @ 5..=134) => format!("{:+03}", n as i32 - 35),
        Some(_) => return None,
    })
}

fn field25(grid: &str) -> Option<u32> {
    if !is_grid(grid, 6) {
        return None;
    }
    let tail: Vec<u32> = grid.bytes().skip(4).map(|c| u32::from(c) - 65).collect();
    // The first four characters count as in the short form, "RR73" too.
    let c: Vec<u32> = grid.bytes().map(u32::from).collect();
    let square = ((c[0] - 65) * 18 + c[1] - 65) * 100 + (c[2] - 48) * 10 + c[3] - 48;
    Some((square * 24 + tail[0]) * 24 + tail[1])
}

fn grid_of25(value: u32) -> Option<String> {
    let (square, tail) = (value / 576, value % 576);
    if square >= GRIDS {
        return None;
    }
    let letter = |n: u32| char::from(b'A' + n as u8);
    Some(format!(
        "{}{}{:02}{}{}",
        letter(square / 1800),
        letter(square / 100 % 18),
        square % 100,
        letter(tail / 24),
        letter(tail % 24)
    ))
}

/// Fields put one after the other.
#[derive(Default)]
struct Fields {
    bits: u128,
    len: u32,
}

impl Fields {
    fn put(mut self, value: impl Into<u128>, len: u32) -> Self {
        let value = value.into();
        debug_assert!(value >> len == 0);
        self.bits = self.bits << len | value;
        self.len += len;
        self
    }

    fn end(self) -> u128 {
        debug_assert_eq!(self.len, MESSAGE_BITS);
        self.bits
    }
}

/// The same fields, taken off the front again.
struct Taken {
    bits: u128,
    left: u32,
}

impl Taken {
    fn take(&mut self, len: u32) -> u32 {
        self.take_long(len) as u32
    }

    fn take_long(&mut self, len: u32) -> u128 {
        self.left -= len;
        self.bits >> self.left & ((1 << len) - 1)
    }

    fn flag(&mut self) -> bool {
        self.take(1) == 1
    }
}

/// Upper case, with single spaces.
fn tidy(text: &str) -> String {
    let words: Vec<String> = text.split_whitespace().map(str::to_uppercase).collect();
    words.join(" ")
}

/// The bits that carry `text`.
///
/// Calls and exchanges take their short forms. Anything else is sent as free
/// text if it is short enough.
///
/// # Errors
///
/// The text does not fit.
pub fn pack(text: &str) -> Result<u128, MessageError> {
    let text = tidy(text);
    let words: Vec<&str> = text.split(' ').collect();
    if text.is_empty() {
        return Err(MessageError::Empty);
    }
    let known = expedition(&words)
        .or_else(|| field_day(&words))
        .or_else(|| roundup(&words))
        .or_else(|| serial(&words))
        .or_else(|| usual(&words))
        .or_else(|| long_call(&words))
        .or_else(|| telemetry(&text));
    if let Some(bits) = known {
        return Ok(bits);
    }
    free_text(&text).ok_or_else(|| why_not(&words))
}

/// Why neither the short forms nor free text took it.
fn why_not(words: &[&str]) -> MessageError {
    let call = |word: &&&str| looks_like_call(word.trim_matches(['<', '>']));
    let calls: Vec<_> = words.iter().filter(call).collect();
    if calls.iter().any(|c| c.trim_matches(['<', '>']).len() > 11) {
        MessageError::LongCall
    } else if calls.iter().any(|c| standard28(c).is_none()) && calls.len() < 3 {
        MessageError::NoRoom
    } else {
        MessageError::FreeText
    }
}

/// Types 1 and 2: `TO FROM [R] [grid, report or closing word]`, and CQ.
fn usual(words: &[&str]) -> Option<u128> {
    let (directed, rest) = match words {
        ["CQ", word, _, ..] if directed_cq(word).is_some() => (directed_cq(word), &words[2..]),
        [_, rest @ ..] => (None, rest),
        [] => return None,
    };
    let (from, rest) = rest.split_first()?;
    let (acknowledged, last) = match rest {
        [] => (false, ""),
        [word] => match word.strip_prefix('R').filter(|r| report(r).is_some()) {
            Some(value) => (true, value),
            None => (false, *word),
        },
        ["R", word] if is_grid(word, 4) || report(word).is_some() => (true, *word),
        _ => return None,
    };
    let last = field15(last)?;
    let split = |word: &'_ str| match word.rsplit_once('/') {
        Some((call, mark @ ("R" | "P"))) if standard28(call).is_some() => {
            (call.to_string(), Some(mark == "P"))
        }
        _ => (word.to_string(), None),
    };
    let (first, first_mark) = split(words[0]);
    let (from, from_mark) = split(from);
    // One kind of mark a message. Two different ones do not fit.
    let portable = match (first_mark, from_mark) {
        (Some(a), Some(b)) if a != b => return None,
        (a, b) => a.or(b).unwrap_or(false),
    };
    let to = directed.or_else(|| field28(&first))?;
    let from = field28(&from).filter(|&f| f >= TOKENS)?;
    // With both calls as codes nobody could tell who is meant.
    let coded = |field| (TOKENS..TOKENS + HASHES).contains(&field);
    if coded(to) && coded(from) || to < TOKENS && coded(from) {
        return None;
    }
    let fields = Fields::default()
        .put(to, 28)
        .put(first_mark.is_some(), 1)
        .put(from, 28)
        .put(from_mark.is_some(), 1)
        .put(acknowledged, 1)
        .put(last, 15);
    Some(fields.put(if portable { 2u32 } else { 1 }, 3).end())
}

/// Type 4: one call of up to 11 characters in full.
fn long_call(words: &[&str]) -> Option<u128> {
    let whole = |word: &str| looks_like_call(word).then(|| call58(word)).flatten();
    let (code, call, second_is_code, closing, cq) = match words {
        ["CQ", call] => (0, whole(call)?, false, 0u32, true),
        [first, second, rest @ ..] => {
            let closing = match rest {
                [] => 0,
                ["RRR"] => 1,
                ["RR73"] => 2,
                ["73"] => 3,
                _ => return None,
            };
            let plain = |word: &str| word.trim_matches(['<', '>']).to_string();
            // The call that is not in brackets goes out in full. Without
            // brackets that is the one that has no shorter form.
            let second_is_code = match (bracketed(first), bracketed(second)) {
                (Some(_), None) => false,
                (None, Some(_)) => true,
                (None, None) => standard28(second).is_some(),
                (Some(_), Some(_)) => return None,
            };
            let (code, call) = if second_is_code {
                (plain(second), *first)
            } else {
                (plain(first), *second)
            };
            if !looks_like_call(&code) {
                return None;
            }
            (
                hash22(&code)? >> 10,
                whole(call)?,
                second_is_code,
                closing,
                false,
            )
        }
        _ => return None,
    };
    let fields = Fields::default()
        .put(code, 12)
        .put(call, 58)
        .put(second_is_code, 1)
        .put(closing, 2)
        .put(cq, 1);
    Some(fields.put(4u32, 3).end())
}

/// Type 0.1: `K1ABC RR73; K1ABD <N0CALL> -08`.
fn expedition(words: &[&str]) -> Option<u128> {
    let [first, "RR73;", second, from, value] = words else {
        return None;
    };
    let value = report(value).filter(|v| (-30..=32).contains(v) && v % 2 == 0)?;
    let fields = Fields::default()
        .put(standard28(first)?, 28)
        .put(standard28(second)?, 28)
        .put(hash22(bracketed(from)?)? >> 12, 10)
        .put(((value + 30) / 2) as u32, 5);
    Some(fields.put(1u32, 3).put(0u32, 3).end())
}

/// Types 0.3 and 0.4: `K1ABD K1ABC [R] 17B EMA`.
fn field_day(words: &[&str]) -> Option<u128> {
    let (to, from, acknowledged, class, section) = match words {
        [to, from, "R", class, section] => (to, from, true, class, section),
        [to, from, class, section] => (to, from, false, class, section),
        _ => return None,
    };
    let (count, letter) = class.split_at_checked(class.len().checked_sub(1)?)?;
    let letter = "ABCDEF".find(letter)? as u32;
    let count = count.parse::<u32>().ok().filter(|n| (1..=32).contains(n))?;
    let section = SECTIONS.split(' ').position(|known| known == *section)? as u32 + 1;
    let (kind, count) = if count <= 16 {
        (3u32, count - 1)
    } else {
        (4, count - 17)
    };
    let fields = Fields::default()
        .put(standard28(to)?, 28)
        .put(standard28(from)?, 28)
        .put(acknowledged, 1)
        .put(count, 4)
        .put(letter, 3)
        .put(section, 7);
    Some(fields.put(kind, 3).put(0u32, 3).end())
}

/// Type 3: `[TU;] K1ABC K1ABD [R] 579 WI`, or a number in place of the state.
fn roundup(words: &[&str]) -> Option<u128> {
    let (thanks, words) = match words {
        ["TU;", rest @ ..] => (true, rest),
        _ => (false, words),
    };
    let (to, from, acknowledged, value, more) = match words {
        [to, from, "R", value, more] => (to, from, true, value, more),
        [to, from, value, more] => (to, from, false, value, more),
        _ => return None,
    };
    let known = value.len() == 3 && value.starts_with('5') && value.ends_with('9');
    let value = known.then(|| value[1..2].parse::<u32>().ok())??;
    let more = match STATES.split(' ').position(|state| state == *more) {
        Some(at) => 8001 + at as u32,
        None if more.len() == 4 => more.parse::<u32>().ok().filter(|n| *n < 8000)?,
        None => return None,
    };
    let fields = Fields::default()
        .put(thanks, 1)
        .put(field28(to)?, 28)
        .put(standard28(from)?, 28)
        .put(acknowledged, 1)
        .put(value.checked_sub(2)?, 3)
        .put(more, 13);
    Some(fields.put(3u32, 3).end())
}

/// Type 5: `<K1ABC> <K1ABD> [R] 570007 FN31PR`.
fn serial(words: &[&str]) -> Option<u128> {
    let (to, from, acknowledged, value, grid) = match words {
        [to, from, "R", value, grid] => (to, from, true, value, grid),
        [to, from, value, grid] => (to, from, false, value, grid),
        _ => return None,
    };
    let known = value.len() == 6 && value.bytes().all(|c| c.is_ascii_digit());
    let value = known.then(|| value.parse::<u32>().ok())??;
    let (quality, number) = (value / 10_000, value % 10_000);
    if !(52..=59).contains(&quality) || number > 2047 {
        return None;
    }
    let fields = Fields::default()
        .put(hash22(bracketed(to)?)? >> 10, 12)
        .put(hash22(bracketed(from)?)?, 22)
        .put(acknowledged, 1)
        .put(quality - 52, 3)
        .put(number, 11)
        .put(field25(grid)?, 25);
    Some(fields.put(5u32, 3).end())
}

/// Type 0.5: 14 to 18 hexadecimal digits, so that free text goes first.
fn telemetry(text: &str) -> Option<u128> {
    if !(14..=18).contains(&text.len()) {
        return None;
    }
    let value = u128::from_str_radix(text, 16).ok()?;
    (value >> 71 == 0).then(|| {
        Fields::default()
            .put(value, 71)
            .put(5u32, 3)
            .put(0u32, 3)
            .end()
    })
}

/// Type 0.0: up to 13 characters.
fn free_text(text: &str) -> Option<u128> {
    if text.len() > 13 {
        return None;
    }
    let mut value = 0u128;
    for c in format!("{text:>13}").chars() {
        value = value * 42 + TEXT_CHARS.find(c)? as u128;
    }
    Some(Fields::default().put(value, 71).put(0u32, 6).end())
}

/// The text of a message.
///
/// `None` if the bits are no message that is defined, which happens when
/// noise passes the checks. A code whose call is not in `calls` reads `<...>`.
#[must_use]
pub fn unpack(bits: u128, calls: &CallBook) -> Option<String> {
    let kind = (bits & 7) as u32;
    let part = (bits >> 3 & 7) as u32;
    let mut f = Taken {
        bits,
        left: MESSAGE_BITS,
    };
    let standard = |value: u32| {
        value
            .checked_sub(TOKENS + HASHES)
            .and_then(call_of_standard)
    };
    let mut words: Vec<String> = Vec::new();
    match (kind, part) {
        (0, 0) => {
            let mut value = f.take_long(71);
            let mut chars = [b' '; 13];
            for slot in chars.iter_mut().rev() {
                *slot = TEXT_CHARS.as_bytes()[(value % 42) as usize];
                value /= 42;
            }
            let text = std::str::from_utf8(&chars).ok()?.trim().to_string();
            return (value == 0 && !text.is_empty()).then_some(text);
        }
        (0, 1) => {
            words.push(standard(f.take(28))?);
            words.push("RR73;".into());
            words.push(standard(f.take(28))?);
            words.push(calls.named(f.take(10), 10));
            words.push(format!("{:+03}", f.take(5) as i32 * 2 - 30));
        }
        (0, 3 | 4) => {
            words.push(standard(f.take(28))?);
            words.push(standard(f.take(28))?);
            if f.flag() {
                words.push("R".into());
            }
            let count = f.take(4) + if part == 3 { 1 } else { 17 };
            let letter = "ABCDEF".chars().nth(f.take(3) as usize)?;
            words.push(format!("{count}{letter}"));
            let section = (f.take(7) as usize).checked_sub(1)?;
            words.push(SECTIONS.split(' ').nth(section)?.into());
        }
        (0, 5) => return Some(format!("{:018X}", f.take_long(71))),
        (1 | 2, _) => {
            let mark = if kind == 1 { "/R" } else { "/P" };
            for first in [true, false] {
                let value = f.take(28);
                let marked = f.flag();
                if !first && value < TOKENS {
                    return None;
                }
                let mut word = word_of28(value, calls)?;
                if marked {
                    if value < TOKENS + HASHES {
                        return None;
                    }
                    word.push_str(mark);
                }
                words.push(word);
            }
            let acknowledged = f.flag();
            let value = f.take(15);
            let last = word_of15(value)?;
            match (acknowledged, value) {
                (false, _) if last.is_empty() => {}
                (false, _) => words.push(last),
                (true, 0..GRIDS) => words.extend(["R".into(), last]),
                (true, _) if value > GRIDS + 4 => words.push(format!("R{last}")),
                (true, _) => return None,
            }
        }
        (3, _) => {
            if f.flag() {
                words.push("TU;".into());
            }
            words.push(word_of28(f.take(28), calls)?);
            words.push(standard(f.take(28))?);
            if f.flag() {
                words.push("R".into());
            }
            words.push(format!("5{}9", f.take(3) + 2));
            words.push(match f.take(13) {
                number @ 0..=7999 => format!("{number:04}"),
                state => STATES
                    .split(' ')
                    .nth(state.checked_sub(8001)? as usize)?
                    .into(),
            });
        }
        (4, _) => {
            let code = f.take(12);
            let call = call_of58(f.take_long(58) as u64)?;
            let second_is_code = f.flag();
            let closing = ["", "RRR", "RR73", "73"][f.take(2) as usize];
            if f.flag() {
                return Some(format!("CQ {call}"));
            }
            let code = calls.named(code, 12);
            words.extend(if second_is_code {
                [call, code]
            } else {
                [code, call]
            });
            if !closing.is_empty() {
                words.push(closing.into());
            }
        }
        (5, _) => {
            words.push(calls.named(f.take(12), 12));
            words.push(calls.named(f.take(22), 22));
            if f.flag() {
                words.push("R".into());
            }
            let quality = f.take(3) + 52;
            words.push(format!("{quality}{:04}", f.take(11)));
            words.push(grid_of25(f.take(25))?);
        }
        _ => return None,
    }
    Some(words.join(" "))
}

/// The calls that `text` names in full.
pub(super) fn calls_in(text: &str) -> impl Iterator<Item = &str> {
    text.split(' ')
        .take(4)
        .filter(|word| looks_like_call(word) && !is_grid(word, 4) && *word != "RR73")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> String {
        let mut calls = CallBook::default();
        for call in ["K1ABC", "K1ABD", "N0CALL", "PJ4/K1ABC"] {
            calls.hear(call);
        }
        unpack(pack(text).unwrap(), &calls).unwrap()
    }

    /// Values printed by the programs published with the article.
    #[test]
    fn fields_match_the_published_programs() {
        assert_eq!(standard28("K1ABC"), Some(10_214_965));
        assert_eq!(standard28("W1AMXT"), None);
        assert_eq!(
            standard28("AA1A"),
            Some(TOKENS + HASHES + standard(10, 10, 1))
        );
        for (call, code) in [
            ("K1ABC", 2_920_267),
            ("N0CALL", 1_910_844),
            ("PJ4/K1ABC", 1_420_834),
        ] {
            assert_eq!(hash22(call), Some(code), "{call}");
        }
        assert_eq!(hash22("K1ABC").unwrap() >> 12, 712);
        assert_eq!(hash22("K1ABC").unwrap() >> 10, 2851);
        assert_eq!(call58("PJ4/K1ABC"), Some(166_563_865_821_947_300));
        assert_eq!(call58("YW18FIFA"), Some(225_199_321_060_198_248));
        for (word, value) in [
            ("FN31", 10_331),
            ("RR73", 32_403),
            ("RRR", 32_402),
            ("73", 32_404),
            ("", 32_401),
            ("-11", 32_424),
            ("+02", 32_437),
        ] {
            assert_eq!(field15(word), Some(value), "{word}");
        }
        assert_eq!(field25("FN31PR"), Some(5_951_033));
        let bits = |text: &str| u128::from_str_radix(text, 2).unwrap();
        for (text, value) in [
            (
                "TNX BOB 73 GL",
                "01100011111011011100111011100010101001001010111000000111111101010000000",
            ),
            (
                "FN31 TEST/+.?",
                "00110110001000111111010001100011101011010001101001110011010110010000011",
            ),
        ] {
            assert_eq!(pack(text).unwrap() >> 6, bits(value), "{text}");
        }
    }

    /// The arithmetic of the article for a call with one letter after the digit.
    fn standard(first: u32, second: u32, digit: u32) -> u32 {
        ((first + 1) * 36 + second) * 10 * 27 * 27 * 27 + digit * 27 * 27 * 27 + 27 * 27
    }

    #[test]
    fn the_table_of_tokens_is_kept() {
        for (word, value) in [
            ("000", 3),
            ("999", 1002),
            ("A", 1004),
            ("Z", 1029),
            ("AA", 1031),
            ("ZZ", 1731),
            ("AAA", 1760),
            ("ZZZ", 20_685),
            ("AAAA", 21_443),
            ("ZZZZ", 532_443),
        ] {
            assert_eq!(directed_cq(word), Some(value), "{word}");
            let text = word_of28(value, &CallBook::default());
            assert_eq!(text, Some(format!("CQ {word}")));
        }
        for unused in [1003, 1030, 1732, 20_686, 532_444, TOKENS - 1] {
            assert_eq!(word_of28(unused, &CallBook::default()), None, "{unused}");
        }
    }

    #[test]
    fn every_kind_of_message_comes_back() {
        for text in [
            "CQ K1ABC FN31",
            "CQ DX K1ABC FN31",
            "CQ 313 K1ABC FN31",
            "CQ K1ABC",
            "QRZ K1ABC",
            "DE K1ABC FN31",
            "K1ABC K1ABD FN31",
            "K1ABC K1ABD -11",
            "K1ABC K1ABD R-09",
            "K1ABC K1ABD R+02",
            "K1ABC K1ABD RRR",
            "K1ABC K1ABD RR73",
            "K1ABC K1ABD 73",
            "K1ABC K1ABD",
            "K1ABC/R K1ABD/R R FN31",
            "K1ABC/P K1ABD FN31",
            "CQ K1ABC/P FN31",
            "<PJ4/K1ABC> K1ABD -10",
            "K1ABD <PJ4/K1ABC> R-10",
            "CQ PJ4/K1ABC",
            "CQ N0CALL",
            "<K1ABC> N0CALL",
            "<K1ABC> PJ4/K1ABC RR73",
            "PJ4/K1ABC <K1ABC> 73",
            "K1ABC RR73; K1ABD <N0CALL> -08",
            "K1ABC K1ABD 6A WI",
            "K1ABC K1ABD R 17B EMA",
            "K1ABC K1ABD 32F DX",
            "K1ABC K1ABD 579 WI",
            "TU; K1ABC K1ABD R 559 0013",
            "<K1ABC> <K1ABD> R 570007 FN31PR",
            "123456789ABCDEF012",
            "TNX BOB 73 GL",
            "HI",
        ] {
            assert_eq!(read(text), text);
        }
    }

    /// The numbers other programs give them, compared on 2027-01-01.
    #[test]
    fn sections_are_numbered_from_one() {
        for (section, number) in [("AB", 1), ("GH", 16), ("WI", 76), ("NB", 86)] {
            let bits = pack(&format!("K1ABC K1ABD 6A {section}")).unwrap();
            assert_eq!(bits >> 6 & 0x7F, number, "{section}");
        }
    }

    #[test]
    fn a_long_call_is_sent_the_way_it_fits() {
        assert_eq!(read("k1abc  n0call rrr"), "<K1ABC> N0CALL RRR");
        assert_eq!(read("N0CALL K1ABC 73"), "N0CALL <K1ABC> 73");
        assert_eq!(pack("K1ABC N0CALL -10"), Err(MessageError::NoRoom));
        assert_eq!(pack("CQ N0CALL FN31"), Err(MessageError::NoRoom));
        assert_eq!(pack("CQ N0CALL/QRP/MM"), Err(MessageError::LongCall));
        assert_eq!(pack(" "), Err(MessageError::Empty));
        assert_eq!(pack("SEE YOU TOMORROW"), Err(MessageError::FreeText));
        assert_eq!(pack("HELLO!"), Err(MessageError::FreeText));
    }

    #[test]
    fn a_code_has_no_name_until_the_call_was_heard() {
        let bits = pack("K1ABD <PJ4/K1ABC> -10").unwrap();
        let mut calls = CallBook::default();
        assert_eq!(unpack(bits, &calls).unwrap(), "K1ABD <...> -10");
        calls.hear("PJ4/K1ABC");
        assert_eq!(unpack(bits, &calls).unwrap(), "K1ABD <PJ4/K1ABC> -10");
        for n in 0..REMEMBERED {
            calls.hear(&format!("N0CALL/{n}"));
        }
        assert_eq!(calls.recent.len(), REMEMBERED);
        assert_eq!(unpack(bits, &calls).unwrap(), "K1ABD <...> -10");
    }

    #[test]
    fn bits_that_mean_nothing_are_refused() {
        let calls = CallBook::default();
        assert_eq!(unpack(0, &calls), None);
        for kind in [6u128, 7, 2 << 3, 6 << 3, 7 << 3] {
            assert_eq!(unpack(kind, &calls), None, "{kind}");
        }
        // From nobody, or with a report that does not exist.
        let usual = pack("K1ABC K1ABD -11").unwrap();
        assert_eq!(unpack(usual & !(((1 << 28) - 1) << 20), &calls), None);
        assert_eq!(unpack(usual | 0x7fff << 3, &calls), None);
    }

    #[test]
    fn only_calls_are_remembered_from_a_text() {
        let calls = |text: &str| calls_in(text).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(calls("CQ DX K1ABC FN31"), ["K1ABC"]);
        assert_eq!(calls("K1ABC K1ABD RR73"), ["K1ABC", "K1ABD"]);
        assert_eq!(calls("<K1ABC> PJ4/K1ABC 73"), ["PJ4/K1ABC"]);
    }
}
