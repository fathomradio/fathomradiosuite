//! ALE 2G, automatic link establishment: calls, sounds and short messages.
//!
//! Written from two reports for the US National Telecommunications and
//! Information Administration: NTIA Report 96-327 (the eight tones, the word
//! types, how addresses and messages are laid out, the link quality command)
//! and the HF ALE Simulator report of 1991 (the Golay code, the inverted check
//! bits, the interleaving, the bit that is added and the three copies). The
//! coding is tested against the numbers printed in the second.
//!
//! A word is 24 bits: a type of 3 bits and three characters of 7. Each half is
//! coded to 24 bits, the halves are interleaved bit by bit, one bit is added,
//! and the 49 bits are sent three times as 49 tones of 8 ms.
//!
//! Every word stands alone, so a receiver may come in at any of them. It tries
//! each eighth of a tone until one makes sense, and then reads by count. The
//! forward error correction would make a word out of a third of all noise. What
//! tells a real one is how many of the 147 bits agree with it.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::OnceLock;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};
use fathomdigital_dsp::Complex32;

/// Printed for a character that was lost.
pub const LOST: char = '*';

/// The place of each tone: `TONES[k]` is what 750 + 250 k Hz stands for.
const TONES: [u8; 8] = [0, 1, 3, 2, 6, 7, 5, 4];
const LOWEST_HZ: f64 = 750.0;
const STEP_HZ: f64 = 250.0;
const TONES_PER_SECOND: u32 = 125;

/// Tones of a word.
const WORD: usize = 49;
/// Bits of one copy of a word.
const COPY: usize = 49;
const COPIES: usize = 3;
const BITS: usize = COPIES * COPY;

/// Looks at the tones this many times a tone.
const TICKS: usize = 8;
const WORD_TICKS: usize = WORD * TICKS;

/// x^11 + x^9 + x^7 + x^6 + x^5 + x + 1.
const GENERATOR: u32 = 0o5343;
/// The code repairs this many bits of a half.
const REPAIRS: u32 = 3;

/// Bits of 147 that have to agree with the first word of a signal. In noise
/// it is about 103, give or take 3.
const FOUND: usize = 120;
/// The same where a word is due.
const DUE: usize = 114;
/// The same after a missing one, where the signal may have ended.
const AFTER_GAP: usize = 120;
/// How much clearer a later first word has to be to count instead.
const BETTER: f32 = 1.1;
/// Words that may be missing before the signal is taken as gone.
const MISSING: usize = 2;

const AMPLITUDE: f32 = 0.5;

/// What a word is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// More of what came before.
    Data,
    Thru,
    To,
    /// The caller's last word: the call is over and nothing is asked.
    ThisWas,
    From,
    /// The caller's name, and that an answer is expected.
    ThisIs,
    Command,
    /// More of what came before, after [`Kind::Data`].
    Repeat,
}

impl Kind {
    const ALL: [Self; 8] = [
        Self::Data,
        Self::Thru,
        Self::To,
        Self::ThisWas,
        Self::From,
        Self::ThisIs,
        Self::Command,
        Self::Repeat,
    ];
}

/// One word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    pub kind: Kind,
    /// Three characters of 7 bits.
    pub chars: [u8; 3],
}

impl Word {
    fn code(self) -> u32 {
        let start = self.kind as u32;
        let add = |code, c: &u8| code << 7 | u32::from(c & 0x7F);
        self.chars.iter().fold(start, add)
    }

    fn of(code: u32) -> Self {
        Self {
            kind: Kind::ALL[(code >> 21 & 7) as usize],
            chars: [14, 7, 0].map(|n| (code >> n & 0x7F) as u8),
        }
    }

    /// May stand in an address: a letter, a digit, the filler `@` or the
    /// wildcard `?`.
    fn is_address(self) -> bool {
        let good =
            |c: &u8| c.is_ascii_uppercase() || c.is_ascii_digit() || matches!(c, b'@' | b'?');
        self.chars.iter().all(good)
    }

    /// Bits as they are sent, once.
    fn bits(self) -> [bool; COPY] {
        let code = self.code();
        // The check bits of the second half are inverted.
        let halves = [golay(code >> 12), golay(code & 0xFFF) ^ 0xFFF];
        std::array::from_fn(|n| n < 48 && halves[n % 2] >> (23 - n / 2) & 1 == 1)
    }

    /// The tones as numbers from 0 to 7, as the reports print them.
    fn tones(self) -> [u8; WORD] {
        let bits = self.bits();
        std::array::from_fn(|n| {
            (0..3).fold(0, |tone, k| tone << 1 | u8::from(bits[(3 * n + k) % COPY]))
        })
    }
}

/// Twelve bits with their eleven check bits and the parity.
fn golay(half: u32) -> u32 {
    let mut rest = half << 11;
    for n in (11..23).rev() {
        if rest >> n & 1 == 1 {
            rest ^= GENERATOR << (n - 11);
        }
    }
    let code = half << 11 | rest;
    code << 1 | code.count_ones() & 1
}

/// The wrong bits of the first half for each pattern of check bits, or None
/// for more than can be repaired.
fn repairs() -> &'static [Option<u16>] {
    static TABLE: OnceLock<Vec<Option<u16>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = vec![None; 1 << 12];
        for half in 0..1u32 << 12 {
            let left = REPAIRS.saturating_sub(half.count_ones());
            if half.count_ones() > REPAIRS {
                continue;
            }
            let check = golay(half) & 0xFFF;
            for wrong in 0..1u32 << 12 {
                if wrong.count_ones() <= left {
                    table[(check ^ wrong) as usize] = Some(half as u16);
                }
            }
        }
        table
    })
}

/// The twelve bits of a codeword with up to three wrong bits.
fn repair(code: u32) -> Option<u32> {
    let half = code >> 12;
    let pattern = (golay(half) ^ code) & 0xFFF;
    repairs()[pattern as usize].map(|wrong| half ^ u32::from(wrong))
}

/// What a caller says of the signal it heard. All ones is no report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quality {
    /// It asks for the same back.
    pub asks: bool,
    /// 0 to 7.
    pub multipath: u8,
    /// 0 to 31.
    pub sinad: u8,
    /// 0 to 31, less is better.
    pub errors: u8,
}

/// What stands between the addresses of a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A short message in capitals, digits and signs.
    Message(String),
    Quality(Quality),
    /// Another command, by its first character, which is not read further.
    Other(char),
}

impl std::fmt::Display for Item {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Message(text) => f.write_str(text.trim_end()),
            Self::Quality(q) => {
                if q.sinad == 31 && q.errors == 31 {
                    f.write_str("Link quality: no report")?;
                } else {
                    write!(
                        f,
                        "Link quality: SINAD {}, errors {}, multipath {} (codes)",
                        q.sinad, q.errors, q.multipath
                    )?;
                }
                f.write_str(if q.asks { ", asks for a report" } else { "" })
            }
            Self::Other(c) => write!(f, "Command \"{c}\", which is not read"),
        }
    }
}

/// One transmission.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Call {
    /// Whom it is for. Empty in a sound, which only says who is there.
    pub to: Vec<String>,
    /// Who sends. None when that part was not heard.
    pub from: Option<String>,
    /// The sender expects an answer, or the link goes on.
    pub goes_on: bool,
    pub items: Vec<Item>,
    /// Words that were read.
    pub words: usize,
    /// Words between them that were not.
    pub lost: usize,
}

impl Call {
    /// Who calls whom.
    #[must_use]
    pub fn title(&self) -> String {
        let mut title = if self.to.is_empty() {
            String::new()
        } else {
            format!("TO {} | ", self.to.join(", "))
        };
        match &self.from {
            Some(from) if self.goes_on => _ = write!(title, "THIS IS {from}"),
            Some(from) => _ = write!(title, "THIS WAS {from}"),
            None => title += "sender not heard",
        }
        if self.lost > 0 {
            let words = if self.lost == 1 { "word" } else { "words" };
            _ = write!(title, " | {} {words} lost", self.lost);
        }
        title
    }

    /// The messages, a line for each.
    #[must_use]
    pub fn text(&self) -> String {
        let lines: Vec<String> = self.items.iter().map(Item::to_string).collect();
        lines.join("\n")
    }
}

/// What the words that follow belong to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Part {
    #[default]
    Nothing,
    To,
    From,
    Message,
    /// A command that is not read.
    Other,
}

/// Puts words together to a call.
#[derive(Clone, Debug, Default)]
struct Reader {
    call: Call,
    part: Part,
    /// The address that is being put together.
    address: String,
    /// What the last word was. None when it was lost.
    last: Option<Kind>,
    /// Lost words that only count when another one follows.
    missing: usize,
}

impl Reader {
    fn word(&mut self, word: Word, out: &mut Vec<Call>) {
        let ended = self.part == Part::From || self.call.from.is_some();
        if ended && matches!(word.kind, Kind::To | Kind::Thru | Kind::Command) {
            // The other station answers, close behind.
            self.end(out);
        }
        self.call.words += 1;
        self.call.lost += std::mem::take(&mut self.missing);
        let text: String = word.chars.iter().map(|c| char::from(*c)).collect();
        match word.kind {
            Kind::To | Kind::Thru => self.start(Part::To, &text),
            Kind::ThisIs | Kind::ThisWas => {
                self.start(Part::From, &text);
                self.call.goes_on = word.kind == Kind::ThisIs;
            }
            // Who sends, said early. The end says it again.
            Kind::From => self.start(Part::Other, ""),
            Kind::Command => self.command(word, &text),
            // Two of a kind stand for another address of the same sort.
            Kind::Repeat if self.part == Part::To && self.last != Some(Kind::Data) => {
                if self.last.is_some() {
                    self.start(Part::To, &text);
                }
            }
            Kind::Data | Kind::Repeat => self.more(word, &text),
        }
        self.last = Some(word.kind);
    }

    /// Words that were due and not read.
    fn lost(&mut self) {
        self.missing += 1;
        if self.part == Part::Message {
            self.add_message(&LOST.to_string().repeat(3));
        }
        self.last = None;
    }

    fn command(&mut self, word: Word, text: &str) {
        self.start(Part::Nothing, "");
        let first = word.chars[0];
        if (0x20..0x60).contains(&first) {
            self.call.items.push(Item::Message(readable(text)));
            self.part = Part::Message;
        } else if first == b'a' {
            let code = word.code();
            self.call.items.push(Item::Quality(Quality {
                asks: code >> 13 & 1 == 1,
                multipath: (code >> 10 & 7) as u8,
                sinad: (code >> 5 & 31) as u8,
                errors: (code & 31) as u8,
            }));
            self.part = Part::Other;
        } else {
            let shown = if first.is_ascii_graphic() {
                char::from(first)
            } else {
                LOST
            };
            self.call.items.push(Item::Other(shown));
            self.part = Part::Other;
        }
    }

    fn more(&mut self, word: Word, text: &str) {
        match self.part {
            Part::To | Part::From if !word.is_address() => self.address.push(LOST),
            Part::To | Part::From => {
                // The two take turns, so the same twice has a gap between.
                if self.last.is_none() || self.last == Some(word.kind) {
                    self.address.push(LOST);
                }
                self.address += text;
            }
            Part::Message => self.add_message(text),
            Part::Other | Part::Nothing => {}
        }
    }

    fn add_message(&mut self, text: &str) {
        if let Some(Item::Message(message)) = self.call.items.last_mut() {
            *message += &readable(text);
        }
    }

    /// Finish the address before and start on `part`.
    fn start(&mut self, part: Part, text: &str) {
        let address = std::mem::take(&mut self.address);
        let name = address.trim_end_matches('@').to_string();
        // Only fillers is an empty place in a group.
        if !name.is_empty() {
            match self.part {
                Part::To if !self.call.to.contains(&name) => self.call.to.push(name),
                Part::From => {
                    // Of several the one with the most of it read.
                    let gaps = |s: &str| (s.contains(LOST), usize::MAX - s.len());
                    let better = |old: &String| gaps(&name) < gaps(old) && !old.starts_with(&name);
                    if self.call.from.as_ref().is_none_or(better) {
                        self.call.from = Some(name);
                    }
                }
                _ => {}
            }
        }
        self.part = part;
        self.address = text.to_string();
    }

    fn end(&mut self, out: &mut Vec<Call>) {
        self.start(Part::Nothing, "");
        let mut call = std::mem::take(self).call;
        // One word alone may be noise.
        if call.words >= 2 {
            for item in &mut call.items {
                if let Item::Message(text) = item {
                    // Lost words after the last one that was read.
                    let end = text.trim_end_matches(LOST).len();
                    text.truncate(end);
                }
            }
            out.push(call);
        }
    }
}

/// `text` without what would move a cursor.
fn readable(text: &str) -> String {
    let show = |c: char| if c.is_ascii_control() { LOST } else { c };
    text.chars().map(show).collect()
}

/// How a word came out at one place.
#[derive(Clone, Copy, Debug)]
struct Try {
    word: Word,
    /// Bits that agree with it.
    agree: usize,
    /// The same with each bit counted by how clear it is.
    clear: f32,
}

impl Try {
    /// A word that opens an address holds nothing but its characters.
    fn fits(&self) -> bool {
        let opens = matches!(
            self.word.kind,
            Kind::To | Kind::Thru | Kind::ThisIs | Kind::ThisWas
        );
        !opens || self.word.is_address()
    }
}

#[derive(Clone, Copy, Debug)]
struct Lock {
    /// Ticks until the next word should end.
    due: usize,
    missing: usize,
    best: Option<Try>,
    /// How far off the best was, in ticks.
    off: isize,
}

/// Audio to calls. Any sample rate from 8000 up works. A change of rate starts
/// over.
#[derive(Clone, Debug, Default)]
pub struct AleReceiver {
    rate: Option<SampleRate>,
    turns: [Complex32; 8],
    steps: [Complex32; 8],
    /// Samples since the last tick, and samples of a tick.
    count: f64,
    tick: f64,
    sums: [Complex32; 8],
    /// The sums of the last ticks, as many as a tone has.
    parts: VecDeque<[Complex32; 8]>,
    /// The three bits of the tone that ended at each tick. Above 0 is a 1.
    bits: VecDeque<[f32; 3]>,
    lock: Option<Lock>,
    /// The best place for a first word, and ticks since then.
    choosing: Option<(Try, usize)>,
    reader: Reader,
}

impl AleReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Start over after a gap, a retune or the end, and give what came in.
    pub fn reset(&mut self, out: &mut Vec<Call>) {
        if let Some((found, _)) = self.choosing.take() {
            self.reader.word(found.word, out);
        } else if let Some(Lock {
            best: Some(best), ..
        }) = self.lock
        {
            self.reader.word(best.word, out);
        }
        self.reader.end(out);
        *self = Self::default();
    }

    /// Whether a signal is being read.
    #[must_use]
    pub fn is_reading(&self) -> bool {
        self.lock.is_some()
    }

    /// # Errors
    ///
    /// `rate` is too low for the highest tone.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Call>,
    ) -> Result<(), ModeError> {
        if self.rate != Some(rate) {
            check(rate)?;
            self.reset(out);
            self.rate = Some(rate);
            self.tick = f64::from(rate.hz()) / f64::from(TONES_PER_SECOND) / TICKS as f64;
            self.turns = [Complex32::new(1.0, 0.0); 8];
            self.steps = std::array::from_fn(|k| {
                let hz = LOWEST_HZ + STEP_HZ * k as f64;
                let angle = -std::f64::consts::TAU * hz / f64::from(rate.hz());
                Complex32::new(angle.cos() as f32, angle.sin() as f32)
            });
        }
        for &sample in samples {
            for k in 0..8 {
                self.sums[k] += self.turns[k] * sample;
                self.turns[k] *= self.steps[k];
            }
            self.count += 1.0;
            if self.count >= self.tick {
                self.count -= self.tick;
                self.tick(out);
            }
        }
        Ok(())
    }

    fn tick(&mut self, out: &mut Vec<Call>) {
        for turn in &mut self.turns {
            *turn /= turn.norm();
        }
        self.parts.push_back(std::mem::take(&mut self.sums));
        if self.parts.len() > TICKS {
            self.parts.pop_front();
        }
        let mut levels = [0.0f32; 8];
        for (k, tone) in TONES.iter().enumerate() {
            let sum: Complex32 = self.parts.iter().map(|part| part[k]).sum();
            levels[usize::from(*tone)] = sum.norm();
        }
        self.bits.push_back(clear_bits(levels));
        if self.bits.len() > WORD_TICKS {
            self.bits.pop_front();
        }
        if self.bits.len() < WORD_TICKS {
            return;
        }
        self.follow(out);
        if self.lock.is_none_or(|lock| lock.missing > 0) {
            self.seek(out);
        }
    }

    /// Look for a first word at this tick.
    fn seek(&mut self, out: &mut Vec<Call>) {
        let first = |t: &Try| {
            let opens = !matches!(t.word.kind, Kind::Data | Kind::Repeat | Kind::Command);
            t.agree >= FOUND && opens && t.word.is_address()
        };
        let now = self.read().filter(first);
        match (&mut self.choosing, now) {
            // Close by it is the same word, and further on the next one.
            (Some((best, ago)), Some(now))
                if now.clear > best.clear * if *ago < TICKS { 1.0 } else { BETTER } =>
            {
                (*best, *ago) = (now, 0);
            }
            (Some((_, ago)), _) => *ago += 1,
            (None, Some(now)) => self.choosing = Some((now, 0)),
            (None, None) => {}
        }
        // The code is cyclic: a third of a word off, two copies make another
        // word that is nearly as good. So wait for as long as a word takes.
        let waited = |(_, ago): &(Try, usize)| *ago == WORD_TICKS - 3;
        if let Some((best, ago)) = self.choosing.filter(waited) {
            self.choosing = None;
            // Another place than before is another transmitter.
            if self.lock.is_some() {
                self.reader.end(out);
            }
            self.take(best.word, ago, out);
        }
    }

    /// Read the word that is due.
    fn follow(&mut self, out: &mut Vec<Call>) {
        let Some(mut lock) = self.lock else {
            return;
        };
        lock.due = lock.due.saturating_sub(1);
        // One tick early to one tick late.
        if lock.due <= 2 {
            let least = if lock.missing > 0 { AFTER_GAP } else { DUE };
            let now = self.read().filter(|t| t.agree >= least && t.fits());
            if let Some(now) = now {
                if lock.best.is_none_or(|best| now.clear > best.clear) {
                    lock.best = Some(now);
                    lock.off = lock.due as isize;
                }
            }
        }
        self.lock = Some(lock);
        if lock.due > 0 {
            return;
        }
        if let Some(best) = lock.best {
            self.take(best.word, lock.off.unsigned_abs(), out);
            self.choosing = None;
        } else if lock.missing < MISSING {
            self.reader.lost();
            self.lock = Some(Lock {
                due: WORD_TICKS,
                missing: lock.missing + 1,
                best: None,
                off: 0,
            });
        } else {
            self.reader.end(out);
            self.lock = None;
        }
    }

    /// Go on from a word that ended `ago` ticks before now.
    fn take(&mut self, word: Word, ago: usize, out: &mut Vec<Call>) {
        self.reader.word(word, out);
        self.lock = Some(Lock {
            // The place after the middle one of three is the last that is
            // looked at.
            due: WORD_TICKS + 1 - ago,
            missing: 0,
            best: None,
            off: 0,
        });
    }

    /// The word that ends at this tick, if the bits make one.
    fn read(&self) -> Option<Try> {
        let bit = |n: usize| self.bits[n / 3 * TICKS + TICKS - 1][n % 3];
        let all: [f32; BITS] = std::array::from_fn(bit);
        let mut halves = [0u32; 2];
        for n in 0..48 {
            let sum = all[n] + all[n + COPY] + all[n + 2 * COPY];
            halves[n % 2] = halves[n % 2] << 1 | u32::from(sum > 0.0);
        }
        let word = Word::of(repair(halves[0])? << 12 | repair(halves[1] ^ 0xFFF)?);
        let sent = word.bits();
        let (mut agree, mut clear) = (0, 0.0);
        for (n, level) in all.iter().enumerate() {
            let one = sent[n % COPY];
            let level = if one { *level } else { -level };
            // Silence says neither.
            agree += usize::from(level > 0.0);
            clear += level;
        }
        Some(Try { word, agree, clear })
    }
}

/// How clear each bit of a tone is, from -1 to 1, by the levels of the tones.
fn clear_bits(levels: [f32; 8]) -> [f32; 3] {
    let total = levels.iter().sum::<f32>().max(1e-12);
    [4, 2, 1].map(|bit| {
        let most = |want: bool| {
            (0..8)
                .filter(|tone| (tone & bit != 0) == want)
                .fold(0.0f32, |most, tone| most.max(levels[tone]))
        };
        (most(true) - most(false)) / total
    })
}

fn check(rate: SampleRate) -> Result<(), ModeError> {
    if rate.hz() < 8_000 {
        return Err(ModeError::Invalid("ALE needs 8000 samples a second"));
    }
    Ok(())
}

/// Decoder for the ALE row of the catalog: a line for each call.
#[derive(Clone, Debug, Default)]
pub struct AleDecoder(AleReceiver);

impl ModeDecoder for AleDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode("ale-2g").expect("a catalog row")
    }

    fn reset(&mut self) {
        self.0 = AleReceiver::new();
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        let mut calls = Vec::new();
        self.0.push(samples, rate, &mut calls)?;
        out.extend(calls.into_iter().map(|call| {
            let (title, text) = (call.title(), call.text());
            let gap = if text.is_empty() { "" } else { " | " };
            DecodeEvent {
                mode_id: "ale-2g".to_string(),
                text: format!("{title}{gap}{}\n", text.replace('\n', " | ")),
                snr_db: None,
                offset_hz: None,
            }
        }));
        Ok(())
    }
}

/// Encoder for test signals. No part of the program that keys a radio offers
/// it.
#[derive(Clone, Copy, Debug, Default)]
pub struct AleEncoder;

impl AleEncoder {
    /// `name` as the words of an address, or `text` as those of a message.
    fn spell(kind: Kind, text: &str, filler: u8) -> Vec<Word> {
        let kinds = [Kind::Data, Kind::Repeat].into_iter().cycle();
        std::iter::once(kind)
            .chain(kinds)
            .zip(text.as_bytes().chunks(3))
            .map(|(kind, part)| Word {
                kind,
                chars: std::array::from_fn(|n| part.get(n).copied().unwrap_or(filler)),
            })
            .collect()
    }

    /// The words of an address.
    ///
    /// # Errors
    ///
    /// It has other characters than capitals and digits, or more than 15.
    pub fn address(kind: Kind, name: &str) -> Result<Vec<Word>, ModeError> {
        let good = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit();
        if name.is_empty() || name.len() > 15 || !name.bytes().all(good) {
            return Err(ModeError::Invalid("no such ALE address"));
        }
        Ok(Self::spell(kind, name, b'@'))
    }

    /// The words of a short message.
    ///
    /// # Errors
    ///
    /// It has other characters than capitals, digits and signs.
    pub fn message(text: &str) -> Result<Vec<Word>, ModeError> {
        if text.is_empty() || !text.bytes().all(|c| (0x20..0x60).contains(&c)) {
            return Err(ModeError::Alphabet("ALE".into()));
        }
        Ok(Self::spell(Kind::Command, text, b' '))
    }

    /// The word of a link quality command.
    #[must_use]
    pub fn quality(q: Quality) -> Word {
        let code = (Kind::Command as u32) << 21
            | u32::from(b'a') << 14
            | u32::from(q.asks) << 13
            | u32::from(q.multipath & 7) << 10
            | u32::from(q.sinad & 31) << 5
            | u32::from(q.errors & 31);
        Word::of(code)
    }

    /// `words` as audio.
    ///
    /// # Errors
    ///
    /// `rate` is too low.
    pub fn words(
        self,
        words: &[Word],
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        check(rate)?;
        let long = f64::from(rate.hz()) / f64::from(TONES_PER_SECOND);
        let (mut n, mut end, mut angle) = (0.0, 0.0, 0.0f64);
        for tone in words.iter().flat_map(|word| word.tones()) {
            let place = TONES.iter().position(|t| *t == tone).unwrap_or(0);
            let hz = LOWEST_HZ + STEP_HZ * place as f64;
            end += long;
            while n < end {
                out.push(AMPLITUDE * angle.cos() as f32);
                angle += std::f64::consts::TAU * hz / f64::from(rate.hz());
                n += 1.0;
            }
            angle %= std::f64::consts::TAU;
        }
        Ok(())
    }
}

impl ModeEncoder for AleEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode("ale-2g").expect("a catalog row")
    }

    /// `text` as a message between made-up stations.
    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        let mut words = Self::address(Kind::To, "K1ABC")?;
        words.extend(Self::message(text)?);
        words.extend(Self::address(Kind::ThisWas, "N0CALL")?);
        self.words(&words, rate, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_the_one_that_is_printed() {
        // The rows of the generator matrix.
        let rows = [
            0o40005343, 0o20007622, 0o10006453, 0o4006166, 0o2006331, 0o1003155, 0o401467,
            0o205570, 0o102674, 0o41336, 0o25615, 0o12707,
        ];
        for (n, row) in rows.into_iter().enumerate() {
            assert_eq!(golay(1 << (11 - n)), row, "row {n}");
        }
        // Three words, and what the simulator printed before decoding them.
        for (word, first, second) in [
            (0o25160315, 0o25164546, 0o3154021),
            (0o24523705, 0o24527342, 0o37051542),
            (0o55160315, 0o55160474, 0o3154021),
        ] {
            assert_eq!(golay(word >> 12), first);
            assert_eq!(golay(word & 0xFFF), second);
        }
        let word = Word::of(0o25160315);
        assert_eq!((word.kind, &word.chars), (Kind::To, b"SAM"));
    }

    #[test]
    fn three_wrong_bits_are_repaired_and_four_are_not_hidden() {
        let code = golay(0o5452);
        for a in 0..24 {
            for b in 0..a {
                for c in 0..b {
                    let wrong = code ^ 1 << a ^ 1 << b ^ 1 << c;
                    assert_eq!(repair(wrong), Some(0o5452));
                    for d in 0..c {
                        assert_eq!(repair(wrong ^ 1 << d), None);
                    }
                }
            }
        }
    }

    #[test]
    fn a_quality_command_is_the_one_that_is_printed() {
        let q = Quality {
            asks: true,
            multipath: 7,
            sinad: 21,
            errors: 5,
        };
        assert_eq!(&AleEncoder::quality(q).chars, b"a}%");
        let q = Quality { asks: false, ..q };
        assert_eq!(&AleEncoder::quality(q).chars, b"a=%");
    }
}
