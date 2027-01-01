//! Receivers that this listener tunes itself: a KiwiSDR over the network, and
//! those on this computer that SoapySDR has a driver for. The foundation has
//! the code that reads them, and it can only receive.

use std::time::{Duration, Instant};

use fathom_receivers::kiwi::Visitor;
use fathom_receivers::{Iq, KiwiSource, LiveRead, LiveSource};
use fathom_stream::{Block, Payload};

use crate::iq_stream::KiwiSpec;

/// A receiver that gives nothing for this long is gone.
const SILENT: Duration = Duration::from_secs(3);

/// Samples thrown away after the start, in seconds, while the tuner settles.
const SETTLE_S: f64 = 0.15;

/// A component from here up counts as clipped. Drivers scale full scale to a
/// little less than 1.
const FULL: f32 = 0.99;

/// What this listener is called in a KiwiSDR's list of listeners.
const VISITOR: Visitor<'_> = Visitor {
    name: "FathomCW",
    password_in: "FATHOM_KIWI_PASSWORD",
};

/// One receiver, on its band until it is dropped.
pub struct Receiver {
    source: Box<dyn LiveSource>,
    name: String,
    samples: Vec<Iq>,
    /// Samples still to throw away.
    settle: usize,
    epoch: u64,
    sent: u64,
    /// Samples were lost since the last block.
    lost: bool,
}

impl Receiver {
    fn new(source: Box<dyn LiveSource>, name: String) -> Self {
        let rate = source.sample_rate();
        Self {
            // A twentieth of a second.
            samples: vec![[0.0; 2]; (rate / 20.0).max(1.0) as usize],
            settle: (rate * SETTLE_S) as usize,
            source,
            name,
            epoch: 0,
            sent: 0,
            lost: false,
        }
    }

    /// Connect to a KiwiSDR and listen around `khz`.
    pub fn kiwi(spec: &KiwiSpec, khz: f64) -> Result<Self, String> {
        let mut source = KiwiSource::open(&spec.addr, &VISITOR)?;
        source.start(khz * 1000.0, spec.gain_db)?;
        let [name, ..] = source.about();
        Ok(Self::new(Box::new(source), name))
    }

    /// Open a receiver through SoapySDR for a band, its centre and width in
    /// kHz.
    #[cfg(feature = "soapy")]
    pub fn soapy(
        spec: &crate::iq_stream::ReceiverSpec,
        slice_khz: (f64, f64),
    ) -> Result<Self, String> {
        use crate::iq_stream::{receiver_center, receiver_rate};
        use fathom_receivers::soapy::{SoapyDevice, SoapySetup};

        let device = SoapyDevice::open(&spec.wanted)?;
        let (band_hz, width_hz) = (slice_khz.0 * 1000.0, slice_khz.1 * 1000.0);
        let rate = match spec.rate {
            Some(rate) => rate,
            None => receiver_rate(&device.rates()?, width_hz)
                .ok_or("the receiver has no rate that suits this band. Choose one with rate=")?,
        };
        let rate = f64::from(rate);
        let source = device.start(&SoapySetup {
            center_hz: receiver_center(band_hz, width_hz, rate),
            sample_rate: rate,
            gain_db: spec.gain_db,
            ppm: spec.ppm,
            antenna: spec.antenna.clone(),
            bias_tee: false,
        })?;
        let name = source.name();
        Ok(Self::new(Box::new(source), name))
    }

    #[must_use]
    pub fn rate(&self) -> u32 {
        self.source.sample_rate() as u32
    }

    /// What it is, to tell the operator.
    #[must_use]
    pub fn about(&self) -> String {
        format!(
            "{} at {} samples a second, tuned to {:.1} kHz",
            self.name,
            self.rate(),
            self.source.center_hz() / 1000.0
        )
    }

    /// Samples at the start of `samples`, or 0 after a loss.
    fn read(&mut self) -> Result<usize, String> {
        let began = Instant::now();
        loop {
            let wait = Duration::from_millis(100);
            match self.source.read(&mut self.samples, wait)? {
                LiveRead::Samples(0) | LiveRead::Nothing => {}
                LiveRead::Samples(count) => return Ok(count),
                LiveRead::Lost => return Ok(0),
            }
            if began.elapsed() >= SILENT {
                return Err("the receiver gives no samples".into());
            }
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
        // Nobody says how many were lost.
        let discontinuity = std::mem::take(&mut self.lost) && self.sent > 0;
        self.epoch += u64::from(discontinuity);
        let samples = &self.samples[from..count];
        let start_sample = self.sent;
        self.sent += samples.len() as u64;
        let clipped = samples
            .iter()
            .filter(|s| s.iter().any(|x| x.abs() >= FULL))
            .count();
        // A KiwiSDR says that it is overloaded, where no sample shows it.
        let told = usize::from(self.source.overloaded());
        Ok(Block {
            epoch: self.epoch,
            start_sample,
            center_hz: Some(self.source.center_hz()),
            utc_ns: None,
            gain_db: self.source.gain_db().map(|db| db as f32),
            clipped: clipped.max(told) as _,
            discontinuity,
            payload: Payload::Iq,
            values: samples.iter().flatten().copied().collect(),
        })
    }
}

/// Lines for `fathom receivers`.
#[cfg(feature = "soapy")]
pub fn list() -> Result<Vec<String>, String> {
    let all = fathom_receivers::soapy::list()?;
    let line = |(name, label)| format!("soapy://{name} | {label}");
    Ok(all.into_iter().map(line).collect())
}
