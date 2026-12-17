//! WSJT-X UDP datagrams, schema 2 and 3.
//!
//! The layout is the one described by the WSJT-X network message header:
//! big-endian Qt types, `utf8` stored as a `QByteArray` (a length, then bytes),
//! and `QDateTime` as a Julian day, milliseconds since midnight, and a timespec.
//! Unknown message types are returned without parsing so a newer program still
//! parses. Extra fields at the end of a known message are ignored.

use fathomlogger_core::{DomainError, UtcDate, UtcTime};
use thiserror::Error;

pub const MAGIC: u32 = 0xadbccbda;
pub const SCHEMA: u32 = 3;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CodecError {
    #[error("truncated WSJT-X datagram")]
    Truncated,
    #[error("bad WSJT-X magic {0:#x}")]
    BadMagic(u32),
    #[error("unsupported WSJT-X schema {0}")]
    BadSchema(u32),
    #[error("WSJT-X text is not UTF-8")]
    BadUtf8,
    #[error("WSJT-X bool byte {0} is not 0 or 1")]
    BadBool(u8),
    #[error("WSJT-X time zone fields are not decoded")]
    TimeZone,
    #[error(transparent)]
    Time(#[from] DomainError),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WsjtxTime {
    pub julian_day: i64,
    pub millis: u32,
    pub timespec: u8,
    pub offset_seconds: Option<i32>,
}

impl WsjtxTime {
    pub fn utc(date: UtcDate, time: UtcTime) -> Self {
        Self {
            julian_day: date.julian_day(),
            millis: time.millis_since_midnight(),
            timespec: 1,
            offset_seconds: None,
        }
    }

    pub fn utc_date_time(&self) -> Result<(UtcDate, UtcTime), CodecError> {
        Ok((
            UtcDate::from_julian_day(self.julian_day)?,
            UtcTime::from_millis(self.millis)?,
        ))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heartbeat {
    pub id: String,
    pub max_schema: u32,
    pub version: String,
    pub revision: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub id: String,
    pub dial_hz: u64,
    pub mode: String,
    pub dx_call: String,
    pub report: String,
    pub tx_mode: String,
    pub tx_enabled: bool,
    pub transmitting: bool,
    pub decoding: bool,
    pub rx_df: u32,
    pub tx_df: u32,
    pub de_call: String,
    pub de_grid: String,
    pub dx_grid: String,
    pub tx_watchdog: bool,
    pub submode: String,
    pub fast_mode: bool,
    pub special_mode: u8,
    pub freq_tolerance: u32,
    pub tr_period: u32,
    pub configuration: String,
    pub tx_message: String,
}

impl Status {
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

#[derive(Clone, Debug, PartialEq)]
pub struct Decode {
    pub id: String,
    pub new: bool,
    pub millis: u32,
    pub snr: i32,
    pub delta_time: f64,
    pub delta_freq: u32,
    pub mode: String,
    pub message: String,
    pub low_confidence: bool,
    pub off_air: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QsoLogged {
    pub id: String,
    pub time_off: WsjtxTime,
    pub dx_call: String,
    pub dx_grid: String,
    pub tx_hz: u64,
    pub mode: String,
    pub report_sent: String,
    pub report_received: String,
    pub tx_power: String,
    pub comments: String,
    pub name: String,
    pub time_on: WsjtxTime,
    pub operator_call: String,
    pub my_call: String,
    pub my_grid: String,
    pub exchange_sent: String,
    pub exchange_received: String,
    pub propagation: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WsjtxMessage {
    Heartbeat(Heartbeat),
    Status(Status),
    Decode(Decode),
    QsoLogged(QsoLogged),
    Close { id: String },
    LoggedAdif { id: String, adif: String },
    Unknown { type_code: u32 },
}

pub fn encode(message: &WsjtxMessage) -> Vec<u8> {
    let mut out = Vec::new();
    match message {
        WsjtxMessage::Heartbeat(body) => {
            header(&mut out, 0);
            push_utf8(&mut out, &body.id);
            push_u32(&mut out, body.max_schema);
            push_utf8(&mut out, &body.version);
            push_utf8(&mut out, &body.revision);
        }
        WsjtxMessage::Status(body) => {
            header(&mut out, 1);
            push_status(&mut out, body);
        }
        WsjtxMessage::Decode(body) => {
            header(&mut out, 2);
            push_utf8(&mut out, &body.id);
            push_bool(&mut out, body.new);
            push_u32(&mut out, body.millis);
            push_i32(&mut out, body.snr);
            push_f64(&mut out, body.delta_time);
            push_u32(&mut out, body.delta_freq);
            push_utf8(&mut out, &body.mode);
            push_utf8(&mut out, &body.message);
            push_bool(&mut out, body.low_confidence);
            push_bool(&mut out, body.off_air);
        }
        WsjtxMessage::QsoLogged(body) => {
            header(&mut out, 5);
            push_qso(&mut out, body);
        }
        WsjtxMessage::Close { id } => {
            header(&mut out, 6);
            push_utf8(&mut out, id);
        }
        WsjtxMessage::LoggedAdif { id, adif } => {
            header(&mut out, 12);
            push_utf8(&mut out, id);
            push_utf8(&mut out, adif);
        }
        WsjtxMessage::Unknown { type_code } => header(&mut out, *type_code),
    }
    out
}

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
        0 => WsjtxMessage::Heartbeat(read_heartbeat(&mut cursor)?),
        1 => WsjtxMessage::Status(read_status(&mut cursor)?),
        2 => WsjtxMessage::Decode(read_decode(&mut cursor)?),
        5 => WsjtxMessage::QsoLogged(read_qso(&mut cursor)?),
        6 => WsjtxMessage::Close { id: cursor.utf8()? },
        12 => WsjtxMessage::LoggedAdif {
            id: cursor.utf8()?,
            adif: cursor.utf8()?,
        },
        other => WsjtxMessage::Unknown { type_code: other },
    };
    Ok(message)
}

fn read_heartbeat(cursor: &mut Cursor<'_>) -> Result<Heartbeat, CodecError> {
    let id = cursor.utf8()?;
    // Schema 2 heartbeats omit the maximum schema. Absence means 2.
    let max_schema = if cursor.exhausted() { 2 } else { cursor.u32()? };
    let version = if cursor.exhausted() {
        String::new()
    } else {
        cursor.utf8()?
    };
    let revision = if cursor.exhausted() {
        String::new()
    } else {
        cursor.utf8()?
    };
    Ok(Heartbeat {
        id,
        max_schema,
        version,
        revision,
    })
}

fn read_status(cursor: &mut Cursor<'_>) -> Result<Status, CodecError> {
    let id = cursor.utf8()?;
    let dial_hz = cursor.u64()?;
    let mode = cursor.utf8()?;
    let mut status = Status::empty(id, dial_hz, mode);
    status.dx_call = optional_utf8(cursor)?;
    status.report = optional_utf8(cursor)?;
    status.tx_mode = optional_utf8(cursor)?;
    status.tx_enabled = optional_bool(cursor)?;
    status.transmitting = optional_bool(cursor)?;
    status.decoding = optional_bool(cursor)?;
    status.rx_df = optional_u32(cursor)?;
    status.tx_df = optional_u32(cursor)?;
    status.de_call = optional_utf8(cursor)?;
    status.de_grid = optional_utf8(cursor)?;
    status.dx_grid = optional_utf8(cursor)?;
    status.tx_watchdog = optional_bool(cursor)?;
    status.submode = optional_utf8(cursor)?;
    status.fast_mode = optional_bool(cursor)?;
    status.special_mode = optional_u8(cursor)?;
    status.freq_tolerance = optional_u32(cursor)?;
    status.tr_period = optional_u32(cursor)?;
    status.configuration = optional_utf8(cursor)?;
    status.tx_message = optional_utf8(cursor)?;
    Ok(status)
}

fn read_decode(cursor: &mut Cursor<'_>) -> Result<Decode, CodecError> {
    Ok(Decode {
        id: cursor.utf8()?,
        new: cursor.bool()?,
        millis: cursor.u32()?,
        snr: cursor.i32()?,
        delta_time: cursor.f64()?,
        delta_freq: cursor.u32()?,
        mode: cursor.utf8()?,
        message: cursor.utf8()?,
        low_confidence: cursor.bool()?,
        off_air: cursor.bool()?,
    })
}

fn read_qso(cursor: &mut Cursor<'_>) -> Result<QsoLogged, CodecError> {
    Ok(QsoLogged {
        id: cursor.utf8()?,
        time_off: cursor.datetime()?,
        dx_call: cursor.utf8()?,
        dx_grid: cursor.utf8()?,
        tx_hz: cursor.u64()?,
        mode: cursor.utf8()?,
        report_sent: cursor.utf8()?,
        report_received: cursor.utf8()?,
        tx_power: cursor.utf8()?,
        comments: cursor.utf8()?,
        name: cursor.utf8()?,
        time_on: cursor.datetime()?,
        operator_call: cursor.utf8()?,
        my_call: cursor.utf8()?,
        my_grid: cursor.utf8()?,
        exchange_sent: cursor.utf8()?,
        exchange_received: cursor.utf8()?,
        propagation: optional_utf8(cursor)?,
    })
}

fn optional_utf8(cursor: &mut Cursor<'_>) -> Result<String, CodecError> {
    if cursor.exhausted() {
        Ok(String::new())
    } else {
        cursor.utf8()
    }
}

fn optional_bool(cursor: &mut Cursor<'_>) -> Result<bool, CodecError> {
    if cursor.exhausted() {
        Ok(false)
    } else {
        cursor.bool()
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
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, CodecError> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn i32(&mut self) -> Result<i32, CodecError> {
        Ok(self.u32()? as i32)
    }

    fn i64(&mut self) -> Result<i64, CodecError> {
        Ok(self.u64()? as i64)
    }

    fn f64(&mut self) -> Result<f64, CodecError> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], CodecError> {
        let slice = self.take(N)?;
        let mut out = [0; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    fn bool(&mut self) -> Result<bool, CodecError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(CodecError::BadBool(other)),
        }
    }

    fn utf8(&mut self) -> Result<String, CodecError> {
        let len = self.u32()?;
        if len == u32::MAX {
            return Ok(String::new());
        }
        let bytes = self.take(len as usize)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| CodecError::BadUtf8)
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
    push_utf8(out, &body.id);
    push_u64(out, body.dial_hz);
    push_utf8(out, &body.mode);
    push_utf8(out, &body.dx_call);
    push_utf8(out, &body.report);
    push_utf8(out, &body.tx_mode);
    push_bool(out, body.tx_enabled);
    push_bool(out, body.transmitting);
    push_bool(out, body.decoding);
    push_u32(out, body.rx_df);
    push_u32(out, body.tx_df);
    push_utf8(out, &body.de_call);
    push_utf8(out, &body.de_grid);
    push_utf8(out, &body.dx_grid);
    push_bool(out, body.tx_watchdog);
    push_utf8(out, &body.submode);
    push_bool(out, body.fast_mode);
    out.push(body.special_mode);
    push_u32(out, body.freq_tolerance);
    push_u32(out, body.tr_period);
    push_utf8(out, &body.configuration);
    push_utf8(out, &body.tx_message);
}

fn push_qso(out: &mut Vec<u8>, body: &QsoLogged) {
    push_utf8(out, &body.id);
    push_datetime(out, &body.time_off);
    push_utf8(out, &body.dx_call);
    push_utf8(out, &body.dx_grid);
    push_u64(out, body.tx_hz);
    push_utf8(out, &body.mode);
    push_utf8(out, &body.report_sent);
    push_utf8(out, &body.report_received);
    push_utf8(out, &body.tx_power);
    push_utf8(out, &body.comments);
    push_utf8(out, &body.name);
    push_datetime(out, &body.time_on);
    push_utf8(out, &body.operator_call);
    push_utf8(out, &body.my_call);
    push_utf8(out, &body.my_grid);
    push_utf8(out, &body.exchange_sent);
    push_utf8(out, &body.exchange_received);
    push_utf8(out, &body.propagation);
}

fn push_datetime(out: &mut Vec<u8>, time: &WsjtxTime) {
    push_i64(out, time.julian_day);
    push_u32(out, time.millis);
    out.push(time.timespec);
    if time.timespec == 2 {
        push_i32(out, time.offset_seconds.unwrap_or(0));
    }
}

fn push_utf8(out: &mut Vec<u8>, text: &str) {
    push_u32(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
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
    fn heartbeat_status_and_logged_adif_round_trip() {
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
        let status = WsjtxMessage::Status(status);
        assert_eq!(decode(&encode(&status)).unwrap(), status);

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
    fn qso_logged_time_is_the_utc_clock_the_operator_confirmed() {
        let date = UtcDate::parse_adif("20261217").unwrap();
        let time = UtcTime::parse_adif("194400").unwrap();
        let logged = QsoLogged {
            id: "WSJT-X".into(),
            time_off: WsjtxTime::utc(date, time),
            dx_call: "K1AMXT".into(),
            dx_grid: "FN31".into(),
            tx_hz: 14_074_000,
            mode: "FT8".into(),
            report_sent: "-06".into(),
            report_received: "+02".into(),
            tx_power: "5".into(),
            comments: String::new(),
            name: String::new(),
            time_on: WsjtxTime::utc(date, time),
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
        let (got_date, got_time) = back.time_on.utc_date_time().unwrap();
        assert_eq!((got_date, got_time), (date, time));
        assert_eq!(back.dx_call, "K1AMXT");
        assert_eq!(back.my_grid, "FN31");
    }
}
