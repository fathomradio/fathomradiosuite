// SPDX-License-Identifier: GPL-2.0-or-later

//! WSJT-X UDP datagrams, schema 2 and 3.
//!
//! The layout is big-endian. A datagram starts with the magic `0xadbccbda`,
//! a schema number, and a message type. Text is a 32-bit byte length and then
//! that many UTF-8 bytes, with no trailing NUL. A length of `0xffffffff` is an
//! empty string. A time is a Julian day, milliseconds since midnight, and a
//! timespec byte: `1` is UTC, `2` is UTC plus a 32-bit second offset, and `3`
//! (a named zone) is rejected. Schema 1 is rejected. This module writes schema
//! 3. Unknown types are returned without parsing the body. Extra bytes after a
//! known message are ignored, and a short heartbeat or status still yields the
//! fields that were present.
//!
//! Companion programs send the decoder Reply (4), Replay (7), Free Text (9),
//! Location (11), Highlight Callsign (13), Switch Configuration (14) and
//! Configure (15). This module reads and writes them. They are requests to a
//! decoder program. Parsing one never tunes, keys or transmits.
//!
//! [`bind`] refuses any address that is not loopback. The socket is bound to
//! `127.0.0.1` when the caller uses [`DEFAULT_UDP_PORT`].

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use thiserror::Error;

/// Magic at the start of every datagram.
pub const MAGIC: u32 = 0xadbccbda;

/// Schema this module writes.
pub const SCHEMA: u32 = 3;

/// UDP port used by the WSJT-X UDP protocol unless the operator chooses another.
pub const DEFAULT_UDP_PORT: u16 = 2237;

const HEARTBEAT: u32 = 0;
const STATUS: u32 = 1;
const DECODE: u32 = 2;
const CLEAR: u32 = 3;
const QSO_LOGGED: u32 = 5;
const REPLY: u32 = 4;
const CLOSE: u32 = 6;
const REPLAY: u32 = 7;
const HALT_TX: u32 = 8;
const FREE_TEXT: u32 = 9;
const WSPR_DECODE: u32 = 10;
const LOCATION: u32 = 11;
const LOGGED_ADIF: u32 = 12;
const HIGHLIGHT_CALLSIGN: u32 = 13;
const SWITCH_CONFIGURATION: u32 = 14;
const CONFIGURE: u32 = 15;

const MAX_TEXT: u32 = 1_048_576;
const UNIX_EPOCH_JULIAN: i64 = 2_440_588;

/// A datagram could not be read.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// The buffer ended inside a field.
    #[error("truncated WSJT-X datagram")]
    Truncated,
    /// The first word was not [`MAGIC`].
    #[error("bad WSJT-X magic {0:#x}")]
    BadMagic(u32),
    /// The schema is older than 2.
    #[error("unsupported WSJT-X schema {0}")]
    BadSchema(u32),
    /// A length-prefixed field was not UTF-8.
    #[error("WSJT-X text is not UTF-8")]
    BadUtf8,
    /// A bool byte was not 0 or 1.
    #[error("WSJT-X bool byte {0} is not 0 or 1")]
    BadBool(u8),
    /// The timespec asked for a named zone, which this codec does not decode.
    #[error("WSJT-X time zone fields are not decoded")]
    TimeZone,
    /// A colour spec byte was not 0 (invalid) to 5.
    #[error("WSJT-X colour spec {0} is not known")]
    BadColorSpec(i8),
}

/// UTC clock fields from a datagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WsjtxTime {
    /// Julian day number.
    pub julian_day: i64,
    /// Milliseconds since midnight.
    pub millis: u32,
    /// `1` for UTC, `2` for an explicit offset.
    pub timespec: u8,
    /// Seconds east of UTC when `timespec` is 2.
    pub offset_seconds: Option<i32>,
}

impl WsjtxTime {
    /// UTC time at `unix_millis` past 1970-01-01.
    #[must_use]
    pub fn from_unix_millis(unix_millis: i64) -> Self {
        let day = unix_millis.div_euclid(86_400_000);
        let millis = unix_millis.rem_euclid(86_400_000) as u32;
        Self {
            julian_day: day + UNIX_EPOCH_JULIAN,
            millis,
            timespec: 1,
            offset_seconds: None,
        }
    }

    /// Milliseconds past 1970-01-01 UTC.
    ///
    /// An offset timespec is converted to UTC. A named zone returns `None`.
    #[must_use]
    pub fn unix_millis(&self) -> Option<i64> {
        if self.timespec == 3 {
            return None;
        }
        let day = self.julian_day.checked_sub(UNIX_EPOCH_JULIAN)?;
        let mut ms = day.checked_mul(86_400_000)?;
        ms = ms.checked_add(i64::from(self.millis))?;
        if self.timespec == 2 {
            let offset = i64::from(self.offset_seconds.unwrap_or(0)).checked_mul(1_000)?;
            ms = ms.checked_sub(offset)?;
        }
        Some(ms)
    }
}

/// Heartbeat, type 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    /// Program id.
    pub id: String,
    /// Highest schema the sender can read.
    pub max_schema: u32,
    /// Version text.
    pub version: String,
    /// Revision text.
    pub revision: String,
}

/// Status, type 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// Program id.
    pub id: String,
    /// Dial frequency in hertz.
    pub dial_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Callsign being worked.
    pub dx_call: String,
    /// Report.
    pub report: String,
    /// Mode used on transmit.
    pub tx_mode: String,
    /// Transmit is enabled.
    pub tx_enabled: bool,
    /// The program says it is transmitting. This crate does not key from the flag.
    pub transmitting: bool,
    /// A decode pass is running.
    pub decoding: bool,
    /// Receive audio offset in hertz.
    pub rx_df: u32,
    /// Transmit audio offset in hertz.
    pub tx_df: u32,
    /// Operator callsign.
    pub de_call: String,
    /// Operator grid.
    pub de_grid: String,
    /// Worked grid.
    pub dx_grid: String,
    /// The program's own watchdog tripped.
    pub tx_watchdog: bool,
    /// Submode.
    pub submode: String,
    /// Fast mode.
    pub fast_mode: bool,
    /// Special operating mode byte.
    pub special_mode: u8,
    /// Frequency tolerance in hertz.
    pub freq_tolerance: u32,
    /// Period in seconds.
    pub tr_period: u32,
    /// Configuration name.
    pub configuration: String,
    /// Message being sent.
    pub tx_message: String,
}

impl Status {
    /// A status with only the id, dial, and mode filled in.
    #[must_use]
    pub fn empty(id: impl Into<String>, dial_hz: u64, mode: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            dial_hz,
            mode: mode.into(),
            dx_call: String::new(),
            report: String::new(),
            tx_mode: String::new(),
            tx_enabled: false,
            transmitting: false,
            decoding: false,
            rx_df: 0,
            tx_df: 0,
            de_call: String::new(),
            de_grid: String::new(),
            dx_grid: String::new(),
            tx_watchdog: false,
            submode: String::new(),
            fast_mode: false,
            special_mode: 0,
            freq_tolerance: 0,
            tr_period: 0,
            configuration: String::new(),
            tx_message: String::new(),
        }
    }
}

/// Decode, type 2.
#[derive(Clone, Debug, PartialEq)]
pub struct Decode {
    /// Program id.
    pub id: String,
    /// The decode is new.
    pub new: bool,
    /// Milliseconds since midnight.
    pub millis: u32,
    /// Signal to noise, in decibels.
    pub snr: i32,
    /// Time offset in seconds.
    pub delta_time: f64,
    /// Audio frequency in hertz.
    pub delta_freq: u32,
    /// Mode token.
    pub mode: String,
    /// Decoded text.
    pub message: String,
    /// The decoder marked the text low confidence.
    pub low_confidence: bool,
    /// The decode was not off the air.
    pub off_air: bool,
}

/// WSPR Decode, type 10.
#[derive(Clone, Debug, PartialEq)]
pub struct WsprDecode {
    /// Program id.
    pub id: String,
    /// The decode is new.
    pub new: bool,
    /// Milliseconds since midnight.
    pub millis: u32,
    /// Signal to noise, in decibels.
    pub snr: i32,
    /// Time offset in seconds.
    pub delta_time: f64,
    /// Signal frequency in hertz.
    pub freq_hz: u64,
    /// Drift in hertz.
    pub drift: i32,
    /// Beacon callsign.
    pub call: String,
    /// Beacon grid.
    pub grid: String,
    /// Power in dBm.
    pub power_dbm: i32,
    /// The decode was not off the air.
    pub off_air: bool,
}

/// Clear, type 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clear {
    /// Program id.
    pub id: String,
    /// Window. Zero is the main window.
    pub window: u8,
}

/// QSO Logged, type 5.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QsoLogged {
    /// Program id.
    pub id: String,
    /// End of the contact.
    pub time_off: WsjtxTime,
    /// Worked callsign.
    pub dx_call: String,
    /// Worked grid.
    pub dx_grid: String,
    /// Transmit frequency in hertz.
    pub tx_hz: u64,
    /// Mode token.
    pub mode: String,
    /// Report sent.
    pub report_sent: String,
    /// Report received.
    pub report_received: String,
    /// Transmit power text.
    pub tx_power: String,
    /// Comment.
    pub comments: String,
    /// Name.
    pub name: String,
    /// Start of the contact.
    pub time_on: WsjtxTime,
    /// Operator callsign.
    pub operator_call: String,
    /// Station callsign.
    pub my_call: String,
    /// Station grid.
    pub my_grid: String,
    /// Exchange sent.
    pub exchange_sent: String,
    /// Exchange received.
    pub exchange_received: String,
    /// Propagation mode. Empty when the datagram ends first.
    pub propagation: String,
}

/// Reply, type 4. A companion asks the decoder to answer the decode it quotes.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    /// Program id of the decoder addressed.
    pub id: String,
    /// Milliseconds since midnight of the quoted decode.
    pub millis: u32,
    /// Signal to noise of the quoted decode, in decibels.
    pub snr: i32,
    /// Time offset in seconds.
    pub delta_time: f64,
    /// Audio frequency in hertz.
    pub delta_freq: u32,
    /// Mode token.
    pub mode: String,
    /// Quoted decode text.
    pub message: String,
    /// The quoted decode was low confidence.
    pub low_confidence: bool,
    /// Keyboard modifier bits held when the operator picked the decode.
    pub modifiers: u8,
}

/// A colour field: a spec byte, then alpha, red, green, blue and padding as
/// 16-bit words. Spec 0 is "no colour", which clears a highlight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// 0 invalid, 1 RGB, 2 HSV, 3 CMYK, 4 HSL, 5 extended RGB.
    pub spec: i8,
    /// Alpha.
    pub alpha: u16,
    /// First component (red for RGB).
    pub red: u16,
    /// Second component (green for RGB).
    pub green: u16,
    /// Third component (blue for RGB).
    pub blue: u16,
    /// Fourth word, used by CMYK.
    pub pad: u16,
}

impl Color {
    /// No colour.
    pub const INVALID: Self = Self {
        spec: 0,
        alpha: 0,
        red: 0,
        green: 0,
        blue: 0,
        pad: 0,
    };

    /// An opaque RGB colour from 8-bit components.
    #[must_use]
    pub fn rgb(red: u8, green: u8, blue: u8) -> Self {
        let wide = |c: u8| u16::from(c) * 0x101;
        Self {
            spec: 1,
            alpha: 0xffff,
            red: wide(red),
            green: wide(green),
            blue: wide(blue),
            pad: 0,
        }
    }

    /// The field holds a colour.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.spec != 0
    }
}

/// Highlight Callsign, type 13. A companion asks the decoder to colour a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HighlightCallsign {
    /// Program id of the decoder addressed.
    pub id: String,
    /// Callsign to colour.
    pub call: String,
    /// Background colour. Invalid clears it.
    pub background: Color,
    /// Foreground colour. Invalid clears it.
    pub foreground: Color,
    /// Colour only the most recent decode of the call.
    pub highlight_last: bool,
}

/// Configure, type 15. A companion asks the decoder to change its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Configure {
    /// Program id of the decoder addressed.
    pub id: String,
    /// Mode token. Empty leaves it unchanged.
    pub mode: String,
    /// Frequency tolerance in hertz. `u32::MAX` leaves it unchanged.
    pub freq_tolerance: u32,
    /// Submode. Empty leaves it unchanged.
    pub submode: String,
    /// Fast mode.
    pub fast_mode: bool,
    /// Period in seconds. `u32::MAX` leaves it unchanged.
    pub tr_period: u32,
    /// Receive audio offset in hertz. `u32::MAX` leaves it unchanged.
    pub rx_df: u32,
    /// Callsign to work. Empty leaves it unchanged.
    pub dx_call: String,
    /// Grid of the callsign to work. Empty leaves it unchanged.
    pub dx_grid: String,
    /// Regenerate the standard messages.
    pub generate_messages: bool,
}

/// One datagram.
///
/// New types arrive in later versions, so a match on this enum needs a
/// wildcard arm.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum WsjtxMessage {
    /// Type 0.
    Heartbeat(Heartbeat),
    /// Type 1.
    Status(Status),
    /// Type 2.
    Decode(Decode),
    /// Type 10.
    WsprDecode(WsprDecode),
    /// Type 3.
    Clear(Clear),
    /// Type 5.
    QsoLogged(QsoLogged),
    /// Type 6.
    Close {
        /// Program id.
        id: String,
    },
    /// Type 8. `auto_only` limits the halt to automatic transmit.
    HaltTx {
        /// Program id.
        id: String,
        /// Halt only automatic transmit.
        auto_only: bool,
    },
    /// Type 12.
    LoggedAdif {
        /// Program id.
        id: String,
        /// ADIF text.
        adif: String,
    },
    /// Type 4, sent to a decoder.
    Reply(Reply),
    /// Type 7, sent to a decoder: send the current decodes again.
    Replay {
        /// Program id of the decoder addressed.
        id: String,
    },
    /// Type 9, sent to a decoder: set the free text message.
    FreeText {
        /// Program id of the decoder addressed.
        id: String,
        /// Message text. Empty with `send` false clears it.
        text: String,
        /// Ask the decoder to send it. This crate never acts on the flag.
        send: bool,
    },
    /// Type 11, sent to a decoder: the operator's location, usually a grid.
    Location {
        /// Program id of the decoder addressed.
        id: String,
        /// Location text.
        location: String,
    },
    /// Type 13, sent to a decoder.
    HighlightCallsign(HighlightCallsign),
    /// Type 14, sent to a decoder: switch to a named configuration.
    SwitchConfiguration {
        /// Program id of the decoder addressed.
        id: String,
        /// Configuration name.
        configuration: String,
    },
    /// Type 15, sent to a decoder.
    Configure(Configure),
    /// A type this crate does not parse.
    Unknown {
        /// Message type word.
        type_code: u32,
    },
}

/// Encode `message` as one datagram.
#[must_use]
pub fn encode(message: &WsjtxMessage) -> Vec<u8> {
    let mut out = Vec::new();
    match message {
        WsjtxMessage::Heartbeat(body) => {
            header(&mut out, HEARTBEAT);
            push_text(&mut out, &body.id);
            push_u32(&mut out, body.max_schema);
            push_text(&mut out, &body.version);
            push_text(&mut out, &body.revision);
        }
        WsjtxMessage::Status(body) => {
            header(&mut out, STATUS);
            push_status(&mut out, body);
        }
        WsjtxMessage::Decode(body) => {
            header(&mut out, DECODE);
            push_text(&mut out, &body.id);
            push_bool(&mut out, body.new);
            push_u32(&mut out, body.millis);
            push_i32(&mut out, body.snr);
            push_f64(&mut out, body.delta_time);
            push_u32(&mut out, body.delta_freq);
            push_text(&mut out, &body.mode);
            push_text(&mut out, &body.message);
            push_bool(&mut out, body.low_confidence);
            push_bool(&mut out, body.off_air);
        }
        WsjtxMessage::WsprDecode(body) => {
            header(&mut out, WSPR_DECODE);
            push_text(&mut out, &body.id);
            push_bool(&mut out, body.new);
            push_u32(&mut out, body.millis);
            push_i32(&mut out, body.snr);
            push_f64(&mut out, body.delta_time);
            push_u64(&mut out, body.freq_hz);
            push_i32(&mut out, body.drift);
            push_text(&mut out, &body.call);
            push_text(&mut out, &body.grid);
            push_i32(&mut out, body.power_dbm);
            push_bool(&mut out, body.off_air);
        }
        WsjtxMessage::Clear(body) => {
            header(&mut out, CLEAR);
            push_text(&mut out, &body.id);
            out.push(body.window);
        }
        WsjtxMessage::QsoLogged(body) => {
            header(&mut out, QSO_LOGGED);
            push_qso(&mut out, body);
        }
        WsjtxMessage::Close { id } => {
            header(&mut out, CLOSE);
            push_text(&mut out, id);
        }
        WsjtxMessage::HaltTx { id, auto_only } => {
            header(&mut out, HALT_TX);
            push_text(&mut out, id);
            push_bool(&mut out, *auto_only);
        }
        WsjtxMessage::LoggedAdif { id, adif } => {
            header(&mut out, LOGGED_ADIF);
            push_text(&mut out, id);
            push_text(&mut out, adif);
        }
        WsjtxMessage::Reply(body) => {
            header(&mut out, REPLY);
            push_text(&mut out, &body.id);
            push_u32(&mut out, body.millis);
            push_i32(&mut out, body.snr);
            push_f64(&mut out, body.delta_time);
            push_u32(&mut out, body.delta_freq);
            push_text(&mut out, &body.mode);
            push_text(&mut out, &body.message);
            push_bool(&mut out, body.low_confidence);
            out.push(body.modifiers);
        }
        WsjtxMessage::Replay { id } => {
            header(&mut out, REPLAY);
            push_text(&mut out, id);
        }
        WsjtxMessage::FreeText { id, text, send } => {
            header(&mut out, FREE_TEXT);
            push_text(&mut out, id);
            push_text(&mut out, text);
            push_bool(&mut out, *send);
        }
        WsjtxMessage::Location { id, location } => {
            header(&mut out, LOCATION);
            push_text(&mut out, id);
            push_text(&mut out, location);
        }
        WsjtxMessage::HighlightCallsign(body) => {
            header(&mut out, HIGHLIGHT_CALLSIGN);
            push_text(&mut out, &body.id);
            push_text(&mut out, &body.call);
            push_color(&mut out, &body.background);
            push_color(&mut out, &body.foreground);
            push_bool(&mut out, body.highlight_last);
        }
        WsjtxMessage::SwitchConfiguration { id, configuration } => {
            header(&mut out, SWITCH_CONFIGURATION);
            push_text(&mut out, id);
            push_text(&mut out, configuration);
        }
        WsjtxMessage::Configure(body) => {
            header(&mut out, CONFIGURE);
            push_text(&mut out, &body.id);
            push_text(&mut out, &body.mode);
            push_u32(&mut out, body.freq_tolerance);
            push_text(&mut out, &body.submode);
            push_bool(&mut out, body.fast_mode);
            push_u32(&mut out, body.tr_period);
            push_u32(&mut out, body.rx_df);
            push_text(&mut out, &body.dx_call);
            push_text(&mut out, &body.dx_grid);
            push_bool(&mut out, body.generate_messages);
        }
        WsjtxMessage::Unknown { type_code } => header(&mut out, *type_code),
    }
    out
}

impl WsjtxMessage {
    /// Program id carried by the datagram, or `None` for an unknown type.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        Some(match self {
            Self::Heartbeat(body) => &body.id,
            Self::Status(body) => &body.id,
            Self::Decode(body) => &body.id,
            Self::WsprDecode(body) => &body.id,
            Self::Clear(body) => &body.id,
            Self::QsoLogged(body) => &body.id,
            Self::Reply(body) => &body.id,
            Self::HighlightCallsign(body) => &body.id,
            Self::Configure(body) => &body.id,
            Self::Close { id }
            | Self::HaltTx { id, .. }
            | Self::LoggedAdif { id, .. }
            | Self::Replay { id }
            | Self::FreeText { id, .. }
            | Self::Location { id, .. }
            | Self::SwitchConfiguration { id, .. } => id,
            Self::Unknown { .. } => return None,
        })
    }
}

/// Decode one datagram.
///
/// # Errors
///
/// The magic, schema, or a field is not valid.
pub fn decode(bytes: &[u8]) -> Result<WsjtxMessage, CodecError> {
    let mut cursor = Cursor { bytes, i: 0 };
    let magic = cursor.u32()?;
    if magic != MAGIC {
        return Err(CodecError::BadMagic(magic));
    }
    let schema = cursor.u32()?;
    if schema < 2 {
        return Err(CodecError::BadSchema(schema));
    }
    let type_code = cursor.u32()?;
    let message = match type_code {
        HEARTBEAT => WsjtxMessage::Heartbeat(read_heartbeat(&mut cursor)?),
        STATUS => WsjtxMessage::Status(read_status(&mut cursor)?),
        DECODE => WsjtxMessage::Decode(read_decode(&mut cursor)?),
        WSPR_DECODE => WsjtxMessage::WsprDecode(WsprDecode {
            id: cursor.text()?,
            new: cursor.bool_byte()?,
            millis: cursor.u32()?,
            snr: cursor.i32()?,
            delta_time: cursor.f64()?,
            freq_hz: cursor.u64()?,
            drift: cursor.i32()?,
            call: cursor.text()?,
            grid: cursor.text()?,
            power_dbm: cursor.i32()?,
            off_air: optional_bool(&mut cursor)?,
        }),
        CLEAR => WsjtxMessage::Clear(Clear {
            id: cursor.text()?,
            window: if cursor.exhausted() { 0 } else { cursor.u8()? },
        }),
        QSO_LOGGED => WsjtxMessage::QsoLogged(read_qso(&mut cursor)?),
        CLOSE => WsjtxMessage::Close { id: cursor.text()? },
        HALT_TX => WsjtxMessage::HaltTx {
            id: cursor.text()?,
            auto_only: if cursor.exhausted() {
                false
            } else {
                cursor.bool_byte()?
            },
        },
        LOGGED_ADIF => WsjtxMessage::LoggedAdif {
            id: cursor.text()?,
            adif: cursor.text()?,
        },
        REPLY => WsjtxMessage::Reply(Reply {
            id: cursor.text()?,
            millis: cursor.u32()?,
            snr: cursor.i32()?,
            delta_time: cursor.f64()?,
            delta_freq: cursor.u32()?,
            mode: cursor.text()?,
            message: cursor.text()?,
            low_confidence: cursor.bool_byte()?,
            modifiers: optional_u8(&mut cursor)?,
        }),
        REPLAY => WsjtxMessage::Replay { id: cursor.text()? },
        FREE_TEXT => WsjtxMessage::FreeText {
            id: cursor.text()?,
            text: cursor.text()?,
            send: optional_bool(&mut cursor)?,
        },
        LOCATION => WsjtxMessage::Location {
            id: cursor.text()?,
            location: cursor.text()?,
        },
        HIGHLIGHT_CALLSIGN => WsjtxMessage::HighlightCallsign(HighlightCallsign {
            id: cursor.text()?,
            call: cursor.text()?,
            background: cursor.color()?,
            foreground: cursor.color()?,
            highlight_last: optional_bool(&mut cursor)?,
        }),
        SWITCH_CONFIGURATION => WsjtxMessage::SwitchConfiguration {
            id: cursor.text()?,
            configuration: cursor.text()?,
        },
        CONFIGURE => WsjtxMessage::Configure(Configure {
            id: cursor.text()?,
            mode: cursor.text()?,
            freq_tolerance: cursor.u32()?,
            submode: cursor.text()?,
            fast_mode: cursor.bool_byte()?,
            tr_period: cursor.u32()?,
            rx_df: cursor.u32()?,
            dx_call: cursor.text()?,
            dx_grid: cursor.text()?,
            generate_messages: optional_bool(&mut cursor)?,
        }),
        other => WsjtxMessage::Unknown { type_code: other },
    };
    Ok(message)
}

/// The station that sent a standard decode, from its text.
///
/// In `CQ K1ABC FN31`, `CQ POTA K1ABC FN31` and `QRZ K1ABC` the sender is the
/// first callsign after the prefix. In a directed message such as
/// `K1ABC N0CALL FN31` the first word is the station being called and the
/// sender is the second. Angle brackets around a hashed call are removed.
/// Grids, reports, `RRR`, `RR73` and `73` are never calls. Free text with no
/// callsign gives `None`.
#[must_use]
pub fn sender_call(text: &str) -> Option<String> {
    let words: Vec<&str> = text
        .split_whitespace()
        .map(|word| word.trim_start_matches('<').trim_end_matches('>'))
        .collect();
    let first = words.first()?;
    if matches!(first.to_ascii_uppercase().as_str(), "CQ" | "QRZ" | "DE") {
        return words[1..]
            .iter()
            .find(|word| looks_like_call(word))
            .map(|word| word.to_ascii_uppercase());
    }
    match words.get(1) {
        Some(second) if looks_like_call(second) => Some(second.to_ascii_uppercase()),
        _ => words
            .iter()
            .find(|word| looks_like_call(word))
            .map(|word| word.to_ascii_uppercase()),
    }
}

/// The station a decoded message is addressed to, or `None` for a CQ, free
/// text or a message with one callsign.
#[must_use]
pub fn called_call(text: &str) -> Option<String> {
    let mut words = text
        .split_whitespace()
        .map(|word| word.trim_start_matches('<').trim_end_matches('>'));
    let (first, second) = (words.next()?, words.next()?);
    let call = |word: &str| looks_like_call(word);
    (call(first) && call(second)).then(|| first.to_ascii_uppercase())
}

/// The locator that ends a decoded message. `RR73` has the shape of one and
/// means "received, best regards".
#[must_use]
pub fn message_grid(text: &str) -> Option<String> {
    let last = text.split_whitespace().skip(1).last()?.to_ascii_uppercase();
    (last != "RR73" && is_grid(&last)).then_some(last)
}

fn looks_like_call(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    if !(3..=20).contains(&upper.len())
        || !upper.chars().all(|c| c.is_ascii_alphanumeric() || c == '/')
        || upper.starts_with('/')
        || upper.ends_with('/')
        || upper == "RR73"
        || is_grid(&upper)
    {
        return false;
    }
    upper.split('/').any(|part| {
        (3..=10).contains(&part.len())
            && part.chars().any(|c| c.is_ascii_digit())
            && part.chars().any(|c| c.is_ascii_alphabetic())
    })
}

fn is_grid(word: &str) -> bool {
    let b = word.as_bytes();
    let field = |c: u8| (b'A'..=b'R').contains(&c);
    let sub = |c: u8| (b'A'..=b'X').contains(&c);
    (b.len() == 4 || b.len() == 6)
        && field(b[0])
        && field(b[1])
        && b[2].is_ascii_digit()
        && b[3].is_ascii_digit()
        && (b.len() == 4 || (sub(b[4]) && sub(b[5])))
}

/// Bind a UDP socket. `addr` must be loopback.
///
/// # Errors
///
/// `addr` is not loopback, or the operating system refused the bind.
pub fn bind(addr: SocketAddr) -> io::Result<UdpSocket> {
    require_loopback(addr)?;
    let socket = UdpSocket::bind(addr)?;
    Ok(socket)
}

/// Bind `127.0.0.1` and [`DEFAULT_UDP_PORT`].
///
/// # Errors
///
/// The port is not available.
pub fn bind_default() -> io::Result<UdpSocket> {
    bind(SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_UDP_PORT)))
}

/// Send `message` to `addr`. `addr` must be loopback.
///
/// # Errors
///
/// `addr` is not loopback, or the send failed.
pub fn send_message(
    socket: &UdpSocket,
    addr: SocketAddr,
    message: &WsjtxMessage,
) -> io::Result<()> {
    require_loopback(addr)?;
    let bytes = encode(message);
    socket.send_to(&bytes, addr)?;
    Ok(())
}

/// Read one datagram. The sender must be a loopback address.
///
/// # Errors
///
/// The socket failed, the sender is not loopback, or the datagram is not valid.
pub fn recv_message(socket: &UdpSocket) -> io::Result<(WsjtxMessage, SocketAddr)> {
    let mut buf = [0u8; 65_536];
    let (n, from) = socket.recv_from(&mut buf)?;
    if !from.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "WSJT-X UDP stays on loopback",
        ));
    }
    let message = decode(&buf[..n]).map_err(|err| io::Error::other(err.to_string()))?;
    Ok((message, from))
}

pub(crate) fn require_loopback(addr: SocketAddr) -> io::Result<()> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{addr} is not loopback; WSJT-X UDP stays on 127.0.0.1"),
        ))
    }
}

fn read_heartbeat(cursor: &mut Cursor<'_>) -> Result<Heartbeat, CodecError> {
    let id = cursor.text()?;
    let max_schema = if cursor.exhausted() { 2 } else { cursor.u32()? };
    let version = optional_text(cursor)?;
    let revision = optional_text(cursor)?;
    Ok(Heartbeat {
        id,
        max_schema,
        version,
        revision,
    })
}

fn read_status(cursor: &mut Cursor<'_>) -> Result<Status, CodecError> {
    let id = cursor.text()?;
    let dial_hz = cursor.u64()?;
    let mode = cursor.text()?;
    let mut status = Status::empty(id, dial_hz, mode);
    status.dx_call = optional_text(cursor)?;
    status.report = optional_text(cursor)?;
    status.tx_mode = optional_text(cursor)?;
    status.tx_enabled = optional_bool(cursor)?;
    status.transmitting = optional_bool(cursor)?;
    status.decoding = optional_bool(cursor)?;
    status.rx_df = optional_u32(cursor)?;
    status.tx_df = optional_u32(cursor)?;
    status.de_call = optional_text(cursor)?;
    status.de_grid = optional_text(cursor)?;
    status.dx_grid = optional_text(cursor)?;
    status.tx_watchdog = optional_bool(cursor)?;
    status.submode = optional_text(cursor)?;
    status.fast_mode = optional_bool(cursor)?;
    status.special_mode = optional_u8(cursor)?;
    status.freq_tolerance = optional_u32(cursor)?;
    status.tr_period = optional_u32(cursor)?;
    status.configuration = optional_text(cursor)?;
    status.tx_message = optional_text(cursor)?;
    Ok(status)
}

fn read_decode(cursor: &mut Cursor<'_>) -> Result<Decode, CodecError> {
    Ok(Decode {
        id: cursor.text()?,
        new: cursor.bool_byte()?,
        millis: cursor.u32()?,
        snr: cursor.i32()?,
        delta_time: cursor.f64()?,
        delta_freq: cursor.u32()?,
        mode: cursor.text()?,
        message: cursor.text()?,
        low_confidence: cursor.bool_byte()?,
        off_air: cursor.bool_byte()?,
    })
}

fn read_qso(cursor: &mut Cursor<'_>) -> Result<QsoLogged, CodecError> {
    Ok(QsoLogged {
        id: cursor.text()?,
        time_off: cursor.datetime()?,
        dx_call: cursor.text()?,
        dx_grid: cursor.text()?,
        tx_hz: cursor.u64()?,
        mode: cursor.text()?,
        report_sent: cursor.text()?,
        report_received: cursor.text()?,
        tx_power: cursor.text()?,
        comments: cursor.text()?,
        name: cursor.text()?,
        time_on: cursor.datetime()?,
        operator_call: cursor.text()?,
        my_call: cursor.text()?,
        my_grid: cursor.text()?,
        exchange_sent: cursor.text()?,
        exchange_received: cursor.text()?,
        propagation: optional_text(cursor)?,
    })
}

fn optional_text(cursor: &mut Cursor<'_>) -> Result<String, CodecError> {
    if cursor.exhausted() {
        Ok(String::new())
    } else {
        cursor.text()
    }
}

fn optional_bool(cursor: &mut Cursor<'_>) -> Result<bool, CodecError> {
    if cursor.exhausted() {
        Ok(false)
    } else {
        cursor.bool_byte()
    }
}

fn optional_u32(cursor: &mut Cursor<'_>) -> Result<u32, CodecError> {
    if cursor.exhausted() {
        Ok(0)
    } else {
        cursor.u32()
    }
}

fn optional_u8(cursor: &mut Cursor<'_>) -> Result<u8, CodecError> {
    if cursor.exhausted() {
        Ok(0)
    } else {
        cursor.u8()
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    i: usize,
}

impl<'a> Cursor<'a> {
    fn exhausted(&self) -> bool {
        self.i >= self.bytes.len()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], CodecError> {
        let end = self.i.checked_add(n).ok_or(CodecError::Truncated)?;
        if end > self.bytes.len() {
            return Err(CodecError::Truncated);
        }
        let slice = &self.bytes[self.i..end];
        self.i = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, CodecError> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, CodecError> {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(self.take(4)?);
        Ok(u32::from_be_bytes(buf))
    }

    fn u64(&mut self) -> Result<u64, CodecError> {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(self.take(8)?);
        Ok(u64::from_be_bytes(buf))
    }

    fn i32(&mut self) -> Result<i32, CodecError> {
        Ok(self.u32()? as i32)
    }

    fn i64(&mut self) -> Result<i64, CodecError> {
        Ok(self.u64()? as i64)
    }

    fn f64(&mut self) -> Result<f64, CodecError> {
        let mut buf = [0u8; 8];
        buf.copy_from_slice(self.take(8)?);
        Ok(f64::from_be_bytes(buf))
    }

    fn bool_byte(&mut self) -> Result<bool, CodecError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(CodecError::BadBool(other)),
        }
    }

    fn text(&mut self) -> Result<String, CodecError> {
        let len = self.u32()?;
        if len == u32::MAX {
            return Ok(String::new());
        }
        if len > MAX_TEXT {
            return Err(CodecError::Truncated);
        }
        let bytes = self.take(len as usize)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| CodecError::BadUtf8)
    }

    fn color(&mut self) -> Result<Color, CodecError> {
        let spec = self.u8()? as i8;
        if !(0..=5).contains(&spec) {
            return Err(CodecError::BadColorSpec(spec));
        }
        Ok(Color {
            spec,
            alpha: self.u16()?,
            red: self.u16()?,
            green: self.u16()?,
            blue: self.u16()?,
            pad: self.u16()?,
        })
    }

    fn u16(&mut self) -> Result<u16, CodecError> {
        let mut buf = [0u8; 2];
        buf.copy_from_slice(self.take(2)?);
        Ok(u16::from_be_bytes(buf))
    }

    fn datetime(&mut self) -> Result<WsjtxTime, CodecError> {
        let julian_day = self.i64()?;
        let millis = self.u32()?;
        let timespec = self.u8()?;
        let offset_seconds = match timespec {
            2 => Some(self.i32()?),
            3 => return Err(CodecError::TimeZone),
            _ => None,
        };
        Ok(WsjtxTime {
            julian_day,
            millis,
            timespec,
            offset_seconds,
        })
    }
}

fn header(out: &mut Vec<u8>, type_code: u32) {
    push_u32(out, MAGIC);
    push_u32(out, SCHEMA);
    push_u32(out, type_code);
}

fn push_status(out: &mut Vec<u8>, body: &Status) {
    push_text(out, &body.id);
    push_u64(out, body.dial_hz);
    push_text(out, &body.mode);
    push_text(out, &body.dx_call);
    push_text(out, &body.report);
    push_text(out, &body.tx_mode);
    push_bool(out, body.tx_enabled);
    push_bool(out, body.transmitting);
    push_bool(out, body.decoding);
    push_u32(out, body.rx_df);
    push_u32(out, body.tx_df);
    push_text(out, &body.de_call);
    push_text(out, &body.de_grid);
    push_text(out, &body.dx_grid);
    push_bool(out, body.tx_watchdog);
    push_text(out, &body.submode);
    push_bool(out, body.fast_mode);
    out.push(body.special_mode);
    push_u32(out, body.freq_tolerance);
    push_u32(out, body.tr_period);
    push_text(out, &body.configuration);
    push_text(out, &body.tx_message);
}

fn push_qso(out: &mut Vec<u8>, body: &QsoLogged) {
    push_text(out, &body.id);
    push_time(out, &body.time_off);
    push_text(out, &body.dx_call);
    push_text(out, &body.dx_grid);
    push_u64(out, body.tx_hz);
    push_text(out, &body.mode);
    push_text(out, &body.report_sent);
    push_text(out, &body.report_received);
    push_text(out, &body.tx_power);
    push_text(out, &body.comments);
    push_text(out, &body.name);
    push_time(out, &body.time_on);
    push_text(out, &body.operator_call);
    push_text(out, &body.my_call);
    push_text(out, &body.my_grid);
    push_text(out, &body.exchange_sent);
    push_text(out, &body.exchange_received);
    push_text(out, &body.propagation);
}

fn push_time(out: &mut Vec<u8>, time: &WsjtxTime) {
    push_i64(out, time.julian_day);
    push_u32(out, time.millis);
    out.push(time.timespec);
    if time.timespec == 2 {
        push_i32(out, time.offset_seconds.unwrap_or(0));
    }
}

fn push_text(out: &mut Vec<u8>, text: &str) {
    push_u32(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

fn push_color(out: &mut Vec<u8>, color: &Color) {
    out.push(color.spec as u8);
    for word in [color.alpha, color.red, color.green, color.blue, color.pad] {
        out.extend_from_slice(&word.to_be_bytes());
    }
}

fn push_bool(out: &mut Vec<u8>, value: bool) {
    out.push(u8::from(value));
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_i32(out: &mut Vec<u8>, value: i32) {
    push_u32(out, value as u32);
}

fn push_i64(out: &mut Vec<u8>, value: i64) {
    push_u64(out, value as u64);
}

fn push_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heartbeat_status_decode_clear_and_adif_round_trip() {
        let heartbeat = WsjtxMessage::Heartbeat(Heartbeat {
            id: "WSJT-X".into(),
            max_schema: SCHEMA,
            version: "2.7.0".into(),
            revision: "0".into(),
        });
        assert_eq!(decode(&encode(&heartbeat)).unwrap(), heartbeat);

        let mut status = Status::empty("WSJT-X", 14_074_000, "FT8");
        status.de_call = "N0CALL".into();
        status.de_grid = "FN31".into();
        status.dx_call = "K1AMXT".into();
        status.transmitting = true;
        status.tx_enabled = true;
        let status = WsjtxMessage::Status(status);
        assert_eq!(decode(&encode(&status)).unwrap(), status);

        let decode_msg = WsjtxMessage::Decode(Decode {
            id: "WSJT-X".into(),
            new: true,
            millis: 1_000,
            snr: -12,
            delta_time: 0.25,
            delta_freq: 1_200,
            mode: "FT8".into(),
            message: "K1AMXT N0CALL FN31".into(),
            low_confidence: false,
            off_air: false,
        });
        assert_eq!(decode(&encode(&decode_msg)).unwrap(), decode_msg);

        let clear = WsjtxMessage::Clear(Clear {
            id: "WSJT-X".into(),
            window: 0,
        });
        assert_eq!(decode(&encode(&clear)).unwrap(), clear);

        let halt = WsjtxMessage::HaltTx {
            id: "WSJT-X".into(),
            auto_only: true,
        };
        assert_eq!(decode(&encode(&halt)).unwrap(), halt);

        let adif = "<CALL:6>K1AMXT<EOR>";
        let logged = WsjtxMessage::LoggedAdif {
            id: "WSJT-X".into(),
            adif: adif.into(),
        };
        assert_eq!(decode(&encode(&logged)).unwrap(), logged);
        assert!(matches!(
            decode(&encode(&WsjtxMessage::Unknown { type_code: 99 })).unwrap(),
            WsjtxMessage::Unknown { type_code: 99 }
        ));
    }

    #[test]
    fn a_hand_built_heartbeat_and_a_short_schema_2_status_decode() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC.to_be_bytes());
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&HEARTBEAT.to_be_bytes());
        bytes.extend_from_slice(&1u32.to_be_bytes());
        bytes.push(b'A');
        match decode(&bytes).unwrap() {
            WsjtxMessage::Heartbeat(body) => {
                assert_eq!(body.id, "A");
                assert_eq!(body.max_schema, 2);
                assert!(body.version.is_empty());
            }
            other => panic!("heartbeat, got {other:?}"),
        }

        let mut status = Vec::new();
        status.extend_from_slice(&MAGIC.to_be_bytes());
        status.extend_from_slice(&2u32.to_be_bytes());
        status.extend_from_slice(&STATUS.to_be_bytes());
        status.extend_from_slice(&0u32.to_be_bytes());
        status.extend_from_slice(&14_074_000u64.to_be_bytes());
        status.extend_from_slice(&3u32.to_be_bytes());
        status.extend_from_slice(b"FT8");
        match decode(&status).unwrap() {
            WsjtxMessage::Status(body) => {
                assert_eq!(body.dial_hz, 14_074_000);
                assert_eq!(body.mode, "FT8");
                assert!(!body.transmitting);
            }
            other => panic!("status, got {other:?}"),
        }
    }

    #[test]
    fn qso_logged_time_round_trips_through_the_unix_clock() {
        let when = WsjtxTime::from_unix_millis(1_797_825_840_000);
        let logged = QsoLogged {
            id: "WSJT-X".into(),
            time_off: when.clone(),
            dx_call: "K1AMXT".into(),
            dx_grid: "FN31".into(),
            tx_hz: 14_074_000,
            mode: "FT8".into(),
            report_sent: "-06".into(),
            report_received: "+02".into(),
            tx_power: "5".into(),
            comments: String::new(),
            name: String::new(),
            time_on: when.clone(),
            operator_call: "N0CALL".into(),
            my_call: "N0CALL".into(),
            my_grid: "FN31".into(),
            exchange_sent: String::new(),
            exchange_received: String::new(),
            propagation: String::new(),
        };
        let WsjtxMessage::QsoLogged(back) =
            decode(&encode(&WsjtxMessage::QsoLogged(logged))).unwrap()
        else {
            panic!("qso logged");
        };
        assert_eq!(back.time_on.unix_millis(), when.unix_millis());
        assert_eq!(back.dx_call, "K1AMXT");
        assert_eq!(back.my_grid, "FN31");
        assert_eq!(WsjtxTime::from_unix_millis(0).julian_day, UNIX_EPOCH_JULIAN);
    }

    #[test]
    fn a_null_string_a_bad_magic_and_schema_1_are_rejected_or_empty() {
        let mut bytes = encode(&WsjtxMessage::Close { id: "x".into() });
        let id_at = 12;
        bytes[id_at..id_at + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        bytes.truncate(id_at + 4);
        match decode(&bytes).unwrap() {
            WsjtxMessage::Close { id } => assert!(id.is_empty()),
            other => panic!("close, got {other:?}"),
        }
        assert!(matches!(
            decode(&[0, 1, 2, 3]).unwrap_err(),
            CodecError::BadMagic(_)
        ));
        let mut old = encode(&WsjtxMessage::Close { id: "x".into() });
        old[4..8].copy_from_slice(&1u32.to_be_bytes());
        assert_eq!(decode(&old).unwrap_err(), CodecError::BadSchema(1));
        assert_eq!(decode(&old[..6]).unwrap_err(), CodecError::Truncated);
    }

    fn inbound_samples() -> Vec<WsjtxMessage> {
        vec![
            WsjtxMessage::Reply(Reply {
                id: "WSJT-X".into(),
                millis: 71_055_000,
                snr: -14,
                delta_time: 0.3,
                delta_freq: 1_450,
                mode: "~".into(),
                message: "CQ K1ABC FN31".into(),
                low_confidence: false,
                modifiers: 0x02,
            }),
            WsjtxMessage::Replay {
                id: "WSJT-X".into(),
            },
            WsjtxMessage::FreeText {
                id: "WSJT-X".into(),
                text: "TNX 73 GL".into(),
                send: true,
            },
            WsjtxMessage::Location {
                id: "WSJT-X".into(),
                location: "FN31pr".into(),
            },
            WsjtxMessage::HighlightCallsign(HighlightCallsign {
                id: "WSJT-X".into(),
                call: "K1AMXT".into(),
                background: Color::rgb(0xff, 0xff, 0x00),
                foreground: Color::INVALID,
                highlight_last: true,
            }),
            WsjtxMessage::SwitchConfiguration {
                id: "WSJT-X".into(),
                configuration: "Portable".into(),
            },
            WsjtxMessage::Configure(Configure {
                id: "WSJT-X".into(),
                mode: "FT8".into(),
                freq_tolerance: u32::MAX,
                submode: String::new(),
                fast_mode: false,
                tr_period: u32::MAX,
                rx_df: 1_500,
                dx_call: "W1AMXY".into(),
                dx_grid: "FN31".into(),
                generate_messages: true,
            }),
        ]
    }

    #[test]
    fn messages_sent_to_a_decoder_round_trip() {
        for message in inbound_samples() {
            assert_eq!(decode(&encode(&message)).unwrap(), message);
            assert_eq!(message.id(), Some("WSJT-X"));
        }
        assert_eq!(WsjtxMessage::Unknown { type_code: 99 }.id(), None);
    }

    #[test]
    fn a_hand_built_reply_follows_the_published_layout() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&MAGIC.to_be_bytes());
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&4u32.to_be_bytes());
        bytes.extend_from_slice(&1u32.to_be_bytes());
        bytes.push(b'A');
        bytes.extend_from_slice(&60_000u32.to_be_bytes());
        bytes.extend_from_slice(&(-7i32).to_be_bytes());
        bytes.extend_from_slice(&0.5f64.to_be_bytes());
        bytes.extend_from_slice(&900u32.to_be_bytes());
        bytes.extend_from_slice(&1u32.to_be_bytes());
        bytes.push(b'~');
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"CQ K1ABC FN31");
        bytes.push(0);
        bytes.push(0x04);
        let WsjtxMessage::Reply(reply) = decode(&bytes).unwrap() else {
            panic!("reply");
        };
        assert_eq!(reply.id, "A");
        assert_eq!(reply.millis, 60_000);
        assert_eq!(reply.snr, -7);
        assert_eq!(reply.delta_freq, 900);
        assert_eq!(reply.message, "CQ K1ABC FN31");
        assert_eq!(reply.modifiers, 0x04);

        // Without the modifiers byte, the reply still decodes.
        bytes.pop();
        let WsjtxMessage::Reply(reply) = decode(&bytes).unwrap() else {
            panic!("reply");
        };
        assert_eq!(reply.modifiers, 0);
    }

    #[test]
    fn short_inbound_payloads_are_truncated_and_trailing_bytes_are_ignored() {
        for message in inbound_samples() {
            let bytes = encode(&message);
            // Cut inside the id: every type needs at least that.
            assert_eq!(
                decode(&bytes[..14]).unwrap_err(),
                CodecError::Truncated,
                "{message:?}"
            );
            let mut long = bytes.clone();
            long.extend_from_slice(&[0xde, 0xad, 0xbe, 0xef, 0x01]);
            assert_eq!(decode(&long).unwrap(), message);
        }
        // A highlight cut inside a colour is truncated.
        let highlight = encode(&inbound_samples()[4]);
        assert_eq!(
            decode(&highlight[..highlight.len() - 8]).unwrap_err(),
            CodecError::Truncated
        );
    }

    #[test]
    fn a_colour_with_an_unknown_spec_is_rejected() {
        let mut bytes = encode(&inbound_samples()[4]);
        let call_end = 12 + 4 + 6 + 4 + 6;
        bytes[call_end] = 9;
        assert_eq!(decode(&bytes).unwrap_err(), CodecError::BadColorSpec(9));
        assert!(Color::rgb(1, 2, 3).is_valid());
        assert!(!Color::INVALID.is_valid());
        assert_eq!(Color::rgb(0xff, 0, 0).red, 0xffff);
    }

    #[test]
    fn the_sender_is_found_in_standard_messages() {
        let cases = [
            ("CQ K1ABC FN31", Some("K1ABC")),
            ("CQ POTA K1ABC FN31", Some("K1ABC")),
            ("CQ DX K1AMXT", Some("K1AMXT")),
            ("QRZ W1AMXY", Some("W1AMXY")),
            ("K1ABC N0CALL FN31", Some("N0CALL")),
            ("K1ABC N0CALL -12", Some("N0CALL")),
            ("K1ABC N0CALL R-07", Some("N0CALL")),
            ("K1ABC N0CALL RR73", Some("N0CALL")),
            ("K1ABC N0CALL 73", Some("N0CALL")),
            ("<K1AMXT> N0CALL", Some("N0CALL")),
            ("K1ABC <N0CALL/P>", Some("N0CALL/P")),
            ("k1abc n0call fn31", Some("N0CALL")),
            ("K1ABC/QRP", Some("K1ABC/QRP")),
            ("CQ FN31", None),
            ("TNX BOB 73 GL", None),
            ("", None),
        ];
        for (text, want) in cases {
            assert_eq!(sender_call(text).as_deref(), want, "{text:?}");
        }
    }

    #[test]
    fn a_message_names_who_it_is_for_and_its_grid() {
        for (text, to, grid) in [
            ("CQ K1ABC FN31", None, Some("FN31")),
            ("K1ABC N0CALL FN31", Some("K1ABC"), Some("FN31")),
            ("<K1AMXT> N0CALL -12", Some("K1AMXT"), None),
            ("K1ABC N0CALL RR73", Some("K1ABC"), None),
            ("TNX BOB 73 GL", None, None),
            ("FN31", None, None),
        ] {
            assert_eq!(called_call(text).as_deref(), to, "{text:?}");
            assert_eq!(message_grid(text).as_deref(), grid, "{text:?}");
        }
    }

    #[test]
    fn a_wspr_decode_round_trips_and_may_leave_out_its_last_field() {
        let beacon = WsjtxMessage::WsprDecode(WsprDecode {
            id: "WSJT-X".into(),
            new: true,
            millis: 120_000,
            snr: -21,
            delta_time: -0.4,
            freq_hz: 14_097_100,
            drift: -1,
            call: "K1ABC".into(),
            grid: "FN31".into(),
            power_dbm: 23,
            off_air: false,
        });
        let bytes = encode(&beacon);
        assert_eq!(decode(&bytes).unwrap(), beacon);
        assert_eq!(decode(&bytes[..bytes.len() - 1]).unwrap(), beacon);
        assert!(decode(&bytes[..bytes.len() - 3]).is_err());
    }

    #[test]
    fn udp_round_trips_on_loopback_and_a_public_address_is_refused() {
        let listener = bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let sender = bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let message = WsjtxMessage::Clear(Clear {
            id: "WSJT-X".into(),
            window: 1,
        });
        send_message(&sender, listener.local_addr().unwrap(), &message).unwrap();
        let (got, from) = recv_message(&listener).unwrap();
        assert_eq!(got, message);
        assert!(from.ip().is_loopback());
        let public = "192.0.2.1:2237".parse().unwrap();
        assert!(bind(public).is_err());
        assert!(send_message(&sender, public, &message).is_err());
    }
}
