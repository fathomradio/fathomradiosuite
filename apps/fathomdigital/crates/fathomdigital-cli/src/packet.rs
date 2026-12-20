//! `fathomdigital packet`: receive-only APRS and AX.25 monitor.
//!
//! Reads KISS from a file or from a TNC on loopback and prints one line per
//! frame. It never writes to the TNC, so it cannot transmit, digipeat or
//! gate.

use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathomdigital_modes::packet::aprs::maidenhead;
use fathomdigital_modes::packet::{Aprs, Message, Position, Receiver, Report, Unreadable};
use fathomdigital_rig::{default_kiss, TncEndpoint, TncKind};

pub const USAGE: &str = "usage: fathomdigital packet FILE.kiss\n       fathomdigital packet --kiss [127.0.0.1:8302] [--seconds N]\n";

#[derive(Default)]
struct Tally {
    frames: u64,
    duplicates: u64,
    unreadable: u64,
}

/// Run the monitor, writing lines to `out` as frames arrive.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    match args {
        [file] if !file.starts_with("--") => {
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let mut rx = Receiver::new();
            let mut tally = Tally::default();
            emit(&mut rx, &bytes, 0, &mut tally, out)?;
            summary(&rx, &tally, out)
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
            listen(endpoint, seconds, out)
        }
        _ => Err(USAGE.into()),
    }
}

fn listen(endpoint: TncEndpoint, seconds: Option<u64>, out: &mut dyn Write) -> Result<(), String> {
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
            Ok(n) => emit(&mut rx, &buf[..n], now_ms(), &mut tally, out)?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("KISS TNC at {addr}: {e}")),
        }
    }
    summary(&rx, &tally, out)
}

fn emit(
    rx: &mut Receiver,
    bytes: &[u8],
    now: i64,
    tally: &mut Tally,
    out: &mut dyn Write,
) -> Result<(), String> {
    for result in rx.push(bytes, now) {
        let line = match result {
            Ok(report) => {
                tally.frames += 1;
                if report.duplicate {
                    tally.duplicates += 1;
                }
                describe(&report)
            }
            Err(Unreadable { port, error }) => {
                tally.unreadable += 1;
                format!("port {port}: unreadable frame: {error}")
            }
        };
        writeln!(out, "{line}").map_err(io_err)?;
    }
    Ok(())
}

fn summary(rx: &Receiver, t: &Tally, out: &mut dyn Write) -> Result<(), String> {
    writeln!(
        out,
        "frames {}, duplicates {}, unreadable {}, dropped {}",
        t.frames,
        t.duplicates,
        t.unreadable,
        rx.dropped()
    )
    .map_err(io_err)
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

fn now_ms() -> i64 {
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
