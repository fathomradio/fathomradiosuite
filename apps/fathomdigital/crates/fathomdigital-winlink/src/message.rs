//! A message in the layout of the Winlink Open B2F specification
//! (<https://winlink.org/B2F>): a header with one field on each line, an empty
//! line, the text, and the attached files.
//!
//! How messages for the internet are addressed (`SMTP:`), the layout of the
//! message ID and that of a position report follow wl2k-go, Copyright (c)
//! 2014-2017 Martin Hebnes Pedersen (LA5NTA), under the MIT License.

use md5::{Digest, Md5};

use crate::words;

/// The longest message ID and the longest subject of the specification.
pub const MAX_ID: usize = 12;
pub const MAX_SUBJECT: usize = 128;
const MAX_FILE_NAME: usize = 255;
/// Where position reports go.
const POSITIONS: &str = "QTH";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    /// When it was written, in milliseconds since 1970.
    pub date_ms: Option<i64>,
    pub kind: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    /// The station it entered the system by.
    pub origin: String,
    pub body: String,
    pub files: Vec<Attachment>,
}

/// Days since 1970 and back, in the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // Years that begin in March have the odd day at their end.
    let year = year - i64::from(month < 3);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year
        - 719_468
}

/// `YYYY/MM/DD HH:MM` in UTC.
#[must_use]
pub fn date(ms: i64) -> String {
    let minutes = ms.div_euclid(60_000);
    let day = minutes.div_euclid(1440);
    let mut year = 1970 + day.div_euclid(366);
    while days(year + 1, 1, 1) <= day {
        year += 1;
    }
    let month = (1..=12).rfind(|m| days(year, *m, 1) <= day).unwrap_or(1);
    let of_month = day - days(year, month, 1) + 1;
    let (hour, minute) = (minutes.rem_euclid(1440) / 60, minutes.rem_euclid(60));
    format!("{year:04}/{month:02}/{of_month:02} {hour:02}:{minute:02}")
}

/// Reads [`date`], also with other marks between the numbers, as some
/// gateways write it.
fn read_date(text: &str) -> Option<i64> {
    let mut numbers = text
        .split(|c: char| !c.is_ascii_digit())
        .map(|n| n.parse::<i64>().ok());
    let mut next = |least, most| numbers.next()?.filter(|n| (least..=most).contains(n));
    let (year, month, day) = (next(1970, 9999)?, next(1, 12)?, next(1, 31)?);
    let (hour, minute) = (next(0, 23)?, next(0, 59)?);
    Some((days(year, month, day) * 1440 + hour * 60 + minute) * 60_000)
}

/// Whether `text` can be a station's call or a tactical address.
#[must_use]
pub fn is_call(text: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'/');
    (1..=20).contains(&text.len()) && text.bytes().all(fits)
}

/// The address `text` as it stands in a header. One of the internet begins
/// with `SMTP:`, and one of this system is only a call.
///
/// # Errors
///
/// It is no address.
pub fn address(text: &str) -> Result<String, String> {
    let text = text.trim();
    let plain = match text.get(..5) {
        Some(mark) if mark.eq_ignore_ascii_case("SMTP:") => &text[5..],
        _ => text,
    };
    let (name, host) = match plain.split_once('@') {
        Some((name, host)) if !host.eq_ignore_ascii_case("winlink.org") => (name, Some(host)),
        Some((name, _)) => (name, None),
        None => (plain, None),
    };
    let good = |part: &str| {
        let bad = |b: u8| !b.is_ascii_graphic() || b",;:<>@\"()".contains(&b);
        !part.is_empty() && !part.bytes().any(bad)
    };
    match host {
        Some(host) if good(name) && good(host) && host.contains('.') && plain.len() <= 200 => {
            Ok(format!("SMTP:{plain}"))
        }
        None if is_call(name) => Ok(name.to_ascii_uppercase()),
        _ => Err(format!(
            "{text:?} is neither a callsign nor an email address"
        )),
    }
}

/// An ID that no other message has.
#[must_use]
pub fn new_id(call: &str, nanos: u128) -> String {
    let sum = Md5::digest(format!("{nanos}-{}-{call}", std::process::id()));
    let letters = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let letter = |byte: &u8| char::from(letters[usize::from(*byte) % 32]);
    sum.iter().take(MAX_ID).map(letter).collect()
}

fn line(what: &str, text: &str) -> Result<String, String> {
    let written = words::header(text)
        .map_err(|c| format!("{what}: {c:?} cannot be sent. Only western letters can"))?;
    if text.chars().any(char::is_control) {
        return Err(format!("{what}: it has to be one line"));
    }
    Ok(written)
}

impl Message {
    /// A report of a position that the operator gave, in degrees.
    ///
    /// # Errors
    ///
    /// There is no such place, or the comment is too long.
    pub fn position(lat: f64, lon: f64, comment: &str, date_ms: i64) -> Result<Self, String> {
        if !(lat.abs() <= 90.0 && lon.abs() <= 180.0) {
            return Err("there is no such position".into());
        }
        let comment = comment.trim();
        if comment.chars().count() > 80 || comment.chars().any(char::is_control) {
            return Err("the comment has to be one line of at most 80 characters".into());
        }
        let place = |value: f64, width: usize, signs: [char; 2]| {
            // Rounded as a whole, so that minutes never read 60.
            let parts = (value.abs() * 600_000.0).round();
            let (degrees, minutes) = ((parts / 600_000.0).floor(), parts % 600_000.0 / 10_000.0);
            let sign = signs[usize::from(value < 0.0)];
            format!("{degrees:0width$}-{minutes:07.4}{sign}")
        };
        let mut body = format!(
            "DATE: {}\r\nLATITUDE: {}\r\nLONGITUDE: {}\r\n",
            date(date_ms),
            place(lat, 2, ['N', 'S']),
            place(lon, 3, ['E', 'W']),
        );
        if !comment.is_empty() {
            body += &format!("COMMENT: {comment}\r\n");
        }
        Ok(Self {
            kind: "Position Report".into(),
            to: vec![POSITIONS.into()],
            subject: "POSITION REPORT".into(),
            date_ms: Some(date_ms),
            body,
            ..Self::default()
        })
    }

    /// The bytes that are compressed and sent.
    ///
    /// # Errors
    ///
    /// Something in it does not fit the format.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let known = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        if self.id.is_empty() || self.id.len() > MAX_ID || !self.id.bytes().all(known) {
            return Err("the message has no proper ID".into());
        }
        if self.to.is_empty() {
            return Err("the message has nobody to go to".into());
        }
        let subject = line("the subject", self.subject.trim())?;
        if subject.is_empty() {
            return Err("the message has no subject".into());
        }
        if subject.len() > MAX_SUBJECT {
            return Err(format!(
                "the subject is longer than {MAX_SUBJECT} characters"
            ));
        }
        let lines: Vec<&str> = self.body.lines().collect();
        let body = words::latin(&(lines.join("\r\n") + "\r\n"))
            .map_err(|c| format!("the text: {c:?} cannot be sent. Only western letters can"))?;
        if self.body.trim().is_empty() {
            return Err("the message has no text".into());
        }
        let mut head = vec![
            ("Mid", self.id.clone()),
            ("Date", date(self.date_ms.unwrap_or_default())),
            ("Type", self.kind.clone()),
            ("From", address(&self.from)?),
        ];
        for (name, list) in [("To", &self.to), ("Cc", &self.cc)] {
            for one in list {
                head.push((name, address(one)?));
            }
        }
        head.push(("Subject", subject));
        head.push(("Mbo", address(&self.origin)?));
        if !body.is_ascii() {
            head.push(("Content-Type", "text/plain; charset=ISO-8859-1".into()));
            head.push(("Content-Transfer-Encoding", "8bit".into()));
        }
        head.push(("Body", body.len().to_string()));
        for file in &self.files {
            let name = line("the name of a file", &file.name)?;
            if name.is_empty() || name.len() > MAX_FILE_NAME {
                return Err("the name of a file is missing or too long".into());
            }
            head.push(("File", format!("{} {name}", file.data.len())));
        }
        let mut bytes: Vec<u8> = head
            .iter()
            .flat_map(|(name, value)| format!("{name}: {value}\r\n").into_bytes())
            .collect();
        bytes.extend(b"\r\n");
        bytes.extend(body);
        if !self.files.is_empty() {
            bytes.extend(b"\r\n");
        }
        for file in &self.files {
            bytes.extend(&file.data);
            bytes.extend(b"\r\n");
        }
        Ok(bytes)
    }

    /// Read what [`Message::encode`] and other programs write.
    ///
    /// # Errors
    ///
    /// It is no message, or a part of it is missing.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let start = bytes.iter().take_while(|b| b.is_ascii_whitespace()).count();
        let mut rest = &bytes[start..];
        let mut message = Self::default();
        let mut sizes = Vec::new();
        let mut body = 0;
        loop {
            let end = rest.iter().position(|b| *b == b'\n');
            let end = end.ok_or("the message ends within its header")?;
            let line = rest[..end].strip_suffix(b"\r").unwrap_or(&rest[..end]);
            rest = &rest[end + 1..];
            if line.is_empty() {
                break;
            }
            // Fields that are not known are left out, as the format asks.
            let Some(colon) = line.iter().position(|b| *b == b':') else {
                continue;
            };
            let value = words::from_header(line[colon + 1..].trim_ascii());
            let number = |text: &str| {
                text.parse::<usize>()
                    .map_err(|_| "a length in the header is no number".to_string())
            };
            match line[..colon].to_ascii_lowercase().as_slice() {
                b"mid" => message.id = value,
                b"date" => message.date_ms = read_date(&value),
                b"type" => message.kind = value,
                b"from" => message.from = value,
                b"to" => message.to.push(value),
                b"cc" => message.cc.push(value),
                b"subject" => message.subject = value,
                b"mbo" => message.origin = value,
                b"body" => body = number(&value)?,
                b"file" => {
                    let (size, name) = value.split_once(' ').ok_or("a file has no name")?;
                    sizes.push((number(size)?, name.trim().to_string()));
                }
                _ => {}
            }
        }
        if message.id.is_empty() {
            return Err("the message has no ID".into());
        }
        let mut part = |size: usize| {
            let part = rest.get(..size).ok_or("the message is not whole")?;
            rest = &rest[size..];
            // The last part may end without its line end.
            rest = rest.strip_prefix(b"\r\n").unwrap_or(rest);
            Ok::<_, String>(part)
        };
        message.body = words::read(part(body)?);
        for (size, name) in sizes {
            let data = part(size)?.to_vec();
            message.files.push(Attachment { name, data });
        }
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Message {
        Message {
            id: "ABCDEFGHIJKL".into(),
            date_ms: Some(1_798_668_060_000),
            kind: "Private".into(),
            from: "N0CALL".into(),
            to: vec!["K1ABC".into(), "someone@example.org".into()],
            cc: vec!["K1ABD@winlink.org".into()],
            subject: "Net tonight".into(),
            origin: "N0CALL".into(),
            body: "Line one\nLine two".into(),
            files: vec![
                Attachment {
                    name: "a b.bin".into(),
                    data: vec![0, 13, 10, 255],
                },
                Attachment {
                    name: "empty".into(),
                    data: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn a_message_has_the_published_layout() {
        let bytes = sample().encode().unwrap();
        let text = "Mid: ABCDEFGHIJKL\r\nDate: 2026/12/30 22:01\r\nType: Private\r\n\
            From: N0CALL\r\nTo: K1ABC\r\nTo: SMTP:someone@example.org\r\nCc: K1ABD\r\n\
            Subject: Net tonight\r\nMbo: N0CALL\r\nBody: 20\r\nFile: 4 a b.bin\r\nFile: 0 empty\r\n\
            \r\nLine one\r\nLine two\r\n\r\n";
        let (head, files) = bytes.split_at(text.len());
        assert_eq!(std::str::from_utf8(head).unwrap(), text);
        assert_eq!(files, b"\0\r\n\xff\r\n\r\n");
        let read = Message::decode(&bytes).unwrap();
        assert_eq!(read.to, ["K1ABC", "SMTP:someone@example.org"]);
        assert_eq!(read.body, "Line one\r\nLine two\r\n");
        assert_eq!(
            (read.files, read.date_ms),
            (sample().files, sample().date_ms)
        );
        for short in 0..bytes.len() - 4 {
            assert!(Message::decode(&bytes[..short]).is_err(), "{short}");
        }
    }

    #[test]
    fn other_letters_come_through_or_are_refused() {
        let mut message = sample();
        message.subject = "Grüße".into();
        message.body = "Schöne Grüße".into();
        let read = Message::decode(&message.encode().unwrap()).unwrap();
        assert_eq!((&*read.subject, &*read.body), ("Grüße", "Schöne Grüße\r\n"));
        message.body = "Привет".into();
        assert!(message.encode().unwrap_err().contains("western"));
    }

    #[test]
    fn nothing_can_add_a_line_to_the_header() {
        let change: [fn(&mut Message); 7] = [
            |m| m.subject = "a\r\nTo: K1ABD".into(),
            |m| m.files[0].name = "a\nb".into(),
            |m| m.to[0] = "K1ABC\r\nCc: K1ABD".into(),
            |m| m.to.clear(),
            |m| m.subject = "x".repeat(129),
            |m| m.id = "with space".into(),
            |m| m.body = " \n".into(),
        ];
        for change in change {
            let mut message = sample();
            change(&mut message);
            assert!(message.encode().is_err());
        }
    }

    #[test]
    fn dates_and_addresses() {
        assert_eq!(date(0), "1970/01/01 00:00");
        assert_eq!(date(951_782_400_000), "2000/02/29 00:00");
        for ms in (0..4_000_000_000_000).step_by(86_399_940_000 / 7 * 7) {
            assert_eq!(read_date(&date(ms)), Some(ms / 60_000 * 60_000));
        }
        assert_eq!(read_date("2026-12-30 22:01"), Some(1_798_668_060_000));
        assert_eq!(read_date("soon"), None);
        assert_eq!(address(" k1abc-7 ").unwrap(), "K1ABC-7");
        assert_eq!(address("smtp:A@b.org").unwrap(), "SMTP:A@b.org");
        for bad in ["", "a b", "a@b", "@b.org", "a@b@c.org", "K1ABC,K1ABD"] {
            assert!(address(bad).is_err(), "{bad}");
        }
        let ids: std::collections::HashSet<_> = (0..500).map(|n| new_id("N0CALL", n)).collect();
        assert!(ids.len() == 500 && ids.iter().all(|id| id.len() == MAX_ID));
    }

    #[test]
    fn a_position_is_written_in_degrees_and_minutes() {
        let report = Message::position(-4.974, 153.5, "At sea", 0).unwrap();
        assert_eq!(
            report.body,
            "DATE: 1970/01/01 00:00\r\nLATITUDE: 04-58.4400S\r\nLONGITUDE: 153-30.0000E\r\n\
             COMMENT: At sea\r\n"
        );
        let edge = Message::position(59.999_999_99, -0.5, "", 0).unwrap();
        assert!(edge.body.contains("60-00.0000N") && edge.body.contains("000-30.0000W"));
        assert!(Message::position(91.0, 0.0, "", 0).is_err());
        assert!(Message::position(f64::NAN, 0.0, "", 0).is_err());
    }
}
