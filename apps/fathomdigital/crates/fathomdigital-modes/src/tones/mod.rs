//! DominoEX, THOR, MFSK, Olivia and Contestia: text as a row of tones, one at a time. And
//! MT63, which has 64 at once.
//!
//! Written from descriptions by the authors of the modes: "MFSK16" and its
//! specification, "DominoEX" and "DominoEX Technical Information" (Greenman),
//! and the pages on their alphabets, code and interleaver (Porcino, Greenman).
//!
//! In MFSK each of 8, 16 or 32 tones is a number of its own. In DominoEX and THOR
//! the number is in the step from one of 18 tones to the next, two more than
//! the number and round the end, so tuning does not matter and no tone comes
//! twice in a row. DominoEX sends its alphabet as it is. THOR and MFSK send
//! theirs with error correction.
//!
//! The descriptions do not have the codes of THOR's second text, so that text
//! is not shown.

mod code;
mod find;
mod letters;
mod mt63;
mod olivia;
mod receive;
mod spectra;
mod walsh;

use std::f64::consts::TAU;

use fathomdigital_core::{ModeEncoder, ModeError, ModeInfo, SampleRate};

pub use find::{TonesFinder, TonesSignal};
pub use receive::TonesDecoder;

const AMPLITUDE: f64 = 0.5;
/// The lowest tone at the start of MFSK, in symbols. THOR starts with as many
/// zeros.
const LEAD: usize = 8;
/// Idle characters at the start of DominoEX, three symbols each.
const DOMINO_LEAD: usize = 6;
/// And at its end.
const DOMINO_TAIL: usize = 3;
/// How long the level takes to rise and fall at the ends, seconds.
const EDGE_S: f64 = 0.005;

/// A row of the catalog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tones {
    pub id: &'static str,
    /// Symbols a second.
    pub baud: f64,
    pub(crate) kind: Kind,
    /// From one tone to the next, in symbol rates.
    spacing: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Domino,
    Thor,
    /// With this many bits to a tone.
    Mfsk(usize),
    /// The same.
    Olivia(usize),
    Contestia(usize),
    /// Whether it spreads a character over twice the time.
    Mt63 {
        long: bool,
    },
}

impl Kind {
    fn bits(self) -> usize {
        match self {
            Self::Mfsk(bits) | Self::Olivia(bits) | Self::Contestia(bits) => bits,
            _ => 4,
        }
    }
}

const fn tones(id: &'static str, kind: Kind, baud: f64, spacing: usize) -> Tones {
    Tones {
        id,
        baud,
        kind,
        spacing,
    }
}

const ALL: [Tones; 40] = [
    tones("dominoex-4", Kind::Domino, 8_000.0 / 2_048.0, 2),
    tones("dominoex-5", Kind::Domino, 11_025.0 / 2_048.0, 2),
    tones("dominoex-8", Kind::Domino, 16_000.0 / 2_048.0, 2),
    tones("dominoex-11", Kind::Domino, 11_025.0 / 1_024.0, 1),
    tones("dominoex-16", Kind::Domino, 16_000.0 / 1_024.0, 1),
    tones("dominoex-22", Kind::Domino, 22_050.0 / 1_024.0, 1),
    tones("thor-4", Kind::Thor, 8_000.0 / 2_048.0, 2),
    tones("thor-5", Kind::Thor, 11_025.0 / 2_048.0, 2),
    tones("thor-8", Kind::Thor, 16_000.0 / 2_048.0, 2),
    tones("thor-11", Kind::Thor, 11_025.0 / 1_024.0, 1),
    tones("thor-16", Kind::Thor, 16_000.0 / 1_024.0, 1),
    tones("thor-22", Kind::Thor, 22_050.0 / 1_024.0, 1),
    tones("mfsk4", Kind::Mfsk(5), 8_000.0 / 2_048.0, 1),
    tones("mfsk8", Kind::Mfsk(5), 7.8125, 1),
    tones("mfsk11", Kind::Mfsk(4), 11_025.0 / 1_024.0, 1),
    tones("mfsk16", Kind::Mfsk(4), 15.625, 1),
    tones("mfsk22", Kind::Mfsk(4), 22_050.0 / 1_024.0, 1),
    tones("mfsk31", Kind::Mfsk(3), 31.25, 1),
    tones("mfsk32", Kind::Mfsk(4), 31.25, 1),
    tones("mfsk64", Kind::Mfsk(4), 62.5, 1),
    tones("olivia-4-125", Kind::Olivia(2), 125.0 / 4.0, 1),
    tones("olivia-4-250", Kind::Olivia(2), 250.0 / 4.0, 1),
    tones("olivia-8-250", Kind::Olivia(3), 250.0 / 8.0, 1),
    tones("olivia-8-500", Kind::Olivia(3), 500.0 / 8.0, 1),
    tones("olivia-16-500", Kind::Olivia(4), 500.0 / 16.0, 1),
    tones("olivia-16-1000", Kind::Olivia(4), 1_000.0 / 16.0, 1),
    tones("olivia-32-1000", Kind::Olivia(5), 1_000.0 / 32.0, 1),
    tones("contestia-4-125", Kind::Contestia(2), 125.0 / 4.0, 1),
    tones("contestia-4-250", Kind::Contestia(2), 250.0 / 4.0, 1),
    tones("contestia-8-250", Kind::Contestia(3), 250.0 / 8.0, 1),
    tones("contestia-8-500", Kind::Contestia(3), 500.0 / 8.0, 1),
    tones("contestia-16-500", Kind::Contestia(4), 500.0 / 16.0, 1),
    tones("contestia-16-1000", Kind::Contestia(4), 1_000.0 / 16.0, 1),
    tones("contestia-32-1000", Kind::Contestia(5), 1_000.0 / 32.0, 1),
    tones("mt63-500-short", Kind::Mt63 { long: false }, 5.0, 1),
    tones("mt63-500-long", Kind::Mt63 { long: true }, 5.0, 1),
    tones("mt63-1000-short", Kind::Mt63 { long: false }, 10.0, 1),
    tones("mt63-1000-long", Kind::Mt63 { long: true }, 10.0, 1),
    tones("mt63-2000-short", Kind::Mt63 { long: false }, 20.0, 1),
    tones("mt63-2000-long", Kind::Mt63 { long: true }, 20.0, 1),
];

impl Tones {
    /// Every row, by family and slowest first.
    pub const ALL: [Self; 40] = ALL;

    /// The rows that [`TonesFinder`] looks for. Letters of
    /// MFSK64 come out of other signals by chance, as it is so fast.
    fn found() -> impl Iterator<Item = Self> {
        let left_out = |mode: &Self| {
            matches!(
                mode.kind,
                Kind::Olivia(_) | Kind::Contestia(_) | Kind::Mt63 { .. }
            ) || mode.id == "mfsk64"
        };
        Self::ALL.into_iter().filter(move |mode| !left_out(mode))
    }

    fn count(&self) -> usize {
        match self.kind {
            Kind::Mfsk(bits) | Kind::Olivia(bits) | Kind::Contestia(bits) => 1 << bits,
            Kind::Mt63 { .. } => 64,
            _ => 18,
        }
    }

    /// From the lowest tone to the highest, with room for the keying.
    #[must_use]
    pub fn width_hz(&self) -> f64 {
        if matches!(self.kind, Kind::Mt63 { .. }) {
            return self.baud * 100.0;
        }
        self.baud * (self.spacing * (self.count() - 1) + 1) as f64
    }

    fn info(&self) -> ModeInfo {
        crate::mode(self.id).expect("every row is in the catalog")
    }
}

/// Where a signal is in the audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TonesConfig {
    pub mode: Tones,
    /// Halfway between the lowest and the highest tone.
    pub centre_hz: f64,
    /// The sideband turns the tones upside down.
    pub reverse: bool,
}

impl TonesConfig {
    /// Around 1500 Hz on upper sideband. MT63 has its lowest tone at 500 Hz, as
    /// in the program of its author.
    #[must_use]
    pub fn new(mode: Tones) -> Self {
        let mt63 = matches!(mode.kind, Kind::Mt63 { .. });
        Self {
            mode,
            centre_hz: if mt63 {
                500.0 + mode.width_hz() / 2.0
            } else {
                1_500.0
            },
            reverse: false,
        }
    }

    fn check(&self, rate: SampleRate) -> Result<(), ModeError> {
        let (hz, half) = (f64::from(rate.hz()), self.mode.width_hz() / 2.0);
        // Negated so that a centre that is not a number is refused too.
        if !(self.centre_hz - half > 0.0 && self.centre_hz + half < hz * 0.45) {
            return Err(ModeError::Invalid(
                "the signal is outside the audio at this sample rate",
            ));
        }
        Ok(())
    }
}

/// The tone for `number` after the tone `last`, and back.
fn step(last: usize, number: usize) -> usize {
    (last + number + 2) % 18
}

/// The order of tones in which neighbours differ in one bit.
fn gray(tone: usize) -> usize {
    tone ^ tone >> 1
}

/// Encoder for the rows in [`Tones::ALL`].
#[derive(Clone, Debug)]
pub struct TonesEncoder {
    config: TonesConfig,
}

impl TonesEncoder {
    #[must_use]
    pub fn new(config: TonesConfig) -> Self {
        Self { config }
    }

    /// The tones of `text`, 0 the lowest.
    fn tones(&self, text: &str) -> Option<Vec<usize>> {
        let kind = self.config.mode.kind;
        if kind == Kind::Domino {
            let mut numbers = Vec::new();
            (0..DOMINO_LEAD).for_each(|_| letters::domino_idle(&mut numbers));
            numbers.extend(letters::domino(text)?);
            // The start of another character ends the last one. Some receivers
            // look ahead for longer.
            (0..DOMINO_TAIL).for_each(|_| letters::domino_idle(&mut numbers));
            return Some(walk(numbers.into_iter().map(usize::from)));
        }
        let size = kind.bits();
        // Fewer bits to a tone need more tones, until the receiver is sure.
        let lead = if size < 4 { 4 * LEAD } else { LEAD };
        let mut bits = vec![false; lead * size / 2];
        letters::binary_idle(&mut bits);
        bits.extend(letters::binary(text)?);
        letters::binary_idle(&mut bits);
        // Some receivers are later with THOR than this code asks for.
        if kind == Kind::Thor {
            (0..2).for_each(|_| letters::binary_idle(&mut bits));
        }
        // Zeros, until the receiver has the last bit.
        let rest = (size - 1) * code::spread(size) * size / 2 + code::DEPTH + size;
        bits.resize((bits.len() + rest).next_multiple_of(size), false);
        let mut spread = code::Spread::new(size, true);
        let numbers = code::encode(&bits)
            .chunks(size)
            .map(|chunk| {
                let mut symbol = chunk.to_vec();
                spread.push(&mut symbol);
                symbol.iter().fold(0, |n, bit| n << 1 | usize::from(*bit))
            })
            .collect::<Vec<_>>();
        Some(if kind == Kind::Thor {
            walk(numbers.into_iter())
        } else {
            let place = |n| (0..1 << size).position(|tone| gray(tone) == n).unwrap_or(0);
            numbers.into_iter().map(place).collect()
        })
    }
}

fn walk(numbers: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut last = 0;
    numbers
        .map(|number| {
            last = step(last, number);
            last
        })
        .collect()
}

impl ModeEncoder for TonesEncoder {
    fn info(&self) -> ModeInfo {
        self.config.mode.info()
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.config.check(rate)?;
        let config = &self.config;
        let made = match config.mode.kind {
            Kind::Olivia(_) | Kind::Contestia(_) => olivia::encode(config, text, rate, out),
            Kind::Mt63 { long } => mt63::encode(config, text, long, rate, out),
            _ => (self.tones(text)).map(|tones| self.sound(&tones, rate, out)),
        };
        made.ok_or_else(|| ModeError::Alphabet(self.info().name.to_string()))
    }
}

impl TonesEncoder {
    fn sound(&self, tones: &[usize], rate: SampleRate, out: &mut Vec<f32>) {
        let mode = &self.config.mode;
        let hz = f64::from(rate.hz());
        let symbol = hz / mode.baud;
        let total = (tones.len() as f64 * symbol).round() as usize;
        let middle = (mode.count() - 1) as f64 / 2.0;
        let side = if self.config.reverse { -1.0 } else { 1.0 };
        let edge = EDGE_S * hz;
        let mut phase = 0.0_f64;
        out.reserve(total);
        for n in 0..total {
            let tone = tones[((n as f64 / symbol) as usize).min(tones.len() - 1)];
            let off = (tone as f64 - middle) * mode.spacing as f64 * mode.baud;
            let near = ((n.min(total - 1 - n) as f64 + 0.5) / edge).min(1.0);
            let level = AMPLITUDE * (near * TAU / 4.0).sin().powi(2);
            out.push((level * phase.sin()) as f32);
            phase = (phase + TAU * (self.config.centre_hz + side * off) / hz) % TAU;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_and_weights_are_those_of_the_descriptions() {
        let weights = [0, 1, 3, 2, 6, 7, 5, 4, 12, 13, 15, 14, 10, 11, 9, 8];
        assert_eq!(std::array::from_fn(gray), weights);
        for (id, baud) in [
            ("dominoex-11", 10.766),
            ("thor-5", 5.383),
            ("mfsk16", 15.625),
        ] {
            let mode = ALL.iter().find(|mode| mode.id == id).unwrap();
            assert!((mode.baud - baud).abs() < 0.001, "{id}");
        }
    }

    #[test]
    fn no_tone_comes_twice_and_every_step_reads_back() {
        for last in 0..18 {
            for number in 0..16 {
                let off = step(last, number) as i32 - last as i32;
                // "Two subtracted, or if the difference is negative, 16 added."
                let read = if off < 0 { off + 16 } else { off - 2 };
                assert_eq!(read, number as i32);
            }
        }
    }

    #[test]
    fn the_second_text_of_dominoex_is_shown_apart() {
        let config = TonesConfig::new(ALL[4]);
        let mut numbers = Vec::new();
        (0..6).for_each(|_| letters::domino_idle(&mut numbers));
        numbers.extend(letters::domino("de N0CALL").unwrap());
        numbers.extend(letters::domino_second("N0CALL in FN31 "));
        numbers.extend(letters::domino("k").unwrap());
        letters::domino_idle(&mut numbers);
        let tones = walk(numbers.into_iter().map(usize::from));
        let mut pcm = Vec::new();
        TonesEncoder::new(config).sound(&tones, SampleRate::HZ_8K, &mut pcm);
        let mut out = Vec::new();
        let mut decoder = TonesDecoder::new(config);
        fathomdigital_core::ModeDecoder::push_samples(
            &mut decoder,
            &pcm,
            SampleRate::HZ_8K,
            &mut out,
        )
        .unwrap();
        let read: String = out.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(read, "de N0CALL\n[N0CALL in FN31 ]\nk");
    }

    #[test]
    fn mfsk_starts_with_the_lowest_tone() {
        let mode = ALL[13];
        let tones = TonesEncoder::new(TonesConfig::new(mode))
            .tones("K")
            .unwrap();
        assert!(tones[..LEAD].iter().all(|tone| *tone == 0));
        assert!(tones[tones.len() - 4..].iter().all(|tone| *tone == 0));
        assert!(tones.iter().any(|tone| *tone > 7));
    }
}
