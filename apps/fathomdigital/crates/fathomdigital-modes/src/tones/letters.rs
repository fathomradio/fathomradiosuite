//! The alphabets of DominoEX, THOR and MFSK.
//!
//! DominoEX writes a character as one to three numbers of four bits. The first
//! is below 8 and the others are not, so a receiver sees where a character
//! starts. The table is version 2.0 of "DominoEX Varicode Table". It gives two
//! characters the same code twice, against the rule that every other entry
//! follows: `<` has that of `:`, and the second text's `4` has that of its `J`.
//! Here each has the free code that the rule leaves for it.
//!
//! THOR and MFSK send "The IZ8BLY MFSK Varicode" bit by bit. A code starts
//! with a 1 and ends with two zeros, and 001 is in none of them, so 001 is
//! where the next one starts.
//!
//! Olivia and MT63 send characters as numbers of seven bits, Contestia as
//! numbers of six without small letters.

/// DominoEX by character, one number to a digit. Zeros at the end of a code are
/// not sent, except that the first digit always is.
const DOMINO: [u16; 256] = [
    0x1f9, 0x1fa, 0x1fb, 0x1fc, 0x1fd, 0x1fe, 0x1ff, 0x288, 0x2c0, 0x289, 0x28a, 0x28b, 0x28c,
    0x2d0, 0x28d, 0x28e, 0x28f, 0x298, 0x299, 0x29a, 0x29b, 0x29c, 0x29d, 0x29e, 0x29f, 0x2a8,
    0x2a9, 0x2aa, 0x2ab, 0x2ac, 0x2ad, 0x2ae, 0x000, 0x7b0, 0x08e, 0x0ab, 0x09a, 0x099, 0x08f,
    0x7a0, 0x08c, 0x08b, 0x09d, 0x088, 0x2b0, 0x7e0, 0x7d0, 0x089, 0x3f0, 0x4a0, 0x4f0, 0x590,
    0x680, 0x5c0, 0x5e0, 0x6c0, 0x6b0, 0x6e0, 0x08a, 0x08d, 0x0a8, 0x7f0, 0x09f, 0x7c0, 0x098,
    0x390, 0x4e0, 0x3c0, 0x3e0, 0x380, 0x4c0, 0x580, 0x5a0, 0x3a0, 0x780, 0x6a0, 0x4b0, 0x480,
    0x4d0, 0x3b0, 0x490, 0x6f0, 0x3d0, 0x2f0, 0x2e0, 0x5b0, 0x6d0, 0x5d0, 0x5f0, 0x690, 0x790,
    0x0ae, 0x0a9, 0x0af, 0x0aa, 0x09c, 0x09b, 0x400, 0x1b0, 0x0c0, 0x0b0, 0x100, 0x0f0, 0x190,
    0x0a0, 0x500, 0x2a0, 0x1e0, 0x090, 0x0e0, 0x600, 0x300, 0x180, 0x280, 0x700, 0x080, 0x200,
    0x0d0, 0x1d0, 0x1c0, 0x1f0, 0x1a0, 0x290, 0x0ac, 0x09e, 0x0ad, 0x0b8, 0x2af, 0x2b8, 0x2b9,
    0x2ba, 0x2bb, 0x2bc, 0x2bd, 0x2be, 0x2bf, 0x2c8, 0x2c9, 0x2ca, 0x2cb, 0x2cc, 0x2cd, 0x2ce,
    0x2cf, 0x2d8, 0x2d9, 0x2da, 0x2db, 0x2dc, 0x2dd, 0x2de, 0x2df, 0x2e8, 0x2e9, 0x2ea, 0x2eb,
    0x2ec, 0x2ed, 0x2ee, 0x2ef, 0x0b9, 0x0ba, 0x0bb, 0x0bc, 0x0bd, 0x0be, 0x0bf, 0x0c8, 0x0c9,
    0x0ca, 0x0cb, 0x0cc, 0x0cd, 0x0ce, 0x0cf, 0x0d8, 0x0d9, 0x0da, 0x0db, 0x0dc, 0x0dd, 0x0de,
    0x0df, 0x0e8, 0x0e9, 0x0ea, 0x0eb, 0x0ec, 0x0ed, 0x0ee, 0x0ef, 0x0f8, 0x0f9, 0x0fa, 0x0fb,
    0x0fc, 0x0fd, 0x0fe, 0x0ff, 0x188, 0x189, 0x18a, 0x18b, 0x18c, 0x18d, 0x18e, 0x18f, 0x198,
    0x199, 0x19a, 0x19b, 0x19c, 0x19d, 0x19e, 0x19f, 0x1a8, 0x1a9, 0x1aa, 0x1ab, 0x1ac, 0x1ad,
    0x1ae, 0x1af, 0x1b8, 0x1b9, 0x1ba, 0x1bb, 0x1bc, 0x1bd, 0x1be, 0x1bf, 0x1c8, 0x1c9, 0x1ca,
    0x1cb, 0x1cc, 0x1cd, 0x1ce, 0x1cf, 0x1d8, 0x1d9, 0x1da, 0x1db, 0x1dc, 0x1dd, 0x1de, 0x1df,
    0x1e8, 0x1e9, 0x1ea, 0x1eb, 0x1ec, 0x1ed, 0x1ee, 0x1ef, 0x1f8,
];

/// DominoEX from 128 on, as the table prints them.
const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜø£Ø×ƒáíóúñÑªº¿®¬½¼¡«»░▒▓│┤ÁÂÀ©╣║╗╝¢¥┐└┴┬├─┼ãÃ╚╔╩╦╠═╬¤ðÐÊËÈIÍÎÏ┘┌█▄¦Ì▀αßγπõÕµþÞÚÛÙýÝ¯´-±‗¾¶§÷¸°¨·¹³²■ ";

/// MFSK by character, first bit on the air first, with the two zeros.
const BINARY: [u16; 256] = [
    0x75c, 0x760, 0x768, 0x76c, 0x770, 0x774, 0x778, 0x77c, 0xa8, 0x780, 0x7a0, 0x7a8, 0x7ac, 0xac,
    0x7b0, 0x7b4, 0x7b8, 0x7bc, 0x7c0, 0x7d0, 0x7d4, 0x7d8, 0x7dc, 0x7e0, 0x7e8, 0x7ec, 0x7f0,
    0x7f4, 0x7f8, 0x7fc, 0x800, 0xa00, 0x4, 0x1c0, 0x1fc, 0x2d8, 0x2a8, 0x2a0, 0x200, 0x1bc, 0x1f4,
    0x1f0, 0x2b4, 0x1e0, 0xa0, 0x1d8, 0x1d4, 0x1e8, 0xe0, 0xf0, 0x140, 0x154, 0x174, 0x160, 0x16c,
    0x1a0, 0x180, 0x1ac, 0x1ec, 0x1f8, 0x2c0, 0x1dc, 0x2bc, 0x1d0, 0x280, 0xbc, 0x100, 0xd4, 0xdc,
    0xb8, 0xf8, 0x150, 0x158, 0xc0, 0x1b4, 0x17c, 0xf4, 0xe8, 0xfc, 0xd0, 0xec, 0x1b0, 0xd8, 0xb4,
    0xb0, 0x15c, 0x1a8, 0x168, 0x170, 0x178, 0x1b8, 0x2e8, 0x2d0, 0x2ec, 0x2d4, 0x2b0, 0x2ac, 0x14,
    0x60, 0x38, 0x34, 0x8, 0x50, 0x58, 0x30, 0x18, 0x80, 0x70, 0x2c, 0x40, 0x1c, 0x10, 0x54, 0x78,
    0x20, 0x28, 0xc, 0x3c, 0x6c, 0x68, 0x74, 0x5c, 0x7c, 0x2dc, 0x2b8, 0x2e0, 0x2f0, 0xa80, 0xaa0,
    0xaa8, 0xaac, 0xab0, 0xab4, 0xab8, 0xabc, 0xac0, 0xad0, 0xad4, 0xad8, 0xadc, 0xae0, 0xae8,
    0xaec, 0xaf0, 0xaf4, 0xaf8, 0xafc, 0xb00, 0xb40, 0xb50, 0xb54, 0xb58, 0xb5c, 0xb60, 0xb68,
    0xb6c, 0xb70, 0xb74, 0xb78, 0xb7c, 0x2f4, 0x2f8, 0x2fc, 0x300, 0x340, 0x350, 0x354, 0x358,
    0x35c, 0x360, 0x368, 0x36c, 0x370, 0x374, 0x378, 0x37c, 0x380, 0x3a0, 0x3a8, 0x3ac, 0x3b0,
    0x3b4, 0x3b8, 0x3bc, 0x3c0, 0x3d0, 0x3d4, 0x3d8, 0x3dc, 0x3e0, 0x3e8, 0x3ec, 0x3f0, 0x3f4,
    0x3f8, 0x3fc, 0x400, 0x500, 0x540, 0x550, 0x554, 0x558, 0x55c, 0x560, 0x568, 0x56c, 0x570,
    0x574, 0x578, 0x57c, 0x580, 0x5a0, 0x5a8, 0x5ac, 0x5b0, 0x5b4, 0x5b8, 0x5bc, 0x5c0, 0x5d0,
    0x5d4, 0x5d8, 0x5dc, 0x5e0, 0x5e8, 0x5ec, 0x5f0, 0x5f4, 0x5f8, 0x5fc, 0x600, 0x680, 0x6a0,
    0x6a8, 0x6ac, 0x6b0, 0x6b4, 0x6b8, 0x6bc, 0x6c0, 0x6d0, 0x6d4, 0x6d8, 0x6dc, 0x6e0, 0x6e8,
    0x6ec, 0x6f0, 0x6f4, 0x6f8, 0x6fc, 0x700, 0x740, 0x750, 0x754, 0x758,
];

/// The second text of DominoEX has a code of its own for each character from
/// the space on, made from the usual one.
fn second(code: u16) -> u16 {
    let (a, b, c) = (code >> 8, code >> 4 & 15, code & 15);
    match (b, c) {
        (0, 0) => 0x388 + a,
        (_, 0) => (0x48 + a) << 4 | b,
        _ => code + 0x500,
    }
}

fn high(index: usize) -> char {
    HIGH.chars().nth(index - 128).unwrap_or(' ')
}

/// The numbers of `text`, or `None` when a character is outside the alphabet.
pub(super) fn domino(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for ch in text.chars() {
        let index = match ch {
            '\r' => continue,
            '\n' => 13,
            ' '..='~' => ch as usize,
            _ => 128 + HIGH.chars().position(|known| known == ch)?,
        };
        put(DOMINO[index], &mut out);
    }
    Some(out)
}

/// What is sent while there is nothing to send: a space in the second text.
pub(super) fn domino_idle(out: &mut Vec<u8>) {
    put(second(DOMINO[32]), out);
}

/// The numbers of `text` in the second text.
#[cfg(test)]
pub(super) fn domino_second(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for ch in text.chars() {
        put(second(DOMINO[ch as usize]), &mut out);
    }
    out
}

fn put(code: u16, out: &mut Vec<u8>) {
    out.push((code >> 8) as u8);
    out.extend(
        [code >> 4 & 15, code & 15]
            .into_iter()
            .filter(|number| *number > 0)
            .map(|number| number as u8),
    );
}

/// A character that was read, and whether it is of the second text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Letter {
    pub(super) ch: char,
    pub(super) second: bool,
}

/// Turns numbers of four bits into characters.
#[derive(Clone, Debug, Default)]
pub(super) struct DominoReader {
    /// The code so far and how many numbers it has. None before the first
    /// start of a character.
    code: u16,
    length: usize,
}

impl DominoReader {
    /// The character that ends where `number` begins another one. The second
    /// value is whether the number may stand where it does.
    pub(super) fn push(&mut self, number: u8) -> (Option<Letter>, bool) {
        let number = u16::from(number);
        if number < 8 {
            let code = std::mem::replace(&mut self.code, number << 8);
            let length = std::mem::replace(&mut self.length, 1);
            if length == 0 || length > 3 {
                return (None, true);
            }
            let usual = DOMINO.iter().position(|known| *known == code);
            let ch = usual.or_else(|| (32..256).find(|index| second(DOMINO[*index]) == code));
            let letter = ch.and_then(printed).map(|ch| Letter {
                ch,
                second: usual.is_none(),
            });
            return (letter, ch.is_some());
        }
        match self.length {
            0 => {}
            1 => self.code |= number << 4,
            2 => self.code |= number,
            _ => {
                self.length = 4;
                return (None, false);
            }
        }
        self.length += usize::from(self.length > 0);
        (None, true)
    }
}

fn printed(index: usize) -> Option<char> {
    match index {
        13 => Some('\n'),
        32..=126 => Some(index as u8 as char),
        128..=255 => Some(high(index)),
        _ => None,
    }
}

/// The bits of `text`, or `None` when a character is outside the alphabet.
pub(super) fn binary(text: &str) -> Option<Vec<bool>> {
    let mut out = Vec::new();
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\n' => put_bits(13, &mut out),
            ' '..='~' | '\u{a0}'..='\u{ff}' => put_bits(ch as usize, &mut out),
            _ => return None,
        }
    }
    Some(out)
}

/// A character that prints nothing, which ends the one before it.
pub(super) fn binary_idle(out: &mut Vec<bool>) {
    put_bits(0, out);
}

fn put_bits(index: usize, out: &mut Vec<bool>) {
    let code = BINARY[index];
    out.extend((0..=code.ilog2()).rev().map(|bit| code >> bit & 1 == 1));
}

/// Turns bits into characters.
#[derive(Clone, Debug, Default)]
pub(super) struct BinaryReader {
    code: u32,
    /// The code before is whole, so this one is too.
    whole: bool,
}

impl BinaryReader {
    /// The character that ends where `bit` begins another one.
    pub(super) fn push(&mut self, bit: bool) -> Option<char> {
        self.code = (self.code << 1 | u32::from(bit)) & 0xffff;
        if self.code & 0b111 != 1 {
            return None;
        }
        let code = std::mem::replace(&mut self.code, 1) >> 1;
        let whole = std::mem::replace(&mut self.whole, true);
        let index = BINARY.iter().position(|known| u32::from(*known) == code)?;
        whole.then_some(())?;
        match index {
            13 => Some('\n'),
            32..=126 | 160..=255 => Some(index as u8 as char),
            _ => None,
        }
    }
}

/// Text as numbers of seven bits, or nothing if a character has none.
pub(super) fn seven(text: &str) -> Option<Vec<usize>> {
    let fits = |ch: &char| matches!(ch, '\r' | '\n' | ' '..='~');
    (text.chars())
        .map(|ch| fits(&ch).then_some(ch as usize))
        .collect()
}

/// Text as the numbers of Contestia, small letters as capitals.
pub(super) fn six(text: &str) -> Option<Vec<usize>> {
    (text.replace("\r\n", "\n").chars())
        .map(|ch| match ch.to_ascii_uppercase() {
            ch @ '!'..='Z' => Some(ch as usize - 32),
            ' ' => Some(59),
            '\r' | '\n' => Some(60),
            _ => None,
        })
        .collect()
}

/// The character of a number that [`six`] makes. The number 61 takes one back,
/// which is not done here.
pub(super) fn of_six(number: u8) -> Option<char> {
    match number {
        1..=58 => Some(char::from(number + 32)),
        59 => Some(' '),
        60 => Some('\r'),
        _ => None,
    }
}

/// One end of a line, whether a program sends one character for it or two.
#[derive(Clone, Debug, Default)]
pub(super) struct Lines {
    ended: bool,
}

impl Lines {
    pub(super) fn push(&mut self, text: &str) -> Option<String> {
        let mut text = text.to_string();
        text.retain(|ch| {
            let ended = std::mem::replace(&mut self.ended, ch == '\r');
            !(ended && ch == '\n')
        });
        Some(text.replace('\r', "\n")).filter(|text| !text.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_dominoex_code_is_used_once_and_follows_the_rules() {
        let all: Vec<u16> = (DOMINO.iter().copied())
            .chain(DOMINO[32..].iter().map(|code| second(*code)))
            .collect();
        for (n, code) in all.iter().enumerate() {
            assert!(code >> 8 < 8, "{n}");
            assert!([0, 8, 9, 10, 11, 12, 13, 14, 15].contains(&(code >> 4 & 15)));
            assert!(!all[..n].contains(code), "{n}: {code:x}");
        }
        assert_eq!(HIGH.chars().count(), 128);
        // As printed in the table: a space, an X and a semicolon.
        let printed = [(' ', 0x388), ('X', 0x4df), (';', 0x58d)];
        for (ch, code) in printed {
            assert_eq!(second(DOMINO[ch as usize]), code);
        }
    }

    #[test]
    fn contestia_has_the_numbers_of_its_description() {
        assert_eq!(six("!Z z\r\n0"), Some(vec![1, 58, 59, 58, 60, 16]));
        assert_eq!(six("["), None);
        assert_eq!(six("\u{e9}"), None);
        let all: String = (' '..='Z').collect();
        let numbers = six(&all).unwrap();
        let read: Option<String> = numbers.iter().map(|n| of_six(*n as u8)).collect();
        assert_eq!(read, Some(all));
        assert_eq!([0, 61, 62, 63].map(of_six), [None; 4]);
    }

    #[test]
    fn dominoex_text_survives_and_the_second_text_is_told_apart() {
        let text: String = (' '..='~').chain("é\nN0CALL".chars()).collect();
        let mut numbers = domino(&text).unwrap();
        numbers.extend(domino_second("ID 4<J"));
        domino_idle(&mut numbers);
        let mut reader = DominoReader::default();
        let read: Vec<Letter> = numbers.iter().filter_map(|n| reader.push(*n).0).collect();
        let of = |second| read.iter().filter(move |l| l.second == second);
        assert_eq!(of(false).map(|l| l.ch).collect::<String>(), text);
        assert_eq!(of(true).map(|l| l.ch).collect::<String>(), "ID 4<J");
        assert_eq!(domino("\u{7}"), None);
        // Four numbers that all go on are no character.
        let mut reader = DominoReader::default();
        assert!(reader.push(0).1 && reader.push(8).1 && reader.push(8).1);
        assert!(!reader.push(8).1);
    }

    #[test]
    fn every_mfsk_code_is_used_once_and_can_be_told_apart() {
        for (n, code) in BINARY.iter().enumerate() {
            let text = format!("{code:b}");
            assert!(text.ends_with("00") && !text.contains("001"), "{n}: {text}");
            assert!(!BINARY[..n].contains(code), "{n}");
        }
        // The example of the description: "e t".
        let bits: String = binary("e t")
            .unwrap()
            .iter()
            .map(|b| if *b { '1' } else { '0' })
            .collect();
        assert_eq!(bits, "10001001100");
        let text: String = (' '..='~').chain("é\nN0CALL".chars()).collect();
        let mut bits = vec![false; 20];
        binary_idle(&mut bits);
        bits.extend(binary(&text).unwrap());
        binary_idle(&mut bits);
        let mut reader = BinaryReader::default();
        let read: String = bits.iter().filter_map(|bit| reader.push(*bit)).collect();
        assert_eq!(read, text);
        assert_eq!(binary("€"), None);
    }

    #[test]
    fn a_line_ends_once() {
        let mut lines = Lines::default();
        assert_eq!(
            lines.push("a\r\nb\rc\nd\r").as_deref(),
            Some("a\nb\nc\nd\n")
        );
        assert_eq!(lines.push("\n"), None);
        assert_eq!(lines.push("\n").as_deref(), Some("\n"));
        assert_eq!(seven("K\u{e9}"), None);
    }
}
