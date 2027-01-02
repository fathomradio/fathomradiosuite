//! RSID: a second and a half of tones that say which mode comes next, and
//! where.
//!
//! Written from "Technical aspects of RS ID and Call ID and use" by Patrick
//! Lindecker, F6CTE (2010), which has the tones, the times, the size of the
//! code and the list of numbers. It does not say which code of that size is
//! used. That was worked out from a recording of the signal that names
//! ALE400, number 125 in the list: its 15 tones are the digits 0, 7 and 13 of
//! that number, lowest power first, times the polynomial whose roots are the
//! powers 1 to 12 of a root of x⁴ + x³ + 1. No other choice fits them.
//!
//! Newer numbers than those of 2010 are not known here. They are not shown.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::{Complex32, Transform, Transforms};

/// Tones of an identifier.
pub const SYMBOLS: usize = 15;
const TONES: usize = 16;
/// Length of a tone, which is also one over the tone spacing.
const SYMBOL_S: f64 = 1_024.0 / 11_025.0;
/// How long an identifier lasts.
pub const LENGTH_S: f64 = SYMBOLS as f64 * SYMBOL_S;
/// From the lowest tone to the highest, with room for the keying.
pub const WIDTH_HZ: f64 = TONES as f64 / SYMBOL_S;

/// Places in time to a tone, and in frequency to the spacing.
const STEPS: usize = 4;
const FINE: usize = 2;
/// Where the middle of an identifier may be.
const LOW_HZ: f64 = 200.0;
const HIGH_HZ: f64 = 3_800.0;
/// Tones that may be read wrong. Any two numbers differ in 13.
const MOST_WRONG: usize = 3;
/// Tones until one is told. More than may be wrong.
const WAIT: usize = MOST_WRONG + 2;
/// Tones until another one can end in the same place.
const REST: usize = SYMBOLS - WAIT;
/// Least share of the level that the right tones have, on average. A tone has a
/// sixteenth of noise alone, and the strongest a fifth.
const LEAST_SHARE: f32 = 0.24;
/// Between an identifier that is sent and its message.
const PAUSE_S: f64 = 0.2;
/// How long the level takes to rise and fall at the ends.
const EDGE_S: f64 = 0.005;

/// A number of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named {
    pub number: u16,
    /// The mode, for people.
    pub name: &'static str,
    /// The same in the catalog, when it is read here.
    pub mode: Option<&'static str>,
}

const fn n(number: u16, name: &'static str, mode: &'static str) -> Named {
    let mode = if mode.is_empty() { None } else { Some(mode) };
    Named { number, name, mode }
}

/// The list of 2010. The call identifier (153) is not a mode.
pub const LIST: &[Named] = &[
    n(1, "PSK31", "psk31"),
    n(2, "PSK63", "psk63"),
    n(3, "QPSK63", "qpsk63"),
    n(4, "PSK125", "psk125"),
    n(5, "QPSK125", "qpsk125"),
    n(7, "PSKFEC31", ""),
    n(8, "PSK10", ""),
    n(9, "MT63 500 long", "mt63-500-long"),
    n(10, "MT63 500 short", "mt63-500-short"),
    n(11, "MT63 500 very short", ""),
    n(12, "MT63 1000 long", "mt63-1000-long"),
    n(13, "MT63 1000 short", "mt63-1000-short"),
    n(14, "MT63 1000 very short", ""),
    n(15, "MT63 2000 long", "mt63-2000-long"),
    n(17, "MT63 2000 short", "mt63-2000-short"),
    n(18, "MT63 2000 very short", ""),
    n(19, "PSKAM10", ""),
    n(20, "PSKAM31", ""),
    n(21, "PSKAM50", ""),
    n(22, "PSK63F", ""),
    n(23, "PSK220F", ""),
    n(24, "CHIP 64", ""),
    n(25, "CHIP 128", ""),
    n(26, "CW", ""),
    n(27, "CCW-OOK 12", ""),
    n(28, "CCW-OOK 24", ""),
    n(29, "CCW-OOK 48", ""),
    n(30, "CCW-FSK 12", ""),
    n(31, "CCW-FSK 24", ""),
    n(33, "CCW-FSK 48", ""),
    n(34, "PACTOR 1 FEC", ""),
    n(35, "Packet 300", "packet-300"),
    n(36, "Packet 1200", "packet-1200"),
    n(37, "ASCII, 7 bits", ""),
    n(38, "ASCII, 8 bits", ""),
    n(39, "RTTY 45", "rtty-45"),
    n(40, "RTTY 50", "rtty-50"),
    n(41, "RTTY 75", "rtty-75"),
    n(42, "AMTOR FEC", "sitor-b"),
    n(43, "THROB 1", ""),
    n(44, "THROB 2", ""),
    n(45, "THROB 4", ""),
    n(46, "THROBX 1", ""),
    n(47, "THROBX 2", ""),
    n(49, "Contestia 8/250", "contestia-8-250"),
    n(50, "Contestia 16/500", "contestia-16-500"),
    n(51, "Contestia 32/1000", "contestia-32-1000"),
    n(52, "Contestia 8/500", "contestia-8-500"),
    n(53, "Contestia 16/1000", "contestia-16-1000"),
    n(54, "Contestia 4/500", ""),
    n(55, "Contestia 4/250", "contestia-4-250"),
    n(56, "Voice", ""),
    n(57, "MFSK16", "mfsk16"),
    n(60, "MFSK8", "mfsk8"),
    n(61, "RTTYM 8/250", ""),
    n(62, "RTTYM 16/500", ""),
    n(63, "RTTYM 32/1000", ""),
    n(65, "RTTYM 8/500", ""),
    n(66, "RTTYM 16/1000", ""),
    n(67, "RTTYM 4/500", ""),
    n(68, "RTTYM 4/250", ""),
    n(69, "Olivia 8/250", "olivia-8-250"),
    n(70, "Olivia 16/500", "olivia-16-500"),
    n(71, "Olivia 32/1000", "olivia-32-1000"),
    n(72, "Olivia 8/500", "olivia-8-500"),
    n(73, "Olivia 16/1000", "olivia-16-1000"),
    n(74, "Olivia 4/500", ""),
    n(75, "Olivia 4/250", "olivia-4-250"),
    n(76, "PAX", ""),
    n(77, "PAX2", ""),
    n(78, "DominoF", ""),
    n(79, "Weather fax", "wefax"),
    n(81, "SSTV", "sstv"),
    n(84, "DominoEX 4", "dominoex-4"),
    n(85, "DominoEX 5", "dominoex-5"),
    n(86, "DominoEX 8", "dominoex-8"),
    n(87, "DominoEX 11", "dominoex-11"),
    n(88, "DominoEX 16", "dominoex-16"),
    n(90, "DominoEX 22", "dominoex-22"),
    n(92, "DominoEX 4 FEC", ""),
    n(93, "DominoEX 5 FEC", ""),
    n(97, "DominoEX 8 FEC", ""),
    n(98, "DominoEX 11 FEC", ""),
    n(99, "DominoEX 16 FEC", ""),
    n(101, "DominoEX 22 FEC", ""),
    n(104, "Feld-Hell", "hell"),
    n(105, "PSK Hell", ""),
    n(106, "Hell 80", ""),
    n(107, "FM Hell 105", ""),
    n(108, "FM Hell 245", ""),
    n(110, "QPSK31", "qpsk31"),
    n(113, "Packet 110", ""),
    n(114, "ALE 2G", "ale-2g"),
    n(116, "Olivia 8/1000", ""),
    n(117, "Contestia 8/1000", ""),
    n(119, "RTTYM 8/1000", ""),
    n(123, "DTMF", ""),
    n(125, "ALE400", ""),
    n(126, "PSK250", "psk250"),
    n(127, "QPSK250", "qpsk250"),
    n(131, "FDMDV", ""),
    n(132, "JT65A", "jt65-a"),
    n(134, "JT65B", "jt65-b"),
    n(135, "JT65C", "jt65-c"),
    n(136, "THOR 4", "thor-4"),
    n(137, "THOR 8", "thor-8"),
    n(138, "THOR 16", "thor-16"),
    n(139, "THOR 5", "thor-5"),
    n(143, "THOR 11", "thor-11"),
    n(145, "THOR 22", "thor-22"),
    n(146, "THROBX 4", ""),
    n(147, "MFSK32", "mfsk32"),
    n(148, "MFSK11", "mfsk11"),
    n(152, "MFSK22", "mfsk22"),
    n(155, "Packet PSK1200", ""),
    n(156, "Packet PSK250", ""),
    n(159, "Packet PSK63", ""),
    n(163, "Olivia 8/125", ""),
    n(169, "Contestia 8/125", ""),
    n(170, "RTTYM 8/125", ""),
    n(172, "MIL-STD-188-110A", ""),
    n(173, "PSK500", "psk500"),
    n(183, "PSK125R", ""),
    n(186, "PSK250R", ""),
    n(187, "PSK500R", ""),
    n(189, "Packet PSK31", ""),
    n(191, "Contestia 64/2000", ""),
    n(193, "Contestia 64/1000", ""),
    n(194, "Contestia 64/500", ""),
    n(201, "Contestia 32/2000", ""),
    n(203, "Olivia 4/125", "olivia-4-125"),
    n(204, "Contestia 4/125", "contestia-4-125"),
    n(211, "Olivia 64/2000", ""),
    n(214, "Olivia 8/2000", ""),
    n(221, "Olivia 32/2000", ""),
    n(229, "Olivia 4/1000", ""),
    n(234, "Olivia 16/2000", ""),
    n(238, "Olivia 4/2000", ""),
    n(247, "Contestia 8/2000", ""),
    n(254, "Contestia 4/2000", ""),
    n(255, "Contestia 4/1000", ""),
    n(259, "Contestia 16/2000", ""),
];

/// The number that names a mode of the catalog.
#[must_use]
pub fn number_of(mode: &str) -> Option<u16> {
    LIST.iter()
        .find(|one| one.mode == Some(mode))
        .map(|one| one.number)
}

/// Product in the field of 16 elements over x⁴ + x³ + 1.
fn times(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0;
    while b > 0 {
        if b & 1 == 1 {
            product ^= a;
        }
        b >>= 1;
        a <<= 1;
        if a & 16 != 0 {
            a ^= 0b1_1001;
        }
    }
    product
}

/// The tones that name `number`, 0 the lowest. Only 12 bits of it count.
#[must_use]
pub fn tones(number: u16) -> [u8; SYMBOLS] {
    let mut word = [0; SYMBOLS];
    for (place, digit) in word.iter_mut().zip([number >> 8, number >> 4, number]) {
        *place = (digit & 15) as u8;
    }
    // Times x - r for each root r, from the highest power down.
    let mut root = 1;
    for _ in 0..12 {
        root = times(root, 2);
        for n in (0..SYMBOLS).rev() {
            let below = if n == 0 { 0 } else { word[n - 1] };
            word[n] = below ^ times(word[n], root);
        }
    }
    word
}

/// A bit of each tone, and all of them, when they are [`packed`].
const ONES: u64 = 0x0111_1111_1111_1111;
const ALL: u64 = 15 * ONES;

/// Tones as one number, four bits to each.
fn packed(tones: impl Iterator<Item = u8>) -> u64 {
    (tones.enumerate()).fold(0, |all, (n, tone)| all | u64::from(tone) << (4 * n))
}

/// The identifier of `number` around `centre_hz`, with height 1.
#[must_use]
pub fn signal(number: u16, centre_hz: f64, reverse: bool, rate: SampleRate) -> Vec<f32> {
    let hz = f64::from(rate.hz());
    let total = (LENGTH_S * hz).round() as usize;
    let tones = tones(number);
    let side = if reverse { -1.0 } else { 1.0 };
    let mut phase = 0.0_f64;
    (0..total)
        .map(|n| {
            let tone = tones[((n as f64 / hz / SYMBOL_S) as usize).min(SYMBOLS - 1)];
            let near = (n.min(total - 1 - n) as f64 + 0.5) / hz / EDGE_S;
            let sample = (near.min(1.0) * TAU / 4.0).sin().powi(2) * phase.sin();
            let off = side * (f64::from(tone) - 7.5) / SYMBOL_S;
            phase = (phase + TAU * (centre_hz + off) / hz) % TAU;
            sample as f32
        })
        .collect()
}

/// What to send before a message in `mode` of the catalog: its identifier and
/// a short pause. Nothing when the list has no number for it.
#[must_use]
pub fn before(mode: &str, centre_hz: f64, reverse: bool, rate: SampleRate) -> Option<Vec<f32>> {
    let mut pcm = signal(number_of(mode)?, centre_hz, reverse, rate);
    for sample in &mut pcm {
        *sample *= 0.5;
    }
    pcm.resize(pcm.len() + (PAUSE_S * f64::from(rate.hz())) as usize, 0.0);
    Some(pcm)
}

/// An identifier that was heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub named: Named,
    /// Its middle, which is also that of the mode it names, in audio hertz.
    pub centre_hz: f64,
    /// The sideband turned it upside down.
    pub reversed: bool,
    /// Tones that were read wrong.
    pub wrong: usize,
    /// It ended so many samples before the newest one.
    pub ago: usize,
}

/// The strongest tone from each place up, and how much of the level it has.
type Column = Vec<(u8, f32)>;

struct Work {
    rate: SampleRate,
    /// Samples in a tone, and points of a spectrum.
    symbol: usize,
    size: usize,
    transform: Transform,
    points: Vec<Complex32>,
    window: VecDeque<f32>,
    /// Samples until the next column.
    wait: usize,
    /// The lowest place, in points.
    first: usize,
    columns: VecDeque<Column>,
    /// What was found, the share of its tones, and the columns since.
    found: Vec<(Heard, f32, usize)>,
}

/// The codes of the list both ways up, found by three neighbouring tones. With
/// at most [`MOST_WRONG`] wrong, one of the first four such groups is right.
struct Codes {
    all: Vec<(Named, bool, u64)>,
    of: [Vec<Vec<u16>>; MOST_WRONG + 1],
}

impl Codes {
    fn new() -> Self {
        let all: Vec<_> = (LIST.iter())
            .flat_map(|one| {
                let code = packed(tones(one.number).into_iter());
                [(*one, false, code), (*one, true, code ^ ALL)]
            })
            .collect();
        let of = std::array::from_fn(|group| {
            let mut of = vec![Vec::new(); 1 << 12];
            for (n, (.., code)) in all.iter().enumerate() {
                of[Self::part(*code, group)].push(n as u16);
            }
            of
        });
        Self { all, of }
    }

    fn part(row: u64, group: usize) -> usize {
        (row >> (12 * group) & 0xFFF) as usize
    }

    /// Those that may be `row`, some more than once.
    fn near(&self, row: u64) -> impl Iterator<Item = &(Named, bool, u64)> {
        (self.of.iter().enumerate())
            .flat_map(move |(group, of)| &of[Self::part(row, group)])
            .map(|n| &self.all[usize::from(*n)])
    }
}

/// Looks for identifiers in the whole passband.
pub struct Receiver {
    codes: Codes,
    work: Option<Work>,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Receiver {
    #[must_use]
    pub fn new() -> Self {
        Self {
            codes: Codes::new(),
            work: None,
        }
    }

    pub fn reset(&mut self) {
        self.work = None;
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// None so far. A rate that cannot hold any identifier reads nothing.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Heard>,
    ) -> Result<(), ModeError> {
        let work = match &mut self.work {
            Some(work) if work.rate == rate => work,
            none => none.insert(Work::new(rate)),
        };
        for (n, &sample) in samples.iter().enumerate() {
            work.window.pop_front();
            work.window
                .push_back(if sample.is_finite() { sample } else { 0.0 });
            work.wait -= 1;
            if work.wait == 0 {
                work.wait = work.symbol / STEPS;
                work.column();
                for mut heard in work.look(&self.codes) {
                    heard.ago += samples.len() - 1 - n;
                    out.push(heard);
                }
            }
        }
        Ok(())
    }
}

impl Work {
    fn new(rate: SampleRate) -> Self {
        let hz = f64::from(rate.hz());
        let symbol = (SYMBOL_S * hz).round() as usize;
        let size = FINE * symbol;
        Self {
            rate,
            symbol,
            size,
            transform: Transforms::default().plan(size, false),
            points: vec![Complex32::default(); size],
            window: vec![0.0; symbol].into(),
            wait: symbol,
            first: ((LOW_HZ - WIDTH_HZ / 2.0) * size as f64 / hz) as usize,
            columns: VecDeque::new(),
            found: Vec::new(),
        }
    }

    fn places(&self) -> usize {
        let hz = f64::from(self.rate.hz());
        let last = ((HIGH_HZ - WIDTH_HZ / 2.0) * self.size as f64 / hz) as usize;
        last.min((self.size / 2).saturating_sub(TONES * FINE))
            .saturating_sub(self.first)
    }

    fn column(&mut self) {
        self.points.fill(Complex32::default());
        for (point, sample) in self.points.iter_mut().zip(&self.window) {
            point.re = *sample;
        }
        self.transform.run(&mut self.points);
        let level: Vec<f32> = self.points[..self.size / 2]
            .iter()
            .map(|point| point.norm_sqr())
            .collect();
        let column = (0..self.places())
            .map(|place| {
                let (mut best, mut most, mut all) = (0, 0.0, f32::MIN_POSITIVE);
                for tone in 0..TONES {
                    let level = level[self.first + place + FINE * tone];
                    all += level;
                    if level > most {
                        (best, most) = (tone as u8, level);
                    }
                }
                (best, most / all)
            })
            .collect();
        self.columns.push_back(column);
        if self.columns.len() > (SYMBOLS - 1) * STEPS + 1 {
            self.columns.pop_front();
        }
    }

    /// What ends with the newest column. It is told some tones later, in case
    /// a better place comes: the tones of one number may be those of another
    /// one that starts up to so many tones earlier or later.
    fn look(&mut self, codes: &Codes) -> Vec<Heard> {
        for (_, _, since) in &mut self.found {
            *since += 1;
        }
        let mut hits = Vec::new();
        if self.columns.len() == (SYMBOLS - 1) * STEPS + 1 {
            for place in 0..self.places() {
                let heard = (0..SYMBOLS).map(|n| self.columns[n * STEPS][place]);
                let row = packed(heard.clone().map(|(tone, _)| tone));
                for &(named, reversed, code) in codes.near(row) {
                    let off = row ^ code;
                    let off = (off | off >> 1 | off >> 2 | off >> 3) & ONES;
                    let wrong = off.count_ones() as usize;
                    if wrong > MOST_WRONG {
                        continue;
                    }
                    let right = heard.clone().enumerate();
                    let share = right
                        .filter(|(n, _)| off >> (4 * n) & 1 == 0)
                        .map(|(_, (_, share))| share)
                        .sum::<f32>()
                        / SYMBOLS as f32;
                    if share < LEAST_SHARE {
                        continue;
                    }
                    let hz = f64::from(self.rate.hz()) / self.size as f64;
                    let up = FINE as f64 * (TONES - 1) as f64 / 2.0 + self.beside(place, code);
                    let heard = Heard {
                        named,
                        centre_hz: ((self.first + place) as f64 + up) * hz,
                        reversed,
                        wrong,
                        ago: 0,
                    };
                    hits.push((heard, share));
                }
            }
        }
        for (heard, share) in hits {
            self.keep(heard, share);
        }
        let step = self.symbol / STEPS;
        self.found.retain(|(_, _, since)| *since < REST * STEPS);
        (self.found.iter())
            .filter(|(_, _, since)| *since == WAIT * STEPS)
            .map(|(heard, _, since)| Heard {
                ago: since * step,
                ..*heard
            })
            .collect()
    }

    /// How far the tones of `code` lie from `place`, by what the places next to
    /// it have of them. At most half a place.
    fn beside(&self, place: usize, code: u64) -> f64 {
        let at = |place: Option<usize>| -> f64 {
            (0..SYMBOLS)
                .filter_map(|n| {
                    let (tone, share) = *self.columns[n * STEPS].get(place?)?;
                    (u64::from(tone) == code >> (4 * n) & 15).then_some(f64::from(share))
                })
                .sum()
        };
        let (below, here, above) = (
            at(place.checked_sub(1)),
            at(Some(place)),
            at(Some(place + 1)),
        );
        let bend = 2.0 * here - below - above;
        if bend > 0.0 {
            (0.5 * (above - below) / bend).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    }

    /// The best of those that lie over each other. The tones of one number can be
    /// those of another one that lies higher or lower.
    fn keep(&mut self, heard: Heard, share: f32) {
        let over = |old: &Heard| (old.centre_hz - heard.centre_hz).abs() < WIDTH_HZ;
        match self.found.iter_mut().find(|(old, ..)| over(old)) {
            // One that was told stays as it is.
            Some(old) if old.1 >= share || old.2 >= WAIT * STEPS => {}
            Some(old) => *old = (heard, share, 0),
            None => self.found.push((heard, share, 0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From a recording of a transmission by another program.
    #[test]
    fn number_125_is_as_it_was_heard() {
        let heard = [0, 10, 8, 2, 5, 8, 7, 2, 0, 15, 15, 10, 13, 5, 13];
        assert_eq!(tones(125), heard);
        assert_eq!(tones(0), [0; SYMBOLS]);
    }

    #[test]
    fn numbers_are_far_apart_even_upside_down() {
        let all: Vec<_> = LIST.iter().map(|one| tones(one.number)).collect();
        for (n, a) in all.iter().enumerate() {
            assert!(n == 0 || LIST[n].number > LIST[n - 1].number);
            for (m, b) in all.iter().enumerate() {
                let same = a.iter().zip(b).filter(|(a, b)| a == b).count();
                let turned = a.iter().zip(b).filter(|(a, b)| **a == 15 - **b).count();
                assert!(m == n || same <= 2, "{n} {m}");
                assert!(turned <= 2, "{n} {m}");
            }
        }
    }

    #[test]
    fn modes_are_in_the_catalog() {
        for one in LIST {
            let Some(id) = one.mode else { continue };
            let mode = crate::mode(id);
            // Pictures have a row for each format.
            assert!(mode.is_some() || id == "sstv", "{id}");
            assert_eq!(number_of(id), Some(one.number));
        }
        assert_eq!(number_of("ft8"), None);
    }
}
