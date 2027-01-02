//! I/Q from another Fathom program on this computer, such as FathomSDR,
//! over the foundation's receive streams, from a network radio, or from a
//! receiver that this listener tunes.
//!
//! One listener can read several bands: each [`BandSpec`] names a stream
//! and, optionally, the slice of it to copy. Nothing
//! here can tune or key a radio.

use std::fmt;
use std::net::{SocketAddr, ToSocketAddrs};

use fathom_stream::{find_stream, is_stream_name, streams_dir, Block, Continuity, Step};

use crate::radio_iq::{is_private, RadioAddr, SCHEME};
use crate::rtl::IqDecimator;

/// The widest passband one decoder takes, in samples a second.
pub const MAX_BAND_RATE: u32 = 192_000;

/// The narrowest and default width of a slice, in kHz.
const SLICE_KHZ: f64 = 24.0;

/// What stands before the address of a dongle.
const DONGLE: &str = "rtl_tcp://";

/// Most bands one listener decodes.
pub const MAX_BANDS: usize = 8;

/// What stands before the arguments that choose a SoapySDR receiver.
const RECEIVER: &str = "soapy://";

/// A receiver on this computer that SoapySDR has a driver for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReceiverSpec {
    /// As it was written.
    text: String,
    /// What chooses it, such as `driver=airspy,serial=7`. Empty when there is
    /// only one.
    pub wanted: String,
    /// Samples a second. `None` takes the lowest that suits the band.
    pub rate: Option<u32>,
    /// `None` lets the receiver set it, if it can.
    pub gain_db: Option<f64>,
    pub ppm: Option<f64>,
    pub antenna: Option<String>,
}

impl ReceiverSpec {
    fn parse(text: &str) -> Result<Self, &'static str> {
        let mut spec = Self {
            text: text.to_owned(),
            ..Self::default()
        };
        let mut wanted = Vec::new();
        for part in text.split(',').filter(|part| !part.trim().is_empty()) {
            let (key, value) = part
                .split_once('=')
                .ok_or("write a receiver as soapy://driver=NAME,serial=NUMBER@7030")?;
            let number = |low: f64, high: f64| {
                let value: Option<f64> = value.trim().parse().ok();
                value.filter(|v| (low..=high).contains(v))
            };
            match key.trim() {
                "rate" => {
                    let rate = number(48_000.0, 20_000_000.0).filter(|rate| rate.fract() == 0.0);
                    spec.rate = Some(rate.ok_or("rate is from 48000 to 20000000")? as u32);
                }
                "gain" => {
                    spec.gain_db = Some(number(-100.0, 200.0).ok_or("gain is a number of dB")?);
                }
                "ppm" => {
                    spec.ppm = Some(number(-1_000.0, 1_000.0).ok_or("ppm is from -1000 to 1000")?);
                }
                "antenna" => spec.antenna = Some(value.trim().to_owned()),
                _ => wanted.push(part.trim()),
            }
        }
        spec.wanted = wanted.join(",");
        Ok(spec)
    }
}

/// What stands before the address of a KiwiSDR.
const KIWI: &str = "kiwi://";

/// How much of the band a KiwiSDR gives, in kHz. Some give more.
const KIWI_KHZ: f64 = 12.0;

/// A KiwiSDR, which is reached over the network.
#[derive(Clone, Debug, PartialEq)]
pub struct KiwiSpec {
    /// `HOST` or `HOST:PORT`.
    pub addr: String,
    /// `None` lets the receiver set it.
    pub gain_db: Option<f64>,
}

impl KiwiSpec {
    fn parse(text: &str) -> Result<Self, &'static str> {
        let (addr, rest) = text.split_once(',').unwrap_or((text, ""));
        if addr.is_empty() {
            return Err("write a KiwiSDR as kiwi://HOST@7030 or kiwi://HOST:PORT@7030");
        }
        let gain_db = match rest {
            "" => None,
            _ => {
                let db = rest.strip_prefix("gain=").and_then(|db| db.parse().ok());
                let fits = db.filter(|db| (0.0..=120.0).contains(db));
                Some(fits.ok_or("a KiwiSDR takes only gain=, from 0 to 120")?)
            }
        };
        Ok(Self {
            addr: addr.to_owned(),
            gain_db,
        })
    }

    /// It is on this computer or a private network, so it is the operator's.
    /// Others belong to somebody else.
    #[must_use]
    pub fn is_near(&self) -> bool {
        let addr = &self.addr;
        // With a port it has as it is, or else with any.
        let found = addr
            .to_socket_addrs()
            .or_else(|_| format!("{addr}:80").to_socket_addrs());
        found.is_ok_and(|mut all| all.all(|one| is_private(one.ip())))
    }
}

/// How much of the rate is used, on each side of the centre.
const USED: f64 = 0.45;

/// The lowest rate that suits a band `width_hz` wide, of a receiver that
/// offers `ranges`. It leaves room to tune beside the band.
#[must_use]
pub fn receiver_rate(ranges: &[(f64, f64)], width_hz: f64) -> Option<u32> {
    let least = 2.5 * width_hz;
    let step = width_hz.max(1.0);
    let fits = |rate: &f64| rate.fract() == 0.0 && Band::factor(*rate as u32, width_hz).is_some();
    ranges
        .iter()
        .filter_map(|&(low, high)| {
            // A whole number of times the width is cut down to it exactly.
            let exact = (low.max(least) / step).ceil() * step;
            [exact, low.max(least).ceil(), high]
                .into_iter()
                .find(|rate| (low.max(least)..=high).contains(rate) && fits(rate))
        })
        .min_by(f64::total_cmp)
        .map(|rate| rate as u32)
}

/// Where to tune for a band: a quarter of the rate above it when there is
/// room, since many receivers make a signal of their own at their centre.
#[must_use]
pub fn receiver_center(band_hz: f64, width_hz: f64, rate: f64) -> f64 {
    let (off, half) = (rate / 4.0, width_hz / 2.0);
    if half < off && off + half < USED * rate {
        band_hz + off
    } else {
        band_hz
    }
}

/// Where the I/Q of a band comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// A program on this computer.
    Stream(SocketAddr),
    /// The same, by the name of its stream.
    Named(String),
    /// A radio that speaks TCI, written as `tci://ADDRESS` or
    /// `tci://ADDRESS/RECEIVER`.
    Radio(RadioAddr),
    /// A dongle behind `rtl_tcp`, written as `rtl_tcp://ADDRESS`. It is tuned
    /// to the centre of its band.
    Dongle(SocketAddr),
    /// A receiver through SoapySDR, written as `soapy://ARGS`. It is tuned
    /// beside its band.
    Receiver(ReceiverSpec),
    /// A KiwiSDR, written as `kiwi://HOST` or `kiwi://HOST:PORT`. It is tuned
    /// to the centre of its band.
    Kiwi(KiwiSpec),
}

impl Source {
    /// It copies one band, on the frequency it is told.
    fn is_tuned(&self) -> bool {
        matches!(self, Self::Dongle(_) | Self::Receiver(_) | Self::Kiwi(_))
    }

    /// Both are the same device. Settings make no other one of it.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Receiver(one), Self::Receiver(other)) => one.wanted == other.wanted,
            (Self::Kiwi(one), Self::Kiwi(other)) => one.addr == other.addr,
            _ => self == other,
        }
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stream(addr) => addr.fmt(f),
            Self::Named(name) => name.fmt(f),
            Self::Radio(radio) => radio.fmt(f),
            Self::Dongle(addr) => write!(f, "{DONGLE}{addr}"),
            Self::Receiver(receiver) => write!(f, "{RECEIVER}{}", receiver.text),
            Self::Kiwi(kiwi) => match kiwi.gain_db {
                Some(db) => write!(f, "{KIWI}{},gain={db}", kiwi.addr),
                None => write!(f, "{KIWI}{}", kiwi.addr),
            },
        }
    }
}

/// Where the stream with this name is now. It can be at another port each time
/// it starts.
pub fn address_of(name: &str) -> Result<SocketAddr, String> {
    let dir = streams_dir().ok_or("this user has no data folder")?;
    find_stream(&dir, name)
        .map(|one| one.addr)
        .map_err(|err| err.to_string())
}

/// One band to copy: `ADDRESS`, `ADDRESS@KHZ` or `ADDRESS@KHZ/WIDTH`. The name
/// of a stream can stand in place of its address.
#[derive(Clone, Debug, PartialEq)]
pub struct BandSpec {
    pub source: Source,
    /// Centre and width of a slice, in kHz. `None` copies the whole stream
    /// and follows its centre.
    pub slice_khz: Option<(f64, f64)>,
}

impl BandSpec {
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = |why: &str| format!("I/Q stream {text:?}: {why}");
        let (addr, slice) = match text.trim().split_once('@') {
            Some((addr, slice)) => (addr, Some(slice)),
            None => (text.trim(), None),
        };
        let source = if let Some(radio) = addr.strip_prefix(SCHEME) {
            Source::Radio(RadioAddr::parse(radio).map_err(bad)?)
        } else if let Some(dongle) = addr.strip_prefix(DONGLE) {
            let addr: SocketAddr = dongle
                .parse()
                .map_err(|_| bad("use an address such as rtl_tcp://127.0.0.1:1234@7030"))?;
            if !is_private(addr.ip()) {
                return Err(bad(
                    "a dongle is read on this computer or a private network only",
                ));
            }
            Source::Dongle(addr)
        } else if let Some(receiver) = addr.strip_prefix(RECEIVER) {
            if cfg!(not(feature = "soapy")) {
                return Err(bad(
                    "this build has no SoapySDR. Build it with --features soapy",
                ));
            }
            Source::Receiver(ReceiverSpec::parse(receiver).map_err(bad)?)
        } else if let Some(kiwi) = addr.strip_prefix(KIWI) {
            Source::Kiwi(KiwiSpec::parse(kiwi).map_err(bad)?)
        } else if is_stream_name(addr) && addr.chars().any(char::is_alphabetic) {
            Source::Named(addr.to_owned())
        } else {
            let addr: SocketAddr = addr
                .parse()
                .map_err(|_| bad("use an address such as 127.0.0.1:7312, or a stream's name"))?;
            if !addr.ip().is_loopback() {
                return Err(bad("streams are read from this computer only"));
            }
            Source::Stream(addr)
        };
        if matches!(source, Source::Kiwi(_)) && slice.is_some_and(|slice| slice.contains('/')) {
            return Err(bad("a KiwiSDR gives 12 kHz, so leave the width out"));
        }
        let usual = match source {
            Source::Kiwi(_) => KIWI_KHZ,
            _ => SLICE_KHZ,
        };
        let slice_khz = slice
            .map(|slice| {
                let (center, width) = match slice.split_once('/') {
                    Some((center, width)) => (center, width.parse().ok()),
                    None => (slice, Some(usual)),
                };
                let center: Option<f64> = center.parse().ok();
                match (center, width) {
                    (Some(center), Some(width))
                        if center.is_finite()
                            && center > 0.0
                            && (usual..=f64::from(MAX_BAND_RATE) / 1000.0)
                                .contains(&width) =>
                    {
                        Ok((center, width))
                    }
                    _ => Err(bad(
                        "after @ use the centre in kHz, then optionally / and a width of 24 to 192 kHz",
                    )),
                }
            })
            .transpose()?;
        if source.is_tuned() && slice_khz.is_none() {
            return Err(bad("say where to tune the receiver, as in @7030"));
        }
        if matches!(source, Source::Dongle(_))
            && slice_khz.is_some_and(|(khz, _)| khz * 1000.0 > f64::from(u32::MAX))
        {
            return Err(bad("the dongle cannot tune that high"));
        }
        Ok(Self { source, slice_khz })
    }

    /// Parse every band, refusing too many or the same one twice.
    pub fn parse_all(texts: &[String]) -> Result<Vec<Self>, String> {
        if texts.len() > MAX_BANDS {
            return Err(format!("at most {MAX_BANDS} I/Q streams"));
        }
        let mut specs: Vec<Self> = Vec::with_capacity(texts.len());
        for text in texts {
            let spec = Self::parse(text)?;
            if specs.contains(&spec) {
                return Err(format!("I/Q stream {text:?} is listed twice"));
            }
            // Neither can be on two frequencies at once.
            if spec.source.is_tuned()
                && specs.iter().any(|other| other.source.is_same(&spec.source))
            {
                return Err(format!("{} can only copy one band", spec.source));
            }
            specs.push(spec);
        }
        Ok(specs)
    }
}

/// What a block gave the decoder.
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// Baseband around `center_khz`, after `lost` missing samples at the
    /// band's rate. `gap` is set whenever it does not continue the last.
    Iq {
        center_khz: f64,
        gap: bool,
        lost: u64,
        i: Vec<f32>,
        q: Vec<f32>,
    },
    /// The slice is not inside what the stream covers now.
    Outside { stream_khz: f64 },
    /// The stream does not say what it is tuned to.
    NoCenter,
    /// Samples already seen.
    Stale,
}

/// Cuts one band out of a stream, block by block.
pub struct Band {
    slice_khz: Option<(f64, f64)>,
    input_rate: u32,
    factor: u32,
    follow: Continuity,
    decimator: IqDecimator,
    /// Offset of the slice from the stream's centre, Hz, once known, and
    /// the mixer's phase in cycles.
    offset_hz: Option<f64>,
    phase: f64,
    /// The last block could not be used, so the next one starts afresh.
    broken: bool,
}

/// The rates a decoder is given.
fn is_decoded(rate: u32) -> bool {
    (8_000..=2 * MAX_BAND_RATE).contains(&rate)
}

impl Band {
    /// How many times a slice is slower than the stream: as narrow as the
    /// slice allows.
    fn factor(input_rate: u32, width_hz: f64) -> Option<u32> {
        let most = (f64::from(input_rate) / width_hz).floor() as u32;
        (1..=most.max(1))
            .rev()
            .find(|f| input_rate.is_multiple_of(*f))
            .filter(|f| is_decoded(input_rate / f))
    }

    pub fn new(spec: &BandSpec, input_rate: u32) -> Result<Self, String> {
        let factor = match spec.slice_khz {
            Some((_, width)) => Self::factor(input_rate, width * 1000.0),
            // As wide as one decoder takes.
            None => (input_rate.div_ceil(MAX_BAND_RATE).max(1)..=input_rate / 8_000)
                .find(|f| input_rate.is_multiple_of(*f)),
        }
        .filter(|f| is_decoded(input_rate / f))
        .ok_or_else(|| format!("a stream of {input_rate} samples a second cannot be copied"))?;
        Ok(Self {
            slice_khz: spec.slice_khz,
            input_rate,
            factor,
            follow: Continuity::new(),
            decimator: IqDecimator::new(factor as usize),
            offset_hz: None,
            phase: 0.0,
            broken: false,
        })
    }

    /// Samples a second handed to the decoder.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.input_rate / self.factor
    }

    /// Multiply by exp(-j·phase), so that the slice's centre goes to 0 Hz.
    /// `step` is how far the phase goes for each sample, in cycles.
    fn shift(&mut self, samples: &[[f32; 2]], step: f64) -> (Vec<f32>, Vec<f32>) {
        // The turns within a piece are the same in each, and only where a
        // piece starts is worked out exactly.
        const PIECE: usize = 64;
        let turn = |cycles: f64| {
            let (sin, cos) = (std::f64::consts::TAU * cycles).sin_cos();
            [cos as f32, sin as f32]
        };
        let turns: [[f32; 2]; PIECE] = std::array::from_fn(|n| turn(step * n as f64));
        let (mut i, mut q) = (vec![0.0; samples.len()], vec![0.0; samples.len()]);
        let out = i.chunks_mut(PIECE).zip(q.chunks_mut(PIECE));
        for (piece, (i, q)) in samples.chunks(PIECE).zip(out) {
            let [cos, sin] = turn(self.phase);
            for (((s, [c, d]), i), q) in piece.iter().zip(&turns).zip(i).zip(q) {
                let (re, im) = (cos * c - sin * d, cos * d + sin * c);
                *i = s[0] * re + s[1] * im;
                *q = s[1] * re - s[0] * im;
            }
            self.phase = (self.phase + step * piece.len() as f64).fract();
        }
        (i, q)
    }

    pub fn push(&mut self, block: &Block) -> Heard {
        let (mut gap, mut lost) = (false, 0);
        match self.follow.observe(block) {
            Step::First | Step::Continues => {}
            Step::Retuned { .. } | Step::Discontinuity => gap = true,
            Step::Missing { samples } => {
                gap = true;
                lost = samples / u64::from(self.factor);
            }
            Step::Stale => return Heard::Stale,
        }
        let Some(stream_hz) = block.center_hz.filter(|hz| hz.is_finite()) else {
            self.broken = true;
            return Heard::NoCenter;
        };
        let (center_hz, offset_hz) = match self.slice_khz {
            Some((khz, width_khz)) => {
                let offset = khz * 1000.0 - stream_hz;
                if offset.abs() + width_khz * 500.0 > f64::from(self.input_rate) / 2.0 {
                    self.broken = true;
                    return Heard::Outside {
                        stream_khz: stream_hz / 1000.0,
                    };
                }
                (khz * 1000.0, offset)
            }
            None => (stream_hz, 0.0),
        };
        gap |= std::mem::take(&mut self.broken)
            || self.offset_hz.is_some_and(|last| last != offset_hz);
        if gap {
            // The filter never mixes two tunings, or both sides of a hole.
            self.decimator = IqDecimator::new(self.factor as usize);
        }
        self.offset_hz = Some(offset_hz);
        let samples = block.values.as_chunks::<2>().0;
        let (mut i, mut q): (Vec<f32>, Vec<f32>) = if offset_hz == 0.0 {
            samples.iter().map(|s| (s[0], s[1])).unzip()
        } else {
            self.shift(samples, offset_hz / f64::from(self.input_rate))
        };
        if self.factor > 1 {
            (i, q) = self.decimator.push(&i, &q);
        }
        Heard::Iq {
            center_khz: center_hz / 1000.0,
            gap,
            lost,
            i,
            q,
        }
    }
}

/// Spots already sent by any band of this listener. Two bands can hear the
/// same signal where they overlap; it goes out once.
#[derive(Debug, Default)]
pub struct SentSpots(Vec<(String, f64, u64)>);

impl SentSpots {
    /// Whether this spot is new. Remembers it if so.
    pub fn first(
        &mut self,
        call: &str,
        khz: f64,
        now_secs: u64,
        tolerance_khz: f64,
        window_secs: u64,
    ) -> bool {
        self.0
            .retain(|(_, _, at)| now_secs.saturating_sub(*at) < window_secs);
        if self
            .0
            .iter()
            .any(|(c, f, _)| c == call && (f - khz).abs() <= tolerance_khz + 1e-6)
        {
            return false;
        }
        self.0.push((call.to_owned(), khz, now_secs));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_stream::Payload;

    #[test]
    fn a_band_is_an_address_and_maybe_a_slice() {
        let whole = BandSpec::parse("127.0.0.1:7312").unwrap();
        assert_eq!(whole.slice_khz, None);
        let slice = BandSpec::parse(" [::1]:7312@14035.5/48 ").unwrap();
        assert_eq!(slice.slice_khz, Some((14_035.5, 48.0)));
        assert_eq!(
            BandSpec::parse("127.0.0.1:7312@7030").unwrap().slice_khz,
            Some((7_030.0, 24.0))
        );
        for bad in [
            "",
            "7312",
            "127.0.0.1",
            "localhost:7312",
            "192.0.2.1:7312",
            "0.0.0.0:7312",
            "127.0.0.1:7312@",
            "127.0.0.1:7312@-7",
            "127.0.0.1:7312@7030/12",
            "127.0.0.1:7312@7030/500",
            "127.0.0.1:7312@7030/x",
            "tci://192.0.2.1:40001",
            "tci://127.0.0.1",
            "TCI:127.0.0.1:1",
        ] {
            assert!(BandSpec::parse(bad).is_err(), "{bad}");
        }
        for bad in [
            "rtl_tcp://127.0.0.1:1234",
            "rtl_tcp://127.0.0.1@7030",
            "rtl_tcp://192.0.2.1:1234@7030",
            "rtl_tcp://127.0.0.1:1234@9000000",
        ] {
            assert!(BandSpec::parse(bad).is_err(), "{bad}");
        }
        let dongle = BandSpec::parse("rtl_tcp://127.0.0.1:1234@7030/48").unwrap();
        assert_eq!(dongle.source.to_string(), "rtl_tcp://127.0.0.1:1234");
        assert_eq!(dongle.slice_khz, Some((7_030.0, 48.0)));
        let one_dongle = [
            "rtl_tcp://127.0.0.1:1234@7030".into(),
            "rtl_tcp://127.0.0.1:1234@14030".into(),
        ];
        assert!(BandSpec::parse_all(&one_dongle).is_err());
        let kiwi = BandSpec::parse("kiwi://kiwi.example:8074,gain=50@7030").unwrap();
        assert_eq!(kiwi.source.to_string(), "kiwi://kiwi.example:8074,gain=50");
        assert_eq!(kiwi.slice_khz, Some((7_030.0, 12.0)));
        for bad in [
            "kiwi://kiwi.example",
            "kiwi://@7030",
            "kiwi://kiwi.example@7030/24",
            "kiwi://kiwi.example,gain=200@7030",
            "kiwi://kiwi.example,rate=12000@7030",
        ] {
            assert!(BandSpec::parse(bad).is_err(), "{bad}");
        }
        let one_kiwi = [
            "kiwi://kiwi.example@7030".into(),
            "kiwi://kiwi.example,gain=50@14030".into(),
        ];
        assert!(BandSpec::parse_all(&one_kiwi).is_err());
        let near = |text: &str| KiwiSpec::parse(text).unwrap().is_near();
        assert!(near("127.0.0.1") && near("192.168.1.9:8073"));
        assert!(!near("192.0.2.1:8073"));
        let radio = BandSpec::parse("tci://10.0.0.5:40001/1@7030/48").unwrap();
        assert_eq!(radio.source.to_string(), "tci://10.0.0.5:40001/1");
        assert_eq!(radio.slice_khz, Some((7_030.0, 48.0)));
        let named = BandSpec::parse("Receiver one@7030").unwrap();
        assert_eq!(named.source, Source::Named("Receiver one".into()));
        assert_eq!(named.slice_khz, Some((7_030.0, 24.0)));
        let twice = [
            "127.0.0.1:7312@7030".into(),
            "127.0.0.1:7312@7030/24".into(),
        ];
        assert!(BandSpec::parse_all(&twice).is_err());
    }

    #[cfg(not(feature = "soapy"))]
    #[test]
    fn a_build_without_the_library_says_so() {
        let err = BandSpec::parse("soapy://driver=airspy@7030").unwrap_err();
        assert!(err.contains("--features soapy"), "{err}");
    }

    #[cfg(feature = "soapy")]
    #[test]
    fn a_receiver_is_named_with_its_settings() {
        let text =
            "soapy://driver=airspy, serial=7,gain=21.5,antenna=Antenna B,rate=3000000,ppm=-2";
        let spec = BandSpec::parse(&format!("{text}@7030/48")).unwrap();
        assert_eq!(spec.source.to_string(), text);
        assert_eq!(spec.slice_khz, Some((7_030.0, 48.0)));
        let Source::Receiver(receiver) = spec.source else {
            panic!("not a receiver");
        };
        assert_eq!(receiver.wanted, "driver=airspy,serial=7");
        assert_eq!((receiver.rate, receiver.ppm), (Some(3_000_000), Some(-2.0)));
        assert_eq!(receiver.gain_db, Some(21.5));
        assert_eq!(receiver.antenna.as_deref(), Some("Antenna B"));
        assert!(BandSpec::parse("soapy://@7030").is_ok(), "the only one");
        for bad in [
            "soapy://driver=airspy",
            "soapy://airspy@7030",
            "soapy://driver=airspy,rate=1000@7030",
            "soapy://driver=airspy,gain=high@7030",
        ] {
            assert!(BandSpec::parse(bad).is_err(), "{bad}");
        }
        let twice = [
            "soapy://driver=airspy@7030".into(),
            "soapy://driver=airspy,gain=20@14030".into(),
        ];
        assert!(BandSpec::parse_all(&twice).is_err());
    }

    #[test]
    fn a_receiver_runs_as_slowly_as_the_band_allows() {
        let rate = |ranges: &[(f64, f64)], khz: f64| receiver_rate(ranges, khz * 1000.0);
        let fixed = [(10e6, 10e6), (2.5e6, 2.5e6)];
        assert_eq!(rate(&fixed, 24.0), Some(2_500_000));
        let dongle = [(225_001.0, 300_000.0), (900_001.0, 3_200_000.0)];
        assert_eq!(rate(&dongle, 24.0), Some(240_000));
        assert_eq!(rate(&dongle, 96.0), Some(288_000));
        // The lower range has no room beside a band this wide.
        assert_eq!(rate(&dongle, 192.0), Some(960_000));
        assert_eq!(rate(&[(1e6, 20e6)], 192.0), Some(1_152_000));
        assert_eq!(rate(&[(48e3, 48e3)], 24.0), None);
        assert_eq!(rate(&[], 24.0), None);
        for (ranges, khz) in [(&fixed, 24.0), (&dongle, 96.0), (&dongle, 192.0)] {
            let input = rate(ranges, khz).unwrap();
            let spec = BandSpec {
                source: Source::Named("any".into()),
                slice_khz: Some((7_030.0, khz)),
            };
            assert!(f64::from(Band::new(&spec, input).unwrap().rate()) >= khz * 1000.0);
        }
    }

    #[test]
    fn a_receiver_is_tuned_beside_its_band() {
        assert_eq!(receiver_center(7_030e3, 24e3, 240e3), 7_090e3);
        assert_eq!(receiver_center(7_030e3, 96e3, 288e3), 7_102e3);
        // No room: on the band itself.
        assert_eq!(receiver_center(7_030e3, 96e3, 192e3), 7_030e3);
    }

    #[test]
    fn the_rate_fits_one_decoder() {
        let rate =
            |spec: &str, input| Band::new(&BandSpec::parse(spec).unwrap(), input).map(|b| b.rate());
        let (whole, slice) = ("127.0.0.1:1", "127.0.0.1:1@7030");
        assert_eq!(rate(whole, 48_000), Ok(48_000));
        assert_eq!(rate(whole, 2_400_000), Ok(160_000));
        assert_eq!(rate(slice, 2_400_000), Ok(24_000));
        assert_eq!(rate(slice, 2_048_000), Ok(25_600));
        assert_eq!(rate(slice, 24_000), Ok(24_000));
        assert_eq!(rate("kiwi://k@7030", 12_000), Ok(12_000));
        assert_eq!(rate("kiwi://k@7030", 20_250), Ok(20_250));
        assert!(rate(whole, 4_000).is_err());
        assert!(rate(whole, 0).is_err());
    }

    fn tone(epoch: u64, start: u64, center_hz: f64, hz: f64) -> Block {
        let rate = 240_000.0;
        Block {
            epoch,
            start_sample: start,
            center_hz: Some(center_hz),
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Iq,
            values: (0..24_000)
                .flat_map(|n| {
                    let t = (start + n) as f64 / rate;
                    let a = std::f64::consts::TAU * (hz - center_hz) * t;
                    [a.cos() as f32, a.sin() as f32]
                })
                .collect(),
        }
    }

    /// Phase advance per sample, as a frequency.
    fn pitch(i: &[f32], q: &[f32], rate: f64) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for n in i.len() / 2..i.len() {
            let (a, b) = (f64::from(i[n]), f64::from(q[n]));
            let (c, d) = (f64::from(i[n - 1]), f64::from(q[n - 1]));
            re += a * c + b * d;
            im += b * c - a * d;
        }
        im.atan2(re) * rate / std::f64::consts::TAU
    }

    #[test]
    #[ignore = "release benchmark: what a wide receiver costs"]
    fn a_wide_receiver_costs() {
        for (rate, width) in [
            (240_000, 24),
            (2_500_000, 24),
            (2_500_000, 192),
            (10_000_000, 24),
        ] {
            let spec = BandSpec::parse(&format!("127.0.0.1:1@7030/{width}")).unwrap();
            let mut band = Band::new(&spec, rate).unwrap();
            let count = rate as usize / 20;
            let mut block = Block {
                epoch: 0,
                start_sample: 0,
                center_hz: Some(7_030e3 + f64::from(rate) / 4.0),
                utc_ns: None,
                gain_db: None,
                clipped: 0,
                discontinuity: false,
                payload: Payload::Iq,
                values: (0..2 * count).map(|n| (n % 7) as f32 * 0.1).collect(),
            };
            let began = std::time::Instant::now();
            for _ in 0..40 {
                std::hint::black_box(band.push(&block));
                block.start_sample += count as u64;
            }
            let share = began.elapsed().as_secs_f64() / 2.0 * 100.0;
            println!(
                "{rate} to {} samples a second: {share:.1}% of a core",
                band.rate()
            );
        }
    }

    #[test]
    fn a_slice_stays_put_while_the_stream_retunes() {
        let spec = BandSpec::parse("127.0.0.1:1@7030").unwrap();
        let mut band = Band::new(&spec, 240_000).unwrap();
        let mut gaps = Vec::new();
        for (n, (epoch, center)) in [(0, 7.0e6), (0, 7.0e6), (1, 7.1e6), (1, 7.1e6)]
            .into_iter()
            .enumerate()
        {
            let heard = band.push(&tone(epoch, n as u64 * 24_000, center, 7_032_000.0));
            let Heard::Iq {
                center_khz,
                gap,
                i,
                q,
                ..
            } = heard
            else {
                panic!("{heard:?}");
            };
            assert_eq!((center_khz, i.len()), (7_030.0, 2_400));
            let hz = pitch(&i, &q, 24_000.0);
            assert!((hz - 2_000.0).abs() < 1.0, "{hz}");
            gaps.push(gap);
        }
        assert_eq!(gaps, [false, false, true, false]);
        // Out of reach, then back.
        assert_eq!(
            band.push(&tone(2, 96_000, 14.0e6, 14.0e6)),
            Heard::Outside {
                stream_khz: 14_000.0
            }
        );
        let back = band.push(&tone(3, 120_000, 7.0e6, 7.032e6));
        assert!(matches!(back, Heard::Iq { gap: true, .. }));
    }

    #[test]
    fn a_whole_stream_follows_its_centre_and_counts_losses() {
        let mut band = Band::new(&BandSpec::parse("127.0.0.1:1").unwrap(), 240_000).unwrap();
        assert_eq!(band.rate(), 120_000);
        let first = band.push(&tone(0, 0, 7.0e6, 7.03e6));
        assert!(matches!(first, Heard::Iq { center_khz, gap: false, .. } if center_khz == 7_000.0));
        let missed = band.push(&tone(0, 48_000, 7.0e6, 7.03e6));
        assert!(matches!(
            missed,
            Heard::Iq {
                gap: true,
                lost: 12_000,
                ..
            }
        ));
        assert_eq!(band.push(&tone(0, 24_000, 7.0e6, 7.03e6)), Heard::Stale);
        let moved = band.push(&tone(1, 72_000, 7.02e6, 7.03e6));
        assert!(matches!(moved, Heard::Iq { center_khz, gap: true, .. } if center_khz == 7_020.0));
        let mut lost = tone(1, 96_000, 7.02e6, 7.03e6);
        lost.center_hz = None;
        assert_eq!(band.push(&lost), Heard::NoCenter);
    }

    #[test]
    fn overlapping_bands_send_a_spot_once() {
        let mut sent = SentSpots::default();
        assert!(sent.first("K1ABC", 7_030.0, 0, 0.2, 600));
        assert!(!sent.first("K1ABC", 7_030.1, 5, 0.2, 600));
        assert!(sent.first("K1ABC", 7_035.0, 5, 0.2, 600));
        assert!(sent.first("K1AMXT", 7_030.0, 5, 0.2, 600));
        assert!(sent.first("K1ABC", 7_030.0, 600, 0.2, 600));
    }
}
