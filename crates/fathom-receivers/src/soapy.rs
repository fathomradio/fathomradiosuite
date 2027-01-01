//! Receivers that [SoapySDR](https://github.com/pothosware/SoapySDR) has a
//! driver for, such as RTL-SDR, Airspy, HackRF and SDRplay.
//!
//! Only the receiving side of a device is ever named here, also when it could
//! transmit: every call takes [`RX`].

use std::time::{Duration, Instant};

use num_complex::Complex;
use soapysdr::{Args, Device, Direction, ErrorCode, Format, Range, RxStream};

use crate::supply::Supply;
use crate::{Iq, LiveRead, LiveSource, Native};

const RX: Direction = Direction::Rx;
/// How far from what was asked a driver may set the rate or the frequency.
const NEAR_HZ: f64 = 100.0;
/// What drivers call the voltage on the antenna socket: those of RTL-SDR and
/// Airspy, of HackRF, whose one socket is meant although its name has the
/// other direction, of SDRplay and of bladeRF. Each is "true" or "false".
const VOLTAGE: [&str; 4] = ["biastee", "bias_tx", "biasT_ctrl", "biastee_rx"];

pub struct SoapySetup {
    pub center_hz: f64,
    pub sample_rate: f64,
    /// None lets the receiver set it, if it can.
    pub gain_db: Option<f64>,
    /// How far the receiver's oscillator is off, parts per million.
    pub ppm: Option<f64>,
    pub antenna: Option<String>,
    /// Put a voltage on the antenna socket while this runs.
    pub bias_tee: bool,
}

/// Samples as the receiver has them, so that a recording is exact and
/// clipping can be seen.
enum Stream {
    Small(RxStream<Complex<i8>>, Vec<Complex<i8>>),
    /// And the value of full scale.
    Whole(RxStream<Complex<i16>>, Vec<Complex<i16>>, f32),
    Float(RxStream<Complex<f32>>, Vec<Complex<f32>>),
}

pub struct SoapySource {
    // Switched off first, and the stream closed before the device is.
    _supply: Option<Supply>,
    stream: Stream,
    device: Device,
    rate: f64,
    center_hz: f64,
    gain_db: Option<f64>,
    at_once: usize,
    /// A change that was taken back has disturbed what is received.
    disturbed: bool,
}

fn told(err: impl std::fmt::Display) -> String {
    format!("SoapySDR: {err}")
}

/// Every receiver found that `wanted` fits, with what names it. Sound cards
/// are left out, since the apps read those themselves.
fn found(wanted: &str) -> Result<Vec<(String, Args)>, String> {
    let all = soapysdr::enumerate(wanted).map_err(told)?;
    Ok(all
        .into_iter()
        .filter(|args| args.get("driver") != Some("audio"))
        .map(|args| (name(&args), args))
        .collect())
}

/// The driver and the serial number find a receiver again on another USB
/// port. What else a driver tells may change from day to day.
fn name(args: &Args) -> String {
    let part = |key: &str| args.get(key).map(|value| format!("{key}={value}"));
    let parts: Vec<String> = ["driver", "serial"].into_iter().filter_map(part).collect();
    parts.join(",")
}

/// Every receiver: what chooses it, and what its driver calls it.
///
/// # Errors
///
/// SoapySDR cannot look.
pub fn list() -> Result<Vec<(String, String)>, String> {
    let line = |(name, args): (String, Args)| {
        let label = args.get("label").unwrap_or("no label").to_owned();
        (name, label)
    };
    Ok(found("")?.into_iter().map(line).collect())
}

/// `ranges` in words, or None when `value` is in one of them. A driver that
/// tells none is asked as it is.
fn outside(value: f64, ranges: &[Range]) -> Option<String> {
    let within = |r: &Range| (r.minimum - 0.5..=r.maximum + 0.5).contains(&value);
    if ranges.is_empty() || ranges.iter().any(within) {
        return None;
    }
    Some(words(ranges))
}

/// The one receiver that `wanted` fits, such as `driver=airspy`, and what
/// names it. It may be empty when there is only one.
fn one(wanted: &str) -> Result<(String, Args), String> {
    let mut all = found(wanted)?;
    match all.len() {
        0 => Err(
            "SoapySDR finds no such receiver. Is it plugged in, is its driver installed, and is \
             no other program using it?"
                .into(),
        ),
        1 => Ok(all.remove(0)),
        _ => {
            let names: Vec<_> = all.into_iter().map(|(name, _)| name).collect();
            Err(format!("choose one of {}", names.join(" ")))
        }
    }
}

/// Its model, and its firmware when the driver tells.
fn model(device: &Device) -> String {
    let mut name = device.hardware_key().unwrap_or_else(|_| "receiver".into());
    let about = device.hardware_info().unwrap_or_default();
    for (key, value) in &about {
        let key = key.to_ascii_lowercase();
        let is = ["fw", "firmware"].iter().any(|part| key.contains(part));
        if (is || key == "version") && !value.is_empty() {
            name += &format!(" | firmware {value}");
        }
    }
    name
}

/// What the driver calls the voltage on the antenna socket, if it has one.
fn voltage(device: &Device) -> Option<&'static str> {
    VOLTAGE.into_iter().find(|key| {
        let now = device.read_setting(*key);
        now.is_ok_and(|now| now == "true" || now == "false")
    })
}

fn words(ranges: &[Range]) -> String {
    let words = ranges.iter().map(|r| {
        if r.minimum == r.maximum {
            r.minimum.to_string()
        } else {
            format!("{} to {}", r.minimum, r.maximum)
        }
    });
    words.collect::<Vec<_>>().join(", ")
}

/// What a receiver is. To ask changes nothing in it.
pub struct About {
    pub model: String,
    /// What it tunes, Hz, as its driver says.
    pub tunes: String,
    /// Samples a second.
    pub rates: String,
    /// dB.
    pub gain: String,
    pub sets_gain_itself: bool,
    pub antennas: Vec<String>,
    /// It can put a voltage on its antenna socket.
    pub supplies: bool,
}

/// A receiver that was opened and not started.
pub struct SoapyDevice {
    device: Device,
    /// What chooses it again.
    pub name: String,
}

impl SoapyDevice {
    /// Open the one that `wanted` fits, such as `driver=airspy`. It may be
    /// empty when there is only one.
    ///
    /// # Errors
    ///
    /// There is none or more than one, or it cannot be opened.
    pub fn open(wanted: &str) -> Result<Self, String> {
        let (name, args) = one(wanted)?;
        let device = Device::new(args).map_err(told)?;
        if device.num_channels(RX).map_err(told)? == 0 {
            return Err("this device cannot receive".into());
        }
        Ok(Self { device, name })
    }

    /// # Errors
    ///
    /// The driver does not answer.
    pub fn about(&self) -> Result<About, String> {
        let device = &self.device;
        Ok(About {
            model: model(device),
            tunes: words(&device.frequency_range(RX, 0).map_err(told)?),
            rates: words(&device.get_sample_rate_range(RX, 0).map_err(told)?),
            gain: words(&[device.gain_range(RX, 0).map_err(told)?]),
            sets_gain_itself: device.has_gain_mode(RX, 0).map_err(told)?,
            antennas: device.antennas(RX, 0).map_err(told)?,
            supplies: voltage(device).is_some(),
        })
    }

    /// The lowest and highest of each range of rates, samples a second.
    ///
    /// # Errors
    ///
    /// The driver does not answer.
    pub fn rates(&self) -> Result<Vec<(f64, f64)>, String> {
        let ranges = self.device.get_sample_rate_range(RX, 0).map_err(told)?;
        Ok(ranges.iter().map(|r| (r.minimum, r.maximum)).collect())
    }

    /// # Errors
    ///
    /// The receiver cannot do what is asked.
    pub fn start(self, setup: &SoapySetup) -> Result<SoapySource, String> {
        let device = self.device;
        if let Some(antenna) = &setup.antenna {
            let has = device.antennas(RX, 0).map_err(told)?;
            if !has.contains(antenna) {
                return Err(format!("the antenna is one of: {}", has.join(", ")));
            }
            device.set_antenna(RX, 0, antenna.as_str()).map_err(told)?;
        }
        let rate = setup.sample_rate;
        let rates = device.get_sample_rate_range(RX, 0).map_err(told)?;
        if let Some(rates) = outside(rate, &rates) {
            return Err(format!("this receiver takes a rate of {rates}"));
        }
        device.set_sample_rate(RX, 0, rate).map_err(told)?;
        let got = device.sample_rate(RX, 0).map_err(told)?;
        if (got - rate).abs() > NEAR_HZ {
            return Err(format!("the receiver runs at {got} samples a second"));
        }
        if let Some(ppm) = setup.ppm {
            let parts = device.list_frequencies(RX, 0).map_err(told)?;
            if !parts.iter().any(|part| part == "CORR") {
                return Err("this receiver cannot correct its oscillator".into());
            }
            device
                .set_component_frequency(RX, 0, "CORR", ppm, ())
                .map_err(told)?;
        }
        let stream = SoapySource::stream(&device)?;
        let mut source = SoapySource {
            at_once: match &stream {
                Stream::Small(from, _) => from.mtu(),
                Stream::Whole(from, ..) => from.mtu(),
                Stream::Float(from, _) => from.mtu(),
            }
            .map_err(told)?,
            stream,
            _supply: None,
            disturbed: false,
            device,
            rate,
            center_hz: setup.center_hz,
            gain_db: None,
        };
        source.tune(setup.center_hz)?;
        source.set_gain(setup.gain_db)?;
        match &mut source.stream {
            Stream::Small(from, _) => from.activate(None),
            Stream::Whole(from, ..) => from.activate(None),
            Stream::Float(from, _) => from.activate(None),
        }
        .map_err(told)?;
        if setup.bias_tee {
            source.supply()?;
        }
        Ok(source)
    }
}

impl SoapySource {
    /// Put the voltage on. The stream runs by then, since starting it can
    /// take a voltage off again.
    fn supply(&mut self) -> Result<(), String> {
        const NONE: &str =
            "its driver has no switch for a voltage on this receiver's antenna socket";
        let key = voltage(&self.device).ok_or(NONE)?;
        let device = self.device.clone();
        self._supply = Some(Supply::until_dropped(move || {
            if device.write_setting(key, "false").is_err() {
                eprintln!("the voltage could not be switched off. Unplug the receiver");
            }
        })?);
        self.device.write_setting(key, "true").map_err(told)?;
        // One driver serves receivers with and without.
        let now = self.device.read_setting(key).map_err(told)?;
        (now == "true").then_some(()).ok_or(NONE.into())
    }

    /// The type the receiver has, so that nothing is lost, or else floats.
    fn stream(device: &Device) -> Result<Stream, String> {
        let (format, full) = device.native_stream_format(RX, 0).map_err(told)?;
        let native = match format {
            Format::CS8 => device
                .rx_stream(&[0])
                .map(|from| Stream::Small(from, Vec::new())),
            Format::CS16 if full >= 1.0 => {
                // Some say 32767, and mean all of the type.
                let full = if full >= 32_767.0 { 32_768.0 } else { full };
                device
                    .rx_stream(&[0])
                    .map(|from| Stream::Whole(from, Vec::new(), full as f32))
            }
            _ => return Self::floats(device),
        };
        // A driver that names no type is taken to have 16 bits.
        native.or_else(|_| Self::floats(device))
    }

    fn floats(device: &Device) -> Result<Stream, String> {
        let from = device.rx_stream(&[0]).map_err(told)?;
        Ok(Stream::Float(from, Vec::new()))
    }

    /// What is opened, to tell the operator.
    pub fn name(&self) -> String {
        model(&self.device)
    }
}

impl LiveSource for SoapySource {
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
        if std::mem::take(&mut self.disturbed) {
            return Ok(LiveRead::Lost);
        }
        let until = Instant::now() + timeout;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let us = left.as_micros() as i64;
            let got = match &mut self.stream {
                Stream::Small(from, kept) => {
                    kept.resize(buf.len(), Complex::default());
                    let got = from.read(&mut [&mut kept[..]], us);
                    for (to, s) in buf.iter_mut().zip(kept.iter()) {
                        *to = [f32::from(s.re) / 128.0, f32::from(s.im) / 128.0];
                    }
                    got
                }
                Stream::Whole(from, kept, full) => {
                    kept.resize(buf.len(), Complex::default());
                    let got = from.read(&mut [&mut kept[..]], us);
                    for (to, s) in buf.iter_mut().zip(kept.iter()) {
                        *to = [f32::from(s.re) / *full, f32::from(s.im) / *full];
                    }
                    got
                }
                Stream::Float(from, kept) => {
                    kept.resize(buf.len(), Complex::default());
                    let got = from.read(&mut [&mut kept[..]], us);
                    for (to, s) in buf.iter_mut().zip(kept.iter()) {
                        *to = [s.re, s.im];
                    }
                    got
                }
            };
            match got {
                Ok(0) => {}
                Ok(samples) => return Ok(LiveRead::Samples(samples)),
                Err(err) => match err.code {
                    ErrorCode::Overflow | ErrorCode::Corruption => return Ok(LiveRead::Lost),
                    ErrorCode::Timeout => {}
                    _ => return Err(told(err)),
                },
            }
            // Some drivers come back before the time is over.
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(LiveRead::Nothing);
            }
            std::thread::sleep(left.min(Duration::from_millis(1)));
        }
    }

    fn at_once(&self) -> usize {
        self.at_once
    }

    fn tune(&mut self, center_hz: f64) -> Result<(), String> {
        // Tried all the same: the driver of the RTL-SDR gives the range of
        // the tuner, and some of those receivers have a converter before it.
        let ranges = self.device.frequency_range(RX, 0).map_err(told)?;
        if let Some(ranges) = outside(center_hz, &ranges) {
            eprintln!("the driver gives {ranges} Hz as what this receiver tunes, so check");
        }
        let set = self.device.set_frequency(RX, 0, center_hz, ());
        set.map_err(told)?;
        let got = self.device.frequency(RX, 0).map_err(told)?;
        if (got - center_hz).abs() > NEAR_HZ {
            if self.device.set_frequency(RX, 0, self.center_hz, ()).is_ok() {
                self.disturbed = true;
            }
            return Err(format!("the receiver tuned to {got} Hz"));
        }
        self.center_hz = got;
        Ok(())
    }

    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String> {
        // First, so that a refusal changes nothing.
        if let Some(db) = gain_db {
            let range = self.device.gain_range(RX, 0).map_err(told)?;
            if let Some(range) = outside(db, &[range]) {
                return Err(format!("this receiver takes a gain of {range} dB"));
            }
        }
        let sets_itself = self.device.has_gain_mode(RX, 0).map_err(told)?;
        if sets_itself {
            let itself = gain_db.is_none();
            let set = self.device.set_gain_mode(RX, 0, itself);
            set.map_err(told)?;
        }
        if let Some(db) = gain_db {
            self.device.set_gain(RX, 0, db).map_err(told)?;
        }
        // One that cannot set it itself stays at what its driver chose.
        self.gain_db = if gain_db.is_none() && sets_itself {
            None
        } else {
            Some(self.device.gain(RX, 0).map_err(told)?)
        };
        Ok(())
    }

    fn native(&self) -> Native {
        match self.stream {
            Stream::Small(..) => Native::I8,
            Stream::Whole(..) => Native::I16,
            Stream::Float(..) => Native::F32,
        }
    }
}
