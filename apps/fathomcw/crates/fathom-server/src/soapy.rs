//! Receivers on this computer that SoapySDR has a driver for.
//!
//! Only the receiving side of a device is ever named here, also when it could
//! transmit: every call takes [`RX`].

use std::time::{Duration, Instant};

use fathom_stream::{Block, Payload};
use num_complex::Complex;
use soapysdr::{Args, Device, Direction, ErrorCode, RxStream};

use crate::iq_stream::{receiver_center, receiver_rate, ReceiverSpec};

const RX: Direction = Direction::Rx;

/// How far from what was asked a driver may set the rate or the frequency.
const NEAR_HZ: f64 = 100.0;

/// A receiver that gives nothing for this long is gone.
const SILENT: Duration = Duration::from_secs(3);

/// Samples thrown away after the start, in seconds, while the tuner settles.
const SETTLE_S: f64 = 0.15;

/// A component from here up counts as clipped. Drivers scale full scale to a
/// little less than 1.
const FULL: f32 = 0.99;

/// One receiver, on its band until it is dropped.
pub struct Receiver {
    // Closed before the device is.
    stream: RxStream<Complex<f32>>,
    device: Device,
    rate: u32,
    center_hz: f64,
    samples: Vec<Complex<f32>>,
    /// Samples still to throw away.
    settle: usize,
    epoch: u64,
    sent: u64,
    /// Samples were lost since the last block.
    lost: bool,
}

fn told(err: impl std::fmt::Display) -> String {
    format!("SoapySDR: {err}")
}

/// Every receiver that `wanted` fits, and what names it. Sound cards are left
/// out, since the listener reads them itself.
fn found(wanted: &str) -> Result<Vec<(String, Args)>, String> {
    let all = soapysdr::enumerate(wanted).map_err(told)?;
    let named = |args: Args| {
        // The serial number finds it again on another USB port.
        let part = |key: &str| args.get(key).map(|value| format!("{key}={value}"));
        let parts: Vec<String> = ["driver", "serial"].into_iter().filter_map(part).collect();
        (format!("soapy://{}", parts.join(",")), args)
    };
    Ok(all
        .into_iter()
        .filter(|args| args.get("driver") != Some("audio"))
        .map(named)
        .collect())
}

/// Lines for `fathom receivers`.
pub fn list() -> Result<Vec<String>, String> {
    let line = |(name, args): (String, Args)| {
        format!("{name} | {}", args.get("label").unwrap_or("no label"))
    };
    Ok(found("")?.into_iter().map(line).collect())
}

fn one(wanted: &str) -> Result<Args, String> {
    let mut all = found(wanted)?;
    match all.len() {
        0 => Err(
            "no such receiver is found. Is it plugged in, is its driver installed, and is no \
             other program using it?"
                .into(),
        ),
        1 => Ok(all.remove(0).1),
        _ => {
            let names: Vec<_> = all.into_iter().map(|(name, _)| name).collect();
            Err(format!("choose one of {}", names.join(" ")))
        }
    }
}

impl Receiver {
    /// Open the receiver and tune it for a band, its centre and width in kHz.
    pub fn open(spec: &ReceiverSpec, slice_khz: (f64, f64)) -> Result<Self, String> {
        let device = Device::new(one(&spec.wanted)?).map_err(told)?;
        if device.num_channels(RX).map_err(told)? == 0 {
            return Err("this device cannot receive".into());
        }
        if let Some(antenna) = &spec.antenna {
            let has = device.antennas(RX, 0).map_err(told)?;
            if !has.contains(antenna) {
                return Err(format!("antenna is one of: {}", has.join(", ")));
            }
            device.set_antenna(RX, 0, antenna.as_str()).map_err(told)?;
        }

        let (band_hz, width_hz) = (slice_khz.0 * 1000.0, slice_khz.1 * 1000.0);
        let rate = match spec.rate {
            Some(rate) => rate,
            None => {
                let ranges = device.get_sample_rate_range(RX, 0).map_err(told)?;
                let ranges: Vec<_> = ranges.iter().map(|r| (r.minimum, r.maximum)).collect();
                receiver_rate(&ranges, width_hz)
                    .ok_or("the receiver has no rate that suits this band. Choose one with rate=")?
            }
        };
        device
            .set_sample_rate(RX, 0, f64::from(rate))
            .map_err(told)?;
        let got = device.sample_rate(RX, 0).map_err(told)?;
        if (got - f64::from(rate)).abs() > NEAR_HZ {
            return Err(format!("the receiver runs at {got} samples a second"));
        }
        if let Some(ppm) = spec.ppm {
            let parts = device.list_frequencies(RX, 0).map_err(told)?;
            if !parts.iter().any(|part| part == "CORR") {
                return Err("this receiver has no ppm".into());
            }
            device
                .set_component_frequency(RX, 0, "CORR", ppm, ())
                .map_err(told)?;
        }

        let center_hz = receiver_center(band_hz, width_hz, f64::from(rate));
        device.set_frequency(RX, 0, center_hz, ()).map_err(told)?;
        let got = device.frequency(RX, 0).map_err(told)?;
        if (got - center_hz).abs() > NEAR_HZ {
            return Err(format!("the receiver tuned to {got} Hz"));
        }
        if let Some(db) = spec.gain_db {
            let range = device.gain_range(RX, 0).map_err(told)?;
            if !(range.minimum..=range.maximum).contains(&db) {
                let (low, high) = (range.minimum, range.maximum);
                return Err(format!("gain is from {low} to {high}"));
            }
        }
        // One that cannot set it itself stays at what its driver chose.
        if device.has_gain_mode(RX, 0).map_err(told)? {
            let itself = spec.gain_db.is_none();
            device.set_gain_mode(RX, 0, itself).map_err(told)?;
        }
        if let Some(db) = spec.gain_db {
            device.set_gain(RX, 0, db).map_err(told)?;
        }

        let mut stream = device.rx_stream(&[0]).map_err(told)?;
        stream.activate(None).map_err(told)?;
        Ok(Self {
            stream,
            device,
            rate,
            center_hz: got,
            // A twentieth of a second.
            samples: vec![Complex::default(); (rate / 20).max(1) as usize],
            settle: (f64::from(rate) * SETTLE_S) as usize,
            epoch: 0,
            sent: 0,
            lost: false,
        })
    }

    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// What it is, to tell the operator.
    #[must_use]
    pub fn about(&self) -> String {
        let name = self.device.hardware_key();
        format!(
            "{} at {} samples a second, tuned to {:.1} kHz",
            name.unwrap_or_else(|_| "a receiver".into()),
            self.rate,
            self.center_hz / 1000.0
        )
    }

    /// Samples at the start of `samples`, or 0 after a loss.
    fn read(&mut self) -> Result<usize, String> {
        let began = Instant::now();
        loop {
            match self.stream.read(&mut [&mut self.samples[..]], 100_000) {
                Ok(0) => {}
                Ok(count) => return Ok(count),
                Err(err) => match err.code {
                    ErrorCode::Overflow | ErrorCode::Corruption => return Ok(0),
                    ErrorCode::Timeout => {}
                    _ => return Err(told(err)),
                },
            }
            if began.elapsed() >= SILENT {
                return Err("the receiver gives no samples".into());
            }
            // Some drivers come back before the time is over.
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The next samples, or why there are no more.
    pub fn next_block(&mut self) -> Result<Block, String> {
        let (from, count) = loop {
            let count = self.read()?;
            if count == 0 {
                self.lost = true;
                continue;
            }
            let from = self.settle.min(count);
            self.settle -= from;
            if from < count {
                break (from, count);
            }
        };
        // The driver does not say how many were lost.
        let discontinuity = std::mem::take(&mut self.lost) && self.sent > 0;
        self.epoch += u64::from(discontinuity);
        let samples = &self.samples[from..count];
        let start_sample = self.sent;
        self.sent += samples.len() as u64;
        Ok(Block {
            epoch: self.epoch,
            start_sample,
            center_hz: Some(self.center_hz),
            utc_ns: None,
            gain_db: None,
            clipped: samples
                .iter()
                .filter(|s| s.re.abs() >= FULL || s.im.abs() >= FULL)
                .count() as _,
            discontinuity,
            payload: Payload::Iq,
            values: samples.iter().flat_map(|s| [s.re, s.im]).collect(),
        })
    }
}
