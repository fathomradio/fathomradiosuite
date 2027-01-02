//! What two stations say to each other about a file in a modem session.
//!
//! The calling station sends one offer and then the file:
//!
//! | bytes | meaning |
//! |-------|---------|
//! | 4     | `FDF1` |
//! | 1     | length of the name |
//! | n     | name, UTF-8 |
//! | 4     | size of the file, big-endian |
//! | 32    | SHA-256 of the file |
//! | size  | the file |
//!
//! The station that received it answers with a verdict: `FDR1`, one byte that
//! is 1 when the file matched and 0 when it did not, and the SHA-256 of what
//! it got. The modem already repeats lost data. The verdict adds that the
//! whole file is there and is the one that was offered.

use sha2::{Digest, Sha256};

const OFFER: &[u8; 4] = b"FDF1";
const VERDICT: &[u8; 4] = b"FDR1";
/// Length of a verdict.
pub const VERDICT_BYTES: usize = 37;
/// Longest name sent, in bytes.
const MAX_NAME: usize = 100;
/// Largest file, as large as a modem session can carry.
pub const MAX_FILE: usize = 16 << 20;

/// A file on its way, as its first bytes describe it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub name: String,
    pub size: usize,
    pub sha256: [u8; 32],
    /// Bytes before the file itself.
    pub header: usize,
}

/// How the start of a stream reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// Too short to tell.
    More,
    Offer(Offer),
    /// Data from a program that does not use this format.
    Other,
}

#[must_use]
pub fn digest(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

/// A name that is safe to show and to use for a file: no folders, no control
/// or direction characters, and not hidden.
#[must_use]
pub fn plain_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut plain = String::new();
    for c in last.chars() {
        let hidden = matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
        let c = if c.is_control() || hidden || ":*?\"<>|".contains(c) {
            '_'
        } else {
            c
        };
        if plain.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        plain.push(c);
    }
    let plain = plain
        .trim_start_matches('.')
        .trim_matches(' ')
        .trim_end_matches('.');
    if plain.is_empty() {
        "file".into()
    } else {
        plain.into()
    }
}

/// The offer and the file, ready for a session.
#[must_use]
pub fn wrap(name: &str, data: &[u8]) -> Vec<u8> {
    let name = plain_name(name);
    let mut out = OFFER.to_vec();
    out.push(name.len() as u8);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&digest(data));
    out.extend_from_slice(data);
    out
}

/// Read the start of a stream.
#[must_use]
pub fn read_start(stream: &[u8]) -> Start {
    let magic = stream.len().min(OFFER.len());
    if stream[..magic] != OFFER[..magic] {
        return Start::Other;
    }
    let Some(&length) = stream.get(4) else {
        return Start::More;
    };
    let header = 5 + usize::from(length) + 36;
    let Some(rest) = stream.get(5..header) else {
        return Start::More;
    };
    let (name, rest) = rest.split_at(length.into());
    let (size, sha256) = rest.split_at(4);
    let size = size.iter().fold(0usize, |n, &b| n << 8 | usize::from(b));
    match std::str::from_utf8(name) {
        Ok(name) if size <= MAX_FILE => Start::Offer(Offer {
            name: plain_name(name),
            size,
            sha256: sha256.try_into().expect("32 bytes"),
            header,
        }),
        _ => Start::Other,
    }
}

#[must_use]
pub fn verdict(matched: bool, sha256: &[u8; 32]) -> Vec<u8> {
    let mut out = VERDICT.to_vec();
    out.push(matched.into());
    out.extend_from_slice(sha256);
    out
}

/// Whether the other station has the file with this digest. `None` when the
/// bytes are not a whole verdict.
#[must_use]
pub fn read_verdict(bytes: &[u8], sha256: &[u8; 32]) -> Option<bool> {
    let bytes = bytes.get(..VERDICT_BYTES)?;
    let (magic, rest) = bytes.split_at(4);
    (magic == VERDICT).then(|| rest[0] == 1 && rest[1..] == sha256[..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_offer_reads_back_at_every_cut() {
        let wire = wrap("log.adi", b"QSO data");
        let header = wire.len() - 8;
        for cut in 0..wire.len() {
            match read_start(&wire[..cut]) {
                Start::More => assert!(cut < header, "{cut}"),
                Start::Offer(offer) => {
                    assert!(cut >= header);
                    assert_eq!((offer.name.as_str(), offer.size), ("log.adi", 8));
                    assert_eq!((offer.header, offer.sha256), (header, digest(b"QSO data")));
                }
                Start::Other => panic!("cut at {cut}"),
            }
        }
        assert_eq!(read_start(b"CQ CQ"), Start::Other);
        let mut huge = wrap("a", b"");
        huge[6..10].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(read_start(&huge), Start::Other);
    }

    #[test]
    fn a_name_cannot_leave_the_folder_or_hide() {
        for (name, plain) in [
            ("../../etc/passwd", "passwd"),
            ("C:\\logs\\a.txt", "a.txt"),
            (".bashrc", "bashrc"),
            ("..", "file"),
            ("", "file"),
            ("a\u{202e}txt.exe", "a_txt.exe"),
            ("one\ntwo", "one_two"),
            ("ok name.adi", "ok name.adi"),
        ] {
            assert_eq!(plain_name(name), plain);
        }
        assert!(plain_name(&"é".repeat(90)).len() <= MAX_NAME);
    }

    #[test]
    fn a_verdict_counts_only_for_its_file() {
        let (a, b) = (digest(b"a"), digest(b"b"));
        assert_eq!(read_verdict(&verdict(true, &a), &a), Some(true));
        assert_eq!(read_verdict(&verdict(true, &b), &a), Some(false));
        assert_eq!(read_verdict(&verdict(false, &a), &a), Some(false));
        assert_eq!(read_verdict(&verdict(true, &a)[..36], &a), None);
        assert_eq!(read_verdict(&[0; 37], &a), None);
    }
}
