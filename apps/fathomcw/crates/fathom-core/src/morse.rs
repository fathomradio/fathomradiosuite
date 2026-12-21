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

/// What the readers write for a run of elements that spells no character.
/// It is not a question mark: "HW?" is ordinary ragchew text, and
/// counting it as a misread makes a clean copy look broken.
pub(crate) const UNKNOWN: char = '*';

/// Prosigns sent as one run with no letter gap, and shown in angle brackets.
/// BT and AR keep their usual single-character forms, `=` and `+`.
const PROSIGNS: &[(&str, &str)] = &[("...-.-", "<SK>"), ("-.--.", "<KN>")];

/// The prosign a pattern spells, written as `<SK>` or `<KN>`.
#[must_use]
pub(crate) fn prosign_for(pattern: &str) -> Option<&'static str> {
    PROSIGNS
        .iter()
        .find(|(p, _)| *p == pattern)
        .map(|(_, s)| *s)
}

/// Encode `text` to a Morse string with spaces between letters and ` / ` between words.
/// `<SK>` and `<KN>` are sent as prosigns. Unknown characters are skipped.
#[must_use]
pub fn encode_morse(text: &str) -> String {
    let mut out = String::new();
    let mut word_open = false;
    let mut letter_open = false;
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        let upper = rest.get(..4).map(str::to_ascii_uppercase);
        let prosign = upper
            .as_deref()
            .and_then(|head| PROSIGNS.iter().find(|(_, s)| *s == head));
        rest = &rest[if prosign.is_some() { 4 } else { ch.len_utf8() }..];
        if ch.is_whitespace() {
            if letter_open {
                word_open = true;
                letter_open = false;
            }
            continue;
        }
        let pattern = match prosign {
            Some((pattern, _)) => *pattern,
            None => {
                let Some(pattern) = pattern_for(ch.to_ascii_uppercase()) else {
                    continue;
                };
                pattern
            }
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

/// Just the dits and dahs of `text`, letter and word spaces dropped. Two
/// spellings with the same keying differ only in where a gap fell (`K8AXLR`
/// and `KOILR`: `8` is `---..`, `OI` is `--- ..`).
#[must_use]
pub(crate) fn keying(text: &str) -> String {
    encode_morse(text)
        .chars()
        .filter(|ch| matches!(ch, '.' | '-'))
        .collect()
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
        match prosign_for(token) {
            Some(prosign) => out.push_str(prosign),
            None => out.push(char_for(token).unwrap_or('?')),
        }
    }
    out
}

#[must_use]
pub(crate) fn pattern_for(ch: char) -> Option<&'static str> {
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
    fn prosigns() {
        assert_eq!(encode_morse("73 <SK>"), "--... ...-- / ...-.-");
        assert_eq!(decode_morse("--... ...-- / ...-.-"), "73 <SK>");
        assert_eq!(decode_morse(&encode_morse("TU <KN>")), "TU <KN>");
        assert_eq!(
            decode_morse(&encode_morse("QTH OH = NAME BOB +")),
            "QTH OH = NAME BOB +"
        );
    }

    #[test]
    fn word_gap() {
        assert_eq!(decode_morse(&encode_morse("CQ DE W1AMXY")), "CQ DE W1AMXY");
    }
}
