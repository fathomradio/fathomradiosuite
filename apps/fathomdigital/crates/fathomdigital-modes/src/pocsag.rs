//! POCSAG, radio paging code No. 1.
//!
//! Written from ITU-R Recommendation M.584-2, Annex I: preamble, batches,
//! codewords, the BCH(31,21) code with its parity bit, and the numeric and
//! alphanumeric formats.
//!
//! The input is what an FM discriminator gives, without de-emphasis and with
//! the low audio left in: a level for each bit, not a tone. Speed and polarity
//! are found by themselves. All three speeds are listened for at once.
//!
//! A receiver finds its place at the synchronization codeword that starts each
//! batch. One batch lasts about a second, in which no clock drifts by a part of
//! a bit that matters, so the bits between are taken by count.

use std::collections::VecDeque;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

/// Printed for a character that was lost. The numeric alphabet has no `*`.
pub const LOST: char = '*';

/// Table 1 of M.584, bit 1 highest.
const SYNC: u32 = 0x7CD2_15D8;
/// Table 2 of M.584.
const IDLE: u32 = 0x7A89_C197;
/// x^10 + x^9 + x^8 + x^6 + x^5 + x^3 + 1.
const GENERATOR: u32 = 0b111_0110_1001;

const WORD: usize = 32;
/// Codewords of a batch after its synchronization codeword.
const WORDS: usize = 16;
const BATCH: usize = WORDS * WORD;
/// Bits of reversals before the first batch.
const PREAMBLE: usize = 576;

/// Looks at the level this many times a bit.
const TICKS: usize = 8;
/// How well a synchronization codeword has to match, as a correlation. Noise
/// is there once in some hours, and then the batch after it makes no sense.
const FOUND: f32 = 0.8;
/// The same where one is expected.
const EXPECTED: f32 = 0.6;
/// A batch with more wrong bits than this is noise. Noise has about 43, with
/// a codeword that cannot be repaired counted as three.
const NOISE: u32 = 27;

/// A bit closer to the middle than this part of a clear one says little.
const UNCLEAR: f32 = 0.25;

/// Table 3 of M.584. Its spare combination is shown as `?`.
const NUMERIC: [char; 16] = [
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '?', 'U', ' ', '-', ']', '[',
];

const AMPLITUDE: f32 = 0.5;

/// Bits a second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PocsagSpeed {
    Baud512,
    Baud1200,
    Baud2400,
}

impl PocsagSpeed {
    pub const ALL: [Self; 3] = [Self::Baud512, Self::Baud1200, Self::Baud2400];

    #[must_use]
    pub const fn baud(self) -> u32 {
        match self {
            Self::Baud512 => 512,
            Self::Baud1200 => 1_200,
            Self::Baud2400 => 2_400,
        }
    }
}

/// What a page's function bits say its text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Numeric,
    Alphanumeric,
}

/// One page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// The pager's number. None when its codeword was lost.
    pub address: Option<u32>,
    /// 0 to 3. The Recommendation has 0 for numeric and 3 for alphanumeric.
    pub function: Option<u8>,
    pub speed: PocsagSpeed,
    /// Bits that were wrong and could be repaired.
    pub repaired: u32,
    /// The 20 bits of each message codeword, or None for a lost one.
    words: Vec<Option<u32>>,
    /// The batches stopped before the page did.
    pub cut: bool,
}

impl Page {
    /// Codewords that could not be repaired.
    #[must_use]
    pub fn lost(&self) -> usize {
        self.words.iter().filter(|w| w.is_none()).count()
    }

    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.address.is_some() && !self.cut && self.lost() == 0
    }

    /// Without a message the page only makes the pager sound.
    #[must_use]
    pub fn is_tone_only(&self) -> bool {
        self.words.is_empty()
    }

    /// The pager, how it was called and what is wrong with the page.
    #[must_use]
    pub fn title(&self) -> String {
        let mut title = match (self.address, self.function) {
            (Some(address), Some(function)) => format!("{address} | function {function}"),
            _ => "pager unknown".to_string(),
        };
        title.push_str(&format!(" | {} baud", self.speed.baud()));
        if self.is_tone_only() {
            title.push_str(" | no message");
        }
        if self.cut {
            title.push_str(" | incomplete");
        } else if self.lost() > 0 {
            title.push_str(" | parts lost");
        }
        title
    }

    /// The format that goes with the function bits. The Recommendation leaves
    /// 1 and 2 open, and networks use them for text.
    #[must_use]
    pub fn format(&self) -> Format {
        if self.function == Some(0) {
            Format::Numeric
        } else {
            Format::Alphanumeric
        }
    }

    #[must_use]
    pub fn text(&self) -> String {
        self.text_as(self.format())
    }

    /// The text, for a network that does not follow the function bits.
    #[must_use]
    pub fn text_as(&self, format: Format) -> String {
        let bits: Vec<Option<bool>> = self
            .words
            .iter()
            .flat_map(|word| (0..20).rev().map(move |n| word.map(|w| w >> n & 1 == 1)))
            .collect();
        let width = match format {
            Format::Numeric => 4,
            Format::Alphanumeric => 7,
        };
        // Bit No. 1 of a character comes first and is the lowest.
        let text: String = bits
            .chunks_exact(width)
            .filter_map(|bits| {
                let code = bits
                    .iter()
                    .rev()
                    .try_fold(0usize, |code, bit| bit.map(|b| code << 1 | usize::from(b)));
                match (code, format) {
                    (None, _) => Some(LOST),
                    (Some(code), Format::Numeric) => Some(NUMERIC[code]),
                    (Some(code), Format::Alphanumeric) => match code as u8 as char {
                        ch @ ('\n' | ' '..='~') => Some(ch),
                        // What fills the last codeword, and other controls.
                        _ => None,
                    },
                }
            })
            .collect();
        text.trim_end().to_string()
    }
}

/// Add the check bits and the parity bit to 21 bits.
fn codeword(information: u32) -> u32 {
    let block = information << 10;
    let word = (block | remainder(block)) << 1;
    word | (word.count_ones() & 1)
}

fn remainder(mut block: u32) -> u32 {
    for n in (10..31).rev() {
        if block >> n & 1 == 1 {
            block ^= GENERATOR << (n - 10);
        }
    }
    block
}

/// The codeword that was sent and how many bits were wrong, up to two. The
/// code tells three wrong bits from two.
fn repair(word: u32) -> Option<(u32, u32)> {
    let good = |word: u32| remainder(word >> 1) == 0 && word.count_ones().is_multiple_of(2);
    if good(word) {
        return Some((word, 0));
    }
    if let Some(n) = (0..WORD).find(|n| good(word ^ 1 << n)) {
        return Some((word ^ 1 << n, 1));
    }
    (0..WORD)
        .flat_map(|a| (0..a).map(move |b| 1 << a | 1 << b))
        .find(|two| good(word ^ two))
        .map(|two| (word ^ two, 2))
}

/// One speed: audio to batches to pages.
#[derive(Clone, Debug)]
struct Ear {
    speed: PocsagSpeed,
    /// Samples in a tick and until the next one.
    step: f64,
    until: f64,
    /// Running sums of the audio, the newest last.
    sums: VecDeque<f64>,
    /// The level of the bit that ended at each tick.
    levels: VecDeque<f32>,
    state: Place,
    page: Option<Page>,
}

/// Where in the batches a receiver is.
#[derive(Clone, Copy, Debug)]
enum Place {
    Nowhere,
    /// A likely synchronization codeword: how good, and how many ticks ago.
    Choosing {
        best: f32,
        ago: usize,
    },
    /// The levels start with the end of a synchronization codeword. `missed`
    /// were not there where they were expected.
    Batch {
        levels: Levels,
        missed: u32,
    },
}

/// See [`Ear::measure`]. `one` is below zero when the polarity is reversed.
#[derive(Clone, Copy, Debug)]
struct Levels {
    middle: f32,
    one: f32,
}

/// Levels kept to look for a synchronization codeword in.
const LOOK: usize = (WORD - 1) * TICKS + 1;
/// Levels of a batch, with a little more to find the next one.
const HELD: usize = LOOK + (BATCH + WORD) * TICKS + TICKS / 2;

impl Ear {
    fn new(speed: PocsagSpeed, rate: SampleRate) -> Self {
        let bit = f64::from(rate.hz()) / f64::from(speed.baud());
        let kept = bit as usize + 3;
        Self {
            speed,
            step: bit / TICKS as f64,
            until: 0.0,
            sums: VecDeque::from(vec![0.0; kept]),
            levels: VecDeque::new(),
            state: Place::Nowhere,
            page: None,
        }
    }

    fn push(&mut self, sample: f32, out: &mut Vec<Page>) {
        let sample = if sample.is_finite() { sample } else { 0.0 };
        let last = self.sums[self.sums.len() - 1];
        self.sums.pop_front();
        self.sums.push_back(last + f64::from(sample));
        // A tick lies between the last sample and this one.
        while self.until <= 1.0 {
            let bit = self.step * TICKS as f64;
            let now = self.sum(1.0 - self.until);
            let then = self.sum(1.0 - self.until + bit);
            self.levels.push_back(((now - then) / bit) as f32);
            self.until += self.step;
            self.tick(out);
        }
        self.until -= 1.0;
    }

    /// The running sum as it was `ago` samples ago.
    fn sum(&self, ago: f64) -> f64 {
        let whole = ago as usize;
        let part = ago - whole as f64;
        let at = self.sums.len() - 1 - whole;
        self.sums[at] * (1.0 - part) + self.sums[at - 1] * part
    }

    /// How well the codeword that ended at `at` is the synchronization
    /// codeword, from -1 to 1, whatever the level and its middle.
    fn likeness(&self, at: usize) -> f32 {
        let (mut sum, mut square, mut cross) = (0.0, 0.0, 0.0);
        for n in 0..WORD {
            let level = self.levels[at - n * TICKS];
            sum += level;
            square += level * level;
            cross += if SYNC >> n & 1 == 1 { level } else { -level };
        }
        let count = WORD as f32;
        let ones = SYNC.count_ones() as f32;
        let mean = (2.0 * ones - count) / count;
        let spread = (square - sum * sum / count) * count * (1.0 - mean * mean);
        if spread > 1e-12 {
            (cross - mean * sum) / spread.sqrt()
        } else {
            0.0
        }
    }

    fn tick(&mut self, out: &mut Vec<Page>) {
        match self.state {
            Place::Nowhere | Place::Choosing { .. } => self.seek(),
            Place::Batch { levels, missed } => {
                if self.levels.len() == HELD {
                    self.batch(levels, missed, out);
                }
            }
        }
    }

    fn seek(&mut self) {
        while self.levels.len() > LOOK + TICKS {
            self.levels.pop_front();
        }
        if self.levels.len() < LOOK {
            return;
        }
        let newest = self.levels.len() - 1;
        let like = self.likeness(newest);
        self.state = match self.state {
            Place::Choosing { best, ago } if like.abs() <= best.abs() => {
                if ago + 1 == TICKS {
                    // The first of them is level with the end of the codeword.
                    let at = newest - TICKS;
                    self.begin(at, self.measure(at), 0);
                    return;
                }
                Place::Choosing { best, ago: ago + 1 }
            }
            _ if like.abs() >= FOUND => Place::Choosing { best: like, ago: 0 },
            _ => return,
        };
    }

    /// Read a batch whose synchronization codeword ended at `at`.
    fn begin(&mut self, at: usize, levels: Levels, missed: u32) {
        // Its levels are needed too.
        self.levels.drain(..at + 1 - LOOK);
        self.state = Place::Batch { levels, missed };
    }

    fn batch(&mut self, levels: Levels, missed: u32, out: &mut Vec<Page>) {
        let words = self.words(levels);
        let wrong: u32 = words.iter().map(|w| w.map_or(3, |(_, wrong)| wrong)).sum();
        if wrong > NOISE {
            self.stop(out);
            return;
        }
        for (n, word) in words.into_iter().enumerate() {
            self.word(n, word, out);
        }
        // The next synchronization codeword, up to half a bit off.
        let due = LOOK - 1 + (BATCH + WORD) * TICKS;
        let (like, at) = (due - TICKS / 2..=due + TICKS / 2)
            .map(|at| (levels.one.signum() * self.likeness(at), at))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("a range that is not empty");
        if like >= EXPECTED {
            self.begin(at, self.measure(at), 0);
        } else if missed == 0 {
            // One may be spoiled. Go on by count.
            self.begin(due, levels, 1);
        } else {
            self.stop(out);
        }
    }

    /// The middle between the levels of 0 and 1, and how far a 1 is from it,
    /// in the synchronization codeword that ended at `at`.
    fn measure(&self, at: usize) -> Levels {
        let mut level = [0.0f32; 2];
        for n in 0..WORD {
            level[(SYNC >> n & 1) as usize] += self.levels[at - n * TICKS];
        }
        let zero = level[0] / SYNC.count_zeros() as f32;
        let one = level[1] / SYNC.count_ones() as f32;
        Levels {
            middle: (zero + one) / 2.0,
            one: (one - zero) / 2.0,
        }
    }

    /// The codewords of the batch that is held.
    fn words(&self, levels: Levels) -> [Option<(u32, u32)>; WORDS] {
        let Levels { mut middle, one } = levels;
        std::array::from_fn(|w| {
            let (mut word, mut unclear) = (0, 0);
            for n in 1..=WORD {
                let level = self.levels[LOOK - 1 + (w * WORD + n) * TICKS];
                // 1 and -1 are what a clear bit gives.
                let clear = (level - middle) / one;
                word = word << 1 | u32::from(clear > 0.0);
                unclear += usize::from(clear.abs() < UNCLEAR);
                // A sound input lets the middle wander after long runs.
                let off = clear - clear.signum();
                middle += off.clamp(-1.0, 1.0) * one / 16.0;
            }
            // A steady level is a signal that went away. It would read as 32
            // equal bits, which are good codewords: page 0 to 7 without a
            // message, or five opening brackets. Those are given up for it.
            let steady = word.count_ones() < 3 || word.count_zeros() < 3;
            repair(word).filter(|_| !steady && unclear <= WORD / 3)
        })
    }

    /// Codeword `n` of a batch.
    fn word(&mut self, n: usize, word: Option<(u32, u32)>, out: &mut Vec<Page>) {
        let Some((word, wrong)) = word else {
            // Part of a message, or what follows one. The next one tells.
            if let Some(page) = &mut self.page {
                page.words.push(None);
                // Two in a row end it.
                if page.words.ends_with(&[None, None]) {
                    page.cut = true;
                    self.end(out);
                }
            }
            return;
        };
        if word >> 31 == 1 {
            let speed = self.speed;
            let page = self.page.get_or_insert_with(|| Page {
                address: None,
                function: None,
                speed,
                repaired: 0,
                words: Vec::new(),
                cut: false,
            });
            page.words.push(Some(word >> 11 & 0xF_FFFF));
            page.repaired += wrong;
            return;
        }
        self.end(out);
        if word != IDLE {
            self.page = Some(Page {
                address: Some((word >> 13 & 0x3_FFFF) << 3 | (n / 2) as u32),
                function: Some((word >> 11 & 3) as u8),
                speed: self.speed,
                repaired: wrong,
                words: Vec::new(),
                cut: false,
            });
        }
    }

    fn end(&mut self, out: &mut Vec<Page>) {
        if let Some(mut page) = self.page.take() {
            // Nothing says whether these belonged to it.
            while page.words.last() == Some(&None) {
                page.words.pop();
            }
            if page.address.is_some() || !page.words.is_empty() {
                out.push(page);
            }
        }
    }

    /// Nothing more comes. A batch is only read once the start of the next one
    /// could be seen, so there may be one left.
    fn flush(&mut self, out: &mut Vec<Page>) {
        for _ in 0..HELD {
            if matches!(self.state, Place::Nowhere) {
                break;
            }
            self.levels.push_back(0.0);
            self.tick(out);
        }
    }

    /// The signal is gone.
    fn stop(&mut self, out: &mut Vec<Page>) {
        if let Some(page) = &mut self.page {
            page.cut = true;
        }
        self.end(out);
        self.state = Place::Nowhere;
        // Another signal may have started meanwhile.
        let held = std::mem::take(&mut self.levels);
        for level in held.into_iter().skip(LOOK) {
            self.levels.push_back(level);
            if matches!(self.state, Place::Batch { .. }) {
                continue;
            }
            self.seek();
        }
    }
}

/// Audio to pages. Any sample rate from 8000 up works. A change of rate starts
/// over.
#[derive(Clone, Debug, Default)]
pub struct PocsagReceiver {
    rate: Option<SampleRate>,
    ears: Vec<Ear>,
}

impl PocsagReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Start over after a gap, a retune or the end, and give what came in.
    pub fn reset(&mut self, out: &mut Vec<Page>) {
        for ear in &mut self.ears {
            ear.flush(out);
            if let Some(page) = &mut ear.page {
                page.cut = true;
            }
            ear.end(out);
        }
        *self = Self::default();
    }

    /// Whether a signal is being read.
    #[must_use]
    pub fn is_reading(&self) -> bool {
        let reads = |ear: &Ear| matches!(ear.state, Place::Batch { .. });
        self.ears.iter().any(reads)
    }

    /// # Errors
    ///
    /// `rate` is too low for the highest speed.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Page>,
    ) -> Result<(), ModeError> {
        if self.rate != Some(rate) {
            check(rate)?;
            self.reset(out);
            self.rate = Some(rate);
            self.ears = PocsagSpeed::ALL.map(|s| Ear::new(s, rate)).into();
        }
        for ear in &mut self.ears {
            for &sample in samples {
                ear.push(sample, out);
            }
        }
        Ok(())
    }
}

fn check(rate: SampleRate) -> Result<(), ModeError> {
    if rate.hz() < 8_000 {
        return Err(ModeError::Invalid("POCSAG needs 8000 samples a second"));
    }
    Ok(())
}

/// Decoder for the POCSAG row of the catalog: a line for each page.
#[derive(Clone, Debug, Default)]
pub struct PocsagDecoder(PocsagReceiver);

impl ModeDecoder for PocsagDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode("pocsag").expect("a catalog row")
    }

    fn reset(&mut self) {
        self.0 = PocsagReceiver::new();
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        let mut pages = Vec::new();
        self.0.push(samples, rate, &mut pages)?;
        out.extend(pages.into_iter().map(|page| DecodeEvent {
            mode_id: "pocsag".to_string(),
            text: format!("{}\n", page.text()),
            snr_db: None,
            offset_hz: None,
        }));
        Ok(())
    }
}

/// A page to make a test signal of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent<'a> {
    pub address: u32,
    pub function: u8,
    pub text: &'a str,
}

/// Encoder for test signals. No part of the program that keys a radio offers
/// it.
#[derive(Clone, Copy, Debug)]
pub struct PocsagEncoder {
    pub speed: PocsagSpeed,
}

impl PocsagEncoder {
    /// The codewords of one transmission without the preamble.
    fn words(pages: &[Sent]) -> Result<Vec<u32>, ModeError> {
        let mut words: Vec<u32> = Vec::new();
        for page in pages {
            if page.address >= 1 << 21 || page.function > 3 {
                return Err(ModeError::Invalid("no such pager address or function"));
            }
            // An address goes in the frame its lowest bits name.
            while words.len() % WORDS / 2 != (page.address & 7) as usize {
                words.push(IDLE);
            }
            words.push(codeword(
                (page.address >> 3) << 2 | u32::from(page.function),
            ));
            let bits = Self::message(page)?;
            words.extend(bits.chunks(20).map(|bits| {
                codeword(bits.iter().fold(1, |code, bit| code << 1 | u32::from(*bit)))
            }));
            words.push(IDLE);
        }
        while words.is_empty() || !words.len().is_multiple_of(WORDS) {
            words.push(IDLE);
        }
        Ok(words)
    }

    fn message(page: &Sent) -> Result<Vec<bool>, ModeError> {
        let numeric = page.function == 0;
        let (width, fill) = if numeric { (4, 12) } else { (7, 0) };
        let mut bits = Vec::new();
        for ch in page.text.chars() {
            let code = if numeric {
                NUMERIC.iter().position(|c| *c == ch && ch != '?')
            } else {
                ch.is_ascii().then_some(ch as usize)
            };
            let code = code.ok_or_else(|| ModeError::Alphabet("POCSAG".into()))?;
            bits.extend((0..width).map(|n| code >> n & 1 == 1));
        }
        let mut n = 0;
        while !bits.len().is_multiple_of(20) {
            bits.push(fill >> (n % width) & 1 == 1);
            n += 1;
        }
        Ok(bits)
    }

    /// `pages` as one transmission, a level for each bit.
    ///
    /// # Errors
    ///
    /// The text, an address or the rate does not suit.
    pub fn pages(
        &self,
        pages: &[Sent],
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        check(rate)?;
        let mut bits: Vec<bool> = (0..PREAMBLE).map(|n| n % 2 == 0).collect();
        for batch in Self::words(pages)?.chunks(WORDS) {
            for word in std::iter::once(&SYNC).chain(batch) {
                bits.extend((0..WORD).rev().map(|n| word >> n & 1 == 1));
            }
        }
        let bit = f64::from(rate.hz()) / f64::from(self.speed.baud());
        let (mut n, mut end) = (0.0, 0.0);
        for one in bits {
            end += bit;
            while n < end {
                // A transmitter gives a 1 the lower frequency.
                out.push(if one { -AMPLITUDE } else { AMPLITUDE });
                n += 1.0;
            }
        }
        Ok(())
    }
}

impl ModeEncoder for PocsagEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode("pocsag").expect("a catalog row")
    }

    /// `text` to a made-up pager.
    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        let page = Sent {
            address: 1_234_567,
            function: 3,
            text,
        };
        self.pages(&[page], rate, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_known_codewords_satisfy_the_code() {
        assert_eq!(codeword(SYNC >> 11), SYNC);
        assert_eq!(codeword(IDLE >> 11), IDLE);
    }

    #[test]
    fn two_wrong_bits_are_repaired_and_three_are_not_hidden() {
        for word in [SYNC, IDLE, codeword(0x15_5AA5)] {
            assert_eq!(repair(word), Some((word, 0)));
            for a in 0..32 {
                for b in 0..a {
                    assert_eq!(repair(word ^ 1 << a ^ 1 << b), Some((word, 2)));
                    if b > 0 {
                        assert_eq!(repair(word ^ 1 << a ^ 1 << b ^ 1), None);
                    }
                }
            }
        }
    }

    #[test]
    fn an_address_waits_for_its_frame() {
        let page = Sent {
            address: 1_234_567,
            function: 3,
            text: "TEST",
        };
        let words = PocsagEncoder::words(&[page]).unwrap();
        assert_eq!(words.iter().position(|w| *w != IDLE), Some(14));
        assert_eq!(words.len(), 32);
        assert_eq!(words[31], IDLE);
    }
}
