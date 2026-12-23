//! SITOR-B, the broadcast form of narrow-band direct printing.
//!
//! Written from ITU-R Recommendations M.476-5 (code table, tones, mode B) and
//! M.625-4 (what to do with characters that differ, end of a transmission).
//!
//! 100 baud, 170 Hz shift, no start or stop bits. A character is seven bits,
//! always four of the higher tone (B) and three of the lower (Y). Each is sent
//! twice, the second time after four others, so a short fade spoils one copy
//! and not the other. Between messages a pair of phasing characters repeats,
//! from which a receiver learns where characters begin.
//!
//! The receiver also finds its place without phasing characters, because every
//! second character repeats the one five before it. A station that is tuned in
//! late is read from there.
//!
//! The selective form, addressed to one ship, is sent with the tones swapped
//! after the call. It is not recognised here and is not meant to be.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use crate::ita2::{self, Printer};
use crate::rtty::ToneFilter;

/// Printed for a character that was lost. ITA2 has no such character.
pub const LOST: char = '*';
/// Characters a second.
pub const CHARACTERS: f64 = BAUD / BITS as f64;

const BAUD: f64 = 100.0;
const SHIFT_HZ: f64 = 170.0;
const BITS: usize = 7;
/// Bits from one first copy to the next: it and a second copy of another.
const PAIR: usize = 2 * BITS;
/// Bits from a first copy to its second.
const APART: usize = 5 * BITS;
/// Pairs that have to agree to find a place or to lose it.
const WINDOW: usize = 20;
/// Bits kept: the window, its second copies and a pair to choose a place in.
const KEPT: usize = WINDOW * PAIR + APART + PAIR;

/// Parts of a hundred of the bits that agree. Noise gives 50.
const FOUND: usize = 74;
const GONE: usize = 62;

/// Whole characters among those of a window, to find a place and to lose it.
/// Noise gives 11.
const WHOLE_FOUND: usize = 17;
const WHOLE_GONE: usize = 9;

/// The bit clock follows the average of this long.
const TIMING_SECONDS: f64 = 1.5;

const AMPLITUDE: f64 = 0.5;
const RAMP_SECONDS: f64 = 0.005;
/// Phasing pairs before a transmission. M.540 asks for 10 s before a message.
const PHASING_PAIRS: usize = 72;
const SILENCE: f64 = 1e-12;

/// The seven bits of each ITA2 code, 1 for the higher tone. The first bit on
/// the air is the highest here.
const CODES: [u8; 32] = codes();

/// Phasing signal 1, sent as a second copy.
const PHASING_1: u8 = seven(b"BBBBYYY");
/// Phasing signal 2, sent as a first copy.
const PHASING_2: u8 = seven(b"YBBYYBB");

const fn seven(tones: &[u8; 7]) -> u8 {
    let (mut code, mut n) = (0, 0);
    while n < 7 {
        code = code << 1 | (tones[n] == b'B') as u8;
        n += 1;
    }
    code
}

/// Table 1 of M.476, in its order: ITA2 code, then the tones.
const fn codes() -> [u8; 32] {
    const TABLE: [(&[u8; 5], &[u8; 7]); 32] = [
        (b"ZZAAA", b"BBBYYYB"),
        (b"ZAAZZ", b"YBYYBBB"),
        (b"AZZZA", b"BYBBBYY"),
        (b"ZAAZA", b"BBYYBYB"),
        (b"ZAAAA", b"YBBYBYB"),
        (b"ZAZZA", b"BBYBBYY"),
        (b"AZAZZ", b"BYBYBBY"),
        (b"AAZAZ", b"BYYBYBB"),
        (b"AZZAA", b"BYBBYYB"),
        (b"ZZAZA", b"BBBYBYY"),
        (b"ZZZZA", b"YBBBBYY"),
        (b"AZAAZ", b"BYBYYBB"),
        (b"AAZZZ", b"BYYBBBY"),
        (b"AAZZA", b"BYYBBYB"),
        (b"AAAZZ", b"BYYYBBB"),
        (b"AZZAZ", b"BYBBYBY"),
        (b"ZZZAZ", b"YBBBYBY"),
        (b"AZAZA", b"BYBYBYB"),
        (b"ZAZAA", b"BBYBYYB"),
        (b"AAAAZ", b"YYBYBBB"),
        (b"ZZZAA", b"YBBBYYB"),
        (b"AZZZZ", b"YYBBBBY"),
        (b"ZZAAZ", b"BBBYYBY"),
        (b"ZAZZZ", b"YBYBBBY"),
        (b"ZAZAZ", b"BBYBYBY"),
        (b"ZAAAZ", b"BBYYYBB"),
        (b"AAAZA", b"YYYBBBB"),
        (b"AZAAA", b"YYBBYBB"),
        (b"ZZZZZ", b"YBYBBYB"),
        (b"ZZAZZ", b"YBBYBBY"),
        (b"AAZAA", b"YYBBBYB"),
        (b"AAAAA", b"YBYBYBB"),
    ];
    let mut codes = [0; 32];
    let mut n = 0;
    while n < 32 {
        let (five, tones) = TABLE[n];
        let (mut ita2, mut bit) = (0, 0);
        while bit < 5 {
            // Z is a mark. ita2.rs keeps the first bit lowest.
            ita2 |= ((five[bit] == b'Z') as usize) << bit;
            bit += 1;
        }
        codes[ita2] = seven(tones);
        n += 1;
    }
    codes
}

fn is_whole(code: u8) -> bool {
    code.count_ones() == 4
}

fn ita2_of(code: u8) -> Option<u8> {
    CODES.iter().position(|c| *c == code).map(|n| n as u8)
}

/// Where a signal is in the audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SitorConfig {
    /// Audio frequency halfway between the tones.
    pub centre_hz: f64,
    /// The higher radio frequency is the lower audio tone, as on lower
    /// sideband.
    pub reverse: bool,
}

impl Default for SitorConfig {
    /// Upper sideband with the 1700 Hz centre of M.476.
    fn default() -> Self {
        Self {
            centre_hz: 1_700.0,
            reverse: false,
        }
    }
}

impl SitorConfig {
    /// Width of the signal.
    pub const WIDTH_HZ: f64 = SHIFT_HZ + BAUD;

    /// Audio of a B and of a Y.
    fn tones(&self) -> (f64, f64) {
        let half = if self.reverse { -SHIFT_HZ } else { SHIFT_HZ } / 2.0;
        (self.centre_hz + half, self.centre_hz - half)
    }

    fn check(&self, rate: SampleRate) -> Result<(), ModeError> {
        let half = Self::WIDTH_HZ / 2.0;
        // Negated so that a centre that is not a number is refused too.
        if !(self.centre_hz > half && self.centre_hz + half < f64::from(rate.hz()) * 0.45) {
            return Err(ModeError::Invalid(
                "SITOR tones are outside the audio at this sample rate",
            ));
        }
        Ok(())
    }
}

/// What the receiver has to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A character. [`LOST`] when neither copy was whole.
    Character(char),
    /// Phasing signals: a pause between messages.
    Pause,
    /// The transmission ended.
    End,
    /// The signal went away.
    Gone,
}

/// Tones to bits, following the sender's clock.
#[derive(Clone, Debug)]
struct Slicer {
    rate: SampleRate,
    high: ToneFilter,
    low: ToneFilter,
    slot: usize,
    length: usize,
    peaks: (f64, f64),
    decay: f64,
    /// Part of a bit, 0 where the filters hold exactly one bit.
    phase: f64,
    step: f64,
    /// Where in a bit the filters give the most, as a slow average.
    timing: (f64, f64),
    power: f64,
    forget: f64,
}

impl Slicer {
    fn new(config: &SitorConfig, rate: SampleRate) -> Self {
        let hz = f64::from(rate.hz());
        let length = (hz / BAUD).round() as usize;
        let (high, low) = config.tones();
        Self {
            rate,
            high: ToneFilter::new(high, hz, length),
            low: ToneFilter::new(low, hz, length),
            slot: 0,
            length,
            peaks: (0.0, 0.0),
            // A tone that fades is forgotten in about a second.
            decay: (-1.0 / hz).exp(),
            phase: 0.0,
            step: BAUD / hz,
            timing: (0.0, 0.0),
            power: 0.0,
            forget: (-1.0 / (TIMING_SECONDS * hz)).exp(),
        }
    }

    /// Move the end of a bit by `late` bits.
    fn shift(&mut self, late: f64) {
        self.phase -= late;
        let (sin, cos) = (TAU * late).sin_cos();
        let (x, y) = self.timing;
        self.timing = (x * cos + y * sin, y * cos - x * sin);
    }

    /// The last bit, above zero for a B. Its size says how clear it was.
    fn push(&mut self, sample: f32) -> Option<f32> {
        // One bad sample would stay in the running sums for good.
        let sample = if sample.is_finite() {
            f64::from(sample)
        } else {
            0.0
        };
        let powers = (
            self.high.push(sample, self.slot),
            self.low.push(sample, self.slot),
        );
        self.slot = (self.slot + 1) % self.length;
        let (high, low) = (powers.0.sqrt(), powers.1.sqrt());
        self.peaks.0 = high.max(self.peaks.0 * self.decay);
        self.peaks.1 = low.max(self.peaks.1 * self.decay);
        let now = high - low - (self.peaks.0 - self.peaks.1) / 2.0;

        // The filters give the most where they hold exactly one bit. Noise
        // gives the same everywhere and averages out.
        let (sin, cos) = (TAU * self.phase).sin_cos();
        let power = now * now;
        self.timing.0 = self.timing.0 * self.forget + power * cos;
        self.timing.1 = self.timing.1 * self.forget + power * sin;
        self.power = self.power * self.forget + power;
        self.phase += self.step;
        if self.phase < 1.0 {
            return None;
        }
        self.phase -= 1.0;
        if self.power > SILENCE {
            // Late is a positive angle. The size of the average says how much
            // to trust it.
            let size = self.timing.0.hypot(self.timing.1) / self.power;
            let late = self.timing.1.atan2(self.timing.0) / TAU;
            self.shift(late * size.min(0.2));
        }
        let full = (self.peaks.0 + self.peaks.1) / 2.0;
        // A crash of static counts for no more than a clear bit.
        Some(if full > SILENCE {
            (now / full).clamp(-1.0, 1.0) as f32
        } else {
            0.0
        })
    }
}

/// Seven bits as a code, by their signs.
fn hard(bits: impl Iterator<Item = f32>) -> u8 {
    bits.fold(0, |code, bit| code << 1 | u8::from(bit > 0.0))
}

/// What joining two copies gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Joined {
    Code(u8),
    Lost,
    Pause,
    End,
    Gone,
}

/// Finds and keeps the place of characters, and joins their two copies.
#[derive(Clone, Debug, Default)]
struct Joiner {
    bits: VecDeque<f32>,
    /// Bits until the next pair is whole. None without a place.
    due: Option<usize>,
    /// Since a place was first good enough: the best score, how many bits ago
    /// that was, and the bits left to look for a better one.
    choice: Option<(usize, usize, usize)>,
    ends: usize,
    paused: bool,
}

impl Joiner {
    fn code(&self, at: usize) -> u8 {
        hard(self.bits.range(at..at + BITS).copied())
    }

    /// How well characters are in place in the window of pairs from bit
    /// `from`: parts of a hundred that agree, and characters that are whole.
    fn agreement(&self, from: usize) -> (usize, usize) {
        let same = |a: u8, b: u8| BITS - (a ^ b).count_ones() as usize;
        let (mut twice, mut phasing, mut whole) = (0, 0, 0);
        for n in 0..WINDOW {
            let first = self.code(from + n * PAIR);
            let second = self.code(from + n * PAIR + APART);
            twice += 2 * same(first, second);
            phasing += same(first, PHASING_2) + same(second, PHASING_1);
            whole += usize::from(is_whole(first)) + usize::from(is_whole(second));
        }
        (twice.max(phasing) * 100 / (WINDOW * PAIR), whole)
    }

    fn push(&mut self, bit: f32, out: &mut Vec<Joined>) {
        self.bits.push_back(bit);
        if self.bits.len() < KEPT {
            return;
        }
        while self.bits.len() > KEPT {
            self.bits.pop_front();
        }
        match self.due {
            Some(1) => {
                self.due = Some(PAIR);
                self.join(KEPT - APART - BITS, out);
                if self.ends >= 2 {
                    *self = Self::default();
                    out.push(Joined::End);
                    return;
                }
                let (agree, whole) = self.agreement(NEWEST);
                if agree < GONE || whole < WHOLE_GONE {
                    *self = Self::default();
                    out.push(Joined::Gone);
                }
            }
            Some(due) => self.due = Some(due - 1),
            None => self.seek(out),
        }
    }

    fn seek(&mut self, out: &mut Vec<Joined>) {
        let (agree, whole) = self.agreement(NEWEST);
        // One bit off its place most bits agree still, and few characters
        // are whole.
        let score = agree * WINDOW * BITS / 100 + 2 * whole;
        self.choice = match self.choice {
            None if agree < FOUND || whole < WHOLE_FOUND => return,
            None => Some((score, 0, PAIR - 1)),
            Some((best, ago, left)) if score <= best => Some((best, ago + 1, left - 1)),
            Some((.., left)) => Some((score, 0, left - 1)),
        };
        let Some((_, ago, 0)) = self.choice else {
            return;
        };
        self.choice = None;
        // Read what is kept, then go on from there.
        for n in 0..WINDOW {
            self.join(NEWEST - ago + n * PAIR, out);
        }
        self.due = Some(PAIR - ago);
    }

    /// Join the first copy at bit `at` with its second.
    fn join(&mut self, at: usize, out: &mut Vec<Joined>) {
        let (first, second) = (self.code(at), self.code(at + APART));
        let far = |a: u8, b: u8| (a ^ b).count_ones();
        let code = if is_whole(first) && first == second {
            first
        } else if far(first, PHASING_2) + far(second, PHASING_1) <= 2 {
            self.ends = 0;
            if !std::mem::replace(&mut self.paused, true) {
                out.push(Joined::Pause);
            }
            return;
        } else {
            let both = hard((at..at + BITS).map(|n| self.bits[n] + self.bits[n + APART]));
            match (is_whole(both), is_whole(first), is_whole(second)) {
                (true, ..) => both,
                (_, true, false) => first,
                (_, false, true) => second,
                _ => 0,
            }
        };
        self.ends = if code == PHASING_1 { self.ends + 1 } else { 0 };
        // Neither phasing signal prints anything.
        if code != PHASING_1 && code != PHASING_2 {
            self.paused = false;
            out.push(ita2_of(code).map_or(Joined::Lost, Joined::Code));
        }
    }
}

/// First bit of the window that ends with the newest bit.
const NEWEST: usize = KEPT - WINDOW * PAIR - APART + BITS;

/// Audio to characters. Any sample rate that holds both tones works. A change
/// of rate starts over.
#[derive(Clone, Debug)]
pub struct SitorReceiver {
    config: SitorConfig,
    slicer: Option<Slicer>,
    joiner: Joiner,
    printer: Printer,
}

impl SitorReceiver {
    #[must_use]
    pub fn new(config: SitorConfig) -> Self {
        Self {
            config,
            slicer: None,
            joiner: Joiner::default(),
            // A shift holds until the next one.
            printer: Printer::new(false),
        }
    }

    /// Start over after a gap or a retune.
    pub fn reset(&mut self) {
        *self = Self::new(self.config);
    }

    /// # Errors
    ///
    /// The tones do not fit in audio at `rate`.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Heard>,
    ) -> Result<(), ModeError> {
        if self.slicer.as_ref().is_none_or(|s| s.rate != rate) {
            self.config.check(rate)?;
            self.reset();
        }
        let config = self.config;
        let slicer = self
            .slicer
            .get_or_insert_with(|| Slicer::new(&config, rate));
        let mut joined = Vec::new();
        for &sample in samples {
            if let Some(bit) = slicer.push(sample) {
                self.joiner.push(bit, &mut joined);
            }
        }
        for item in joined {
            out.push(match item {
                Joined::Code(code) => match self.printer.print(code) {
                    Some(ch) => Heard::Character(ch),
                    None => continue,
                },
                Joined::Lost => Heard::Character(LOST),
                Joined::Pause => Heard::Pause,
                Joined::End => Heard::End,
                Joined::Gone => Heard::Gone,
            });
            if matches!(item, Joined::End | Joined::Gone) {
                self.printer.reset();
            }
        }
        Ok(())
    }
}

/// Decoder for the SITOR-B and NAVTEX rows of the catalog: the text as it
/// comes. [`crate::navtex`] makes messages of it.
#[derive(Clone, Debug)]
pub struct SitorDecoder {
    id: &'static str,
    receiver: SitorReceiver,
}

impl SitorDecoder {
    #[must_use]
    pub fn new(config: SitorConfig) -> Self {
        Self::named("sitor-b", config)
    }

    pub(crate) fn named(id: &'static str, config: SitorConfig) -> Self {
        Self {
            id,
            receiver: SitorReceiver::new(config),
        }
    }
}

impl ModeDecoder for SitorDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode(self.id).expect("both are catalog rows")
    }

    fn reset(&mut self) {
        self.receiver.reset();
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        let mut heard = Vec::new();
        self.receiver.push(samples, rate, &mut heard)?;
        for item in heard {
            if let Heard::Character(ch) = item {
                out.push(DecodeEvent {
                    mode_id: self.id.to_string(),
                    text: ch.to_string(),
                    snr_db: None,
                    offset_hz: Some(self.receiver.config.centre_hz as f32),
                });
            }
        }
        Ok(())
    }
}

/// Encoder for the same rows. It makes test signals. No part of the program
/// that keys a radio offers it: these are distress and safety broadcasts.
#[derive(Clone, Debug)]
pub struct SitorEncoder {
    id: &'static str,
    config: SitorConfig,
}

impl SitorEncoder {
    pub(crate) fn new(id: &'static str, config: SitorConfig) -> Self {
        Self { id, config }
    }
}

impl ModeEncoder for SitorEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode(self.id).expect("both are catalog rows")
    }

    /// `text` between phasing signals and the end of a transmission.
    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.config.check(rate)?;
        // M.625 starts the text with a new line, M.540 with ZCZC.
        let start = if text.starts_with("ZCZC") { "" } else { "\n" };
        let codes = ita2::codes(&format!("{start}{text}"))
            .ok_or_else(|| ModeError::Alphabet(self.info().name.to_string()))?;
        let mut first = vec![PHASING_2; PHASING_PAIRS];
        first.extend(codes.iter().map(|code| CODES[usize::from(*code)]));
        first.extend([PHASING_1; 17]);
        let second = |n: usize| match n.checked_sub(2) {
            Some(n) if n >= PHASING_PAIRS => first[n],
            _ => PHASING_1,
        };
        let sent = (0..first.len()).flat_map(|n| [first[n], second(n)]);

        let hz = f64::from(rate.hz());
        let bit = hz / BAUD;
        let (high, low) = self.config.tones();
        let total = (first.len() * PAIR) as f64 * bit;
        let ramp = RAMP_SECONDS * hz;
        let (mut n, mut end, mut phase) = (0.0, 0.0, 0.0_f64);
        for code in sent {
            for place in (0..BITS).rev() {
                end += bit;
                let tone = if code >> place & 1 == 1 { high } else { low };
                while n < end {
                    let level = (n / ramp).min((total - n) / ramp).clamp(0.0, 1.0);
                    out.push((AMPLITUDE * level * phase.sin()) as f32);
                    phase = (phase + TAU * tone / hz) % TAU;
                    n += 1.0;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_table_is_whole() {
        let mut all: Vec<u8> = CODES.to_vec();
        all.extend([PHASING_1, PHASING_2, seven(b"BBYYBBY")]);
        assert!(all.iter().all(|code| is_whole(*code)));
        all.sort_unstable();
        all.dedup();
        // Every way to choose four of seven, each once.
        assert_eq!(all.len(), 35);
    }
}
