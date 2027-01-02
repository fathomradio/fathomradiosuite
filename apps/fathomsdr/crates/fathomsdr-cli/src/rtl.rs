//! An RTL-SDR behind `rtl_tcp`, the small server that comes with its driver.
//!
//! The server sends 12 bytes about the tuner and then raw samples, 8 bits
//! each for I and Q. It takes commands of 5 bytes: a number and a 32-bit
//! value. It never answers one, so what it cannot do is checked here as far
//! as it can be known. Nothing in the protocol can transmit.
//!
//! The commands and the gains of each tuner follow `rtl_tcp.c` and
//! `librtlsdr.c` of rtl-sdr, <https://github.com/rtlsdrblog/rtl-sdr-blog>,
//! GPL-2.0-or-later:
//!
//! Copyright (C) 2012-2014 by Steve Markgraf <steve@steve-m.de>
//! Copyright (C) 2012-2013 by Hoernchen <la@tfc-server.de>
//! Copyright (C) 2012 by Dimitri Stolnikov <horiz0n@gmx.net>

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use fathomsdr_core::{decode, Datatype, Iq, LiveRead, LiveSource, Native};

use fathom_receivers::Supply;

/// Where `rtl_tcp` listens unless told otherwise.
pub const USUAL: &str = "127.0.0.1:1234";

/// What the converter's resampler can do, in words.
const RATES: &str = "an RTL-SDR takes --rate-in from 225001 to 300000 or from 900001 to 3200000";

const CONNECT: Duration = Duration::from_secs(5);
/// The server hands on this many samples at once, a USB transfer of its driver.
const TRANSFER: usize = 131_072;

const FREQUENCY: u8 = 0x01;
const SAMPLE_RATE: u8 = 0x02;
const GAIN_BY_HAND: u8 = 0x03;
const GAIN: u8 = 0x04;
const CORRECTION: u8 = 0x05;
const DIGITAL_GAIN: u8 = 0x08;
const DIRECT_SAMPLING: u8 = 0x09;
const BIAS_TEE: u8 = 0x0e;

/// What the server calls a tuner, its highest frequency and its gains in
/// tenths of a dB.
struct Tuner {
    name: &'static str,
    highest_hz: f64,
    gains: &'static [i32],
}

const E4000: [i32; 14] = [
    -10, 15, 40, 65, 90, 115, 140, 165, 190, 215, 240, 290, 340, 420,
];
const FC0012: [i32; 5] = [-99, -40, 71, 179, 192];
const FC0013: [i32; 23] = [
    -99, -73, -65, -63, -60, -58, -54, 58, 61, 63, 65, 67, 68, 70, 71, 179, 181, 182, 184, 186,
    188, 191, 197,
];
const R82XX: [i32; 29] = [
    0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372,
    386, 402, 421, 434, 439, 445, 480, 496,
];

/// `count` is how many gains the server says there are. A server for another
/// receiver may borrow the name of a tuner and have gains of its own.
fn tuner(kind: u32, count: u32) -> Tuner {
    let (name, highest_hz, gains): (_, _, &'static [i32]) = match kind {
        1 => ("E4000", 2_200e6, &E4000),
        2 => ("FC0012", 948.6e6, &FC0012),
        3 => ("FC0013", 1_700e6, &FC0013),
        4 => ("FC2580", 924e6, &[]),
        5 => ("R820T", 1_766e6, &R82XX),
        6 => ("R828D", 1_766e6, &R82XX),
        _ => ("unknown", f64::from(u32::MAX), &[]),
    };
    let same = gains.len() == count as usize;
    Tuner {
        name,
        highest_hz,
        gains: if same { gains } else { &[] },
    }
}

/// Which input of the converter is read without the tuner, for shortwave on
/// receivers that are wired for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direct {
    I,
    Q,
}

pub struct RtlSetup {
    pub center_hz: f64,
    pub sample_rate: f64,
    /// None lets the tuner set it.
    pub gain_db: Option<f64>,
    /// How far the receiver's oscillator is off, parts per million.
    pub ppm: Option<i32>,
    pub direct: Option<Direct>,
    /// Put a voltage on the antenna socket while this runs.
    pub bias_tee: bool,
}

pub struct RtlSource {
    stream: TcpStream,
    tuner: Tuner,
    rate: f64,
    center_hz: f64,
    gain_db: Option<f64>,
    direct: bool,
    supply: Option<Supply>,
    bytes: Vec<u8>,
    /// Bytes at the start of `bytes` that are half a sample.
    held: usize,
}

impl RtlSource {
    /// Connect to the server at `addr`, `HOST:PORT`, and set the receiver up.
    pub fn open(addr: &str, setup: &RtlSetup) -> Result<Self, String> {
        let rate = setup.sample_rate;
        // What the converter's resampler can do. The server says nothing when
        // it refuses, and goes on at another rate.
        if !((225_001.0..=300_000.0).contains(&rate) || (900_001.0..=3_200_000.0).contains(&rate)) {
            return Err(RATES.into());
        }
        let (stream, tuner) = greeted(addr)?;
        let failed = |err: std::io::Error| format!("rtl_tcp at {addr}: {err}");
        let mut source = Self {
            stream,
            tuner,
            rate,
            center_hz: setup.center_hz,
            gain_db: None,
            direct: setup.direct.is_some(),
            supply: None,
            bytes: Vec::new(),
            held: 0,
        };
        // Another program may have left any of these set.
        source.send(SAMPLE_RATE, rate as u32)?;
        source.send(DIGITAL_GAIN, 0)?;
        source.send(
            DIRECT_SAMPLING,
            match setup.direct {
                None => 0,
                Some(Direct::I) => 1,
                Some(Direct::Q) => 2,
            },
        )?;
        // Left alone unless asked for, as rtl_tcp has an option for it too.
        if let Some(ppm) = setup.ppm {
            source.send(CORRECTION, ppm as u32)?;
        }
        source.tune(setup.center_hz)?;
        source.set_gain(setup.gain_db)?;
        if setup.bias_tee {
            let stream = source.stream.try_clone().map_err(failed)?;
            source.supply = Some(Supply::until_dropped(move || supply_off(&stream))?);
            source.send(BIAS_TEE, 1)?;
        }
        Ok(source)
    }

    /// The tuner, to tell the operator.
    pub fn tuner(&self) -> &'static str {
        self.tuner.name
    }

    fn send(&mut self, number: u8, value: u32) -> Result<(), String> {
        self.stream
            .write_all(&command(number, value))
            .map_err(|err| format!("rtl_tcp: {err}"))
    }
}

/// Connect to the server and hear about its tuner.
fn greeted(addr: &str) -> Result<(TcpStream, Tuner), String> {
    let stream = connect(addr)?;
    let failed = |err: std::io::Error| format!("rtl_tcp at {addr}: {err}");
    stream.set_nodelay(true).map_err(failed)?;
    stream.set_write_timeout(Some(CONNECT)).map_err(failed)?;
    stream.set_read_timeout(Some(CONNECT)).map_err(failed)?;
    let mut about = [0; 12];
    (&stream)
        .read_exact(&mut about)
        .map_err(|err| match err.kind() {
            ErrorKind::WouldBlock | ErrorKind::TimedOut => format!(
                "rtl_tcp at {addr} does not answer. It serves one program at a time: is \
                 another one using it?"
            ),
            _ => failed(err),
        })?;
    if about[..4] != *b"RTL0" {
        return Err(format!("what answers at {addr} is not rtl_tcp"));
    }
    let word = |at: usize| u32::from_be_bytes(std::array::from_fn(|n| about[at + n]));
    Ok((stream, tuner(word(4), word(8))))
}

/// Lines about the receiver behind the server at `addr`. Nothing is changed
/// there.
pub fn about(addr: &str) -> Result<Vec<String>, String> {
    let (_, tuner) = greeted(addr)?;
    let gains = match tuner.gains {
        [low, .., high] => format!(
            "gain {} to {} dB in {} steps, or automatic",
            f64::from(*low) / 10.0,
            f64::from(*high) / 10.0,
            tuner.gains.len()
        ),
        _ => "gain as its driver has it, or automatic".into(),
    };
    Ok(vec![
        format!("RTL-SDR | {} tuner | rtl_tcp tells no firmware", tuner.name),
        format!("tunes up to {} Hz", tuner.highest_hz),
        RATES.into(),
        gains,
        "--bias-tee on is passed on. Not every receiver has it".into(),
    ])
}

fn connect(addr: &str) -> Result<TcpStream, String> {
    let all = addr
        .to_socket_addrs()
        .map_err(|err| format!("{addr}: {err}. Write live:rtl=HOST:PORT"))?;
    let mut why = "no such address".to_owned();
    for one in all {
        match TcpStream::connect_timeout(&one, CONNECT) {
            Ok(stream) => return Ok(stream),
            Err(err) => why = err.to_string(),
        }
    }
    Err(format!(
        "no rtl_tcp at {addr}: {why}. Start rtl_tcp first, on the computer with the receiver"
    ))
}

/// Take the voltage off. The connection stays open, or the thread that reads
/// it would take that for a fault.
fn supply_off(mut stream: &TcpStream) {
    if stream.write_all(&command(BIAS_TEE, 0)).is_err() {
        return;
    }
    // A connection closed with samples unread is cut, and the command would
    // be lost with it. So the samples are read until the server has had time
    // to take it.
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let until = Instant::now() + Duration::from_millis(300);
    let mut waste = vec![0; 1 << 16];
    while Instant::now() < until {
        match stream.read(&mut waste) {
            Ok(0) => break,
            Err(err) if !matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                break;
            }
            _ => {}
        }
    }
}

fn command(number: u8, value: u32) -> [u8; 5] {
    let [a, b, c, d] = value.to_be_bytes();
    [number, a, b, c, d]
}

impl Drop for RtlSource {
    fn drop(&mut self) {
        // While there is still a connection.
        self.supply = None;
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl LiveSource for RtlSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_hz(&self) -> f64 {
        self.center_hz
    }

    fn gain_db(&self) -> Option<f64> {
        self.gain_db
    }

    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String> {
        let until = Instant::now() + timeout;
        self.bytes.resize(buf.len() * 2, 0);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(LiveRead::Nothing);
            }
            self.stream
                .set_read_timeout(Some(left))
                .map_err(|err| format!("rtl_tcp: {err}"))?;
            match self.stream.read(&mut self.bytes[self.held..]) {
                Ok(0) => {
                    return Err("rtl_tcp ended the connection. Is the receiver plugged in?".into());
                }
                Ok(got) => {
                    let have = self.held + got;
                    self.held = have % 2;
                    let samples = have / 2;
                    if samples == 0 {
                        continue;
                    }
                    let (decoded, _) = decode(Datatype::Cu8, &self.bytes[..samples * 2]);
                    buf[..samples].copy_from_slice(&decoded);
                    self.bytes[0] = self.bytes[have - 1];
                    return Ok(LiveRead::Samples(samples));
                }
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Err(err) => return Err(format!("rtl_tcp: {err}")),
            }
        }
    }

    fn at_once(&self) -> usize {
        TRANSFER
    }

    fn tune(&mut self, center_hz: f64) -> Result<(), String> {
        let highest = if self.direct {
            // The converter's clock. It hears nothing above.
            28.8e6
        } else {
            self.tuner.highest_hz
        };
        let whole = center_hz.round();
        if !(1.0..=highest).contains(&whole) {
            return Err(format!(
                "this receiver tunes up to {highest} Hz{}",
                if self.direct { " with --direct" } else { "" }
            ));
        }
        self.send(FREQUENCY, whole as u32)?;
        self.center_hz = whole;
        Ok(())
    }

    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String> {
        let Some(db) = gain_db else {
            self.send(GAIN_BY_HAND, 0)?;
            self.gain_db = None;
            return Ok(());
        };
        if self.direct {
            return Err("--gain is for the tuner, which --direct goes around".into());
        }
        let wanted = db * 10.0;
        let off = |step: i32| (f64::from(step) - wanted).abs();
        let nearest = self.tuner.gains.iter().copied();
        let tenths = nearest
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .unwrap_or(wanted.round() as i32);
        self.send(GAIN_BY_HAND, 1)?;
        self.send(GAIN, tenths as u32)?;
        self.gain_db = Some(f64::from(tenths) / 10.0);
        Ok(())
    }

    fn native(&self) -> Native {
        Native::U8
    }
}
