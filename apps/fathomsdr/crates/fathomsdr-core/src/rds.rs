//! Radio Data System: the name, kind and text that an FM station sends
//! beside its sound.
//!
//! Written from the United States RBDS Standard, April 1998 (EIA/NAB, the
//! same system as CENELEC EN 50067), with the call letter table of NRSC-4-B
//! (2005). Section numbers below are those of the 1998 text.
//!
//! [`RadioDataReceiver`] takes the multiplex. It brings the 57 kHz subcarrier
//! down, finds the bits and the blocks, and puts the groups together. A block
//! with one or two neighboring wrong bits is corrected. The code could correct
//! five, but then takes noise for data far too often. [`StationData`] is what
//! was read. A name has to come twice, and a text in a corrected block too.

use std::collections::VecDeque;

use crate::receiver::{stage_factors, Oscillator, Stage};
use crate::{Iq, ReceiverError};

/// 1.5: the 57 kHz subcarrier divided by 48.
const BITS_PER_S: f64 = 1_187.5;
const SUBCARRIER_HZ: f64 = 57_000.0;
/// 1.7: nothing is sent farther from the subcarrier.
const HALF_WIDTH_HZ: f64 = 2.0 * BITS_PER_S;
/// Samples for each bit after decimation, at least.
const PER_BIT: f64 = 14.0;
/// Bits looked at to find where they begin.
const SEARCH_BITS: usize = 128;
/// Places in a bit that are tried.
const PLACES: usize = 16;
/// Start over after this many bits without blocks, about 1.5 s.
const LOST_BITS: u32 = 1_800;

const POLYNOMIAL: u32 = 0b101_1011_1001;
/// Annex A: offset words A, B, C, D, and C' for block 3 of a version B group.
const OFFSETS: [u16; 5] = [0x0FC, 0x198, 0x168, 0x1B4, 0x350];
const C_PRIME: usize = 4;
/// Place of each offset word in a group.
const PLACE: [usize; 5] = [0, 1, 2, 3, 2];

/// 2.3: the remainder of `information · x¹⁰` divided by the generator.
fn checkword(information: u16) -> u16 {
    let mut rest = u32::from(information) << 10;
    for bit in (10..26).rev() {
        if rest & (1 << bit) != 0 {
            rest ^= POLYNOMIAL << (bit - 10);
        }
    }
    rest as u16
}

/// What is left of a block when its checkword is taken away: the offset word,
/// plus the errors.
fn remainder(block: u32) -> u16 {
    checkword((block >> 10) as u16) ^ (block & 0x3FF) as u16
}

/// The one or two neighboring wrong bits that leave `rest`.
fn small_error(rest: u16) -> Option<u32> {
    let single = (0..26).map(|n| 1u32 << n);
    let double = (0..25).map(|n| 3u32 << n);
    single.chain(double).find(|&e| remainder(e) == rest)
}

/// One block of 16 bits, as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataBlock {
    pub word: u16,
    /// A wrong bit was put right, so it is a little less certain.
    pub corrected: bool,
}

/// One group of four blocks. A block that could not be read is missing.
pub type DataGroup = [Option<DataBlock>; 4];

/// A loop filter that steers to the carrier's phase, and one to the middle of
/// each bit.
#[derive(Debug, Clone)]
struct Bits {
    rate: f64,
    mixer: Oscillator,
    stages: Vec<Stage>,
    /// The receive filter for a whole bit, in both halves.
    shape: Vec<f32>,
    raw: VecDeque<Iq>,
    /// The newest filtered samples, and the number of the first of them.
    shaped: VecDeque<Iq>,
    first: u64,
    /// When the next bit is read, in samples. None while searching.
    next: Option<f64>,
    phase: f64,
    turn: f64,
    last: bool,
}

impl Bits {
    fn new(multiplex_rate: f64) -> Result<Self, ReceiverError> {
        if !multiplex_rate.is_finite() || multiplex_rate < 2.0 * (SUBCARRIER_HZ + HALF_WIDTH_HZ) {
            return Err(ReceiverError::TooNarrow);
        }
        let total = (multiplex_rate / (PER_BIT * BITS_PER_S)).floor().max(1.0) as usize;
        let mut stages = Vec::new();
        let mut now = multiplex_rate;
        for factor in stage_factors(total) {
            let out = now / factor as f64;
            stages.push(Stage::new(now, factor, HALF_WIDTH_HZ, out - HALF_WIDTH_HZ)?);
            now = out;
        }
        let reach = (2.5 * now / BITS_PER_S) as i64;
        let mut shape: Vec<f32> = (-reach..=reach)
            .map(|n| bit_shape(n as f64 / now) as f32)
            .collect();
        let size: f32 = shape.iter().map(|v| v * v).sum::<f32>().sqrt();
        shape.iter_mut().for_each(|v| *v /= size);
        Ok(Self {
            rate: now,
            mixer: Oscillator::new(-SUBCARRIER_HZ / multiplex_rate),
            stages,
            raw: VecDeque::from(vec![[0.0; 2]; shape.len()]),
            shape,
            shaped: VecDeque::new(),
            first: 0,
            next: None,
            phase: 0.0,
            turn: 0.0,
            last: false,
        })
    }

    fn reset(&mut self) {
        for stage in &mut self.stages {
            stage.reset();
        }
        self.raw.iter_mut().for_each(|s| *s = [0.0; 2]);
        self.search();
    }

    /// Look for the bits anew.
    fn search(&mut self) {
        self.shaped.clear();
        self.next = None;
        (self.phase, self.turn) = (0.0, 0.0);
    }

    /// Take one multiplex sample. Gives a bit now and then.
    fn push(&mut self, x: f32) -> Option<bool> {
        let [cos, sin] = self.mixer.next();
        let mut sample: Option<Iq> = Some([x * cos, x * sin]);
        for stage in &mut self.stages {
            sample = sample.and_then(|s| stage.push(s));
        }
        self.raw.pop_front();
        self.raw.push_back(sample?);
        let mut sum = [0.0f32; 2];
        for (tap, s) in self.shape.iter().zip(&self.raw) {
            sum[0] += tap * s[0];
            sum[1] += tap * s[1];
        }
        self.shaped.push_back(sum);
        let bit = self.rate / BITS_PER_S;
        let Some(next) = self.next else {
            if self.shaped.len() as f64 >= SEARCH_BITS as f64 * bit + 2.0 {
                self.next = Some(self.first as f64 + self.best_place(bit) + bit);
            }
            return None;
        };
        let side = bit / 8.0;
        let newest = (self.first + self.shaped.len() as u64 - 1) as f64;
        if next + side + 1.0 > newest {
            return None;
        }
        let power = |s: Iq| f64::from(s[0] * s[0] + s[1] * s[1]);
        let early = power(self.at(next - side));
        let late = power(self.at(next + side));
        let middle = self.at(next);
        // The slope of the power on both sides is the same in the middle.
        let slope = (late - early) / (late + early).max(1e-20);
        self.next = Some(next + bit + 0.02 * bit * slope);
        while (self.first as f64) < next - bit {
            self.shaped.pop_front();
            self.first += 1;
        }
        Some(self.decide(middle))
    }

    /// Between two samples.
    fn at(&self, time: f64) -> Iq {
        let from = (time - self.first as f64).max(0.0);
        let n = from as usize;
        let part = (from - n as f64) as f32;
        let one = |n: usize| self.shaped.get(n).copied().unwrap_or_default();
        let (a, b) = (one(n), one(n + 1));
        [a[0] + part * (b[0] - a[0]), a[1] + part * (b[1] - a[1])]
    }

    /// Where in a bit the power is greatest, in samples.
    fn best_place(&self, bit: f64) -> f64 {
        let power = |place: usize| -> f64 {
            let from = bit * place as f64 / PLACES as f64;
            (0..SEARCH_BITS - 1)
                .map(|n| self.at(self.first as f64 + from + n as f64 * bit))
                .map(|s| f64::from(s[0] * s[0] + s[1] * s[1]))
                .sum()
        };
        let best = (0..PLACES).max_by(|a, b| power(*a).total_cmp(&power(*b)));
        bit * best.unwrap_or(0) as f64 / PLACES as f64
    }

    /// Steer to the phase and give the bit, 1 when the sign changed (1.6).
    fn decide(&mut self, s: Iq) -> bool {
        let (sin, cos) = self.phase.sin_cos();
        let (re, im) = (f64::from(s[0]), f64::from(s[1]));
        let (along, across) = (re * cos + im * sin, im * cos - re * sin);
        let error = across * along.signum() / along.hypot(across).max(1e-12);
        // About 15 Hz wide, for a carrier off by a sound card's clock.
        self.turn = (self.turn + 6.0e-4 * error).clamp(-0.1, 0.1);
        self.phase = (self.phase + self.turn + 0.034 * error) % std::f64::consts::TAU;
        let sign = along > 0.0;
        std::mem::replace(&mut self.last, sign) != sign
    }
}

/// 1.7: half of the shaping of one bit, `t` seconds from its middle. The other
/// half is in the transmitter.
fn bit_shape(t: f64) -> f64 {
    // The transform of cos(π·f·td/4) up to 2/td.
    let half = |t: f64| {
        let sinc = |x: f64| {
            let x = std::f64::consts::PI * x;
            if x.abs() < 1e-9 {
                1.0
            } else {
                x.sin() / x
            }
        };
        let (top, off) = (2.0 * BITS_PER_S, 1.0 / (8.0 * BITS_PER_S));
        sinc(2.0 * top * (t + off)) + sinc(2.0 * top * (t - off))
    };
    let quarter = 1.0 / (4.0 * BITS_PER_S);
    half(t + quarter) - half(t - quarter)
}

/// Finds blocks in the bits (annex C) and puts them into groups.
#[derive(Debug, Clone, Default)]
struct Blocks {
    register: u32,
    bits: u64,
    /// Whole blocks seen lately: when, and their place.
    seen: VecDeque<(u64, usize)>,
    /// The place of the block under way, and its bits so far.
    place: Option<usize>,
    count: u32,
    group: DataGroup,
    version_b: Option<bool>,
    /// Which of the last 50 blocks could not be read.
    bad: VecDeque<bool>,
    since_synchronized: u32,
}

impl Blocks {
    fn push(&mut self, bit: bool) -> Option<DataGroup> {
        self.register = (self.register << 1 | u32::from(bit)) & 0x3FF_FFFF;
        self.bits += 1;
        let Some(place) = self.place else {
            self.since_synchronized += 1;
            return self.search();
        };
        self.since_synchronized = 0;
        self.count += 1;
        if self.count < 26 {
            return None;
        }
        self.count = 0;
        let read = self.read(place);
        self.bad.push_back(read.is_none());
        if self.bad.len() > 50 {
            self.bad.pop_front();
        }
        self.group[place] = read;
        if place == 1 {
            self.version_b = read.map(|b| b.word & 0x0800 != 0);
        }
        self.place = Some((place + 1) % 4);
        // Noise passes for a block one time in twenty.
        if self.bad.iter().filter(|b| **b).count() > 35
            || (self.bad.len() >= 12 && self.bad.iter().rev().take(12).all(|b| *b))
        {
            *self = Self::default();
            return None;
        }
        if place < 3 {
            return None;
        }
        self.version_b = None;
        Some(std::mem::take(&mut self.group)).filter(|g| g.iter().any(Option::is_some))
    }

    /// Three whole blocks in their places, of the last six.
    fn search(&mut self) -> Option<DataGroup> {
        if self.bits < 26 {
            return None;
        }
        let rest = remainder(self.register);
        let place = PLACE[OFFSETS.iter().position(|&o| o == rest)?];
        let now = self.bits;
        while self.seen.front().is_some_and(|(at, _)| now - at > 26 * 5) {
            self.seen.pop_front();
        }
        let fits = self.seen.iter().filter(|(at, was)| {
            let bits = now - at;
            bits > 0 && bits.is_multiple_of(26) && (was + (bits / 26) as usize) % 4 == place
        });
        if fits.count() >= 2 {
            *self = Self {
                register: self.register,
                place: Some((place + 1) % 4),
                ..Self::default()
            };
        } else {
            self.seen.push_back((now, place));
        }
        None
    }

    fn read(&self, place: usize) -> Option<DataBlock> {
        let rest = remainder(self.register);
        let block = |errors: u32| DataBlock {
            word: ((self.register ^ errors) >> 10) as u16,
            corrected: errors != 0,
        };
        let is_c_prime = rest == OFFSETS[C_PRIME] && place == 2;
        if rest == OFFSETS[place] || is_c_prime {
            return Some(block(0));
        }
        let offset = match (place, self.version_b) {
            (2, Some(true)) => OFFSETS[C_PRIME],
            // Either could be meant.
            (2, None) => return None,
            _ => OFFSETS[place],
        };
        small_error(rest ^ offset).map(block)
    }
}

/// Reads the radio data in a multiplex signal.
#[derive(Debug, Clone)]
pub struct RadioDataReceiver {
    bits: Bits,
    blocks: Blocks,
    station: StationData,
}

impl RadioDataReceiver {
    /// A receiver for a multiplex of `rate` samples per second.
    ///
    /// # Errors
    ///
    /// The rate does not hold the 57 kHz subcarrier.
    pub fn new(rate: f64) -> Result<Self, ReceiverError> {
        Ok(Self {
            bits: Bits::new(rate)?,
            blocks: Blocks::default(),
            station: StationData::default(),
        })
    }

    pub fn process(&mut self, multiplex: &[f32]) {
        for &x in multiplex {
            let Some(bit) = self.bits.push(x) else {
                continue;
            };
            if let Some(group) = self.blocks.push(bit) {
                self.station.take(&group);
            }
            if self.blocks.since_synchronized > LOST_BITS {
                self.blocks = Blocks::default();
                self.bits.search();
            }
        }
    }

    /// What was read since the last [`reset`](Self::reset).
    pub fn station(&self) -> &StationData {
        &self.station
    }

    /// Blocks are being read now.
    pub fn is_synchronized(&self) -> bool {
        self.blocks.place.is_some()
    }

    /// Forget the station, as after a retune.
    pub fn reset(&mut self) {
        self.bits.reset();
        self.blocks = Blocks::default();
        self.station = StationData::default();
    }
}

/// Which tables a station's numbers are read by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataRegion {
    /// The United States, Canada and Mexico.
    NorthAmerica,
    Elsewhere,
}

/// A character that has come, and one that waits for its second time.
type Slot = (Option<u8>, Option<u8>);

/// Text that comes in pieces.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pieces<const N: usize>([Slot; N]);

impl<const N: usize> Default for Pieces<N> {
    fn default() -> Self {
        Self([(None, None); N])
    }
}

impl<const N: usize> Pieces<N> {
    /// Put `code` at `at`, at once when it is `sure` and else the second time.
    fn put(&mut self, at: usize, code: u8, sure: bool) {
        let Some((shown, waits)) = self.0.get_mut(at) else {
            return;
        };
        if sure || *waits == Some(code) {
            *shown = Some(code);
            *waits = None;
        } else if *shown != Some(code) {
            *waits = Some(code);
        }
    }
}

/// The date and time a station gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationTime {
    /// UTC, in milliseconds since 1970. Whole minutes.
    pub utc_ms: i64,
    /// Local time less UTC, in half hours.
    pub offset_half_hours: i8,
}

/// The text a station sends, such as the song.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StationText {
    /// With `_` for each character that did not come yet.
    pub text: String,
    /// Nothing is missing, and the end is known.
    pub complete: bool,
}

/// Most names kept of a station that changes its name.
const NAMES: usize = 8;

/// What a station says about itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StationData {
    identity: Option<u16>,
    identity_waits: Option<u16>,
    kind: Option<u8>,
    kind_waits: Option<u8>,
    traffic_program: bool,
    traffic_now: bool,
    /// The name under way, from its first piece on.
    name_now: Vec<u8>,
    name_waits: Option<Vec<u8>>,
    names: Vec<Vec<u8>>,
    parts: Pieces<8>,
    text_flag: Option<(bool, bool)>,
    text: Pieces<64>,
    time: Option<StationTime>,
}

impl StationData {
    /// Take in one group.
    pub fn take(&mut self, group: &DataGroup) {
        let clean = |b: Option<DataBlock>| b.filter(|b| !b.corrected).map(|b| b.word);
        if let Some(code) = clean(group[0]) {
            if self.identity != Some(code) {
                if self.identity_waits.replace(code) == Some(code) {
                    if self.identity.is_some() {
                        // Another station, so nothing of the old one stays.
                        *self = Self::default();
                    }
                    self.identity = Some(code);
                    self.identity_waits = None;
                }
            } else {
                self.identity_waits = None;
            }
        }
        // Everything else needs the second block, which says what it is.
        let Some(second) = clean(group[1]) else {
            return;
        };
        self.traffic_program = second & 0x0400 != 0;
        let kind = (second >> 5 & 31) as u8;
        if self.kind_waits.replace(kind) == Some(kind) {
            self.kind = Some(kind);
        }
        let version_b = second & 0x0800 != 0;
        match second >> 12 {
            0 => {
                self.traffic_now = second & 0x10 != 0;
                self.take_name((second & 3) as usize, group[3]);
            }
            2 => self.take_text(second, version_b, group),
            4 if !version_b => {
                if let (Some(c), Some(d)) = (clean(group[2]), clean(group[3])) {
                    self.time = station_time(second, c, d);
                }
            }
            _ => {}
        }
    }

    /// 3.1.5.1: two of the eight characters of the name.
    fn take_name(&mut self, piece: usize, block: Option<DataBlock>) {
        let Some(block) = block else {
            self.name_now.clear();
            return;
        };
        let codes = block.word.to_be_bytes();
        for (n, code) in codes.into_iter().enumerate() {
            self.parts.put(2 * piece + n, code, false);
        }
        // A name is taken only whole and in order. Half of one and half of the
        // next would be neither.
        if piece == 0 {
            self.name_now.clear();
        }
        if self.name_now.len() != 2 * piece {
            self.name_now.clear();
            return;
        }
        self.name_now.extend(codes);
        if self.name_now.len() < 8 {
            return;
        }
        let name = std::mem::take(&mut self.name_now);
        if self.names.contains(&name) || self.name_waits.as_ref() == Some(&name) {
            self.names.retain(|n| *n != name);
            self.names.push(name);
            self.name_waits = None;
            if self.names.len() > NAMES {
                self.names.remove(0);
            }
        } else {
            self.name_waits = Some(name);
        }
    }

    /// 3.1.5.3: four characters of a text of 64, or two of one of 32.
    fn take_text(&mut self, second: u16, version_b: bool, group: &DataGroup) {
        let flag = (second & 0x10 != 0, version_b);
        if self.text_flag != Some(flag) {
            self.text_flag = Some(flag);
            self.text = Pieces::default();
        }
        let piece = (second & 15) as usize;
        let mut put = |at: usize, block: Option<DataBlock>| {
            let Some(block) = block else { return };
            for (n, code) in block.word.to_be_bytes().into_iter().enumerate() {
                self.text.put(at + n, code, !block.corrected);
            }
        };
        if version_b {
            put(2 * piece, group[3]);
        } else {
            put(4 * piece, group[2]);
            put(4 * piece + 2, group[3]);
        }
    }

    /// The program identification, by which a receiver knows a station.
    #[must_use]
    pub fn identity(&self) -> Option<u16> {
        self.identity
    }

    /// The name, when the station has one and not several.
    #[must_use]
    pub fn name(&self) -> Option<String> {
        match self.names.as_slice() {
            [name] => Some(words(name)),
            _ => None,
        }
    }

    /// Everything that came in place of the name, the newest last. Some
    /// stations send slogans or the song there, a few letters at a time.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.names.iter().map(|n| words(n)).collect()
    }

    /// The name as far as it came, with `_` for what is missing.
    #[must_use]
    pub fn partial_name(&self) -> Option<String> {
        let some = self.parts.0.iter().any(|(shown, _)| shown.is_some());
        some.then(|| {
            let codes: Vec<Option<u8>> = self.parts.0.iter().map(|(shown, _)| *shown).collect();
            with_gaps(&codes)
        })
    }

    /// The text of now. It is not the name.
    #[must_use]
    pub fn text(&self) -> Option<StationText> {
        let (_, version_b) = self.text_flag?;
        let all = if version_b { 32 } else { 64 };
        let codes: Vec<Option<u8>> = self.text.0[..all].iter().map(|(shown, _)| *shown).collect();
        let last = codes.iter().rposition(Option::is_some)?;
        let end = codes.iter().position(|c| *c == Some(0x0D));
        let upto = end.unwrap_or(last + 1);
        Some(StationText {
            text: with_gaps(&codes[..upto]),
            complete: codes[..upto].iter().all(Option::is_some) && (end.is_some() || upto == all),
        })
    }

    /// What kind of program it is, such as `News`.
    #[must_use]
    pub fn kind(&self, region: DataRegion) -> Option<&'static str> {
        let kinds = match region {
            DataRegion::NorthAmerica => &KINDS_AMERICA,
            DataRegion::Elsewhere => &KINDS_EUROPE,
        };
        kinds
            .get(usize::from(self.kind?))
            .copied()
            .filter(|k| !k.is_empty())
    }

    /// The call letters that a North American station's identity stands for.
    #[must_use]
    pub fn call_letters(&self) -> Option<String> {
        call_letters(self.identity?)
    }

    /// The station gives traffic news, and is giving them now.
    #[must_use]
    pub fn traffic(&self) -> (bool, bool) {
        (
            self.traffic_program,
            self.traffic_program && self.traffic_now,
        )
    }

    /// The time the station gave last.
    #[must_use]
    pub fn time(&self) -> Option<StationTime> {
        self.time
    }
}

/// 3.1.5.6. A station without a right clock sends zeros.
fn station_time(second: u16, c: u16, d: u16) -> Option<StationTime> {
    let day = i64::from(second & 3) << 15 | i64::from(c >> 1);
    let hour = i64::from(c & 1) << 4 | i64::from(d >> 12);
    let minute = i64::from(d >> 6 & 63);
    let offset = (d & 31) as i8;
    if day == 0 || hour > 23 || minute > 59 || offset > 28 {
        return None;
    }
    // Annex G: modified Julian day 40 587 is 1970-01-01.
    let minutes = ((day - 40_587) * 24 + hour) * 60 + minute;
    Some(StationTime {
        utc_ms: minutes * 60_000,
        offset_half_hours: if d & 32 != 0 { -offset } else { offset },
    })
}

fn words(codes: &[u8]) -> String {
    let codes: Vec<Option<u8>> = codes.iter().copied().map(Some).collect();
    with_gaps(&codes)
}

fn with_gaps(codes: &[Option<u8>]) -> String {
    let text: String = codes.iter().map(|c| c.map_or('_', letter)).collect();
    text.trim_end().to_string()
}

/// Figure E.1. The other two tables are for scripts that few receivers show,
/// so their control codes are not followed.
fn letter(code: u8) -> char {
    const HIGH: &str = "áàéèíìóòúùÑÇŞßiĲâäêëîïôöûüñçşǧıĳ\
        ªα©‰Ǧěňőπ€£$←↑→↓º¹²³±İńűµ¿÷°¼½¾§\
        ÁÀÉÈÍÌÓÒÚÙŘČŠŽĐĿÂÄÊËÎÏÔÖÛÜřčšžđŀ\
        ÃÅÆŒŷÝÕØÞŊŔĆŚŹŦðãåæœŵýõøþŋŕćśźŧ ";
    match code {
        b'$' => '¤',
        b'^' => '―',
        b'`' => '‖',
        b'~' => '‾',
        // A line break is only a wish.
        0..=0x1F | 0x7F => ' ',
        0x20..=0x7E => code as char,
        _ => HIGH.chars().nth(usize::from(code - 0x80)).unwrap_or(' '),
    }
}

/// Annex F, the North American table.
const KINDS_AMERICA: [&str; 32] = [
    "",
    "News",
    "Information",
    "Sports",
    "Talk",
    "Rock",
    "Classic rock",
    "Adult hits",
    "Soft rock",
    "Top 40",
    "Country",
    "Oldies",
    "Soft",
    "Nostalgia",
    "Jazz",
    "Classical",
    "Rhythm and blues",
    "Soft rhythm and blues",
    "Foreign language",
    "Religious music",
    "Religious talk",
    "Personality",
    "Public",
    "College",
    "",
    "",
    "",
    "",
    "",
    "Weather",
    "Emergency test",
    "Emergency",
];

/// Annex F, the table of the rest of the world.
const KINDS_EUROPE: [&str; 32] = [
    "",
    "News",
    "Current affairs",
    "Information",
    "Sport",
    "Education",
    "Drama",
    "Culture",
    "Science",
    "Varied",
    "Pop music",
    "Rock music",
    "Easy listening",
    "Light classics",
    "Serious classics",
    "Other music",
    "Weather",
    "Finance",
    "Children's programs",
    "Social affairs",
    "Religion",
    "Phone in",
    "Travel",
    "Leisure",
    "Jazz music",
    "Country music",
    "National music",
    "Oldies music",
    "Folk music",
    "Documentary",
    "Alarm test",
    "Alarm",
];

/// NRSC-4-B, D.7.1: the call letters behind an identity. Linked stations and
/// those in Canada and Mexico have none. Neither has one that starts with 1,
/// which may stand for any other first digit.
fn call_letters(identity: u16) -> Option<String> {
    if let Some((_, call)) = THREE_LETTERS.iter().find(|(code, _)| *code == identity) {
        return Some((*call).into());
    }
    let digits = [12, 8, 4, 0].map(|shift| identity >> shift & 15);
    // Codes with zeros in some places were moved here.
    let code = match digits {
        [0xA, 0xF, 0xA, p] if p != 0 => p << 12,
        [0xA, 0xF, p, q] => p << 12 | q << 8,
        [0xA, p, q, r] => p << 12 | q << 4 | r,
        _ => identity,
    };
    if code >> 12 == 1 {
        return None;
    }
    let (first, number) = match code {
        0x1000..=0x54A7 => ('K', code - 0x1000),
        0x54A8..=0x994F => ('W', code - 0x54A8),
        _ => return None,
    };
    let rest = [number / 676, number / 26 % 26, number % 26];
    let letters = rest.map(|n| char::from(b'A' + n as u8));
    Some([first].into_iter().chain(letters).collect())
}

/// NRSC-4-B, table D.7.
const THREE_LETTERS: [(u16, &str); 72] = [
    (0x9950, "KEX"),
    (0x9951, "KFH"),
    (0x9952, "KFI"),
    (0x9953, "KGA"),
    (0x9954, "KGO"),
    (0x9955, "KGU"),
    (0x9956, "KGW"),
    (0x9957, "KGY"),
    (0x9958, "KID"),
    (0x9959, "KIT"),
    (0x995A, "KJR"),
    (0x995B, "KLO"),
    (0x995C, "KLZ"),
    (0x995D, "KMA"),
    (0x995E, "KMJ"),
    (0x995F, "KNX"),
    (0x9960, "KOA"),
    (0x9964, "KQV"),
    (0x9965, "KSL"),
    (0x9966, "KUJ"),
    (0x9967, "KVI"),
    (0x9968, "KWG"),
    (0x996B, "KYW"),
    (0x996D, "WBZ"),
    (0x996E, "WDZ"),
    (0x996F, "WEW"),
    (0x9971, "WGL"),
    (0x9972, "WGN"),
    (0x9973, "WGR"),
    (0x9975, "WHA"),
    (0x9976, "WHB"),
    (0x9977, "WHK"),
    (0x9978, "WHO"),
    (0x997A, "WIP"),
    (0x997B, "WJR"),
    (0x997C, "WKY"),
    (0x997D, "WLS"),
    (0x997E, "WLW"),
    (0x9981, "WOC"),
    (0x9983, "WOL"),
    (0x9984, "WOR"),
    (0x9988, "WWJ"),
    (0x9989, "WWL"),
    (0x9990, "KDB"),
    (0x9991, "KGB"),
    (0x9992, "KOY"),
    (0x9993, "KPQ"),
    (0x9994, "KSD"),
    (0x9995, "KUT"),
    (0x9996, "KXL"),
    (0x9997, "KXO"),
    (0x9999, "WBT"),
    (0x999A, "WGH"),
    (0x999B, "WGY"),
    (0x999C, "WHP"),
    (0x999D, "WIL"),
    (0x999E, "WMC"),
    (0x999F, "WMT"),
    (0x99A0, "WOI"),
    (0x99A1, "WOW"),
    (0x99A2, "WRR"),
    (0x99A3, "WSB"),
    (0x99A4, "WSM"),
    (0x99A5, "KBW"),
    (0x99A6, "KCY"),
    (0x99A7, "KDF"),
    (0x99AA, "KHQ"),
    (0x99AB, "KOB"),
    (0x99B3, "WIS"),
    (0x99B4, "WJW"),
    (0x99B5, "WJZ"),
    (0x99B9, "WRC"),
];

/// The same signal from the other side: the data of a made-up station.
#[derive(Debug, Clone)]
pub struct MadeUpData {
    /// Half of the shaping, [`Self::FINE`] values for each bit.
    wave: Vec<f32>,
}

impl MadeUpData {
    const FINE: usize = 32;

    /// `groups` over and over. Blocks 3 of version B groups must hold the
    /// identity again.
    pub fn new(groups: &[[u16; 4]]) -> Self {
        let mut bits: Vec<bool> = Vec::new();
        for group in groups {
            for (place, &word) in group.iter().enumerate() {
                let offset = match place {
                    2 if group[1] & 0x0800 != 0 => OFFSETS[C_PRIME],
                    _ => OFFSETS[place],
                };
                let block = u32::from(word) << 10 | u32::from(checkword(word) ^ offset);
                bits.extend((0..26).rev().map(|n| block >> n & 1 != 0));
            }
        }
        // The signs return to the start, so that the loop has no seam.
        if bits.iter().filter(|b| **b).count() % 2 != 0 {
            let twice = bits.clone();
            bits.extend(twice);
        }
        let mut sign = 1.0;
        let signs: Vec<f64> = bits
            .iter()
            .map(|&bit| {
                if bit {
                    sign = -sign;
                }
                sign
            })
            .collect();
        let len = signs.len() * Self::FINE;
        let mut wave = vec![0.0f32; len];
        let reach = 3 * Self::FINE as i64;
        let top = bit_shape(-1.0 / (4.0 * BITS_PER_S));
        for (n, sign) in signs.iter().enumerate() {
            for k in -reach..=reach {
                let t = k as f64 / Self::FINE as f64 / BITS_PER_S;
                let at = ((n * Self::FINE) as i64 + k).rem_euclid(len as i64) as usize;
                wave[at] += (sign * bit_shape(t) / top) as f32;
            }
        }
        Self { wave }
    }

    /// The height of the subcarrier `t` seconds from the start, about -1 to 1.
    pub fn at(&self, t: f64) -> f64 {
        let place = t * BITS_PER_S * Self::FINE as f64;
        let n = place as usize;
        let part = (place - place.floor()) as f32;
        let (a, b) = (
            self.wave[n % self.wave.len()],
            self.wave[(n + 1) % self.wave.len()],
        );
        f64::from(a + part * (b - a)) * (std::f64::consts::TAU * SUBCARRIER_HZ * t).sin()
    }

    /// The groups of a station with a name and a text of at most 64
    /// characters, all in ASCII: the name four times for each quarter of the
    /// text.
    pub fn groups(identity: u16, kind: u8, names: &[&str], text: &str) -> Vec<[u16; 4]> {
        let pair = |text: &[u8], at: usize| {
            let one = |n: usize| text.get(n).copied().unwrap_or(b' ');
            u16::from_be_bytes([one(at), one(at + 1)])
        };
        let about = u16::from(kind) << 5;
        let mut text = text.as_bytes().to_vec();
        if text.len() < 64 {
            text.push(0x0D);
        }
        let mut pieces = (0..text.len().div_ceil(4)).cycle();
        let mut out = Vec::new();
        for name in names {
            // Often enough to be taken for the name, and all of the text.
            for _ in 0..text.len().div_ceil(4).max(4) {
                for piece in 0..4u16 {
                    let name = pair(name.as_bytes(), 2 * usize::from(piece));
                    // No other frequencies: 224 and a filler, 205.
                    out.push([identity, about | piece, 0xE0CD, name]);
                }
                let piece = pieces.next().unwrap_or(0);
                let (c, d) = (pair(&text, 4 * piece), pair(&text, 4 * piece + 2));
                out.push([identity, 0x2000 | about | piece as u16, c, d]);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 256_000.0;

    struct Dice(u64);

    impl Dice {
        fn next(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1u64 << 53) as f64 - 0.5
        }

        fn normal(&mut self) -> f64 {
            (0..12).map(|_| self.next()).sum()
        }
    }

    /// The groups as a multiplex, played at `speed` with noise of `noise`.
    fn multiplex(groups: &[[u16; 4]], seconds: f64, speed: f64, noise: f64) -> Vec<f32> {
        let data = MadeUpData::new(groups);
        let mut dice = Dice(0x1234_5678_9abc_def1);
        (0..(seconds * RATE) as usize)
            .map(|n| {
                let t = 0.000_37 + n as f64 / RATE * speed;
                (0.027 * data.at(t) + noise * dice.normal()) as f32
            })
            .collect()
    }

    fn received(multiplex: &[f32]) -> RadioDataReceiver {
        let mut rx = RadioDataReceiver::new(RATE).unwrap();
        multiplex.chunks(1_000).for_each(|part| rx.process(part));
        rx
    }

    fn clean(words: [u16; 4]) -> DataGroup {
        words.map(|word| {
            Some(DataBlock {
                word,
                corrected: false,
            })
        })
    }

    #[test]
    fn small_errors_are_put_right_and_large_ones_seen() {
        for offset in OFFSETS {
            assert_eq!(remainder(u32::from(offset)), offset);
        }
        let sent = u32::from(0x21C7u16) << 10 | u32::from(checkword(0x21C7) ^ OFFSETS[0]);
        let mut blocks = Blocks::default();
        let mut read = |errors: u32| {
            blocks.register = sent ^ errors;
            blocks.read(0)
        };
        assert_eq!(
            read(0).map(|b| (b.word, b.corrected)),
            Some((0x21C7, false))
        );
        for n in 0..25 {
            for errors in [1 << n, 3 << n] {
                let got = read(errors).map(|b| (b.word, b.corrected));
                assert_eq!(got, Some((0x21C7, true)), "{errors:x}");
            }
        }
        // The code sees every burst of up to ten.
        for burst in [0b111, 0b1001, 0b10_0110_0001] {
            assert_ne!(read(burst).map(|b| b.word), Some(0x21C7));
        }
    }

    #[test]
    fn both_halves_of_the_shaping_leave_neighbors_alone() {
        // 1.7: a bit has nothing left in the middle of the bits beside it.
        let step = 1.0 / BITS_PER_S / 64.0;
        let both = |shift: i64| -> f64 {
            (-640..=640i64)
                .map(|n| bit_shape(n as f64 * step) * bit_shape((n + shift) as f64 * step))
                .sum()
        };
        let own = both(0);
        for bits in 1..4 {
            assert!((both(64 * bits) / own).abs() < 0.01, "{bits}");
        }
    }

    #[test]
    fn a_name_a_text_and_a_kind_are_read() {
        let groups = MadeUpData::groups(0x0AB2, 14, &["FATHOM"], "One, two, three");
        for (speed, noise) in [(1.0, 0.0), (1.000_1, 0.0), (0.999_9, 0.02), (1.0, 0.04)] {
            let rx = received(&multiplex(&groups, 6.0, speed, noise));
            let station = rx.station();
            assert!(rx.is_synchronized(), "{speed} {noise}");
            assert_eq!(station.identity(), Some(0x0AB2), "{speed} {noise}");
            assert_eq!(station.name().as_deref(), Some("FATHOM"));
            assert_eq!(station.kind(DataRegion::NorthAmerica), Some("Jazz"));
            assert_eq!(
                station.kind(DataRegion::Elsewhere),
                Some("Serious classics")
            );
            let text = station.text().unwrap();
            assert_eq!(
                (text.text.as_str(), text.complete),
                ("One, two, three", true)
            );
            assert_eq!((station.traffic(), station.time()), ((false, false), None));
        }
    }

    #[test]
    fn noise_alone_says_nothing() {
        let mut dice = Dice(77);
        let noise: Vec<f32> = (0..(20.0 * RATE) as usize)
            .map(|_| (0.1 * dice.normal()) as f32)
            .collect();
        let rx = received(&noise);
        assert_eq!(rx.station().identity(), None);
        assert_eq!(rx.station().names(), Vec::<String>::new());
        assert_eq!(rx.station().text(), None);
    }

    #[test]
    fn a_weak_signal_shows_nothing_wrong() {
        let groups = MadeUpData::groups(0x0AB2, 14, &["FATHOM"], "One, two, three");
        let mut whole = 0;
        for noise in [0.06, 0.08, 0.1, 0.12] {
            let rx = received(&multiplex(&groups, 12.0, 1.0, noise));
            let station = rx.station();
            assert!(station.identity().is_none_or(|i| i == 0x0AB2), "{noise}");
            assert!(station.names().iter().all(|n| n == "FATHOM"), "{noise}");
            if let Some(text) = station.text() {
                let fits = text.text.chars().zip("One, two, three".chars());
                assert!(fits.clone().all(|(a, b)| a == '_' || a == b), "{text:?}");
                whole += usize::from(text.complete);
            }
        }
        assert!(whole < 4, "the weakest is too weak");
    }

    #[test]
    fn a_retune_forgets_the_station_and_another_identity_replaces_it() {
        let old = MadeUpData::groups(0x0AB2, 14, &["FATHOM"], "One, two, three");
        let new = MadeUpData::groups(0x0AB3, 1, &["OTHER"], "Four");
        let mut rx = received(&multiplex(&old, 4.0, 1.0, 0.0));
        rx.process(&multiplex(&new, 4.0, 1.0, 0.0));
        assert_eq!(rx.station().identity(), Some(0x0AB3));
        assert_eq!(rx.station().names(), ["OTHER"]);
        assert_eq!(rx.station().text().unwrap().text, "Four");
        rx.reset();
        assert_eq!(rx.station(), &StationData::default());
        assert!(!rx.is_synchronized());
    }

    #[test]
    fn a_changing_name_is_a_list_and_never_a_mixture() {
        let mut station = StationData::default();
        let groups = MadeUpData::groups(0x0AB2, 14, &["ONE", "TWO"], "x");
        for (n, group) in groups.iter().chain(&groups).enumerate() {
            // Now and then a piece is lost, just as one name changes.
            let mut group = clean(*group);
            if n % 19 == 0 {
                group[3] = None;
            }
            station.take(&group);
        }
        assert_eq!(station.name(), None);
        assert_eq!(station.names(), ["ONE", "TWO"]);
    }

    #[test]
    fn a_text_shows_its_gaps_and_a_new_one_starts_over() {
        let mut station = StationData::default();
        let two = |a: u8, b: u8| u16::from_be_bytes([a, b]);
        station.take(&clean([1, 0x2000, two(b'a', b'b'), two(b'c', b'd')]));
        station.take(&clean([1, 0x2002, two(b'i', b'j'), two(0x0D, b' ')]));
        let text = station.text().unwrap();
        assert_eq!((text.text.as_str(), text.complete), ("abcd____ij", false));
        // A corrected block counts from its second time on.
        let mut middle = clean([1, 0x2001, two(b'e', b'f'), two(b'g', b'h')]);
        middle[2] = middle[2].map(|b| DataBlock {
            corrected: true,
            ..b
        });
        station.take(&middle);
        assert_eq!(station.text().unwrap().text, "abcd__ghij");
        station.take(&middle);
        let text = station.text().unwrap();
        assert_eq!((text.text.as_str(), text.complete), ("abcdefghij", true));
        // The other flag, in version B with two letters a piece.
        station.take(&clean([1, 0x2810, 1, two(b'z', 0x91)]));
        let text = station.text().unwrap();
        assert_eq!((text.text.as_str(), text.complete), ("zä", false));
    }

    #[test]
    fn the_clock_is_universal_time_and_an_offset() {
        // 1982-09-06 is day 45 218, the example of annex G.
        let (day, hour, minute) = (45_218u32, 23u16, 58u16);
        let second = 0x4000 | (day >> 15) as u16;
        let third = (day << 1) as u16 | hour >> 4;
        let fourth = (hour & 15) << 12 | minute << 6 | 32 | 10;
        let mut station = StationData::default();
        station.take(&clean([1, second, third, fourth]));
        let time = station.time().unwrap();
        let text = crate::format_utc(i128::from(time.utc_ms) * 1_000_000).unwrap();
        assert!(text.starts_with("1982-09-06T23:58:00"), "{text}");
        assert_eq!(time.offset_half_hours, -10);
        station.take(&clean([1, 0x4000, 0, 0]));
        assert_eq!(station.time(), None, "zeros mean no clock");
    }

    #[test]
    fn call_letters_follow_the_american_table() {
        let call = |code| call_letters(code);
        // The examples and the exceptions of the standard.
        assert_eq!(call(0x21C7).as_deref(), Some("KGTB"));
        assert_eq!(call(0x7106).as_deref(), Some("WKTI"));
        assert_eq!(call(0x54A7).as_deref(), Some("KZZZ"));
        assert_eq!(call(0x54A8).as_deref(), Some("WAAA"));
        assert_eq!(call(0x994F).as_deref(), Some("WZZZ"));
        assert_eq!(call(0x9950).as_deref(), Some("KEX"));
        assert_eq!(call(0xA3F2), call(0x30F2));
        assert_eq!(call(0xAF32), call(0x3200));
        assert_eq!(call(0xAFA2), call(0x2000));
        assert!(call(0x30F2).is_some() && call(0x3200).is_some() && call(0x2000).is_some());
        // Canada, Mexico, linked stations, and what may be any digit.
        for code in [0xC123, 0xF123, 0xB201, 0x1234, 0x0AB2] {
            assert_eq!(call(code), None, "{code:04X}");
        }
    }

    #[test]
    fn a_narrow_multiplex_is_refused() {
        assert!(RadioDataReceiver::new(110_000.0).is_err());
        assert!(RadioDataReceiver::new(f64::NAN).is_err());
    }
}
