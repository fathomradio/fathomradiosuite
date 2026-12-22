//! `fathomdigital packet`: receive-only APRS and AX.25 monitor.
//!
//! Reads KISS from a file or from a TNC on loopback, or packet audio from a
//! WAV file, a sound device or a receive stream, and prints one line per
//! frame. It never writes to the TNC and opens no radio, so it cannot
//! transmit, digipeat or gate.

use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathom_ipc::{MapNotice, Session, StationLink, SuiteEvent};
use fathomdigital_core::SampleRate;
use fathomdigital_modes::packet::aprs::maidenhead;
use fathomdigital_modes::packet::audio::{PacketDemodulator, PacketSpeed};
use fathomdigital_modes::packet::{Aprs, Message, Position, Receiver, Report, Unreadable};
use fathomdigital_modes::packet_speed;
use fathomdigital_rig::{default_kiss, station, TncEndpoint, TncKind};

use crate::keyboard::read_wav;
use crate::listen::{hear_args, Listener};

pub const USAGE: &str = "usage: fathomdigital packet FILE.kiss|FILE.wav [--baud 1200] [--publish [127.0.0.1:7311]]\n       fathomdigital packet --audio [--input NAME | --stream [127.0.0.1:7312]] [--baud 1200] [--seconds N] [--publish [127.0.0.1:7311]]\n       fathomdigital packet --kiss [127.0.0.1:8302] [--seconds N] [--publish [127.0.0.1:7311]]\n";

/// Where positions go: nowhere, or the station as map observations.
#[derive(Default)]
struct Publisher {
    session: Option<Session>,
    sent: u64,
}

impl Publisher {
    fn open(addr: std::net::SocketAddr, out: &mut dyn Write) -> Result<Self, String> {
        match station(addr).map_err(|e| format!("station at {addr}: {e}"))? {
            StationLink::Live(session) => {
                writeln!(out, "publishing APRS positions to the station at {addr}")
                    .map_err(io_err)?;
                Ok(Self {
                    session: Some(session),
                    sent: 0,
                })
            }
            StationLink::Standalone { reason } => {
                writeln!(out, "not publishing: {reason}").map_err(io_err)?;
                Ok(Self::default())
            }
        }
    }

    fn report(&mut self, report: &Report) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(observation) = map_notice(report) else {
            return;
        };
        if session
            .send(&SuiteEvent::MapObservation { observation })
            .is_ok()
        {
            self.sent += 1;
        } else {
            // The station went away; keep monitoring without it.
            self.session = None;
        }
    }
}

/// The map observation for a position report, or `None` for anything else
/// and for duplicates. Each station is one map item: the ID is its source
/// address, so a new beacon replaces the last one.
pub fn map_notice(report: &Report) -> Option<MapNotice> {
    if report.duplicate {
        return None;
    }
    let p = match report.aprs.as_ref()?.as_ref().ok()? {
        Aprs::Position(p) | Aprs::MicE { position: p, .. } => p,
        _ => return None,
    };
    let source = report.frame.source.to_string();
    Some(MapNotice {
        event_id: format!("aprs:{source}"),
        layer: "aprs".into(),
        label: source,
        utc_ms: (report.heard_at_ms > 0).then_some(report.heard_at_ms),
        lat: Some(p.lat),
        lon: Some(p.lon),
        precision_km: Some(p.precision_m / 1000.0),
        locator: String::new(),
        freq_hz: None,
        predicted: false,
        footprint_km: None,
        path: Vec::new(),
        source: "fathomdigital".into(),
    })
}

/// Split off a trailing `--publish [ADDR]`.
fn publish_flag(args: &[String]) -> Result<(&[String], Option<std::net::SocketAddr>), String> {
    let Some(at) = args.iter().position(|a| a == "--publish") else {
        return Ok((args, None));
    };
    let addr = match &args[at + 1..] {
        [] => std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT)),
        [a] => a
            .parse()
            .map_err(|_| format!("--publish: {a} is not an address"))?,
        _ => return Err(USAGE.into()),
    };
    Ok((&args[..at], Some(addr)))
}

#[derive(Default)]
struct Tally {
    frames: u64,
    duplicates: u64,
    unreadable: u64,
}

/// Run the monitor, writing lines to `out` as frames arrive.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (args, publish) = publish_flag(args)?;
    let (baud, args) = baud_flag(args)?;
    let args = args.as_slice();
    let mut publisher = match publish {
        Some(addr) => Publisher::open(addr, out)?,
        None => Publisher::default(),
    };
    match args {
        [file] if is_wav(file) => {
            let (rate, pcm) = read_wav(file)?;
            let mut heard = Heard::new(baud.unwrap_or(PacketSpeed::Vhf1200), publisher);
            // A recording does not say when it was made, so frames are timed
            // back from its end. That still tells a copy from a new beacon.
            let blocks = pcm.chunks(rate.hz() as usize);
            let mut left = blocks.len() as i64;
            for block in blocks {
                left -= 1;
                heard.clock = Some(-1000 * left);
                heard.push(block, rate, out)?;
            }
            heard.finish(out)
        }
        [flag, rest @ ..] if flag == "--audio" => {
            let mut heard = Heard::new(baud.unwrap_or(PacketSpeed::Vhf1200), publisher);
            hear_args(&mut heard, rest, out).unwrap_or_else(|| Err(USAGE.into()))
        }
        // Only audio has a speed to choose.
        _ if baud.is_some() => Err(USAGE.into()),
        [file] if !file.starts_with("--") => {
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let mut rx = Receiver::new();
            let mut tally = Tally::default();
            emit_all(&mut rx, &bytes, 0, &mut tally, &mut publisher, out)?;
            summary(&rx, &tally, &publisher, out)
        }
        [flag, rest @ ..] if flag == "--kiss" => {
            let (addr, rest) = match rest.first() {
                Some(a) if !a.starts_with("--") => (Some(a.as_str()), &rest[1..]),
                _ => (None, rest),
            };
            let seconds = match rest {
                [] => None,
                [flag, n] if flag == "--seconds" => {
                    Some(n.parse::<u64>().map_err(|_| USAGE.to_string())?)
                }
                _ => return Err(USAGE.into()),
            };
            let endpoint = match addr {
                Some(a) => {
                    TncEndpoint::parse(TncKind::Kiss, a, false).map_err(|e| e.to_string())?
                }
                None => default_kiss(),
            };
            listen(endpoint, seconds, &mut publisher, out)
        }
        _ => Err(USAGE.into()),
    }
}

fn is_wav(file: &str) -> bool {
    !file.starts_with("--") && file.to_ascii_lowercase().ends_with(".wav")
}

/// Take `--baud N` out of `args`.
fn baud_flag(args: &[String]) -> Result<(Option<PacketSpeed>, Vec<String>), String> {
    let mut args = args.to_vec();
    let Some(at) = args.iter().position(|a| a == "--baud") else {
        return Ok((None, args));
    };
    let speed = args
        .get(at + 1)
        .and_then(|baud| packet_speed(&format!("packet-{baud}")))
        .ok_or("--baud takes 300 or 1200")?;
    args.drain(at..at + 2);
    Ok((Some(speed), args))
}

/// Packet audio on its way to the monitor's output.
struct Heard {
    demodulator: PacketDemodulator,
    rx: Receiver,
    tally: Tally,
    publisher: Publisher,
    /// Milliseconds to use in place of the time of day.
    clock: Option<i64>,
}

impl Heard {
    fn new(speed: PacketSpeed, publisher: Publisher) -> Self {
        Self {
            demodulator: PacketDemodulator::new(speed),
            rx: Receiver::new(),
            tally: Tally::default(),
            publisher,
            clock: None,
        }
    }
}

impl Listener for Heard {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let frames = self
            .demodulator
            .push(samples, rate)
            .map_err(|e| e.to_string())?;
        let now = self.clock.unwrap_or_else(now_ms);
        for frame in frames {
            let result = self.rx.frame(0, &frame, now);
            emit(result, &mut self.tally, &mut self.publisher, out)?;
        }
        out.flush().map_err(io_err)
    }

    fn reset(&mut self, _: &mut dyn Write) -> Result<(), String> {
        self.demodulator.reset();
        Ok(())
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        summary(&self.rx, &self.tally, &self.publisher, out)
    }
}

fn listen(
    endpoint: TncEndpoint,
    seconds: Option<u64>,
    publisher: &mut Publisher,
    out: &mut dyn Write,
) -> Result<(), String> {
    let addr = endpoint.addr;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
        .map_err(|e| format!("KISS TNC at {addr}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(250)))
        .map_err(|e| e.to_string())?;
    writeln!(out, "listening to the KISS TNC at {addr}; receive only").map_err(io_err)?;
    let deadline = seconds.map(|s| Instant::now() + Duration::from_secs(s));
    let mut rx = Receiver::new();
    let mut tally = Tally::default();
    let mut buf = [0u8; 4096];
    while deadline.is_none_or(|d| Instant::now() < d) {
        match stream.read(&mut buf) {
            Ok(0) => {
                writeln!(out, "the TNC closed the connection").map_err(io_err)?;
                break;
            }
            Ok(n) => emit_all(&mut rx, &buf[..n], now_ms(), &mut tally, publisher, out)?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("KISS TNC at {addr}: {e}")),
        }
    }
    summary(&rx, &tally, publisher, out)
}

fn emit_all(
    rx: &mut Receiver,
    bytes: &[u8],
    now: i64,
    tally: &mut Tally,
    publisher: &mut Publisher,
    out: &mut dyn Write,
) -> Result<(), String> {
    for result in rx.push(bytes, now) {
        emit(result, tally, publisher, out)?;
    }
    Ok(())
}

fn emit(
    result: Result<Report, Unreadable>,
    tally: &mut Tally,
    publisher: &mut Publisher,
    out: &mut dyn Write,
) -> Result<(), String> {
    let line = match result {
        Ok(report) => {
            tally.frames += 1;
            if report.duplicate {
                tally.duplicates += 1;
            }
            publisher.report(&report);
            describe(&report)
        }
        Err(Unreadable { port, error }) => {
            tally.unreadable += 1;
            format!("port {port}: unreadable frame: {error}")
        }
    };
    writeln!(out, "{line}").map_err(io_err)
}

fn summary(
    rx: &Receiver,
    t: &Tally,
    publisher: &Publisher,
    out: &mut dyn Write,
) -> Result<(), String> {
    writeln!(
        out,
        "frames {}, duplicates {}, unreadable {}, dropped {}",
        t.frames,
        t.duplicates,
        t.unreadable,
        rx.dropped()
    )
    .map_err(io_err)?;
    if publisher.sent > 0 || publisher.session.is_some() {
        writeln!(out, "published {} map observations", publisher.sent).map_err(io_err)?;
    }
    Ok(())
}

/// One line for a report: monitor header, then what the frame says.
#[must_use]
pub fn describe(r: &Report) -> String {
    let mut line = format!("{} ", r.frame);
    match &r.aprs {
        None => {
            let _ = write!(
                line,
                "{:?} frame, {} bytes",
                r.frame.kind(),
                r.frame.info.len()
            );
        }
        Some(Err(e)) => {
            let _ = write!(line, "APRS not readable: {e}");
        }
        Some(Ok(Aprs::Position(p))) => write_position(&mut line, p),
        Some(Ok(Aprs::MicE {
            position,
            status,
            speed_knots,
            course_deg,
        })) => {
            let mut position = position.clone();
            let comment = std::mem::take(&mut position.comment);
            let _ = write!(line, "Mic-E {status} ");
            write_position(&mut line, &position);
            let _ = write!(line, " {speed_knots} kn");
            if let Some(c) = course_deg {
                let _ = write!(line, " course {c}");
            }
            if !comment.is_empty() {
                let _ = write!(line, " {comment:?}");
            }
        }
        Some(Ok(Aprs::Status { text, .. })) => {
            let _ = write!(line, "status {text:?}");
        }
        Some(Ok(Aprs::Message(m))) => {
            let _ = match m {
                Message::Text { to, text, id } => match id {
                    Some(id) => write!(line, "message to {to} {text:?} (id {id})"),
                    None => write!(line, "message to {to} {text:?}"),
                },
                Message::Ack { to, id } => write!(line, "ack to {to} for {id}"),
                Message::Rej { to, id } => write!(line, "rej to {to} for {id}"),
            };
        }
        Some(Ok(Aprs::NotDecoded { kind })) => {
            let _ = write!(line, "{kind} report, not decoded yet");
        }
        Some(Ok(Aprs::Other { data_type })) => {
            let _ = write!(line, "APRS data type {data_type:?}, not decoded");
        }
    }
    if r.duplicate {
        line.push_str(" (duplicate)");
    }
    line
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn io_err(e: io::Error) -> String {
    e.to_string()
}

fn write_position(line: &mut String, p: &Position) {
    let _ = write!(
        line,
        "position {:.5} {:.5} {} ±{} m symbol {}{}",
        p.lat,
        p.lon,
        maidenhead(p.lat, p.lon),
        if p.precision_m < 1.0 {
            format!("{:.1}", p.precision_m)
        } else {
            format!("{:.0}", p.precision_m)
        },
        p.symbol.0,
        p.symbol.1
    );
    if let Some(t) = &p.timestamp {
        let _ = write!(line, " at {t}");
    }
    if !p.comment.is_empty() {
        let _ = write!(line, " {:?}", p.comment);
    }
}
