//! APRS information fields, from the "APRS Protocol Reference", version
//! 1.0.1 (APRS Working Group, 2000), and what has changed since from version
//! 1.2 draft c (November 2024).
//!
//! The first byte of the information field is the data type. This module
//! reads positions (uncompressed, with position ambiguity, and compressed),
//! status reports and messages, including acknowledgements and rejections.
//! Mic-E positions are decoded by [`parse_frame`], which also reads the
//! destination address that carries their latitude. Objects, items, weather
//! and telemetry are read too, and a packet that a gateway passed on is
//! opened. What stands after a position is read by [`super::extra`]. Raw
//! NMEA and raw weather instruments are recognised and reported as not
//! decoded, so the station still appears in a list without a position.

use std::fmt;

use super::extra::{self, Extra, Telemetry, Weather};

/// Why an information field could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AprsError {
    /// The field is empty or not ASCII text.
    NotText,
    /// The field ends before the format it announces is complete.
    Truncated,
    /// A latitude, longitude or timestamp is malformed or out of range.
    Malformed(&'static str),
}

impl fmt::Display for AprsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotText => f.write_str("information field is not ASCII text"),
            Self::Truncated => f.write_str("information field is too short"),
            Self::Malformed(what) => write!(f, "malformed {what}"),
        }
    }
}

impl std::error::Error for AprsError {}

/// A decoded information field.
#[derive(Clone, Debug, PartialEq)]
pub enum Aprs {
    Position(Position),
    Status {
        timestamp: Option<String>,
        text: String,
    },
    Message(Message),
    /// A Mic-E report: position, the sender's status message and motion.
    MicE {
        position: Position,
        /// Standard or custom Mic-E message, such as `En Route`.
        status: &'static str,
    },
    /// Something a station reports on behalf of, such as a storm or a runner.
    Object(Object),
    /// The same for a thing that stays where it is, without a timestamp.
    Item(Object),
    /// Weather from a station that gives its position in another report.
    Weather {
        /// Month, day, hour and minute, as sent.
        time: String,
        weather: Weather,
    },
    Telemetry(Telemetry),
    /// A packet from another network that a gateway passed on.
    ThirdParty {
        /// Who sent it first, which is not the station that was heard.
        source: String,
        report: Box<Aprs>,
    },
    /// A known data type this module does not decode yet.
    NotDecoded {
        kind: &'static str,
    },
    /// A data type outside the ones listed above.
    Other {
        data_type: char,
    },
}

/// An object or an item: a named thing at a position.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub name: String,
    /// `false` when the report takes the object off the map.
    pub live: bool,
    pub position: Position,
}

impl Aprs {
    /// The position in the report, whatever kind it is.
    #[must_use]
    pub fn position(&self) -> Option<&Position> {
        match self {
            Self::Position(p) | Self::MicE { position: p, .. } => Some(p),
            Self::Object(o) | Self::Item(o) => Some(&o.position),
            Self::ThirdParty { report, .. } => report.position(),
            _ => None,
        }
    }
}

/// A reported position. Coordinates are degrees, north and east positive.
#[derive(Clone, Debug, PartialEq)]
pub struct Position {
    pub lat: f64,
    pub lon: f64,
    /// Symbol table identifier (`/`, `\` or an overlay) and symbol code.
    pub symbol: (char, char),
    /// How far from the true position the report may be, in metres. For an
    /// ambiguous report this is half the side of the area it names.
    pub precision_m: f64,
    /// Digits the sender blanked (0 to 4).
    pub ambiguity: u8,
    pub compressed: bool,
    /// The sender can receive APRS messages (data type `=` or `@`).
    pub messaging: bool,
    /// The raw timestamp, such as `171944z`, when the report had one.
    pub timestamp: Option<String>,
    /// What the sender wrote, without what is in `extra`.
    pub comment: String,
    pub extra: Extra,
}

impl Position {
    /// `false` for the position a station sends when it does not know where
    /// it is: 0, 0 with the symbol for "ambiguous".
    #[must_use]
    pub fn is_known(&self) -> bool {
        self.symbol != ('\\', '.') || self.lat.abs() > 0.01 || self.lon.abs() > 0.01
    }
}

/// An APRS message, acknowledgement or rejection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Text {
        to: String,
        text: String,
        /// The sender expects an acknowledgement quoting this id.
        id: Option<String>,
    },
    Ack {
        to: String,
        id: String,
    },
    Rej {
        to: String,
        id: String,
    },
}

/// One metre of latitude is about this many degrees.
const METRES_PER_MINUTE: f64 = 1852.0;

/// Decode an information field.
pub fn parse(info: &[u8]) -> Result<Aprs, AprsError> {
    if info.is_empty() || !info.is_ascii() {
        return Err(AprsError::NotText);
    }
    let text = std::str::from_utf8(info).map_err(|_| AprsError::NotText)?;
    let data_type = char::from(info[0]);
    let rest = &text[1..];
    Ok(match data_type {
        '!' if rest.starts_with('!') => Aprs::NotDecoded {
            kind: "raw weather",
        },
        '!' | '=' => Aprs::Position(position(rest, None, data_type == '=')?),
        '/' | '@' => {
            let stamp = rest.get(..7).ok_or(AprsError::Truncated)?;
            if !valid_timestamp(stamp) {
                return Err(AprsError::Malformed("timestamp"));
            }
            Aprs::Position(position(&rest[7..], Some(stamp.into()), data_type == '@')?)
        }
        '>' => {
            let stamped = rest.len() >= 7
                && rest.as_bytes()[..6].iter().all(u8::is_ascii_digit)
                && rest.as_bytes()[6] == b'z';
            let (timestamp, text) = if stamped {
                (Some(rest[..7].to_string()), &rest[7..])
            } else {
                (None, rest)
            };
            Aprs::Status {
                timestamp,
                text: text.into(),
            }
        }
        ':' => Aprs::Message(message(rest)?),
        '`' | '\'' => Aprs::NotDecoded { kind: "Mic-E" },
        ';' => object(rest)?,
        ')' => item(rest)?,
        '_' => {
            let (time, weather) =
                extra::positionless(rest).ok_or(AprsError::Malformed("weather report"))?;
            Aprs::Weather { time, weather }
        }
        'T' if rest.starts_with('#') => {
            Aprs::Telemetry(extra::telemetry(rest).ok_or(AprsError::Malformed("telemetry"))?)
        }
        '$' if rest.starts_with("ULTW") => Aprs::NotDecoded {
            kind: "raw weather",
        },
        '$' => Aprs::NotDecoded { kind: "raw NMEA" },
        '#' | '*' => Aprs::NotDecoded {
            kind: "raw weather",
        },
        '}' => third_party(rest)?,
        other => Aprs::Other { data_type: other },
    })
}

/// Decode an information field with the AX.25 destination call (without
/// SSID), which Mic-E needs. Other data types read as [`parse`].
pub fn parse_frame(dest: &str, info: &[u8]) -> Result<Aprs, AprsError> {
    match info.first() {
        Some(b'`' | b'\'') if info.is_ascii() => mic_e(dest, info),
        _ => parse(info),
    }
}

/// Nine characters of name, `*` or `_` for removed, a timestamp and a
/// position (chapter 11). Some reports leave the timestamp out.
fn object(s: &str) -> Result<Aprs, AprsError> {
    if s.len() < 10 {
        return Err(AprsError::Truncated);
    }
    let live = match s.as_bytes()[9] {
        b'*' => true,
        b'_' => false,
        _ => return Err(AprsError::Malformed("object")),
    };
    let rest = &s[10..];
    let stamp = rest.get(..7).filter(|t| valid_timestamp(t));
    let at = if stamp.is_some() { 7 } else { 0 };
    named(&s[..9], live, &rest[at..], stamp.map(Into::into)).map(Aprs::Object)
}

/// Three to nine characters of name, `!` or `_` for removed and a position.
fn item(s: &str) -> Result<Aprs, AprsError> {
    let end = s
        .bytes()
        .position(|b| matches!(b, b'!' | b'_'))
        .ok_or(AprsError::Truncated)?;
    if !(3..=9).contains(&end) {
        return Err(AprsError::Malformed("item name"));
    }
    named(&s[..end], s.as_bytes()[end] == b'!', &s[end + 1..], None).map(Aprs::Item)
}

fn named(
    name: &str,
    live: bool,
    rest: &str,
    timestamp: Option<String>,
) -> Result<Object, AprsError> {
    let name = name.trim_end();
    if name.is_empty() || !name.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Err(AprsError::Malformed("name"));
    }
    Ok(Object {
        name: name.into(),
        live,
        position: position(rest, timestamp, false)?,
    })
}

/// `SOURCE>DEST,NETWORK,GATEWAY*:` and the packet as it was (chapter 17).
fn third_party(s: &str) -> Result<Aprs, AprsError> {
    let bad = AprsError::Malformed("third-party header");
    let (header, info) = s.split_once(':').ok_or(bad.clone())?;
    let (source, path) = header.split_once('>').ok_or(bad.clone())?;
    let printable = |s: &str| s.bytes().all(|b| (b'!'..=b'~').contains(&b));
    if !(1..=9).contains(&source.len()) || !printable(source) || !printable(path) {
        return Err(bad);
    }
    let dest = path.split(',').next().unwrap_or_default();
    let dest = dest.split('-').next().unwrap_or_default();
    let report = if info.starts_with('}') {
        // Passed on twice. One level is what the reference describes.
        Aprs::NotDecoded {
            kind: "third-party",
        }
    } else {
        parse_frame(dest, info.as_bytes())?
    };
    Ok(Aprs::ThirdParty {
        source: source.into(),
        report: Box::new(report),
    })
}

const STANDARD_MESSAGES: [&str; 8] = [
    "Emergency",
    "Priority",
    "Special",
    "Committed",
    "Returning",
    "In Service",
    "En Route",
    "Off Duty",
];
const CUSTOM_MESSAGES: [&str; 8] = [
    "Emergency",
    "Custom-6",
    "Custom-5",
    "Custom-4",
    "Custom-3",
    "Custom-2",
    "Custom-1",
    "Custom-0",
];

/// Mic-E (chapter 10): latitude, message bits, hemisphere and longitude
/// offset in the destination; longitude, speed, course and symbol in the
/// first eight bytes after the data type.
fn mic_e(dest: &str, info: &[u8]) -> Result<Aprs, AprsError> {
    let d = dest.as_bytes();
    if d.len() != 6 {
        return Err(AprsError::Malformed("Mic-E destination"));
    }
    if info.len() < 9 {
        return Err(AprsError::Truncated);
    }
    let bad = AprsError::Malformed("Mic-E destination");
    // (digit or blank, message bit: 0 none, 1 standard, 2 custom, flag set)
    let mut lat = String::with_capacity(8);
    let (mut standard, mut custom, mut bits, mut flags) = (false, false, 0usize, [false; 3]);
    for (i, &c) in d.iter().enumerate() {
        let (digit, kind) = match c {
            b'0'..=b'9' => (c, 0),
            b'L' => (b' ', 0),
            b'P'..=b'Y' => (c - b'P' + b'0', 1),
            b'Z' => (b' ', 1),
            b'A'..=b'J' if i < 3 => (c - b'A' + b'0', 2),
            b'K' if i < 3 => (b' ', 2),
            _ => return Err(bad),
        };
        if i < 3 {
            bits = bits << 1 | usize::from(kind != 0);
            standard |= kind == 1;
            custom |= kind == 2;
        } else {
            flags[i - 3] = kind != 0;
        }
        if i == 4 {
            lat.push('.');
        }
        lat.push(char::from(digit));
    }
    let [north, offset, west] = flags;
    lat.push(if north { 'N' } else { 'S' });
    let ambiguity = ambiguity_of(&lat)?;
    let lat = degrees(&lat, 2, ambiguity, b'N', b'S', 90.0)?;

    let v = |i: usize| {
        u16::from(info[i])
            .checked_sub(28)
            .ok_or(AprsError::Malformed("Mic-E longitude"))
    };
    let mut deg = v(1)? + if offset { 100 } else { 0 };
    if (180..=189).contains(&deg) {
        deg -= 80;
    } else if (190..=199).contains(&deg) {
        deg -= 190;
    }
    let mut min = v(2)?;
    if min >= 60 {
        min -= 60;
    }
    let hundredths = v(3)?;
    if deg > 179 || hundredths > 99 {
        return Err(AprsError::Malformed("Mic-E longitude"));
    }
    let mut lon: Vec<u8> = format!(
        "{deg:03}{min:02}.{hundredths:02}{}",
        if west { 'W' } else { 'E' }
    )
    .into_bytes();
    for &i in &[7, 6, 4, 3][..usize::from(ambiguity)] {
        lon[i] = b' ';
    }
    let lon = degrees(
        std::str::from_utf8(&lon).map_err(|_| AprsError::NotText)?,
        3,
        ambiguity,
        b'E',
        b'W',
        180.0,
    )?;

    let (sp, dc, se) = (v(4)?, v(5)?, v(6)?);
    let mut speed = sp * 10 + dc / 10;
    if speed >= 800 {
        speed -= 800;
    }
    let mut course = (dc % 10) * 100 + se;
    if course >= 400 {
        course -= 400;
    }
    let status = match (standard, custom) {
        (true, true) => "Unknown",
        (false, true) => CUSTOM_MESSAGES[bits],
        _ => STANDARD_MESSAGES[bits],
    };
    let resolution_min = [0.01, 0.1, 1.0, 10.0, 60.0][usize::from(ambiguity)];
    let mut comment = String::from_utf8_lossy(&info[9..]).into_owned();
    let mut extra = Extra {
        course_deg: (1..=360).contains(&course).then_some(course),
        speed_knots: Some(f64::from(speed)),
        altitude_m: extra::mic_e_altitude(&mut comment),
        ..Extra::default()
    };
    let mut position = Position {
        lat,
        lon,
        symbol: (char::from(info[8]), char::from(info[7])),
        precision_m: resolution_min * METRES_PER_MINUTE / 2.0,
        ambiguity,
        compressed: false,
        messaging: false,
        timestamp: None,
        comment: String::new(),
        extra: Extra::default(),
    };
    extra::comment(&mut comment, &mut position, &mut extra);
    position.comment = comment;
    position.extra = extra;
    Ok(Aprs::MicE { position, status })
}

/// `DDHHMMz`, `DDHHMM/` or `HHMMSSh`.
fn valid_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 7 && b[..6].iter().all(u8::is_ascii_digit) && matches!(b[6], b'z' | b'/' | b'h')
}

fn position(s: &str, timestamp: Option<String>, messaging: bool) -> Result<Position, AprsError> {
    let first = s.bytes().next().ok_or(AprsError::Truncated)?;
    if first.is_ascii_digit() || first == b' ' {
        uncompressed(s, timestamp, messaging)
    } else {
        compressed(s, timestamp, messaging)
    }
}

/// `DDMM.hhN` + table + `DDDMM.hhW` + code + comment. Blanked digits mark
/// ambiguity; the longitude is read with the latitude's ambiguity.
fn uncompressed(
    s: &str,
    timestamp: Option<String>,
    messaging: bool,
) -> Result<Position, AprsError> {
    let b = s.as_bytes();
    if b.len() < 19 {
        return Err(AprsError::Truncated);
    }
    let lat_text = &s[..8];
    let ambiguity = ambiguity_of(lat_text)?;
    let lat = degrees(lat_text, 2, ambiguity, b'N', b'S', 90.0)?;
    let lon = degrees(&s[9..18], 3, ambiguity, b'E', b'W', 180.0)?;
    let resolution_min = [0.01, 0.1, 1.0, 10.0, 60.0][usize::from(ambiguity)];
    let mut position = Position {
        lat,
        lon,
        symbol: (char::from(b[8]), char::from(b[18])),
        precision_m: resolution_min * METRES_PER_MINUTE / 2.0,
        ambiguity,
        compressed: false,
        messaging,
        timestamp,
        comment: s[19..].into(),
        extra: Extra::default(),
    };
    extra::read(&mut position, None);
    Ok(position)
}

/// Count blanked digits, which must be the rightmost ones of `DDMM.hh`.
fn ambiguity_of(lat: &str) -> Result<u8, AprsError> {
    let b = lat.as_bytes();
    // Least significant first: hundredths, tenths, minute units, minute tens.
    let order = [6, 5, 3, 2];
    let blanks = order.iter().take_while(|&&i| b[i] == b' ').count();
    let rest_digits = [0, 1, 2, 3, 5, 6]
        .iter()
        .filter(|i| !order[..blanks].contains(i))
        .all(|&i| b[i].is_ascii_digit());
    if !rest_digits || b[4] != b'.' {
        return Err(AprsError::Malformed("latitude"));
    }
    Ok(blanks as u8)
}

/// Degrees from `DDMM.hhH` (`whole` = 2) or `DDDMM.hhH` (`whole` = 3). A
/// blanked area is reported at its centre.
fn degrees(
    s: &str,
    whole: usize,
    ambiguity: u8,
    pos: u8,
    neg: u8,
    limit: f64,
) -> Result<f64, AprsError> {
    let what = if whole == 2 { "latitude" } else { "longitude" };
    let b = s.as_bytes();
    let hemisphere = b[whole + 5];
    if b[whole + 2] != b'.' || (hemisphere != pos && hemisphere != neg) {
        return Err(AprsError::Malformed(what));
    }
    let digits: String = s[..whole + 5]
        .chars()
        .filter(|&c| c != '.')
        .map(|c| if c == ' ' { '0' } else { c })
        .collect();
    if !digits.bytes().all(|d| d.is_ascii_digit()) {
        return Err(AprsError::Malformed(what));
    }
    let deg: f64 = digits[..whole]
        .parse()
        .map_err(|_| AprsError::Malformed(what))?;
    let hundredths: f64 = digits[whole..]
        .parse()
        .map_err(|_| AprsError::Malformed(what))?;
    let mut minutes = hundredths / 100.0;
    if minutes >= 60.0 {
        return Err(AprsError::Malformed(what));
    }
    if ambiguity > 0 {
        let resolution = [0.01, 0.1, 1.0, 10.0, 60.0][usize::from(ambiguity)];
        minutes += resolution / 2.0;
    }
    let value = deg + minutes / 60.0;
    if value > limit {
        return Err(AprsError::Malformed(what));
    }
    Ok(if hemisphere == neg { -value } else { value })
}

/// table + `YYYY` + `XXXX` (base 91) + code + two course/speed or range
/// bytes + type byte, then the comment.
fn compressed(s: &str, timestamp: Option<String>, messaging: bool) -> Result<Position, AprsError> {
    let b = s.as_bytes();
    if b.len() < 13 {
        return Err(AprsError::Truncated);
    }
    let table = b[0];
    if !(table == b'/'
        || table == b'\\'
        || table.is_ascii_uppercase()
        || (b'a'..=b'j').contains(&table))
    {
        return Err(AprsError::Malformed("compressed position"));
    }
    let y = base91(&b[1..5]).ok_or(AprsError::Malformed("compressed latitude"))?;
    let x = base91(&b[5..9]).ok_or(AprsError::Malformed("compressed longitude"))?;
    let lat = 90.0 - f64::from(y) / 380_926.0;
    let lon = -180.0 + f64::from(x) / 190_463.0;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err(AprsError::Malformed("compressed position"));
    }
    let mut position = Position {
        lat,
        lon,
        symbol: (char::from(table), char::from(b[9])),
        // One step of y is about 0.29 m of latitude.
        precision_m: 0.3,
        ambiguity: 0,
        compressed: true,
        messaging,
        timestamp,
        comment: s[13..].into(),
        extra: Extra::default(),
    };
    extra::read(&mut position, Some([b[10], b[11], b[12]]));
    Ok(position)
}

fn base91(digits: &[u8]) -> Option<u32> {
    digits.iter().try_fold(0u32, |acc, &d| {
        (33..=123)
            .contains(&d)
            .then(|| acc * 91 + u32::from(d - 33))
    })
}

/// `:ADDRESSEE:text{id`, with the addressee padded to nine characters.
fn message(s: &str) -> Result<Message, AprsError> {
    if s.len() < 10 {
        return Err(AprsError::Truncated);
    }
    if s.as_bytes()[9] != b':' {
        return Err(AprsError::Malformed("message addressee"));
    }
    let to = s[..9].trim_end().to_string();
    if to.is_empty() {
        return Err(AprsError::Malformed("message addressee"));
    }
    let body = &s[10..];
    let id_ok =
        |id: &str| (1..=5).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
    for (prefix, ack) in [("ack", true), ("rej", false)] {
        if let Some(id) = body.strip_prefix(prefix) {
            if id_ok(id) {
                let id = id.to_string();
                return Ok(if ack {
                    Message::Ack { to, id }
                } else {
                    Message::Rej { to, id }
                });
            }
        }
    }
    let (text, id) = match body.rsplit_once('{') {
        Some((text, id)) if id_ok(id) => (text, Some(id.to_string())),
        _ => (body, None),
    };
    Ok(Message::Text {
        to,
        text: text.into(),
        id,
    })
}

/// The six-character Maidenhead locator for a position.
#[must_use]
pub fn maidenhead(lat: f64, lon: f64) -> String {
    let lon = (lon + 180.0).clamp(0.0, 359.999_999);
    let lat = (lat + 90.0).clamp(0.0, 179.999_999);
    let field = |v: f64, size: f64| (v / size).floor() as u8;
    let mut out = String::with_capacity(6);
    out.push(char::from(b'A' + field(lon, 20.0)));
    out.push(char::from(b'A' + field(lat, 10.0)));
    out.push(char::from(b'0' + field(lon % 20.0, 2.0)));
    out.push(char::from(b'0' + field(lat % 10.0, 1.0)));
    out.push(char::from(b'a' + field(lon % 2.0, 2.0 / 24.0)));
    out.push(char::from(b'a' + field(lat % 1.0, 1.0 / 24.0)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(info: &str) -> Position {
        match parse(info.as_bytes()).unwrap() {
            Aprs::Position(p) => p,
            other => panic!("{other:?}"),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn an_uncompressed_position_in_fn31() {
        let p = pos("!4130.00N/07300.00W>mobile");
        assert!(close(p.lat, 41.5) && close(p.lon, -73.0), "{p:?}");
        assert_eq!(p.symbol, ('/', '>'));
        assert_eq!((p.ambiguity, p.compressed, p.messaging), (0, false, false));
        assert!(close(p.precision_m, 9.26));
        assert_eq!(p.comment, "mobile");
        assert_eq!(maidenhead(p.lat, p.lon), "FN31mm");
    }

    #[test]
    fn southern_and_eastern_hemispheres_are_negative_and_positive() {
        let p = pos("=4130.00S/07300.00E-");
        assert!(close(p.lat, -41.5) && close(p.lon, 73.0));
        assert!(p.messaging);
    }

    #[test]
    fn ambiguity_reports_the_centre_of_the_blanked_area() {
        let p = pos("!4130.  N/07300.  W-");
        assert_eq!(p.ambiguity, 2);
        assert!(close(p.lat, 41.0 + 30.5 / 60.0), "{p:?}");
        assert!(close(p.lon, -(73.0 + 0.5 / 60.0)));
        assert!(close(p.precision_m, 926.0));
        let coarse = pos("!41  .  N/073  .  W-");
        assert_eq!(coarse.ambiguity, 4);
        assert!(close(coarse.lat, 41.5) && close(coarse.lon, -73.5));
        // A blank that is not one of the rightmost digits is malformed.
        assert!(parse(b"!41 0.00N/07300.00W-").is_err());
    }

    #[test]
    fn timestamped_positions_keep_their_timestamp() {
        let p = pos("@171944z4130.00N/07300.00W_weather");
        assert_eq!(p.timestamp.as_deref(), Some("171944z"));
        assert!(p.messaging);
        assert!(parse(b"/1719x4z4130.00N/07300.00W_").is_err());
    }

    #[test]
    fn a_compressed_position_decodes() {
        // y = 90 - 41.5 = 48.5 deg * 380926, x = (180 - 73) * 190463, in base 91.
        fn enc(mut v: u32) -> String {
            let mut out = [0u8; 4];
            for slot in out.iter_mut().rev() {
                *slot = (v % 91) as u8 + 33;
                v /= 91;
            }
            String::from_utf8(out.to_vec()).unwrap()
        }
        let y = (48.5 * 380_926.0_f64).round() as u32;
        let x = (107.0 * 190_463.0_f64).round() as u32;
        let p = pos(&format!("!/{}{}>  Tcompressed", enc(y), enc(x)));
        assert!(
            (p.lat - 41.5).abs() < 1e-5 && (p.lon + 73.0).abs() < 1e-5,
            "{p:?}"
        );
        assert!(p.compressed);
        assert_eq!(p.comment, "compressed");
        assert!(parse(b"!/ABC").is_err());
        assert!(parse(b"!*ABCDEFGH>  T").is_err(), "bad symbol table");
    }

    #[test]
    fn out_of_range_or_short_positions_are_refused() {
        for bad in [
            "!9130.00N/07300.00W-",
            "!4160.00N/07300.00W-",
            "!4130.00X/07300.00W-",
            "!4130.00N/18100.00W-",
            "!4130.00N/0730",
        ] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn status_with_and_without_a_timestamp() {
        assert_eq!(
            parse(b">171944zon the air").unwrap(),
            Aprs::Status {
                timestamp: Some("171944z".into()),
                text: "on the air".into()
            }
        );
        assert_eq!(
            parse(b">monitoring").unwrap(),
            Aprs::Status {
                timestamp: None,
                text: "monitoring".into()
            }
        );
    }

    #[test]
    fn messages_acks_and_rejections() {
        assert_eq!(
            parse(b":N0CALL-1 :hello there{42").unwrap(),
            Aprs::Message(Message::Text {
                to: "N0CALL-1".into(),
                text: "hello there".into(),
                id: Some("42".into())
            })
        );
        assert_eq!(
            parse(b":N0CALL   :no id here").unwrap(),
            Aprs::Message(Message::Text {
                to: "N0CALL".into(),
                text: "no id here".into(),
                id: None
            })
        );
        assert_eq!(
            parse(b":N0CALL-9 :ack42").unwrap(),
            Aprs::Message(Message::Ack {
                to: "N0CALL-9".into(),
                id: "42".into()
            })
        );
        assert_eq!(
            parse(b":N0CALL-9 :rej7").unwrap(),
            Aprs::Message(Message::Rej {
                to: "N0CALL-9".into(),
                id: "7".into()
            })
        );
        // "acknowledged" is text, not an ack.
        assert!(matches!(
            parse(b":N0CALL-9 :acknowledged").unwrap(),
            Aprs::Message(Message::Text { .. })
        ));
        assert!(parse(b":N0CALL:short").is_err());
    }

    #[test]
    fn other_data_types_are_named_not_guessed() {
        assert_eq!(parse(b"`abc").unwrap(), Aprs::NotDecoded { kind: "Mic-E" });
        assert_eq!(
            parse(b"$GPRMC,").unwrap(),
            Aprs::NotDecoded { kind: "raw NMEA" }
        );
        for raw in ["!!006B0058", "#50B7500820082", "$ULTW0031", "*7007600"] {
            assert_eq!(
                parse(raw.as_bytes()).unwrap(),
                Aprs::NotDecoded {
                    kind: "raw weather"
                }
            );
        }
        assert_eq!(parse(b"Tx").unwrap(), Aprs::Other { data_type: 'T' });
        assert_eq!(parse(b""), Err(AprsError::NotText));
        assert_eq!(parse(&[b'>', 0xC3]), Err(AprsError::NotText));
    }

    #[test]
    fn mic_e_position_message_and_motion() {
        // 41 34.50N 072 45.75W, En Route, 36 kn, course 270, symbol />.
        let Aprs::MicE {
            position: p,
            status,
        } = parse_frame("TQ3T5P", b"`dIgoZb>/mobile").unwrap()
        else {
            panic!()
        };
        assert!((p.lat - 41.575).abs() < 1e-9);
        assert!((p.lon + 72.7625).abs() < 1e-9);
        assert_eq!(
            (status, p.extra.speed_knots, p.extra.course_deg),
            ("En Route", Some(36.0), Some(270))
        );
        assert_eq!(p.symbol, ('/', '>'));
        assert_eq!(p.comment, "mobile");
    }

    #[test]
    fn mic_e_hemispheres_offset_and_messages() {
        // 33 51.00S 151 12.00E: south, +100 offset, east; all bits clear.
        let Aprs::MicE {
            position: p,
            status,
        } = parse_frame("3351P0", b"`O(\x1c\x1c\x1c\x1c>/").unwrap()
        else {
            panic!()
        };
        assert!((p.lat + 33.85).abs() < 1e-9);
        assert!((p.lon - 151.2).abs() < 1e-9);
        assert_eq!((status, p.extra.course_deg), ("Emergency", None));
        // Custom bits, and a mix of custom and standard.
        let status = |dest| match parse_frame(dest, b"`dIg\x1c\x1c\x1c>/").unwrap() {
            Aprs::MicE { status, .. } => status,
            other => panic!("{other:?}"),
        };
        assert_eq!(status("EBDT5P"), "Custom-0");
        assert_eq!(status("TB3T5P"), "Unknown");
        assert_eq!(status("PPPT5P"), "Off Duty");
    }

    #[test]
    fn mic_e_ambiguity_and_errors() {
        let Aprs::MicE { position: p, .. } = parse_frame("TQ3TLZ", b"`dIgoZb>/").unwrap() else {
            panic!()
        };
        assert_eq!(p.ambiguity, 2);
        assert!((p.lat - (41.0 + 34.5 / 60.0)).abs() < 1e-9);
        assert!((p.lon + (72.0 + 45.5 / 60.0)).abs() < 1e-9);
        assert_eq!(
            parse_frame("TQ3T5", b"`dIgoZb>/"),
            Err(AprsError::Malformed("Mic-E destination"))
        );
        assert_eq!(
            parse_frame("TQ3A5P", b"`dIgoZb>/"),
            Err(AprsError::Malformed("Mic-E destination"))
        );
        assert_eq!(parse_frame("TQ3T5P", b"`dIgo"), Err(AprsError::Truncated));
        assert_eq!(
            parse_frame("TQZT5P", b"`dIgoZb>/"),
            Err(AprsError::Malformed("latitude"))
        );
    }
}
