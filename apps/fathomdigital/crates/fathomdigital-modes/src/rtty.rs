//! Radioteletype: two-tone start-stop signalling with the ITA2 alphabet.
//!
//! Written from ITU-T Recommendation S.1 (alphabet and start-stop signals)
//! and the usual amateur parameters: 45.45, 50 or 75 baud, 170 Hz shift, one
//! start bit, five data bits and one and a half stop bits. Rest, stop and a
//! 1 bit are mark; start and a 0 bit are space.
//!
//! The transmitter is one phase-continuous tone. The receiver mixes each tone
//! to zero and sums it over one bit, which is the matched filter for a square
//! keyed tone. The larger tone wins, after allowing for one tone being weaker
//! than the other. Characters are held back until a few in a row look like
//! keying, so noise prints little.

use std::f64::consts::TAU;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use crate::ita2::{self, Printer};

/// Bits in a character after the start bit.
const DATA_BITS: u32 = 5;
const STOP_BITS: f64 = 1.5;
/// Length of a character in bits.
pub(crate) const CHARACTER_BITS: f64 = 1.0 + DATA_BITS as f64 + STOP_BITS;
/// Letters-shift codes sent before the text so the receiver can settle.
const LEAD_IN: usize = 4;
const AMPLITUDE: f64 = 0.5;
/// Ramp at both ends of a transmission.
const RAMP_SECONDS: f64 = 0.005;
/// Characters averaged by the squelch.
const SQUELCH_CHARACTERS: usize = 3;
/// Average tone contrast that opens the squelch. Noise averages 0.5.
pub(crate) const SQUELCH_CONTRAST: f64 = 0.72;
/// Tone power under this is silence, not a signal.
const SILENCE: f64 = 1e-12;

/// Speed of a signal, one per catalog row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RttySpeed {
    /// 45.45 baud: 22 ms a bit.
    Baud45,
    /// 50 baud: 20 ms a bit.
    Baud50,
    /// 75 baud.
    Baud75,
}

impl RttySpeed {
    /// Every speed, slowest first.
    pub const ALL: [Self; 3] = [Self::Baud45, Self::Baud50, Self::Baud75];

    /// Bits a second.
    #[must_use]
    pub fn baud(self) -> f64 {
        match self {
            Self::Baud45 => 1000.0 / 22.0,
            Self::Baud50 => 50.0,
            Self::Baud75 => 75.0,
        }
    }

    /// Catalog id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Baud45 => "rtty-45",
            Self::Baud50 => "rtty-50",
            Self::Baud75 => "rtty-75",
        }
    }
}

/// Where a signal is in the audio and how it is keyed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RttyConfig {
    pub speed: RttySpeed,
    /// Distance between the tones.
    pub shift_hz: f64,
    /// Audio frequency halfway between the tones.
    pub centre_hz: f64,
    /// Mark is the lower audio tone, which is right for lower sideband.
    /// Set this when it is the higher one, as on upper sideband.
    pub reverse: bool,
    /// Go back to letters after a space when receiving.
    pub unshift_on_space: bool,
}

impl RttyConfig {
    /// 170 Hz shift on 2125 and 2295 Hz, mark low, unshift on space.
    #[must_use]
    pub fn new(speed: RttySpeed) -> Self {
        Self {
            speed,
            shift_hz: 170.0,
            centre_hz: 2210.0,
            reverse: false,
            unshift_on_space: true,
        }
    }

    /// Mark and space tones in hertz.
    #[must_use]
    pub fn tones(&self) -> (f64, f64) {
        let half = self.shift_hz / 2.0;
        if self.reverse {
            (self.centre_hz + half, self.centre_hz - half)
        } else {
            (self.centre_hz - half, self.centre_hz + half)
        }
    }

    /// Check the tones against `rate`.
    fn check(&self, rate: SampleRate) -> Result<(), ModeError> {
        if !self.shift_hz.is_finite() || self.shift_hz < self.speed.baud() {
            return Err(ModeError::Invalid("RTTY shift is less than the speed"));
        }
        let half = self.shift_hz / 2.0;
        // Negated so that a centre that is not a number is refused too.
        if !(self.centre_hz - half > 0.0 && self.centre_hz + half < f64::from(rate.hz()) * 0.45) {
            return Err(ModeError::Invalid(
                "RTTY tones are outside the audio at this sample rate",
            ));
        }
        Ok(())
    }

    fn info(&self) -> ModeInfo {
        crate::mode(self.speed.id()).expect("every speed is a catalog row")
    }
}

/// Encoder for the RTTY rows of the catalog.
#[derive(Clone, Debug)]
pub struct RttyEncoder {
    config: RttyConfig,
}

impl RttyEncoder {
    #[must_use]
    pub fn new(config: RttyConfig) -> Self {
        Self { config }
    }
}

impl ModeEncoder for RttyEncoder {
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
        let codes =
            ita2::codes(text).ok_or_else(|| ModeError::Alphabet(self.info().name.to_string()))?;
        // (mark, length in bits), starting and ending at rest.
        let mut keying = vec![(true, CHARACTER_BITS)];
        for code in std::iter::repeat_n(ita2::LTRS, LEAD_IN).chain(codes) {
            keying.push((false, 1.0));
            keying.extend((0..DATA_BITS).map(|bit| (code >> bit & 1 == 1, 1.0)));
            keying.push((true, STOP_BITS));
        }
        keying.push((true, CHARACTER_BITS));

        let hz = f64::from(rate.hz());
        let bit = hz / self.config.speed.baud();
        let (mark, space) = self.config.tones();
        let bits: f64 = keying.iter().map(|(_, length)| length).sum();
        let total = (bits * bit).round();
        let ramp = RAMP_SECONDS * hz;
        out.reserve(total as usize);
        let (mut n, mut end, mut phase) = (0.0, 0.0, 0.0_f64);
        for (is_mark, length) in keying {
            // Ends are kept as fractions so rounding never adds up.
            end += length * bit;
            let step = TAU * if is_mark { mark } else { space } / hz;
            while n < end.min(total) {
                let level = (n / ramp).min((total - 1.0 - n) / ramp).min(1.0);
                out.push((AMPLITUDE * level * phase.sin()) as f32);
                phase = (phase + step) % TAU;
                n += 1.0;
            }
        }
        Ok(())
    }
}

/// One tone mixed to zero and summed over the last bit.
#[derive(Clone, Debug)]
pub(crate) struct ToneFilter {
    step: f64,
    phase: f64,
    history: Vec<(f64, f64)>,
    sum: (f64, f64),
}

impl ToneFilter {
    pub(crate) fn new(tone_hz: f64, rate_hz: f64, length: usize) -> Self {
        Self {
            step: TAU * tone_hz / rate_hz,
            phase: 0.0,
            history: vec![(0.0, 0.0); length],
            sum: (0.0, 0.0),
        }
    }

    /// Power of the tone over the last bit, 1 for a full-scale sine.
    pub(crate) fn push(&mut self, sample: f64, slot: usize) -> f64 {
        let (sin, cos) = self.phase.sin_cos();
        self.phase = (self.phase + self.step) % TAU;
        let new = (sample * cos, sample * sin);
        let old = std::mem::replace(&mut self.history[slot], new);
        self.sum.0 += new.0 - old.0;
        self.sum.1 += new.1 - old.1;
        let scale = 2.0 / self.history.len() as f64;
        (self.sum.0 * self.sum.0 + self.sum.1 * self.sum.1) * scale * scale
    }
}

/// A character being received.
#[derive(Clone, Copy, Debug)]
struct Character {
    /// Sample at which the filters crossed from mark to space.
    start: f64,
    /// Bit looked at next: 0 is the start bit, 6 the stop bit.
    bit: u32,
    code: u8,
    contrast: f64,
    levels: Levels,
    rested: bool,
}

/// Power of each tone summed over the bits it was on for and those it was not.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Levels {
    mark: (f64, f64),
    space: (f64, f64),
    /// Mark bits and space bits.
    bits: (f64, f64),
}

impl Levels {
    fn bit(&mut self, is_mark: bool, mark_power: f64, space_power: f64) {
        if is_mark {
            self.mark.0 += mark_power;
            self.space.1 += space_power;
            self.bits.0 += 1.0;
        } else {
            self.mark.1 += mark_power;
            self.space.0 += space_power;
            self.bits.1 += 1.0;
        }
    }

    pub(crate) fn add(&mut self, other: &Self) {
        self.mark.0 += other.mark.0;
        self.mark.1 += other.mark.1;
        self.space.0 += other.space.0;
        self.space.1 += other.space.1;
        self.bits.0 += other.bits.0;
        self.bits.1 += other.bits.1;
    }

    /// Both tones are `ratio` times stronger on than off, so they are keyed
    /// against each other and neither is noise or a steady carrier.
    pub(crate) fn both_keyed(&self, ratio: f64) -> bool {
        let (marks, spaces) = self.bits;
        self.mark.0 * spaces > ratio * self.mark.1 * marks
            && self.space.0 * marks > ratio * self.space.1 * spaces
    }
}

/// Filters for one sample rate.
#[derive(Clone, Debug)]
pub(crate) struct Receiver {
    rate: SampleRate,
    /// Samples in a bit.
    bit: f64,
    mark: ToneFilter,
    space: ToneFilter,
    slot: usize,
    /// Recent peak level of each tone.
    peaks: (f64, f64),
    decay: f64,
    now: f64,
    was_mark: bool,
    /// When mark last came on.
    rose: f64,
    character: Option<Character>,
}

/// What a finished character frame was.
pub(crate) enum Frame {
    Code {
        code: u8,
        contrast: f64,
        levels: Levels,
        /// Mark was on for a whole bit before the start, as it is after a
        /// stop bit and before a transmission's first character.
        rested: bool,
    },
    /// The stop bit was missing.
    Broken,
}

impl Receiver {
    pub(crate) fn new(config: &RttyConfig, rate: SampleRate) -> Self {
        let hz = f64::from(rate.hz());
        let bit = hz / config.speed.baud();
        let length = bit.round() as usize;
        let (mark, space) = config.tones();
        Self {
            rate,
            bit,
            mark: ToneFilter::new(mark, hz, length),
            space: ToneFilter::new(space, hz, length),
            slot: 0,
            peaks: (0.0, 0.0),
            // A tone that stops is forgotten over about eight characters.
            decay: (-1.0 / (8.0 * CHARACTER_BITS * bit)).exp(),
            now: 0.0,
            was_mark: false,
            rose: 0.0,
            character: None,
        }
    }

    pub(crate) fn push(&mut self, sample: f32) -> Option<Frame> {
        // One bad sample would stay in the running sums for good.
        let sample = if sample.is_finite() {
            f64::from(sample)
        } else {
            0.0
        };
        let mark_power = self.mark.push(sample, self.slot);
        let space_power = self.space.push(sample, self.slot);
        self.slot = (self.slot + 1) % self.mark.history.len();
        self.now += 1.0;

        let (mark, space) = (mark_power.sqrt(), space_power.sqrt());
        self.peaks.0 = mark.max(self.peaks.0 * self.decay);
        self.peaks.1 = space.max(self.peaks.1 * self.decay);
        // Halfway between the two levels each tone swings between, so a tone
        // that fades out still leaves the other one keyed on and off.
        let is_mark = mark - space > (self.peaks.0 - self.peaks.1) / 2.0;
        let fell = self.was_mark && !is_mark;
        if is_mark && !self.was_mark {
            self.rose = self.now;
        }
        self.was_mark = is_mark;

        let Some(mut character) = self.character else {
            if fell {
                self.character = Some(Character {
                    start: self.now,
                    bit: 0,
                    code: 0,
                    contrast: 0.0,
                    levels: Levels::default(),
                    rested: self.now - self.rose >= self.bit,
                });
            }
            return None;
        };
        // The filters cross half a bit after the edge and hold exactly one
        // whole bit half a bit later.
        if self.now < character.start + (0.5 + f64::from(character.bit)) * self.bit {
            return None;
        }
        let total = mark_power + space_power;
        if total > SILENCE {
            character.contrast += (mark_power - space_power).abs() / total;
        }
        character.levels.bit(is_mark, mark_power, space_power);
        let stop = DATA_BITS + 1;
        match character.bit {
            0 if is_mark => {
                self.character = None;
                return None;
            }
            0 => {}
            bit if bit == stop => {
                self.character = None;
                return Some(if is_mark {
                    Frame::Code {
                        code: character.code,
                        contrast: character.contrast / f64::from(stop + 1),
                        levels: character.levels,
                        rested: character.rested,
                    }
                } else {
                    Frame::Broken
                });
            }
            bit => character.code |= u8::from(is_mark) << (bit - 1),
        }
        character.bit += 1;
        self.character = Some(character);
        None
    }
}

/// Decoder for the RTTY rows of the catalog. Any sample rate that holds both
/// tones works. A change of rate starts over.
#[derive(Clone, Debug)]
pub struct RttyDecoder {
    config: RttyConfig,
    receiver: Option<Receiver>,
    printer: Printer,
    recent: [f64; SQUELCH_CHARACTERS],
    open: bool,
    /// Codes received while the squelch was making up its mind.
    held: Vec<u8>,
}

impl RttyDecoder {
    #[must_use]
    pub fn new(config: RttyConfig) -> Self {
        Self {
            config,
            receiver: None,
            printer: Printer::new(config.unshift_on_space),
            recent: [0.0; SQUELCH_CHARACTERS],
            open: false,
            held: Vec::with_capacity(SQUELCH_CHARACTERS),
        }
    }

    fn frame(&mut self, frame: Frame, out: &mut Vec<DecodeEvent>) {
        let (code, contrast) = match frame {
            Frame::Code { code, contrast, .. } => (Some(code), contrast),
            Frame::Broken => (None, 0.0),
        };
        self.recent.rotate_left(1);
        self.recent[SQUELCH_CHARACTERS - 1] = contrast;
        let average = self.recent.iter().sum::<f64>() / SQUELCH_CHARACTERS as f64;
        if average < SQUELCH_CONTRAST {
            if self.open {
                self.open = false;
                self.printer.reset();
            }
            // Keep what may turn out to be the start of a signal.
            if self.held.len() == SQUELCH_CHARACTERS - 1 {
                self.held.remove(0);
            }
            match code {
                Some(code) => self.held.push(code),
                None => self.held.clear(),
            }
            return;
        }
        self.open = true;
        self.held.extend(code);
        for code in std::mem::take(&mut self.held) {
            if let Some(ch) = self.printer.print(code) {
                out.push(DecodeEvent {
                    mode_id: self.config.speed.id().to_string(),
                    text: ch.to_string(),
                    snr_db: None,
                    offset_hz: Some(self.config.centre_hz as f32),
                });
            }
        }
    }
}

impl ModeDecoder for RttyDecoder {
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
            let frame = self.receiver.as_mut().and_then(|r| r.push(sample));
            if let Some(frame) = frame {
                self.frame(frame, out);
            }
        }
        Ok(())
    }
}
