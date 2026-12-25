//! I/Q from another Fathom program on this computer, such as FathomSDR,
//! over the foundation's receive streams, or from a network radio.
//!
//! One listener can read several bands: each [`BandSpec`] names a stream
//! and, optionally, the slice of it to copy. Nothing
//! here can tune or key a radio.

use std::fmt;
use std::net::SocketAddr;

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

/// Where the I/Q of a band comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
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
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stream(addr) => addr.fmt(f),
            Self::Named(name) => name.fmt(f),
            Self::Radio(radio) => radio.fmt(f),
            Self::Dongle(addr) => write!(f, "{DONGLE}{addr}"),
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
        let slice_khz = slice
            .map(|slice| {
                let (center, width) = match slice.split_once('/') {
                    Some((center, width)) => (center, width.parse().ok()),
                    None => (slice, Some(SLICE_KHZ)),
                };
                let center: Option<f64> = center.parse().ok();
                match (center, width) {
                    (Some(center), Some(width))
                        if center.is_finite()
                            && center > 0.0
                            && (SLICE_KHZ..=f64::from(MAX_BAND_RATE) / 1000.0)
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
        if matches!(source, Source::Dongle(_))
            && slice_khz.is_none_or(|(khz, _)| khz * 1000.0 > f64::from(u32::MAX))
        {
            return Err(bad("say where to tune the dongle, as in @7030"));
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
            // rtl_tcp serves one program at a time, on one frequency.
            if matches!(spec.source, Source::Dongle(_))
                && specs.iter().any(|other| other.source == spec.source)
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

impl Band {
    pub fn new(spec: &BandSpec, input_rate: u32) -> Result<Self, String> {
        let factor = match spec.slice_khz {
            // As narrow as the slice allows.
            Some((_, width)) => {
                let most = (f64::from(input_rate) / (width * 1000.0)).floor() as u32;
                (1..=most.max(1))
                    .rev()
                    .find(|f| input_rate.is_multiple_of(*f))
            }
            // As wide as one decoder takes.
            None => (input_rate.div_ceil(MAX_BAND_RATE).max(1)..=input_rate / 8_000)
                .find(|f| input_rate.is_multiple_of(*f)),
        }
        .filter(|f| (8_000..=2 * MAX_BAND_RATE).contains(&(input_rate / f)))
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
        let n = block.samples();
        let (mut i, mut q) = (Vec::with_capacity(n), Vec::with_capacity(n));
        let step = offset_hz / f64::from(self.input_rate);
        for s in block.values.as_chunks::<2>().0 {
            if offset_hz == 0.0 {
                i.push(s[0]);
                q.push(s[1]);
                continue;
            }
            let (sin, cos) = (std::f64::consts::TAU * self.phase).sin_cos();
            let (sin, cos) = (sin as f32, cos as f32);
            // Multiply by exp(-j·phase): the slice's centre goes to 0 Hz.
            i.push(s[0] * cos + s[1] * sin);
            q.push(s[1] * cos - s[0] * sin);
            self.phase = (self.phase + step).fract();
        }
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
