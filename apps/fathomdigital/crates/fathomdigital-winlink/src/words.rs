//! Letters outside ASCII, in a header (RFC 2047) and in a text.
//!
//! B2F names ASCII only. Other programs put ISO 8859-1 and UTF-8 there, so
//! both are read. What is written is ISO 8859-1, which they agree on.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

/// UTF-8 if it is that, and otherwise ISO 8859-1.
#[must_use]
pub fn read(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

/// `text` in ISO 8859-1, or the first letter that it does not have.
pub fn latin(text: &str) -> Result<Vec<u8>, char> {
    text.chars()
        .map(|c| u8::try_from(c).map_err(|_| c))
        .collect()
}

/// `text` for a header: as it is, or as one encoded word.
pub fn header(text: &str) -> Result<String, char> {
    if text.is_ascii() {
        return Ok(text.into());
    }
    let mut word = String::from("=?ISO-8859-1?Q?");
    for byte in latin(text)? {
        match byte {
            b' ' => word.push('_'),
            b if b.is_ascii_alphanumeric() => word.push(char::from(b)),
            b => word.push_str(&format!("={b:02X}")),
        }
    }
    Ok(word + "?=")
}

fn quoted(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        rest = tail;
        let hex = tail.get(..2).and_then(|h| std::str::from_utf8(h).ok());
        let code = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
        bytes.push(match (first, code) {
            (b'=', Some(code)) => {
                rest = &tail[2..];
                code
            }
            (b'_', _) => b' ',
            (other, _) => *other,
        });
    }
    bytes
}

/// One encoded word without its marks: character set, way and text.
fn word(inside: &str) -> Option<String> {
    let mut parts = inside.splitn(3, '?');
    let (set, way, text) = (parts.next()?, parts.next()?, parts.next()?);
    let bytes = match way {
        "Q" | "q" => quoted(text),
        "B" | "b" => STANDARD.decode(text).ok()?,
        _ => return None,
    };
    if set.eq_ignore_ascii_case("iso-8859-1") {
        return Some(bytes.iter().map(|b| char::from(*b)).collect());
    }
    Some(read(&bytes))
}

/// The value of a header with its encoded words read.
#[must_use]
pub fn from_header(bytes: &[u8]) -> String {
    let text = read(bytes);
    let (mut out, mut rest) = (String::new(), text.as_str());
    let mut after_word = false;
    while let Some(start) = rest.find("=?") {
        let (before, tail) = rest.split_at(start);
        // The text of a word may begin with '=', so its end is looked for
        // after the two marks in front of it.
        let marks = tail[2..].match_indices('?').nth(1).map(|(at, _)| at + 3);
        let end = marks.and_then(|from| Some(from + tail[from..].find("?=")?));
        let Some((end, read)) = end.and_then(|end| Some((end, word(&tail[2..end])?))) else {
            out.push_str(before);
            out.push_str("=?");
            rest = &tail[2..];
            after_word = false;
            continue;
        };
        // Spaces between two words only part them.
        if !(after_word && before.trim().is_empty()) {
            out.push_str(before);
        }
        out.push_str(&read);
        rest = &tail[end + 2..];
        after_word = true;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_read_and_written() {
        for text in ["Net", "Grüße aus Köln = 1_2?", "=é"] {
            assert_eq!(from_header(header(text).unwrap().as_bytes()), text);
        }
        assert_eq!(header("é a").unwrap(), "=?ISO-8859-1?Q?=E9_a?=");
        assert_eq!(header("Привет"), Err('П'));
        let read = |text: &str| from_header(text.as_bytes());
        assert_eq!(
            read("Re: =?utf-8?B?w6k=?= =?UTF-8?q?=C3=A9?= x"),
            "Re: éé x"
        );
        for odd in [
            "=?",
            "a =?x?Q?",
            "=?utf-8?Z?a?=",
            "=?é?",
            "1 =?= 2",
            "=?a?b?=",
        ] {
            assert_eq!(read(odd), odd);
        }
        assert_eq!(from_header(b"caf\xe9"), "café");
    }
}
