//! `fathomdigital packet`: receive-only APRS and AX.25 monitor.
//!
//! Reads KISS from a file or from a TNC on loopback, or packet audio from a
//! WAV file, a sound device or a receive stream, and prints one line per
//! frame. It never writes to the TNC and opens no radio, so it cannot
//! transmit, digipeat or gate.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathom_ipc::{Session, StationLink, SuiteEvent};
use fathomdigital_core::SampleRate;
use fathomdigital_modes::packet::audio::{PacketDemodulator, PacketSpeed};
use fathomdigital_modes::packet::stations::Stations;
use fathomdigital_modes::packet::{describe, Receiver, Report, Unreadable};
use fathomdigital_modes::packet_speed;
use fathomdigital_rig::{default_kiss, station, TncEndpoint, TncKind};
use fathomdigital_server::stations;

use crate::keyboard::read_wav;
use crate::listen::{hear_args, Listener};
use crate::ssdv::Keeper;

pub const USAGE: &str = "usage: fathomdigital packet FILE.kiss|FILE.wav [--baud 1200] [--detail] [--publish [127.0.0.1:7311]]\n       fathomdigital packet --audio [--input NAME | --stream [127.0.0.1:7312]] [--baud 1200] [--seconds N] [--detail] [--publish [127.0.0.1:7311]]\n       fathomdigital packet --kiss [127.0.0.1:8302] [--seconds N] [--detail] [--publish [127.0.0.1:7311]]\n       With --pictures FOLDER, SSDV pictures in the frames are written there.\n";

/// Where positions go: nowhere, or the station as map observations.
#[derive(Default)]
struct Publisher {
    session: Option<Session>,
    stations: Stations,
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
                    ..Self::default()
                })
            }
            StationLink::Standalone { reason } => {
                writeln!(out, "not publishing: {reason}").map_err(io_err)?;
                Ok(Self::default())
            }
        }
    }

    /// Wait until the station has read what was sent. It answers in order, so
    /// its answer means that everything before it arrived. A connection that
    /// closes earlier can take unread observations with it.
    fn settle(&mut self) -> Option<String> {
        let session = self.session.as_mut().filter(|_| self.sent > 0)?;
        match session.report(Duration::from_secs(2)) {
            Ok(_) => None,
            Err(e) => Some(format!("the station did not confirm them: {e}")),
        }
    }

    fn report(&mut self, report: &Report) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let news = stations::news(&mut self.stations, report);
        let Some(observation) = news.and_then(|news| news.map_notice()) else {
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

/// What the monitor prints and counts.
struct Monitor {
    publisher: Publisher,
    /// With `--detail`, how the frames arrived.
    detail: Option<String>,
    /// With `--pictures`.
    pictures: Option<Keeper>,
    frames: u64,
    duplicates: u64,
    unreadable: u64,
}

/// Run the monitor, writing lines to `out` as frames arrive.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (args, publish) = publish_flag(args)?;
    let (baud, args) = baud_flag(args)?;
    let detail = args.iter().any(|arg| arg == "--detail");
    let mut args: Vec<String> = args.into_iter().filter(|arg| arg != "--detail").collect();
    let mut pictures = None;
    if let Some(at) = args.iter().position(|arg| arg == "--pictures") {
        let folder = args.get(at + 1).ok_or(USAGE)?;
        pictures = Some(Keeper::new(folder.as_ref()));
        args.drain(at..at + 2);
    }
    let args = args.as_slice();
    let publisher = match publish {
        Some(addr) => Publisher::open(addr, out)?,
        None => Publisher::default(),
    };
    let mut monitor = Monitor {
        publisher,
        detail: detail.then(|| "KISS".into()),
        pictures,
        frames: 0,
        duplicates: 0,
        unreadable: 0,
    };
    match args {
        [file] if is_wav(file) => {
            let (rate, pcm) = read_wav(file)?;
            let mut heard = Heard::new(baud.unwrap_or(PacketSpeed::Vhf1200), monitor);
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
            let mut heard = Heard::new(baud.unwrap_or(PacketSpeed::Vhf1200), monitor);
            hear_args(&mut heard, rest, out).unwrap_or_else(|| Err(USAGE.into()))
        }
        // Only audio has a speed to choose.
        _ if baud.is_some() => Err(USAGE.into()),
        [file] if !file.starts_with("--") => {
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let mut rx = Receiver::new();
            monitor.emit_all(&mut rx, &bytes, 0, out)?;
            monitor.summary(&rx, out)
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
            listen(endpoint, seconds, &mut monitor, out)
        }
        _ => Err(USAGE.into()),
    }
}

fn is_wav(file: &str) -> bool {
    !file.starts_with("--") && file.to_ascii_lowercase().ends_with(".wav")
}

/// Take `--baud N` out of `args`: a speed, or the name of another kind.
fn baud_flag(args: &[String]) -> Result<(Option<PacketSpeed>, Vec<String>), String> {
    let mut args = args.to_vec();
    let Some(at) = args.iter().position(|a| a == "--baud") else {
        return Ok((None, args));
    };
    let speed = args
        .get(at + 1)
        .and_then(|baud| packet_speed(baud).or_else(|| packet_speed(&format!("packet-{baud}"))))
        .ok_or("--baud takes 300, 1200, 9600, 19200, fsk-1200, fsk-2400, fsk-4800, bpsk-1200 or bpsk-2400")?;
    args.drain(at..at + 2);
    Ok((Some(speed), args))
}

/// Packet audio on its way to the monitor's output.
struct Heard {
    demodulator: PacketDemodulator,
    rx: Receiver,
    monitor: Monitor,
    /// Milliseconds to use in place of the time of day.
    clock: Option<i64>,
}

impl Heard {
    fn new(speed: PacketSpeed, mut monitor: Monitor) -> Self {
        if let Some(detail) = &mut monitor.detail {
            *detail = match speed {
                PacketSpeed::Hf300 | PacketSpeed::Vhf1200 => {
                    format!("{} baud AFSK", speed.baud())
                }
                PacketSpeed::Bpsk1200 | PacketSpeed::Bpsk2400 => {
                    format!("{} baud BPSK", speed.baud())
                }
                _ => format!("{} baud FSK", speed.baud()),
            };
        }
        Self {
            demodulator: PacketDemodulator::new(speed),
            rx: Receiver::new(),
            monitor,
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
        if self.demodulator.take_foreign() {
            let baud = self.demodulator.speed().baud();
            writeln!(
                out,
                "data at {baud} baud, but no packet could be read in it: telemetry of another kind, or too weak"
            )
            .map_err(io_err)?;
        }
        let now = self.clock.unwrap_or_else(now_ms);
        for frame in frames {
            let result = self.rx.frame(0, &frame, now);
            self.monitor.emit(result, now, out)?;
        }
        out.flush().map_err(io_err)
    }

    fn reset(&mut self, _: &mut dyn Write) -> Result<(), String> {
        self.demodulator.reset();
        Ok(())
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.monitor.summary(&self.rx, out)
    }
}

fn listen(
    endpoint: TncEndpoint,
    seconds: Option<u64>,
    monitor: &mut Monitor,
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
    let mut buf = [0u8; 4096];
    while deadline.is_none_or(|d| Instant::now() < d) {
        match stream.read(&mut buf) {
            Ok(0) => {
                writeln!(out, "the TNC closed the connection").map_err(io_err)?;
                break;
            }
            Ok(n) => monitor.emit_all(&mut rx, &buf[..n], now_ms(), out)?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("KISS TNC at {addr}: {e}")),
        }
    }
    monitor.summary(&rx, out)
}

impl Monitor {
    fn emit_all(
        &mut self,
        rx: &mut Receiver,
        bytes: &[u8],
        now: i64,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        for result in rx.push(bytes, now) {
            self.emit(result, now, out)?;
        }
        Ok(())
    }

    /// Print what was heard at `now`, which is zero or less when nobody knows
    /// the time of day.
    fn emit(
        &mut self,
        result: Result<Report, Unreadable>,
        now: i64,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let (line, octets) = match result {
            Ok(report) => {
                self.frames += 1;
                if report.duplicate {
                    self.duplicates += 1;
                }
                self.publisher.report(&report);
                (describe(&report), report.octets)
            }
            Err(Unreadable {
                port,
                error,
                octets,
            }) => {
                self.unreadable += 1;
                (format!("port {port}: unreadable frame: {error}"), octets)
            }
        };
        writeln!(out, "{line}").map_err(io_err)?;
        if let Some(pictures) = &mut self.pictures {
            pictures.add(&octets, now, out)?;
        }
        let Some(how) = &self.detail else {
            return Ok(());
        };
        let when = if now > 0 {
            utc(now)
        } else {
            "time not known".into()
        };
        write!(out, "    {when}, {how}, {} bytes:", octets.len()).map_err(io_err)?;
        for octet in octets {
            write!(out, " {octet:02x}").map_err(io_err)?;
        }
        writeln!(out).map_err(io_err)
    }

    fn summary(&mut self, rx: &Receiver, out: &mut dyn Write) -> Result<(), String> {
        writeln!(
            out,
            "frames {}, duplicates {}, unreadable {}, dropped {}",
            self.frames,
            self.duplicates,
            self.unreadable,
            rx.dropped()
        )
        .map_err(io_err)?;
        let unconfirmed = self.publisher.settle();
        let publisher = &self.publisher;
        if publisher.sent > 0 || publisher.session.is_some() {
            writeln!(out, "published {} map observations", publisher.sent).map_err(io_err)?;
        }
        if let Some(why) = unconfirmed {
            writeln!(out, "{why}").map_err(io_err)?;
        }
        Ok(())
    }
}

/// `ms` after the start of 1970 as a date and time.
pub(crate) fn utc(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let (mut days, of_day) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let mut year = 1970;
    while days >= 365 + i64::from(leap(year)) {
        days -= 365 + i64::from(leap(year));
        year += 1;
    }
    let february = 28 + i64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (of_day / 3600, of_day / 60 % 60, of_day % 60);
    format!(
        "{year}-{month:02}-{:02} {hour:02}:{minute:02}:{second:02} UTC",
        days + 1
    )
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn io_err(e: io::Error) -> String {
    e.to_string()
}

#[cfg(test)]
mod tests {
    use super::utc;

    #[test]
    fn times_are_utc_dates() {
        for (seconds, want) in [
            (0, "1970-01-01 00:00:00 UTC"),
            (951_782_400, "2000-02-29 00:00:00 UTC"),
            (1_709_251_199, "2024-02-29 23:59:59 UTC"),
            (1_767_225_599, "2025-12-31 23:59:59 UTC"),
            (1_767_225_600, "2026-01-01 00:00:00 UTC"),
        ] {
            assert_eq!(utc(seconds * 1000 + 999), want);
        }
    }
}
