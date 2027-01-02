//! Finds the carriers, and keeps hold of them.
//!
//! The end of every symbol is sent before it as well, so the signal is like
//! itself 128 samples later, and that shows where the symbols begin and how
//! far off the carriers are, up to half the distance between them. A signal
//! that is one carrier off looks the same. But one frame is much like the
//! next, and then it is the opposite of the next: that tells the two apart.

use std::f32::consts::{PI, TAU};

use fathomdigital_dsp::Complex32;

use super::net::{Layer, Squeeze, Weights};
use super::signal::{middle_hz, width_hz, Carriers, BODY, RATE_HZ, REPEATED, SYMBOL};

/// Kept of the likeness from one symbol to the next.
const KEPT: f32 = 0.95;
/// Likeness that a signal has at least.
const LIKE: f32 = 0.38;
/// One tone is like itself everywhere. Symbols are only at one place.
const PEAK: f32 = 4.0;
/// Symbols in a row before a signal counts, and before another one does.
const SURE: usize = 5;
/// Symbols without a signal until it is given up.
const PATIENCE: usize = 75;
/// How slowly place and frequency follow.
const SLOW: f32 = 0.999;
const PLACE_GAIN: f32 = 0.002;
const CLOCK_GAIN: f32 = 2e-6;
const MOST_PPM: f32 = 250.0;
/// Another signal, when it is so far off.
const OTHER_HZ: f32 = 5.0;
/// Before the place gets to an edge it is moved by so many samples.
const SHIFT: usize = SYMBOL / 4;

/// Symbols over which one frame is compared with the next.
const COMPARED: usize = 16;
/// Below this a signal is not taken, as its carriers are one off.
const WRONG: f32 = 0.08;
const WRONG_KEPT: f32 = 0.96;
/// Below this, for a while, it was taken wrongly.
const WRONG_LATER: f32 = -0.05;
/// Which way it is off shows from samples so far apart.
const ASIDE: usize = 4;
const ASIDE_USUAL: f32 = 1.74;
const ASIDE_LEAST: f32 = 1.0;
const ASIDE_SYMBOLS: usize = 50;
const ASIDE_FOR: usize = 100;
const LONG: usize = (COMPARED + 2) * SYMBOL + ASIDE;

/// Kept of the likeness to the end of an over, and how much there has to be.
const END_KEPT: f32 = 0.7;
const END: f32 = 0.75;

const LEVEL_KEPT: f32 = 0.998_75;

pub(super) enum Heard {
    /// The carriers were found.
    Start,
    /// The numbers of a frame.
    Frame(Vec<f32>),
    /// The over ended with its last symbols.
    End,
    /// The signal is gone, or another one is in its place.
    Lost,
}

/// Tells the first symbol of a frame from the second.
struct Order {
    layers: [Layer; 3],
    odd: f32,
    even: f32,
}

impl Order {
    fn whole(&mut self, numbers: &[f32], odd: bool) -> bool {
        let [first, second, last] = &self.layers;
        let x = first.run(numbers, Squeeze::Relu);
        let x = second.run(&x, Squeeze::Relu);
        let sure = last.run(&x, Squeeze::Sigmoid)[0];
        let (this, other) = if odd {
            (&mut self.odd, self.even)
        } else {
            (&mut self.even, self.odd)
        };
        *this = SLOW * *this + (1.0 - SLOW) * sure;
        *this > other
    }
}

struct Held {
    /// Where a symbol begins.
    place: f32,
    /// How fast that moves, in samples a symbol.
    drift: f32,
    off_hz: f32,
    phase: Complex32,
    frame: Vec<Complex32>,
    without: usize,
    another: usize,
    ending: f32,
    right: f32,
}

pub(super) struct Finder {
    carriers: Carriers,
    order: Order,
    level: f32,
    /// The newest samples. The last three symbols are searched.
    past: Vec<Complex32>,
    like: Vec<Complex32>,
    held: Option<Held>,
    seen: usize,
    odd: bool,
    /// Best likeness.
    best: f32,
    /// One frame compared with the next.
    right: f32,
    aside: Complex32,
    aside_symbols: usize,
    /// Symbols since a signal was refused.
    since_wrong: usize,
    /// It is one carrier too high (1) or too low (-1).
    pub(super) carrier_off: i8,
}

impl Finder {
    pub(super) fn new(weights: &mut Weights) -> Self {
        Self {
            carriers: Carriers::new(),
            order: Order {
                layers: ["sync_dense1", "sync_dense2", "sync_dense3"].map(|n| weights.layer(n)),
                odd: 0.0,
                even: 0.0,
            },
            level: 0.5,
            past: vec![Complex32::default(); LONG],
            like: vec![Complex32::default(); SYMBOL],
            held: None,
            seen: 0,
            odd: false,
            best: 0.0,
            right: 0.0,
            aside: Complex32::default(),
            aside_symbols: 0,
            since_wrong: ASIDE_FOR + 1,
            carrier_off: 0,
        }
    }

    pub(super) fn off_hz(&self) -> f32 {
        self.held.as_ref().map_or(0.0, |h| h.off_hz)
    }

    pub(super) fn clock_ppm(&self) -> f32 {
        self.held.as_ref().map_or(0.0, |h| h.drift) * 1e6 / SYMBOL as f32
    }

    /// Signal over noise in 3 kHz. The likeness is signal over both. The last
    /// two numbers fit that to what was measured with known noise.
    pub(super) fn snr_db(&self) -> f32 {
        let like = self.best.clamp(1e-6, 1.0 - 1e-6);
        let width = 10.0 * (3_000.0 / width_hz()).log10();
        1.243_925_6 * (10.0 * (like / (1.0 - like)).log10() - width) + 3.332_532_5
    }

    /// Samples for the next call: usually one symbol.
    pub(super) fn wanted(&self) -> usize {
        match &self.held {
            Some(h) if h.place > (3 * SYMBOL / 4) as f32 => SYMBOL + SHIFT,
            Some(h) if h.place < (SYMBOL / 4) as f32 => SYMBOL - SHIFT,
            _ => SYMBOL,
        }
    }

    pub(super) fn run(&mut self, samples: &[Complex32]) -> Option<Heard> {
        self.follow_shift(samples.len());
        for x in samples {
            self.level = LEVEL_KEPT * self.level + (1.0 - LEVEL_KEPT) * x.norm_sqr();
        }
        let gain = (10.0_f32.powf(-0.15) / (self.level.sqrt() + 1e-6)).clamp(0.1, 10.0);
        self.past.extend(samples.iter().map(|x| x * gain));
        self.past.drain(..samples.len());

        self.compare_symbols();
        let mut best = (0, 0.0);
        let mut least = f32::MAX;
        for (n, like) in self.like.iter().enumerate() {
            let like = like.norm();
            least = least.min(like);
            if like > best.1 {
                best = (n, like);
            }
        }
        self.best = best.1;
        let there = best.1 > LIKE && best.1 >= PEAK * least;
        let at = best.0 as f32;
        let off_hz = -self.like[best.0].arg() * RATE_HZ as f32 / (TAU * BODY as f32);
        let known_hz = self.held.as_ref().map_or(off_hz, |h| h.off_hz);
        self.compare_frames(known_hz);

        let heard = if let Some(held) = self.held.take() {
            self.hold(held, there, at, off_hz)
        } else {
            self.look(there, at, off_hz)
        };
        self.odd = !self.odd;
        heard
    }

    /// After more or fewer samples than a symbol, everything has moved.
    fn follow_shift(&mut self, samples: usize) {
        let Some(held) = self.held.as_mut().filter(|_| samples != SYMBOL) else {
            return;
        };
        if samples > SYMBOL {
            held.place -= SHIFT as f32;
            self.like.rotate_left(SHIFT);
        } else {
            held.place += SHIFT as f32;
            self.like.rotate_right(SHIFT);
        }
    }

    /// For every place a symbol can begin: is what is before it the same as
    /// its end?
    fn compare_symbols(&mut self) {
        let newest = &self.past[LONG - 3 * SYMBOL..];
        for (n, like) in self.like.iter_mut().enumerate() {
            let before = &newest[SYMBOL + n - REPEATED..][..REPEATED];
            let end = &newest[SYMBOL + n - REPEATED + BODY..][..REPEATED];
            let (mut same, mut all) = (Complex32::default(), 1e-12);
            for (a, b) in before.iter().zip(end) {
                same += a * b.conj();
                all += a.norm_sqr() + b.norm_sqr();
            }
            *like = *like * KEPT + same * (2.0 * (1.0 - KEPT) / all);
        }
    }

    /// The likeness of one frame and the next.
    fn compare_frames(&mut self, off_hz: f32) {
        const FRAME: usize = 2 * SYMBOL;
        let start = LONG - COMPARED * SYMBOL;
        let now = &self.past[start..];
        let compare = |back: usize, turns: f32| {
            let before = &self.past[start - back..][..now.len()];
            let same: Complex32 = now.iter().zip(before).map(|(a, b)| a * b.conj()).sum();
            same * Complex32::from_polar(1.0, -TAU * turns.fract())
        };
        let turns = |samples: usize| off_hz * samples as f32 / RATE_HZ as f32;
        let power = |s: &[Complex32]| s.iter().map(Complex32::norm_sqr).sum::<f32>();
        let both = power(now) + power(&self.past[start - FRAME..][..now.len()]);
        self.right = 2.0 * compare(FRAME, turns(FRAME)).re / (both + 1e-12);

        if self.held.is_some() || self.since_wrong > ASIDE_FOR {
            self.aside = Complex32::default();
            self.aside_symbols = 0;
            self.carrier_off = 0;
            return;
        }
        self.since_wrong += 1;
        let middle = middle_hz() * ASIDE as f32 / RATE_HZ as f32;
        let more = compare(FRAME + ASIDE, turns(FRAME + ASIDE) + middle);
        let less = compare(FRAME - ASIDE, turns(FRAME - ASIDE) - middle);
        self.aside += more * less.conj();
        self.aside_symbols += 1;
        let slope = self.aside.arg() * 180.0 / PI / (2 * ASIDE) as f32 - ASIDE_USUAL;
        self.carrier_off = if self.aside_symbols < ASIDE_SYMBOLS || slope.abs() <= ASIDE_LEAST {
            0
        } else if slope > 0.0 {
            1
        } else {
            -1
        };
    }

    fn look(&mut self, there: bool, at: f32, off_hz: f32) -> Option<Heard> {
        self.seen = if there { self.seen + 1 } else { 0 };
        if self.seen < SURE {
            return None;
        }
        self.seen = 0;
        if self.right < WRONG {
            self.refuse();
            return None;
        }
        self.order.odd = 0.0;
        self.order.even = 0.0;
        self.held = Some(Held {
            place: at,
            drift: 0.0,
            off_hz,
            phase: Complex32::new(1.0, 0.0),
            frame: vec![Complex32::default(); 2 * SYMBOL],
            without: 0,
            another: 0,
            ending: 0.0,
            right: self.right,
        });
        Some(Heard::Start)
    }

    fn refuse(&mut self) {
        self.since_wrong = 0;
        self.like.fill(Complex32::default());
    }

    fn hold(&mut self, mut held: Held, there: bool, at: f32, off_hz: f32) -> Option<Heard> {
        let error = at - held.place;
        if there {
            let most = MOST_PPM * 1e-6 * SYMBOL as f32;
            held.drift = (held.drift + CLOCK_GAIN * error).clamp(-most, most);
        }
        held.place += held.drift + PLACE_GAIN * error;
        held.off_hz = SLOW * held.off_hz + (1.0 - SLOW) * off_hz;

        held.without = if there { 0 } else { held.without + 1 };
        let moved = (at - held.place).abs() > REPEATED as f32;
        let another = there && (moved || (off_hz - held.off_hz).abs() > OTHER_HZ);
        held.another = if another { held.another + 1 } else { 0 };
        held.right = WRONG_KEPT * held.right + (1.0 - WRONG_KEPT) * self.right;
        if held.right < WRONG_LATER {
            self.refuse();
            return Some(Heard::Lost);
        }
        if held.without == PATIENCE || held.another == SURE {
            return Some(Heard::Lost);
        }

        let start = LONG - 2 * SYMBOL - REPEATED + held.place as usize;
        let step = Complex32::from_polar(1.0, -TAU * held.off_hz / RATE_HZ as f32);
        held.frame.drain(..SYMBOL);
        for x in &self.past[start..start + SYMBOL] {
            held.phase *= step;
            held.frame.push(x * held.phase);
        }
        held.phase /= held.phase.norm();

        let ending = self.carriers.ending(&held.frame[SYMBOL + REPEATED..]);
        held.ending = END_KEPT * held.ending + (1.0 - END_KEPT) * ending;
        if held.ending > END {
            // Not found again at once in what is left of it.
            self.like.fill(Complex32::default());
            return Some(Heard::End);
        }
        let numbers = self.carriers.numbers(&held.frame);
        self.held = Some(held);
        let whole = self.order.whole(&numbers, self.odd);
        whole.then_some(Heard::Frame(numbers))
    }
}
