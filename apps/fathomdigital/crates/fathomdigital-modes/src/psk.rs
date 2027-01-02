//! PSK31 and its faster forms: one carrier whose phase changes carry the bits.
//!
//! Written from ITU-R Recommendation M.2034 (signal and alphabet) and the
//! ARRL's published PSK31 specification (the QPSK code table). In BPSK a 0
//! turns the phase half way round and a 1 leaves it alone. In QPSK each
//! quarter turn comes from the last five bits, and the receiver works out
//! the likeliest text from them.
//!
//! The transmitter shapes every symbol as a raised cosine over two symbols,
//! so the level passes through zero at each reversal and the signal stays
//! narrow. The receiver uses the matching filter, corrected so neighbouring
//! symbols do not leak into each other. It follows the carrier and the symbol
//! clock, and prints only while the phase changes look like PSK.

use std::f64::consts::{PI, TAU};

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use crate::varicode::{self, Reader};

const AMPLITUDE: f64 = 0.5;
/// Reversals sent first so the receiver can settle.
const PREAMBLE: usize = 48;
/// Steady carrier sent last, which also flushes the QPSK receiver.
const POSTAMBLE: usize = 40;
/// Filter outputs in one symbol.
const TICKS: usize = 16;
/// Half the receive filter, in symbols.
const REACH: usize = 4;
/// QPSK bits are decided this long after they arrive.
const DEPTH: usize = 32;
/// QPSK follows the carrier with bits this old, which are mostly right.
const TRACKING_DEPTH: usize = 10;

/// Quarter turns of the carrier for the last five bits, oldest bit highest.
/// Positive is a phase advance.
const QPSK_TURNS: [i8; 32] = [
    2, 1, -1, 0, -1, 0, 2, 1, 0, -1, 1, 2, 1, 2, 0, -1, 1, 2, 0, -1, 0, -1, 1, 2, -1, 0, 2, 1, 2,
    1, -1, 0,
];

/// Symbols a second, one per pair of catalog rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PskSpeed {
    /// 31.25 baud.
    Baud31,
    /// 62.5 baud.
    Baud63,
    Baud125,
    Baud250,
    Baud500,
}

impl PskSpeed {
    /// Every speed, slowest first.
    pub const ALL: [Self; 5] = [
        Self::Baud31,
        Self::Baud63,
        Self::Baud125,
        Self::Baud250,
        Self::Baud500,
    ];

    /// Symbols a second.
    #[must_use]
    pub fn baud(self) -> f64 {
        match self {
            Self::Baud31 => 31.25,
            Self::Baud63 => 62.5,
            Self::Baud125 => 125.0,
            Self::Baud250 => 250.0,
            Self::Baud500 => 500.0,
        }
    }
}

/// Where a signal is in the audio and how it is keyed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PskConfig {
    pub speed: PskSpeed,
    /// QPSK with the error-correcting code, instead of BPSK.
    pub quadrature: bool,
    /// Audio frequency of the carrier.
    pub centre_hz: f64,
    /// The sideband turns phase advances into delays, as lower sideband does.
    /// BPSK reads the same either way.
    pub reverse: bool,
}

impl PskConfig {
    /// A carrier at 1000 Hz on upper sideband.
    #[must_use]
    pub fn new(speed: PskSpeed, quadrature: bool) -> Self {
        Self {
            speed,
            quadrature,
            centre_hz: 1000.0,
            reverse: false,
        }
    }

    /// Catalog id.
    #[must_use]
    pub fn id(&self) -> &'static str {
        match (self.quadrature, self.speed) {
            (false, PskSpeed::Baud31) => "psk31",
            (false, PskSpeed::Baud63) => "psk63",
            (false, PskSpeed::Baud125) => "psk125",
            (false, PskSpeed::Baud250) => "psk250",
            (false, PskSpeed::Baud500) => "psk500",
            (true, PskSpeed::Baud31) => "qpsk31",
            (true, PskSpeed::Baud63) => "qpsk63",
            (true, PskSpeed::Baud125) => "qpsk125",
            (true, PskSpeed::Baud250) => "qpsk250",
            (true, PskSpeed::Baud500) => "qpsk500",
        }
    }

    fn check(&self, rate: SampleRate) -> Result<(), ModeError> {
        let (hz, baud) = (f64::from(rate.hz()), self.speed.baud());
        if hz < baud * TICKS as f64 {
            return Err(ModeError::Invalid(
                "the sample rate is too low for this speed",
            ));
        }
        // Negated so that a centre that is not a number is refused too.
        if !(self.centre_hz - baud > 0.0 && self.centre_hz + baud < hz * 0.45) {
            return Err(ModeError::Invalid(
                "the PSK signal is outside the audio at this sample rate",
            ));
        }
        Ok(())
    }

    fn info(&self) -> ModeInfo {
        crate::mode(self.id()).expect("every speed is a catalog row")
    }

    /// Quarter turns as this sideband has them.
    fn turns(&self, last_five: usize) -> i8 {
        let turns = QPSK_TURNS[last_five & 31];
        if self.reverse {
            -turns
        } else {
            turns
        }
    }
}

/// Level of one symbol `t` symbols from its middle.
fn pulse(t: f64) -> f64 {
    if t.abs() < 1.0 {
        (PI * t / 2.0).cos().powi(2)
    } else {
        0.0
    }
}

/// Encoder for the PSK and QPSK rows of the catalog.
#[derive(Clone, Debug)]
pub struct PskEncoder {
    config: PskConfig,
}

impl PskEncoder {
    #[must_use]
    pub fn new(config: PskConfig) -> Self {
        Self { config }
    }
}

impl ModeEncoder for PskEncoder {
    fn info(&self) -> ModeInfo {
        self.config.info()
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.config.check(rate)?;
        let text = varicode::bits(text)
            .ok_or_else(|| ModeError::Alphabet(self.info().name.to_string()))?;
        let mut phases = vec![0.0];
        let (mut turned, mut last) = (0_i64, 0_usize);
        let bits = std::iter::repeat_n(false, PREAMBLE)
            .chain(text)
            .chain(std::iter::repeat_n(true, POSTAMBLE));
        for bit in bits {
            last = last << 1 | usize::from(bit);
            turned += if self.config.quadrature {
                i64::from(self.config.turns(last))
            } else {
                2 * i64::from(!bit)
            };
            phases.push(turned.rem_euclid(4) as f64 * PI / 2.0);
        }

        let hz = f64::from(rate.hz());
        let symbol = hz / self.config.speed.baud();
        let total = ((phases.len() + 1) as f64 * symbol).round() as usize;
        let step = TAU * self.config.centre_hz / hz;
        out.reserve(total);
        for n in 0..total {
            // Symbol 0 has its middle one symbol in.
            let t = n as f64 / symbol - 1.0;
            let first = t.floor();
            let (mut i, mut q) = (0.0, 0.0);
            for k in [first, first + 1.0] {
                if k >= 0.0 {
                    if let Some(phase) = phases.get(k as usize) {
                        i += pulse(t - k) * phase.cos();
                        q += pulse(t - k) * phase.sin();
                    }
                }
            }
            let (sin, cos) = (step * n as f64 % TAU).sin_cos();
            out.push((AMPLITUDE * (i * cos - q * sin)) as f32);
        }
        Ok(())
    }
}

/// A complex number, only as far as this file needs one.
#[derive(Clone, Copy, Debug, Default)]
struct Iq {
    i: f64,
    q: f64,
}

impl Iq {
    fn turn(angle: f64) -> Self {
        Self {
            i: angle.cos(),
            q: angle.sin(),
        }
    }

    fn times(self, other: Self) -> Self {
        Self {
            i: self.i * other.i - self.q * other.q,
            q: self.i * other.q + self.q * other.i,
        }
    }

    fn conj(self) -> Self {
        Self {
            i: self.i,
            q: -self.q,
        }
    }

    fn mix(self, other: Self, share: f64) -> Self {
        Self {
            i: self.i + (other.i - self.i) * share,
            q: self.q + (other.q - self.q) * share,
        }
    }

    fn size(self) -> f64 {
        self.i.hypot(self.q)
    }

    fn angle(self) -> f64 {
        self.q.atan2(self.i)
    }
}

/// Phase changes far below the signal's level, which are what is left when it
/// stops.
const FAINT: f64 = 0.05;

/// Power, as a share of all the audio, under which a signal is only the trace
/// that a strong one elsewhere leaves in the filter.
const TRACE: f64 = 1e-6;

/// `value` with a size of 1, or 0 when it is faint.
fn unit(value: Iq) -> Iq {
    let size = value.size();
    if size < FAINT {
        return Iq::default();
    }
    Iq {
        i: value.i / size,
        q: value.q / size,
    }
}

/// Works out the likeliest bits from quarter turns.
#[derive(Clone, Debug)]
struct Viterbi {
    /// By the last four bits.
    scores: [f64; 16],
    paths: [u64; 16],
    turns: [Iq; 32],
    /// The last changes, newest at `at`.
    changes: [Iq; 64],
    at: usize,
}

impl Viterbi {
    fn new(config: &PskConfig) -> Self {
        Self {
            scores: [0.0; 16],
            paths: [0; 16],
            turns: std::array::from_fn(|five| Iq::turn(f64::from(config.turns(five)) * PI / 2.0)),
            changes: [Iq::default(); 64],
            at: 0,
        }
    }

    /// Take the next phase change, with the level of the signal taken out,
    /// and return the likeliest text's last 64 bits, newest lowest.
    fn push(&mut self, change: Iq) -> u64 {
        self.at = (self.at + 1) % self.changes.len();
        self.changes[self.at] = change;
        let (scores, paths) = (self.scores, self.paths);
        for state in 0..16 {
            // Two histories lead here. They differ in the oldest bit.
            let ways = [state, state | 16].map(|five| {
                let fit = change.times(self.turns[five].conj()).i;
                (scores[five >> 1] + fit, paths[five >> 1])
            });
            let (score, path) = if ways[1].0 > ways[0].0 {
                ways[1]
            } else {
                ways[0]
            };
            self.scores[state] = score;
            self.paths[state] = path << 1 | (state as u64 & 1);
        }
        let mut best = 0;
        for state in 1..16 {
            if self.scores[state] > self.scores[best] {
                best = state;
            }
        }
        let top = self.scores[best];
        self.scores.iter_mut().for_each(|score| *score -= top);
        self.paths[best]
    }

    /// Phase of the change `age` symbols back, less what the text `path`
    /// calls for.
    fn error(&self, path: u64, age: usize) -> Iq {
        let change = self.changes[(self.at + self.changes.len() - age) % self.changes.len()];
        let wanted = self.turns[(path >> age & 31) as usize];
        unit(change.times(wanted.conj()))
    }
}

/// Filters and loops for one sample rate.
#[derive(Clone, Debug)]
struct Receiver {
    rate: SampleRate,
    baud: f64,
    /// Samples between filter outputs.
    tick: f64,
    taps: Vec<f64>,
    /// The last samples mixed to zero, twice over so that a run of the
    /// filter's length is always in one piece.
    history: Vec<Iq>,
    at: usize,
    now: f64,
    next_tick: f64,
    phase: f64,
    /// Carrier found minus carrier asked for.
    off_hz: f64,
    ticks: u64,
    before: Iq,
    /// Signal power by place in the symbol. It is highest in the middle.
    power: [f64; TICKS],
    /// Tick the next symbol is read at.
    next_symbol: f64,
    symbol: Iq,
    level: f64,
    /// Power of all the audio, averaged as long as `level`.
    audio: f64,
}

impl Receiver {
    fn new(config: &PskConfig, rate: SampleRate) -> Self {
        let hz = f64::from(rate.hz());
        let baud = config.speed.baud();
        let symbol = hz / baud;
        let half = (REACH as f64 * symbol).round() as i64;
        // The pulse overlaps itself one symbol on by a sixth of its power.
        // Adding copies that shrink by `ratio` cancels that at every symbol.
        let ratio = 8_f64.sqrt() - 3.0;
        let mut taps: Vec<f64> = (-half..half)
            .map(|n| {
                let t = n as f64 / symbol;
                (1 - REACH as i32..REACH as i32)
                    .map(|k| ratio.powi(k.abs()) * pulse(t - f64::from(k)))
                    .sum()
            })
            .collect();
        let gain: f64 = taps
            .iter()
            .zip(-half..half)
            .map(|(tap, n)| tap * pulse(n as f64 / symbol))
            .sum();
        taps.iter_mut().for_each(|tap| *tap *= 2.0 / gain);
        Self {
            rate,
            baud,
            tick: symbol / TICKS as f64,
            history: vec![Iq::default(); taps.len() * 2],
            taps,
            at: 0,
            now: 0.0,
            next_tick: 0.0,
            phase: 0.0,
            off_hz: 0.0,
            ticks: 0,
            before: Iq::default(),
            power: [0.0; TICKS],
            next_symbol: 0.0,
            symbol: Iq::default(),
            level: 0.0,
            audio: 0.0,
        }
    }

    /// The change of phase since the last symbol, once a symbol. Its size is
    /// about 1.
    fn push(&mut self, sample: f32, centre_hz: f64) -> Option<Iq> {
        // One bad sample would stay in the running averages for good.
        let sample = if sample.is_finite() {
            f64::from(sample)
        } else {
            0.0
        };
        let symbol = self.tick * TICKS as f64;
        self.audio += (sample * sample - self.audio) / (16.0 * symbol);
        let mixed = Iq::turn(-self.phase);
        let mixed = Iq {
            i: mixed.i * sample,
            q: mixed.q * sample,
        };
        let step = TAU * (centre_hz + self.off_hz) / f64::from(self.rate.hz());
        self.phase = (self.phase + step) % TAU;
        let length = self.taps.len();
        self.history[self.at] = mixed;
        self.history[self.at + length] = mixed;
        self.at = (self.at + 1) % length;
        self.now += 1.0;
        if self.now < self.next_tick {
            return None;
        }
        self.next_tick += self.tick;
        self.tick()
    }

    fn tick(&mut self) -> Option<Iq> {
        let run = &self.history[self.at..self.at + self.taps.len()];
        let mut filtered = Iq::default();
        for (sample, tap) in run.iter().zip(&self.taps) {
            filtered.i += sample.i * tap;
            filtered.q += sample.q * tap;
        }
        let before = std::mem::replace(&mut self.before, filtered);
        self.ticks += 1;
        let now = self.ticks as f64;
        let place = &mut self.power[self.ticks as usize % TICKS];
        *place += (filtered.size().powi(2) - *place) / 24.0;
        if now < self.next_symbol {
            return None;
        }
        let symbol = before.mix(filtered, 1.0 - (now - self.next_symbol).clamp(0.0, 1.0));
        self.next_symbol += TICKS as f64 + 0.2 * self.late();
        let change = symbol.times(self.symbol.conj());
        self.symbol = symbol;
        self.level += (change.size() - self.level) / 16.0;
        if self.level < TRACE * self.audio {
            return Some(Iq::default());
        }
        let scale = 1.0 / self.level.max(1e-12);
        Some(Iq {
            i: change.i * scale,
            q: change.q * scale,
        })
    }

    /// Ticks from where symbols are read now to where the power peaks.
    fn late(&self) -> f64 {
        let ticks = TICKS as f64;
        let (mut peak, mut total) = (Iq::default(), 0.0);
        for (place, power) in self.power.iter().enumerate() {
            let turn = Iq::turn(TAU * place as f64 / ticks);
            peak.i += power * turn.i;
            peak.q += power * turn.q;
            total += power;
        }
        // A steady carrier says nothing about where symbols are.
        if peak.size() < 0.02 * total {
            return 0.0;
        }
        let off = peak.angle() / TAU * ticks - self.next_symbol;
        off - (off / ticks).round() * ticks
    }
}

/// Where the squelch average rests when there is no signal.
fn quiet(config: &PskConfig) -> Iq {
    Iq {
        i: if config.quadrature { 0.65 } else { 0.0 },
        q: 0.0,
    }
}

/// Each symbol's phase against the one before, in radians, and its power, with
/// the carrier taken to be exactly at the centre of `config`.
pub(crate) fn symbols(config: &PskConfig, samples: &[f32], rate: SampleRate) -> Vec<(f64, f64)> {
    let mut receiver = Receiver::new(config, rate);
    samples
        .iter()
        .filter_map(|&sample| {
            let change = receiver.push(sample, config.centre_hz)?;
            Some((change.angle(), receiver.symbol.size().powi(2)))
        })
        .collect()
}

/// Decoder for the PSK and QPSK rows of the catalog. Any sample rate that
/// holds the signal works. A change of rate starts over.
#[derive(Clone, Debug)]
pub struct PskDecoder {
    config: PskConfig,
    receiver: Option<Receiver>,
    viterbi: Viterbi,
    reader: Reader,
    /// Average of the phase changes with the keying taken out. Its size is 1
    /// for a clean signal and less for noise.
    steady: Iq,
    open: bool,
    /// A character has started since there might be a signal.
    started: bool,
    /// Text received while the squelch was making up its mind.
    held: String,
    codes: (u32, u32),
}

impl PskDecoder {
    #[must_use]
    pub fn new(config: PskConfig) -> Self {
        Self {
            config,
            receiver: None,
            viterbi: Viterbi::new(&config),
            reader: Reader::default(),
            steady: quiet(&config),
            open: false,
            started: false,
            held: String::new(),
            codes: (0, 0),
        }
    }

    /// Where the carrier is, once a signal has been found.
    #[must_use]
    pub fn carrier_hz(&self) -> Option<f64> {
        let receiver = self.receiver.as_ref().filter(|_| self.open)?;
        Some(self.config.centre_hz + receiver.off_hz)
    }

    /// How many codes were characters and how many were not, while a signal
    /// may have been there.
    pub(crate) fn codes(&self) -> (u32, u32) {
        self.codes
    }

    /// Text ready to print after the next symbol.
    fn change(&mut self, change: Iq) -> Option<String> {
        // `error` is the change with the keying taken out. For the squelch it
        // is as old as the bit that is printed.
        let (bit, error, tracking) = if self.config.quadrature {
            let path = self.viterbi.push(change);
            (
                path >> DEPTH & 1 == 1,
                self.viterbi.error(path, DEPTH),
                self.viterbi.error(path, TRACKING_DEPTH).angle(),
            )
        } else {
            // Doubling the angle makes both changes the same one.
            let error = unit(change);
            let error = error.times(error);
            (change.i > 0.0, error, error.angle() / 2.0)
        };
        // The likeliest text agrees with noise fairly well too, so QPSK has to
        // agree better.
        let (opens, holds, share) = if self.config.quadrature {
            (0.77, 0.71, 1.0 / 48.0)
        } else {
            (0.5, 0.3, 1.0 / 32.0)
        };
        let faint = error.size() < 0.5;
        // A signal that has just gone takes the average down fast. Later the
        // silence counts as noise.
        let error = if !faint || self.steady.size() > holds {
            error
        } else {
            quiet(&self.config)
        };
        self.steady = self.steady.mix(error, share);
        let quality = self.steady.size();
        let holding = quality > holds;
        self.open = quality > opens || self.open && holding;

        let receiver = self.receiver.as_mut()?;
        if holding {
            receiver.off_hz += 0.06 * tracking / TAU * receiver.baud;
        } else {
            // Noise does not get to walk the receiver away.
            receiver.off_hz *= 1.0 - share;
        }
        receiver.off_hz = receiver.off_hz.clamp(-receiver.baud, receiver.baud);
        if !holding {
            self.started = false;
            self.held.clear();
        }
        self.started |= holding && self.reader.between();
        // What is left after a signal stops holds no bits.
        let before = (self.reader.good, self.reader.bad);
        let ch = self.reader.push(bit && !faint).filter(|_| self.started);
        if self.started {
            self.codes.0 += self.reader.good - before.0;
            self.codes.1 += self.reader.bad - before.1;
        }
        self.held.extend(ch);
        if !self.open || self.held.is_empty() {
            return None;
        }
        Some(std::mem::take(&mut self.held))
    }
}

impl ModeDecoder for PskDecoder {
    fn info(&self) -> ModeInfo {
        self.config.info()
    }

    fn reset(&mut self) {
        *self = Self::new(self.config);
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        if self.receiver.as_ref().is_none_or(|r| r.rate != rate) {
            self.config.check(rate)?;
            self.reset();
            self.receiver = Some(Receiver::new(&self.config, rate));
        }
        for &sample in samples {
            let change = self
                .receiver
                .as_mut()
                .and_then(|r| r.push(sample, self.config.centre_hz));
            let Some(text) = change.and_then(|change| self.change(change)) else {
                continue;
            };
            out.push(DecodeEvent {
                mode_id: self.config.id().to_string(),
                text,
                snr_db: None,
                offset_hz: self.carrier_hz().map(|hz| hz as f32),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The specification's worked example: a space between two gaps.
    #[test]
    fn the_code_table_gives_the_published_example() {
        let bits = [0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];
        let turns: Vec<i8> = bits
            .windows(5)
            .map(|five| QPSK_TURNS[five.iter().fold(0, |code, bit| code << 1 | bit)])
            .collect();
        assert_eq!(turns, [2, 1, -1, -1, 0, 1, 2]);
        // Idle and a steady carrier are the same as in BPSK.
        assert_eq!((QPSK_TURNS[0], QPSK_TURNS[31]), (2, 0));
    }

    /// The table is a convolutional code: two parity checks of the five bits.
    /// A misprint would break that.
    #[test]
    fn the_code_table_is_two_parity_checks() {
        // Half turns apart differ in both checks.
        let pair = |five: usize| match QPSK_TURNS[five] {
            2 => 0b00,
            1 => 0b01,
            0 => 0b11,
            _ => 0b10,
        };
        for a in 0..32 {
            for b in 0..32 {
                assert_eq!(pair(a ^ b), pair(a) ^ pair(b), "{a:05b} {b:05b}");
            }
        }
    }

    #[test]
    fn one_symbol_does_not_leak_into_the_next() {
        let rate = SampleRate::HZ_8K;
        let config = PskConfig::new(PskSpeed::Baud31, false);
        let taps = Receiver::new(&config, rate).taps;
        let symbol = 256;
        let half = taps.len() as i64 / 2;
        for apart in 0..4_i64 {
            let through: f64 = taps
                .iter()
                .zip(-half..)
                .map(|(tap, n)| tap * pulse((n - apart * symbol) as f64 / symbol as f64))
                .sum::<f64>()
                / 2.0;
            let want = f64::from(apart == 0);
            assert!((through - want).abs() < 0.002, "{apart}: {through}");
        }
    }
}
