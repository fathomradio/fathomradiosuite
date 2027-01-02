//! How evenly a station is keyed: its dits, dahs and the gaps between them.
//!
//! For a display that shows a fist. It measures one carrier whose speed the
//! decoder already knows, and nothing it finds goes back to the decoder.

use crate::envelope::{quadrature_envelope_iq, quadrature_envelope_with};

/// A key-down or the pause after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Element {
    /// Seconds from the start of the audio.
    pub at_s: f32,
    pub seconds: f32,
    pub key_down: bool,
}

/// One kind of element, in units of the average dit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lengths {
    pub count: usize,
    pub mean: f32,
    /// Standard deviation.
    pub spread: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fingering {
    pub elements: Vec<Element>,
    /// The average dit, in seconds. The lengths below count in these.
    pub dit_s: f32,
    pub dits: Lengths,
    /// Three when keyed by the book.
    pub dahs: Lengths,
    /// Pauses inside a letter. One by the book.
    pub inside: Lengths,
    /// Pauses between letters. Three by the book.
    pub between: Lengths,
    /// Pauses between words. Seven by the book.
    pub words: Lengths,
}

/// What the evenness of the elements says about how they are made. A guess
/// from one side: a very good hand looks like a keyer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Everything is even, the pauses between letters too: a computer or a
    /// keyer's memory.
    Machine,
    /// Even dits and dahs, with the pauses of a hand: a keyer with paddles.
    Keyer,
    /// Even dits, and dahs made by hand.
    SemiAutomatic,
    /// Dits and dahs made by hand.
    StraightKey,
}

impl Style {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Keyer => "keyer",
            Self::SemiAutomatic => "semiAutomatic",
            Self::StraightKey => "straightKey",
        }
    }
}

impl Fingering {
    /// How it seems to be keyed. `None` when there is too little, or when the
    /// spread could also come from noise. The limits come from made-up fists.
    #[must_use]
    pub fn style(&self) -> Option<Style> {
        if self.dits.count < 12 || self.dahs.count < 12 || self.between.count < 8 {
            return None;
        }
        let (dits, dahs) = (self.dits.spread, self.dahs.spread);
        if dits < 0.1 && dahs < 0.18 {
            let even = self.between.spread < 0.06 * self.between.mean;
            return Some(if even { Style::Machine } else { Style::Keyer });
        }
        if dahs < 0.25 {
            return None;
        }
        match dits {
            d if d < 0.09 => Some(Style::SemiAutomatic),
            d if d >= 0.11 => Some(Style::StraightKey),
            _ => None,
        }
    }
}

/// Fewer marks than this say nothing about a fist.
const FEWEST_MARKS: usize = 12;
/// Marks and pauses shorter than this share of a dit are noise.
const GLITCH: f32 = 0.35;
/// Marks this many times as strong as the pauses are keying. Noise alone
/// comes to about 3.
const CLEAR: f32 = 4.5;
/// A pause of more dits is the end of a message.
const LONGEST_WORD_PAUSE: f32 = 14.0;

/// Measure the carrier at `freq_hz` keyed at about `wpm`. `q` is the second
/// half of an I/Q recording. `None` when there is too little, or when the
/// keying does not stand clear of the noise.
#[must_use]
pub fn fingering(
    i: &[f32],
    q: Option<&[f32]>,
    sample_rate: u32,
    freq_hz: f32,
    wpm: f32,
) -> Option<Fingering> {
    if sample_rate == 0 || !(4.0..=80.0).contains(&wpm) || !freq_hz.is_finite() {
        return None;
    }
    let dit = 1.2 / wpm;
    // Averages over a third of a dit, so the edges stay where they are.
    let bandwidth = 3.0 / dit;
    let (env, rate) = match q {
        Some(q) => quadrature_envelope_iq(i, q, sample_rate, freq_hz, bandwidth, true),
        None => quadrature_envelope_with(i, sample_rate, freq_hz, bandwidth, true),
    };
    let mut runs = runs_of(&env, (0.4 * 60.0 * dit * rate) as usize)?;
    let glitch = GLITCH * dit * rate;
    absorb(&mut runs, glitch);
    // What is before the first mark and after the last is no pause.
    while runs.first().is_some_and(|run| !run.0) {
        runs.remove(0);
    }
    while runs.last().is_some_and(|run| !run.0) {
        runs.pop();
    }
    let elements: Vec<Element> = runs
        .iter()
        .map(|&(key_down, from, to)| Element {
            at_s: from / rate,
            seconds: (to - from) / rate,
            key_down,
        })
        .collect();
    let lengths = |down: bool| {
        elements
            .iter()
            .filter(move |e| e.key_down == down)
            .map(|e| e.seconds)
    };
    if lengths(true).count() < FEWEST_MARKS {
        return None;
    }
    let short: Vec<f32> = lengths(true).filter(|s| *s < 2.0 * dit).collect();
    // Without dits there is nothing to count in.
    if short.len() < 3 {
        return None;
    }
    let dit_s = short.iter().sum::<f32>() / short.len() as f32;
    let between = |down: bool, low: f32, high: f32| {
        let all: Vec<f32> = lengths(down)
            .filter(|s| (low * dit..high * dit).contains(s))
            .map(|s| s / dit_s)
            .collect();
        let count = all.len();
        let mean = all.iter().sum::<f32>() / count.max(1) as f32;
        let spread =
            (all.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / count.max(1) as f32).sqrt();
        Lengths {
            count,
            mean,
            spread,
        }
    };
    Some(Fingering {
        dit_s,
        dits: between(true, 0.0, 2.0),
        dahs: between(true, 2.0, 8.0),
        inside: between(false, 0.0, 2.0),
        between: between(false, 2.0, 5.0),
        words: between(false, 5.0, LONGEST_WORD_PAUSE),
        elements,
    })
}

/// Key-down or not, from and to, in envelope samples. The level that decides
/// lies halfway between the noise and the marks near it, so a slow fade is
/// followed. Edges are placed between two samples.
fn runs_of(env: &[f32], window: usize) -> Option<Vec<(bool, f32, f32)>> {
    let window = window.max(32);
    let mut levels = Vec::new();
    let mut part = Vec::new();
    for at in (0..env.len()).step_by(window) {
        part.clear();
        part.extend_from_slice(&env[at..(at + window).min(env.len())]);
        part.sort_unstable_by(f32::total_cmp);
        let pick = |share: f32| part[((part.len() - 1) as f32 * share) as usize];
        levels.push((pick(0.2), pick(0.9)));
    }
    let loudest = levels.iter().map(|l| l.1).fold(0.0, f32::max);
    // A part without keying takes the level of the loudest one, so its
    // noise is not read as marks.
    let slice: Vec<f32> = levels
        .iter()
        .map(|&(low, high)| {
            if high > CLEAR * low && high > 0.1 * loudest {
                0.5 * (low + high)
            } else {
                0.5 * loudest
            }
        })
        .collect();
    let keyed = levels.iter().filter(|(low, high)| *high > CLEAR * low);
    keyed.clone().next()?;
    let level = |n: usize| {
        let x = (n as f32 / window as f32 - 0.5).max(0.0);
        let at = (x as usize).min(slice.len() - 1);
        let next = slice[(at + 1).min(slice.len() - 1)];
        slice[at] + (next - slice[at]) * (x - at as f32).min(1.0)
    };
    let mut runs: Vec<(bool, f32, f32)> = Vec::new();
    let mut before = env.first().copied()? - level(0);
    let mut from = 0.0;
    for (n, value) in env.iter().enumerate().skip(1) {
        let now = value - level(n);
        if (now > 0.0) != (before > 0.0) {
            let edge = (n - 1) as f32 + before / (before - now);
            runs.push((before > 0.0, from, edge));
            from = edge;
        }
        before = now;
    }
    runs.push((before > 0.0, from, env.len() as f32));
    Some(runs)
}

/// Join runs across anything shorter than `least`, the shortest first.
fn absorb(runs: &mut Vec<(bool, f32, f32)>, least: f32) {
    loop {
        let shortest = (1..runs.len().saturating_sub(1))
            .map(|n| (n, runs[n].2 - runs[n].1))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((n, _)) = shortest.filter(|(_, length)| *length < least) else {
            return;
        };
        runs[n - 1].2 = runs[n + 1].2;
        runs.drain(n..=n + 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{render_audio, render_iq, Fist, Station};

    const TEXT: &str = "CQ CQ DE N0CALL N0CALL PARIS PARIS K";

    /// Without a rise time, which would shorten every mark at half height.
    fn heard(mut station: Station, seed: u64) -> Option<Fingering> {
        station.hard = true;
        let audio = render_audio(&[station], 8_000, 20.0, 0.02, seed);
        fingering(&audio, None, 8_000, 700.0, 22.0)
    }

    #[test]
    fn a_machine_keys_by_the_book() {
        let f = heard(Station::new(TEXT, 700.0, 22.0, 30.0), 1).unwrap();
        assert!((f.dit_s - 1.2 / 22.0).abs() < 0.003, "{}", f.dit_s);
        assert!((f.dahs.mean - 3.0).abs() < 0.15, "{:?}", f.dahs);
        assert!((f.inside.mean - 1.0).abs() < 0.15, "{:?}", f.inside);
        assert!((f.between.mean - 3.0).abs() < 0.2, "{:?}", f.between);
        assert!((f.words.mean - 7.0).abs() < 0.4, "{:?}", f.words);
        assert!(f.dits.spread < 0.08 && f.dahs.spread < 0.08, "{f:?}");
        // Marks and pauses take turns, and nothing overlaps.
        for pair in f.elements.windows(2) {
            assert_ne!(pair[0].key_down, pair[1].key_down);
            assert!((pair[0].at_s + pair[0].seconds - pair[1].at_s).abs() < 1.0e-3);
        }
        let marks: usize = crate::morse::encode_morse(TEXT)
            .chars()
            .filter(|c| matches!(c, '.' | '-'))
            .count();
        assert_eq!(f.dits.count + f.dahs.count, marks);
    }

    #[test]
    fn a_rough_fist_spreads_wider() {
        let mut by_hand = Station::new(TEXT, 700.0, 22.0, 30.0);
        by_hand.fist = Fist::Straight;
        by_hand.jitter = 0.2;
        let hand = heard(by_hand, 2).unwrap();
        let machine = heard(Station::new(TEXT, 700.0, 22.0, 30.0), 2).unwrap();
        assert!(
            hand.dits.spread > 2.0 * machine.dits.spread,
            "{:?} {:?}",
            hand.dits,
            machine.dits
        );
    }

    #[test]
    fn a_fade_is_followed() {
        let mut fading = Station::new(TEXT, 700.0, 22.0, 30.0);
        (fading.qsb_hz, fading.qsb_depth) = (0.2, 0.7);
        let f = heard(fading, 3).unwrap();
        assert!((f.dahs.mean - 3.0).abs() < 0.3, "{:?}", f.dahs);
    }

    #[test]
    fn noise_and_a_few_marks_say_nothing() {
        let noise = render_audio(&[], 8_000, 20.0, 0.02, 4);
        assert!(fingering(&noise, None, 8_000, 700.0, 22.0).is_none());
        assert_eq!(heard(Station::new("EE", 700.0, 22.0, 30.0), 5), None);
        assert_eq!(fingering(&[], None, 8_000, 700.0, 22.0), None);
        assert_eq!(fingering(&noise, None, 8_000, 700.0, f32::NAN), None);
        assert_eq!(fingering(&noise, None, 0, 700.0, 22.0), None);
    }

    #[test]
    fn iq_below_the_centre_works_the_same() {
        let mut station = Station::new(TEXT, -1_200.0, 22.0, 30.0);
        station.hard = true;
        let (i, q) = render_iq(&[station], 48_000, 20.0, 0.02, 6);
        let f = fingering(&i, Some(&q), 48_000, -1_200.0, 22.0).unwrap();
        assert!((f.dahs.mean - 3.0).abs() < 0.15, "{:?}", f.dahs);
    }

    /// A key-down for each dit and dah of `text`, lengths in dits by `mark` and
    /// `gap`, with noise.
    fn keyed(wpm: f32, snr_db: f32, seed: u64, bug: bool) -> Vec<f32> {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut uniform = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let dit = 1.2 / wpm;
        let rate = 8_000.0_f32;
        let mut audio = vec![0.0_f32; 2_000];
        for sign in crate::morse::encode_morse(TEXT).chars() {
            let (mark, gap) = match sign {
                '.' => (1.0, 1.0),
                '-' if bug => (2.6 + 1.6 * uniform(), 0.8 + 0.6 * uniform()),
                '-' => (3.0, 1.0),
                ' ' => (0.0, 1.6 + 1.5 * uniform()),
                _ => (0.0, 1.0 + 2.0 * uniform()),
            };
            for (dits, level) in [(mark, 0.3), (gap, 0.0)] {
                for _ in 0..(dits * dit * rate) as usize {
                    let t = audio.len() as f32 / rate;
                    audio.push(level * (std::f32::consts::TAU * 700.0 * t).sin());
                }
            }
        }
        let noise = 0.3 / 2.0_f32.sqrt() / 10.0_f32.powf(snr_db / 20.0);
        for v in &mut audio {
            let g: f32 = (0..12).map(|_| uniform()).sum::<f32>() - 6.0;
            *v += noise * g;
        }
        audio
    }

    #[test]
    fn the_way_of_sending_is_told_from_how_even_it_is() {
        let known = [
            ("machine", Style::Machine),
            ("paddle", Style::Keyer),
            ("hand gaps", Style::Keyer),
            ("bug", Style::SemiAutomatic),
            ("straight", Style::StraightKey),
        ];
        for (wpm, snr_db) in [(15.0, 30.0), (25.0, 10.0), (35.0, 0.0)] {
            for (name, style) in known {
                for seed in 1..=3 {
                    let audio = match name {
                        "bug" | "hand gaps" => keyed(wpm, snr_db, seed, name == "bug"),
                        _ => {
                            let mut station = Station::new(TEXT, 700.0, wpm, snr_db);
                            station.seed = seed;
                            station.fist = match name {
                                "machine" => Fist::Machine,
                                "paddle" => Fist::Paddle,
                                _ => Fist::Straight,
                            };
                            render_audio(&[station], 8_000, 40.0, 0.02, seed)
                        }
                    };
                    let f = fingering(&audio, None, 8_000, 700.0, wpm).unwrap();
                    assert_eq!(f.style(), Some(style), "{name} {wpm} {snr_db} {seed}");
                }
            }
        }
    }

    #[test]
    fn few_or_blurred_elements_have_no_style() {
        let short = heard(Station::new("CQ DE K1ABC", 700.0, 22.0, 30.0), 1).unwrap();
        assert_eq!(short.style(), None);
        let mut blurred = heard(Station::new(TEXT, 700.0, 22.0, 30.0), 1).unwrap();
        // Noise widens dits and dahs alike. A hand widens the dahs more.
        blurred.dits.spread = 0.15;
        blurred.dahs.spread = 0.15;
        assert_eq!(blurred.style(), None);
    }
}
