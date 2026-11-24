//! ITU Morse alphabet used on the amateur bands.

const TABLE: &[(&str, char)] = &[
    (".-", 'A'),
    ("-...", 'B'),
    ("-.-.", 'C'),
    ("-..", 'D'),
    (".", 'E'),
    ("..-.", 'F'),
    ("--.", 'G'),
    ("....", 'H'),
    ("..", 'I'),
    (".---", 'J'),
    ("-.-", 'K'),
    (".-..", 'L'),
    ("--", 'M'),
    ("-.", 'N'),
    ("---", 'O'),
    (".--.", 'P'),
    ("--.-", 'Q'),
    (".-.", 'R'),
    ("...", 'S'),
    ("-", 'T'),
    ("..-", 'U'),
    ("...-", 'V'),
    (".--", 'W'),
    ("-..-", 'X'),
    ("-.--", 'Y'),
    ("--..", 'Z'),
    ("-----", '0'),
    (".----", '1'),
    ("..---", '2'),
    ("...--", '3'),
    ("....-", '4'),
    (".....", '5'),
    ("-....", '6'),
    ("--...", '7'),
    ("---..", '8'),
    ("----.", '9'),
    (".-.-.-", '.'),
    ("--..--", ','),
    ("..--..", '?'),
    ("-..-.", '/'),
    ("-...-", '='),
    (".-.-.", '+'),
    ("-....-", '-'),
    ("-.--.", '('),
    ("-.--.-", ')'),
    ("---...", ':'),
    (".-..-.", '"'),
    (".--.-.", '@'),
];

/// Encode `text` to a Morse string with spaces between letters and ` / ` between words.
/// Unknown characters are skipped.
#[must_use]
pub fn encode_morse(text: &str) -> String {
    let mut out = String::new();
    let mut word_open = false;
    let mut letter_open = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if letter_open {
                word_open = true;
                letter_open = false;
            }
            continue;
        }
        let up = ch.to_ascii_uppercase();
        let Some(pattern) = pattern_for(up) else {
            continue;
        };
        if letter_open {
            out.push(' ');
        } else if word_open && !out.is_empty() {
            out.push_str(" / ");
            word_open = false;
        }
        out.push_str(pattern);
        letter_open = true;
    }
    out
}

/// Decode a Morse string (`.` `-`, letter spaces, `/` word gaps) into text.
/// Unknown patterns become `?`.
#[must_use]
pub fn decode_morse(pattern: &str) -> String {
    let mut out = String::new();
    for token in pattern.split_whitespace() {
        if token == "/" {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            continue;
        }
        out.push(char_for(token).unwrap_or('?'));
    }
    out
}

#[must_use]
fn pattern_for(ch: char) -> Option<&'static str> {
    TABLE.iter().find(|(_, c)| *c == ch).map(|(p, _)| *p)
}

#[must_use]
pub(crate) fn char_for(pattern: &str) -> Option<char> {
    TABLE.iter().find(|(p, _)| *p == pattern).map(|(_, c)| *c)
}

/// Dit length in seconds for a PARIS speed.
#[must_use]
pub fn dit_seconds(wpm: f32) -> f32 {
    1.2 / wpm.max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_alphabet() {
        let text = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let encoded = encode_morse(text);
        assert_eq!(decode_morse(&encoded), text);
    }

    #[test]
    fn word_gap() {
        assert_eq!(decode_morse(&encode_morse("CQ DE W1AW")), "CQ DE W1AW");
    }
}
