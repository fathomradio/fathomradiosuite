//! International Telegraph Alphabet No. 2, from ITU-T Recommendation S.1.
//!
//! A code is five bits. Bit 0 here is the first bit on the air. Figures F, G
//! and H are left to national use by the recommendation, so they have no
//! character here. Some stations send a national figures case instead, which
//! differs in the punctuation only.

pub(crate) const FIGS: u8 = 27;
pub(crate) const LTRS: u8 = 31;
pub(crate) const SPACE: u8 = 4;
const CR: u8 = 8;
const LF: u8 = 2;

/// Letters case by code. `\0` is a code that prints nothing.
const LETTERS: [char; 32] = [
    '\0', 'E', '\n', 'A', ' ', 'S', 'I', 'U', '\0', 'D', 'R', 'J', 'N', 'F', 'C', 'K', 'T', 'Z',
    'L', 'W', 'H', 'Y', 'P', 'Q', 'O', 'B', 'G', '\0', 'M', 'X', 'V', '\0',
];

/// Figures case by code. Who-are-you (D) and the bell (J) print nothing.
const FIGURES: [char; 32] = [
    '\0', '3', '\n', '-', ' ', '\'', '8', '7', '\0', '\0', '4', '\0', ',', '\0', ':', '(', '5',
    '+', ')', '2', '\0', '6', '0', '1', '9', '?', '\0', '\0', '.', '/', '=', '\0',
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Case {
    #[default]
    Letters,
    Figures,
}

/// Turns codes into characters.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Printer {
    case: Case,
    unshift_on_space: bool,
}

impl Printer {
    pub(crate) fn new(unshift_on_space: bool) -> Self {
        Self {
            case: Case::Letters,
            unshift_on_space,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.case = Case::Letters;
    }

    /// The character `code` prints, if it prints one.
    pub(crate) fn print(&mut self, code: u8) -> Option<char> {
        match code {
            FIGS => self.case = Case::Figures,
            LTRS => self.case = Case::Letters,
            SPACE if self.unshift_on_space => self.case = Case::Letters,
            _ => {}
        }
        let table = match self.case {
            Case::Letters => &LETTERS,
            Case::Figures => &FIGURES,
        };
        Some(table[usize::from(code & 31)]).filter(|ch| *ch != '\0')
    }
}

/// Codes for `text`, or `None` when a character is outside the alphabet.
///
/// Lower case is sent as upper case. A new line is sent as carriage return
/// and line feed. After a space that follows figures the case is always sent
/// again, so the text prints the same whether or not the receiver goes back
/// to letters on a space.
pub(crate) fn codes(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() + 8);
    let mut case = Some(Case::Letters);
    for ch in text.chars().map(|ch| ch.to_ascii_uppercase()) {
        match ch {
            '\r' => continue,
            '\n' => out.extend([CR, LF]),
            ' ' => {
                out.push(SPACE);
                if case == Some(Case::Figures) {
                    case = None;
                }
            }
            _ => {
                let find = |table: &[char; 32]| {
                    table
                        .iter()
                        .position(|entry| *entry == ch && ch != '\0')
                        .map(|code| code as u8)
                };
                let (need, code) = match (find(&LETTERS), find(&FIGURES)) {
                    (Some(code), _) => (Case::Letters, code),
                    (None, Some(code)) => (Case::Figures, code),
                    (None, None) => return None,
                };
                if case != Some(need) {
                    out.push(match need {
                        Case::Letters => LTRS,
                        Case::Figures => FIGS,
                    });
                    case = Some(need);
                }
                out.push(code);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn print(codes: &[u8], unshift: bool) -> String {
        let mut printer = Printer::new(unshift);
        codes.iter().filter_map(|c| printer.print(*c)).collect()
    }

    #[test]
    fn every_printable_character_survives_both_kinds_of_receiver() {
        let text = "THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG 0123456789 -':(),+?./=\n599 599 N0CALL FN31";
        let codes = codes(text).unwrap();
        assert_eq!(print(&codes, true), text);
        assert_eq!(print(&codes, false), text);
    }

    #[test]
    fn letters_and_figures_share_the_key_of_the_recommendation() {
        // The figure on each letter's key.
        for (letter, figure) in "QWERTYUIOPAKLZXCVBNMS"
            .chars()
            .zip("1234567890-()+/:=?,.'".chars())
        {
            let code = codes(&letter.to_string()).unwrap()[0];
            assert_eq!(codes(&figure.to_string()).unwrap(), vec![FIGS, code]);
        }
    }

    #[test]
    fn a_character_outside_the_alphabet_is_refused() {
        for text in ["A@B", "é", "\0", "50%"] {
            assert_eq!(codes(text), None, "{text:?}");
        }
        assert_eq!(codes("cq").unwrap(), codes("CQ").unwrap());
    }
}
