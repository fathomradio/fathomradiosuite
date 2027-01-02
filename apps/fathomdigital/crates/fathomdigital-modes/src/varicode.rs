//! Varicode, the PSK31 alphabet, from ITU-R Recommendation M.2034.
//!
//! A code starts and ends with a 1 and has no two zeros in a row, so two
//! zeros between characters are enough to tell them apart.

/// Codes by ASCII character, first bit on the air first.
const CODES: [u16; 128] = [
    0b1010101011,
    0b1011011011,
    0b1011101101,
    0b1101110111,
    0b1011101011,
    0b1101011111,
    0b1011101111,
    0b1011111101,
    0b1011111111,
    0b11101111,
    0b11101,
    0b1101101111,
    0b1011011101,
    0b11111,
    0b1101110101,
    0b1110101011,
    0b1011110111,
    0b1011110101,
    0b1110101101,
    0b1110101111,
    0b1101011011,
    0b1101101011,
    0b1101101101,
    0b1101010111,
    0b1101111011,
    0b1101111101,
    0b1110110111,
    0b1101010101,
    0b1101011101,
    0b1110111011,
    0b1011111011,
    0b1101111111,
    0b1,
    0b111111111,
    0b101011111,
    0b111110101,
    0b111011011,
    0b1011010101,
    0b1010111011,
    0b101111111,
    0b11111011,
    0b11110111,
    0b101101111,
    0b111011111,
    0b1110101,
    0b110101,
    0b1010111,
    0b110101111,
    0b10110111,
    0b10111101,
    0b11101101,
    0b11111111,
    0b101110111,
    0b101011011,
    0b101101011,
    0b110101101,
    0b110101011,
    0b110110111,
    0b11110101,
    0b110111101,
    0b111101101,
    0b1010101,
    0b111010111,
    0b1010101111,
    0b1010111101,
    0b1111101,
    0b11101011,
    0b10101101,
    0b10110101,
    0b1110111,
    0b11011011,
    0b11111101,
    0b101010101,
    0b1111111,
    0b111111101,
    0b101111101,
    0b11010111,
    0b10111011,
    0b11011101,
    0b10101011,
    0b11010101,
    0b111011101,
    0b10101111,
    0b1101111,
    0b1101101,
    0b101010111,
    0b110110101,
    0b101011101,
    0b101110101,
    0b101111011,
    0b1010101101,
    0b111110111,
    0b111101111,
    0b111111011,
    0b1010111111,
    0b101101101,
    0b1011011111,
    0b1011,
    0b1011111,
    0b101111,
    0b101101,
    0b11,
    0b111101,
    0b1011011,
    0b101011,
    0b1101,
    0b111101011,
    0b10111111,
    0b11011,
    0b111011,
    0b1111,
    0b111,
    0b111111,
    0b110111111,
    0b10101,
    0b10111,
    0b101,
    0b110111,
    0b1111011,
    0b1101011,
    0b11011111,
    0b1011101,
    0b111010101,
    0b1010110111,
    0b110111011,
    0b1010110101,
    0b1011010111,
    0b1110110101,
];

/// Bits of `text` with the gap after each character, or `None` when a
/// character is outside the alphabet. A new line is sent as carriage return
/// and line feed. Other control characters are not sent.
pub(crate) fn bits(text: &str) -> Option<Vec<bool>> {
    let mut out = Vec::with_capacity(text.len() * 8);
    let mut put = |ch: u8| {
        let code = CODES[usize::from(ch)];
        out.extend((0..=code.ilog2()).rev().map(|bit| code >> bit & 1 == 1));
        out.extend([false, false]);
    };
    for ch in text.chars() {
        match ch {
            '\r' => {}
            '\n' => {
                put(b'\r');
                put(b'\n');
            }
            ' '..='~' => put(ch as u8),
            _ => return None,
        }
    }
    Some(out)
}

/// Turns bits into characters.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reader {
    code: u32,
    /// The last character was a carriage return, which has already printed
    /// the new line.
    returned: bool,
    /// Codes seen that are characters, and that are not.
    pub(crate) good: u32,
    pub(crate) bad: u32,
}

impl Reader {
    /// Whether the last two bits were a gap, so a character starts next.
    pub(crate) fn between(self) -> bool {
        self.code == 0
    }

    /// The character `bit` completes, if it prints one.
    pub(crate) fn push(&mut self, bit: bool) -> Option<char> {
        // Longer than any code: noise. Kept from growing until a gap comes.
        self.code = (self.code << 1 | u32::from(bit)) & 0xffff;
        if self.code & 0b11 != 0 || self.code == 0 {
            return None;
        }
        let code = std::mem::take(&mut self.code) >> 2;
        let Some(ch) = CODES.iter().position(|entry| u32::from(*entry) == code) else {
            self.bad += 1;
            return None;
        };
        self.good += 1;
        let ch = ch as u8;
        let returned = std::mem::replace(&mut self.returned, ch == b'\r');
        match ch {
            b'\r' => Some('\n'),
            b'\n' if returned => None,
            b'\n' | b' '..=b'~' => Some(char::from(ch)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bits: &[bool]) -> String {
        let mut reader = Reader::default();
        bits.iter().filter_map(|bit| reader.push(*bit)).collect()
    }

    #[test]
    fn every_code_follows_the_rules_and_is_used_once() {
        for (ch, code) in CODES.iter().enumerate() {
            let text = format!("{code:b}");
            assert!(text.ends_with('1') && !text.contains("00"), "{ch}: {text}");
            assert_eq!(CODES.iter().filter(|other| *other == code).count(), 1);
        }
        // The commonest letters are the shortest.
        assert_eq!(CODES[usize::from(b' ')], 0b1);
        assert_eq!(CODES[usize::from(b'e')], 0b11);
    }

    #[test]
    fn all_printable_text_and_new_lines_survive() {
        let text: String = (' '..='~').chain("\nN0CALL\n".chars()).collect();
        assert_eq!(read(&bits(&text).unwrap()), text);
        assert_eq!(bits("73\u{7}"), None);
        assert_eq!(bits("é"), None);
        // A line feed alone is a new line too, and so is a carriage return.
        assert_eq!(read(&[true, true, true, false, true, false, false]), "\n");
        assert_eq!(read(&[true, true, true, true, true, false, false]), "\n");
    }

    #[test]
    fn a_long_run_of_noise_is_dropped() {
        let mut noise = [true, false].repeat(40);
        noise.extend([false, false]);
        noise.extend(bits("ok").unwrap());
        assert_eq!(read(&noise), "ok");
    }
}
