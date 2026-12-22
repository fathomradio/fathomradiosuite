//! Learning practice: a character course, practice text, its audio, and
//! scoring of what the learner copied.
//!
//! Everything here is text and samples. Nothing opens a sound device, a
//! radio or the network, and nothing can reach a spot feed or a log. The same
//! seed always gives the same lesson.

use std::collections::BTreeMap;
use std::fmt;

use crate::callsign::is_plausible_callsign;
use crate::send::{SendError, SendEvent, SendSpeed, Sender};

/// The order the course adds characters. Common letters come early, so
/// words appear soon, and lookalikes such as S, H and 5 are kept apart.
pub const COURSE: &str = "KRSUATONIMELDPWGYCFHBVJXQZ5012938476/?.,=+";
/// Characters a new learner starts with.
pub const FIRST_LEVEL: usize = 2;
/// Share of a lesson to copy before the next character is added.
pub const COURSE_TARGET: f32 = 0.9;
/// Shortest lesson that can add a character.
const COURSE_MIN_CHARS: u32 = 50;
/// Times the newest character must be in it.
const COURSE_MIN_NEWEST: u32 = 5;

/// Longest text scored or sent, in characters.
pub const MAX_LESSON_CHARS: usize = 4_000;
/// Longest audio rendered, seconds.
const MAX_AUDIO_S: f64 = 3_600.0;

#[derive(Debug, Clone, PartialEq)]
pub enum LearnError {
    /// The text is empty.
    Empty,
    /// More than [`MAX_LESSON_CHARS`], or more than an hour of audio.
    TooLong,
    /// None of the practice words can be spelled with these characters.
    NoWords,
    /// The pitch or sample rate cannot carry a tone.
    Tone,
    Send(SendError),
}

impl fmt::Display for LearnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "there is no text to practice"),
            Self::TooLong => write!(
                f,
                "a lesson is at most {MAX_LESSON_CHARS} characters and one hour"
            ),
            Self::NoWords => write!(f, "no practice words use only these characters yet"),
            Self::Tone => write!(
                f,
                "the pitch must be above 0 and below half the sample rate"
            ),
            Self::Send(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for LearnError {}

impl From<SendError> for LearnError {
    fn from(err: SendError) -> Self {
        Self::Send(err)
    }
}

/// The characters of a course level, oldest first.
#[must_use]
pub fn course_characters(level: usize) -> &'static str {
    // Every course character is one byte.
    &COURSE[..level.clamp(FIRST_LEVEL, COURSE.len())]
}

/// The level after a lesson at `level`: one more character when the learner
/// copied [`COURSE_TARGET`] of a lesson that was long enough and used the
/// newest character.
#[must_use]
pub fn next_level(level: usize, lesson: &Score) -> usize {
    let level = level.clamp(FIRST_LEVEL, COURSE.len());
    let newest = &course_characters(level)[level - 1..];
    let heard_newest = lesson
        .characters
        .get(newest)
        .is_some_and(|c| c.sent >= COURSE_MIN_NEWEST);
    let passed =
        lesson.sent >= COURSE_MIN_CHARS && heard_newest && lesson.accuracy() >= COURSE_TARGET;
    (level + usize::from(passed)).min(COURSE.len())
}

/// Kinds of practice text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    /// Random groups of five.
    Groups,
    /// Common words.
    Words,
    /// Made-up callsigns with four-letter suffixes, which are not issued in
    /// the US and rare elsewhere.
    Calls,
    /// Contest exchanges with a rising serial number.
    Exchanges,
    /// One numbered message. Its check is the number of words between the
    /// two breaks, so the learner can tell when a word was missed.
    Message,
}

const WORDS: &str = "A AN AT AS IT IS IN ON OR SO TO US WE BE BY DO GO HE IF ME MY NO OF UP \
    ART ASK ATE EAR EAT KIT OUT OUR RUN SAT SEA SET SIT SUN TEA TEN TIN TOE USE ALL AND ANY ARE \
    BIG BUT CAN DAY FOR GET HAD HAS HER HIM HIS HOW ITS JOB KEY MAY NEW NOT NOW OLD ONE SAY SEE \
    SHE THE TOO TWO VERY WAS WAY WHO WHY YES YOU ABOUT AFTER AGAIN ALSO AROUND ASKED BACK BEEN \
    BEFORE BEST BETTER BOTH CALL CAME CLEAR COME COPY COULD DOWN EACH EVEN EVERY FIND FIRST FROM \
    GIVE GOOD GREAT HAVE HEAR HERE HOME HOUSE INTO JUST KEEP KIND KNOW LAST LEFT LIGHT LIKE LINE \
    LITTLE LONG LOOK MADE MAKE MANY MORE MOST MUCH MUST NAME NEAR NEED NEVER NEXT NIGHT NOISE \
    NOTE ONLY OPEN OTHER OVER PLACE POINT POWER QUICK QUIET RADIO RAIN READ RIGHT ROCK ROUND SAME \
    SEND SHORT SMALL SOME SOUND START STATION STILL STONE STORM TAKE TELL THAN THANK THAT THEM \
    THEN THERE THESE THEY THING THINK THIS TIME TONE TOOK TRAIN TREE TURN UNDER UNTIL WANT WATER \
    WEATHER WELL WERE WHAT WHEN WHERE WHICH WHILE WIND WIRE WITH WORD WORK WORLD WOULD WRITE YEAR \
    ZERO";

const PREFIXES: [&str; 16] = [
    "K", "W", "N", "AA", "VE", "G", "DL", "F", "JA", "EA", "I", "OH", "SM", "VK", "ZL", "PY",
];

/// Splitmix64. Small, repeatable and good enough to pick practice text.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    fn call(&mut self) -> String {
        loop {
            let call = self.shape();
            // Too many repeats of one letter would never be spotted.
            if is_plausible_callsign(&call) {
                return call;
            }
        }
    }

    fn shape(&mut self) -> String {
        let mut call = (*self.pick(&PREFIXES)).to_owned();
        call.push(char::from(b'0' + self.below(10) as u8));
        for _ in 0..4 {
            call.push(char::from(b'A' + self.below(26) as u8));
        }
        call
    }
}

/// Practice text. `count` is how many groups, words, calls or exchanges, or
/// how many words a message holds. `characters` limits groups and words to
/// a course level; the other kinds need the whole alphabet and ignore it.
///
/// # Errors
///
/// [`LearnError::Empty`] when `count` or `characters` is empty,
/// [`LearnError::NoWords`] when no word can be spelled, and
/// [`LearnError::TooLong`].
pub fn practice_text(
    material: Material,
    characters: &str,
    count: usize,
    seed: u64,
) -> Result<String, LearnError> {
    if count == 0 || characters.is_empty() {
        return Err(LearnError::Empty);
    }
    if count > MAX_LESSON_CHARS {
        return Err(LearnError::TooLong);
    }
    let mut rng = Rng(seed);
    let parts: Vec<String> = match material {
        Material::Groups => {
            let set: Vec<char> = characters.chars().collect();
            let newest = set.len() - 1;
            (0..count)
                .map(|_| {
                    (0..5)
                        // A quarter of the draws are the newest character.
                        .map(|_| match rng.below(4) {
                            0 => set[newest],
                            _ => *rng.pick(&set),
                        })
                        .collect()
                })
                .collect()
        }
        Material::Words => {
            let words: Vec<&str> = WORDS
                .split_whitespace()
                .filter(|w| w.chars().all(|c| characters.contains(c)))
                .collect();
            if words.is_empty() {
                return Err(LearnError::NoWords);
            }
            (0..count).map(|_| (*rng.pick(&words)).to_owned()).collect()
        }
        Material::Calls => (0..count).map(|_| rng.call()).collect(),
        Material::Exchanges => {
            let first = 1 + rng.below(500);
            (0..count)
                .map(|i| format!("{} 5NN {:03}", rng.call(), first + i))
                .collect()
        }
        Material::Message => {
            let words: Vec<&str> = WORDS.split_whitespace().collect();
            let body: Vec<&str> = (0..count).map(|_| *rng.pick(&words)).collect();
            vec![format!(
                "NR {} R {} {count} = {} = +",
                1 + rng.below(999),
                rng.call(),
                body.join(" ")
            )]
        }
    };
    let text = parts.join(" ");
    if symbols(&text).len() > MAX_LESSON_CHARS {
        return Err(LearnError::TooLong);
    }
    Ok(text)
}

/// Rise and fall of each element, seconds.
const EDGE_S: f64 = 0.005;
/// Silence before and after the text, seconds.
const LEAD_S: f64 = 0.5;

/// The text as clean Morse audio, at half of full scale.
///
/// # Errors
///
/// [`LearnError::Send`] for a bad speed or a character with no code,
/// [`LearnError::Tone`], [`LearnError::Empty`] and [`LearnError::TooLong`].
pub fn practice_audio(
    text: &str,
    speed: SendSpeed,
    pitch_hz: f32,
    sample_rate: u32,
) -> Result<Vec<f32>, LearnError> {
    let rate = f64::from(sample_rate);
    let pitch = f64::from(pitch_hz);
    if !(pitch > 0.0 && pitch < rate / 2.0) {
        return Err(LearnError::Tone);
    }
    if symbols(text).len() > MAX_LESSON_CHARS {
        return Err(LearnError::TooLong);
    }
    let mut sender = Sender::new(speed)?;
    sender.type_text(text, (LEAD_S * 1e6) as u64)?;
    let mut keyed = Vec::new();
    let mut down_at = 0;
    for event in sender.advance(u64::MAX) {
        match event {
            SendEvent::Key { at_us, down: true } => down_at = at_us,
            SendEvent::Key { at_us, down: false } => keyed.push((down_at, at_us)),
            _ => {}
        }
    }
    let end = keyed.last().ok_or(LearnError::Empty)?.1 as f64 / 1e6;
    if end > MAX_AUDIO_S {
        return Err(LearnError::TooLong);
    }
    let mut audio = vec![0.0f32; ((end + LEAD_S) * rate).ceil() as usize];
    for (from, to) in keyed {
        let (from, to) = (from as f64 / 1e6, to as f64 / 1e6);
        // Edges start at the key's edges, so half amplitude to half
        // amplitude is exactly the keyed time.
        let first = (from * rate).ceil() as usize;
        let last = ((to + EDGE_S) * rate).floor() as usize;
        for (n, out) in audio.iter_mut().enumerate().take(last + 1).skip(first) {
            let t = n as f64 / rate;
            let x = ((t - from) / EDGE_S).min((to + EDGE_S - t) / EDGE_S);
            let level = 0.5 - 0.5 * (std::f64::consts::PI * x.clamp(0.0, 1.0)).cos();
            *out = (0.5 * level * (std::f64::consts::TAU * pitch * t).sin()) as f32;
        }
    }
    Ok(audio)
}

/// How one character was copied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CharacterScore {
    pub sent: u32,
    pub copied: u32,
}

/// A lesson compared with what the learner wrote.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Score {
    /// Characters sent, not counting spaces.
    pub sent: u32,
    pub copied: u32,
    /// Characters left out.
    pub missed: u32,
    /// Characters written that were never sent.
    pub extra: u32,
    /// By character sent. Prosigns appear as `<SK>`.
    pub characters: BTreeMap<String, CharacterScore>,
    /// (sent, written) and how often, most frequent first.
    pub confused: Vec<((String, String), u32)>,
}

impl Score {
    /// Share of the lesson copied, 0 to 1, less a mark for every extra
    /// character, so writing everything twice does not help.
    #[must_use]
    pub fn accuracy(&self) -> f32 {
        if self.sent == 0 {
            return 0.0;
        }
        self.copied.saturating_sub(self.extra) as f32 / self.sent as f32
    }
}

/// Characters and prosigns, uppercase, without spaces. `<BT>` and `<AR>` are
/// the same signals as `=` and `+`.
fn symbols(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(ch) = rest.chars().next() {
        if ch == '<' {
            if let Some(end) = rest.find('>') {
                let name = rest[1..end].to_ascii_uppercase();
                if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) {
                    out.push(match name.as_str() {
                        "BT" => "=".to_owned(),
                        "AR" => "+".to_owned(),
                        _ => format!("<{name}>"),
                    });
                    rest = &rest[end + 1..];
                    continue;
                }
            }
        }
        if !ch.is_whitespace() {
            out.push(ch.to_ascii_uppercase().to_string());
        }
        rest = &rest[ch.len_utf8()..];
    }
    out
}

/// Compare what was sent with what the learner wrote, by the fewest changes
/// that turn one into the other. Spaces and case do not count.
///
/// # Errors
///
/// [`LearnError::Empty`] when nothing was sent and [`LearnError::TooLong`]
/// when either text is over [`MAX_LESSON_CHARS`].
pub fn score_copy(sent: &str, written: &str) -> Result<Score, LearnError> {
    let (a, b) = (symbols(sent), symbols(written));
    if a.is_empty() {
        return Err(LearnError::Empty);
    }
    if a.len().max(b.len()) > MAX_LESSON_CHARS {
        return Err(LearnError::TooLong);
    }
    // cost[i][j]: changes from the first i sent to the first j written.
    let width = b.len() + 1;
    let mut cost = vec![0u16; (a.len() + 1) * width];
    for i in 0..=a.len() {
        for j in 0..width {
            cost[i * width + j] = if i == 0 || j == 0 {
                (i + j) as u16
            } else {
                let swap = cost[(i - 1) * width + j - 1] + u16::from(a[i - 1] != b[j - 1]);
                let skip = cost[(i - 1) * width + j].min(cost[i * width + j - 1]) + 1;
                swap.min(skip)
            };
        }
    }
    let mut score = Score {
        sent: a.len() as u32,
        ..Score::default()
    };
    let mut confused: BTreeMap<(String, String), u32> = BTreeMap::new();
    let (mut i, mut j) = (a.len(), b.len());
    while i > 0 || j > 0 {
        let here = cost[i * width + j];
        // On a tie a wrong character is a confusion, not a miss and an extra.
        if i > 0 && j > 0 && here == cost[(i - 1) * width + j - 1] + u16::from(a[i - 1] != b[j - 1])
        {
            i -= 1;
            j -= 1;
            let entry = score.characters.entry(a[i].clone()).or_default();
            entry.sent += 1;
            if a[i] == b[j] {
                entry.copied += 1;
                score.copied += 1;
            } else {
                *confused.entry((a[i].clone(), b[j].clone())).or_default() += 1;
            }
        } else if i > 0 && here == cost[(i - 1) * width + j] + 1 {
            i -= 1;
            score.characters.entry(a[i].clone()).or_default().sent += 1;
            score.missed += 1;
        } else {
            j -= 1;
            score.extra += 1;
        }
    }
    score.confused = confused.into_iter().collect();
    // Stable, so equal counts stay in alphabetical order.
    score.confused.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    Ok(score)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::practice::score_practice;

    #[test]
    fn the_course_covers_every_common_character_once() {
        let mut chars: Vec<char> = COURSE.chars().collect();
        chars.sort_unstable();
        let mut want: Vec<char> = ('A'..='Z')
            .chain('0'..='9')
            .chain("/?.,=+".chars())
            .collect();
        want.sort_unstable();
        assert_eq!(chars, want);
        assert_eq!(course_characters(0), "KR");
        assert_eq!(course_characters(3), "KRS");
        assert_eq!(course_characters(999), COURSE);
    }

    #[test]
    fn a_fixed_script_has_a_known_score() {
        let score = score_copy("PARIS TEST <SK> 73", "paris hezst <sk>3").unwrap();
        // sent:    P A R I S T E S T <SK> 7 3
        // written: P A R I S H E Z S T <SK> _ 3
        assert_eq!((score.sent, score.copied), (12, 10));
        assert_eq!((score.missed, score.extra), (1, 1));
        assert_eq!(score.confused, [(("T".into(), "H".into()), 1)]);
        assert_eq!(score.characters["T"], CharacterScore { sent: 2, copied: 1 });
        assert_eq!(
            score.characters["<SK>"],
            CharacterScore { sent: 1, copied: 1 }
        );
        assert!((score.accuracy() - 9.0 / 12.0).abs() < 1e-6);

        let same = score_copy("CQ = DE +", "cq<bt>de<AR>").unwrap();
        assert_eq!((same.sent, same.copied, same.extra), (6, 6, 0));
        let twice = score_copy("KRKR", "KRKRKRKR").unwrap();
        assert_eq!(twice.accuracy(), 0.0);
        assert_eq!(score_copy("KR", "").unwrap().missed, 2);
        assert_eq!(score_copy(" ", "K"), Err(LearnError::Empty));
        let long = "K".repeat(MAX_LESSON_CHARS + 1);
        assert_eq!(score_copy(&long, "K"), Err(LearnError::TooLong));
        let ranked = score_copy("SSSHHVV", "HHHSSUU").unwrap();
        assert_eq!(ranked.confused[0].1, 3);
    }

    #[test]
    fn the_course_moves_on_only_after_a_good_lesson() {
        let text = practice_text(Material::Groups, course_characters(4), 20, 1).unwrap();
        let good = score_copy(&text, &text).unwrap();
        assert_eq!(next_level(4, &good), 5);
        assert_eq!(next_level(COURSE.len(), &good), COURSE.len());
        // 10 of 100 missed is 90%, 11 is not.
        let chars = symbols(&text);
        let short = |n: usize| score_copy(&text, &chars[n..].concat()).unwrap();
        assert_eq!(next_level(4, &short(10)), 5);
        assert_eq!(next_level(4, &short(11)), 4);
        // Too short, or without the newest character.
        let tiny = score_copy("KRSU", "KRSU").unwrap();
        assert_eq!(next_level(4, &tiny), 4);
        let old = "KRS".repeat(30);
        assert_eq!(next_level(4, &score_copy(&old, &old).unwrap()), 4);
    }

    #[test]
    fn practice_text_is_repeatable_and_stays_in_its_level() {
        let all = course_characters(COURSE.len());
        for material in [
            Material::Groups,
            Material::Words,
            Material::Calls,
            Material::Exchanges,
            Material::Message,
        ] {
            let text = practice_text(material, all, 12, 7).unwrap();
            assert_eq!(practice_text(material, all, 12, 7).unwrap(), text);
            assert_ne!(practice_text(material, all, 12, 8).unwrap(), text);
            assert!(practice_audio(&text, SendSpeed::standard(40.0), 600.0, 8_000).is_ok());
        }
        let level = course_characters(6);
        for material in [Material::Groups, Material::Words] {
            let text = practice_text(material, level, 200, 3).unwrap();
            assert!(
                text.chars().all(|c| c == ' ' || level.contains(c)),
                "{text}"
            );
        }
        assert_eq!(
            practice_text(Material::Words, "KR", 5, 1),
            Err(LearnError::NoWords)
        );
        assert_eq!(
            practice_text(Material::Groups, "KR", 0, 1),
            Err(LearnError::Empty)
        );
        assert_eq!(
            practice_text(Material::Groups, "KR", 801, 1),
            Err(LearnError::TooLong)
        );
        for call in practice_text(Material::Calls, all, 500, 5)
            .unwrap()
            .split(' ')
        {
            assert!(is_plausible_callsign(call), "{call}");
            let suffix = call.rsplit(|c: char| c.is_ascii_digit()).next().unwrap();
            assert_eq!(suffix.len(), 4, "{call}");
        }
    }

    #[test]
    fn exchanges_count_up_and_a_message_checks() {
        let text = practice_text(Material::Exchanges, "KR", 5, 9).unwrap();
        let serials: Vec<u32> = text
            .split(' ')
            .skip(2)
            .step_by(3)
            .map(|n| n.parse().unwrap())
            .collect();
        assert_eq!(serials.len(), 5);
        assert!(serials.windows(2).all(|w| w[1] == w[0] + 1));
        let text = practice_text(Material::Message, "KR", 14, 9).unwrap();
        let parts: Vec<&str> = text.split(" = ").collect();
        let [head, body, end] = parts[..] else {
            panic!("{text}")
        };
        assert_eq!(end, "+");
        assert_eq!(head.split(' ').next_back(), Some("14"));
        assert_eq!(body.split(' ').count(), 14);
    }

    #[test]
    fn audio_has_the_right_timing_and_decodes() {
        // PARIS and its word gap last exactly 60 / effective speed.
        let speed = SendSpeed::farnsworth(20.0, 10.0);
        let one = practice_audio("PARIS E", speed, 600.0, 8_000).unwrap();
        let start = one.iter().position(|x| x.abs() > 0.25).unwrap();
        let last_dit = one.iter().rposition(|x| x.abs() > 0.25).unwrap();
        // From the first dit to the end of E: one word and a 60 ms dit.
        let secs = (last_dit - start) as f64 / 8_000.0;
        assert!((secs - 6.06).abs() < 0.005, "{secs}");
        assert!(one[..3_900].iter().all(|x| *x == 0.0));
        assert!(one.iter().all(|x| x.abs() <= 0.5));
        // No clicks: a low tone never jumps, even where an element ends
        // away from a zero crossing.
        let low = practice_audio("PARIS", speed, 130.0, 8_000).unwrap();
        assert!(low.windows(2).all(|w| (w[1] - w[0]).abs() < 0.07));

        let text = practice_text(Material::Words, course_characters(26), 40, 11).unwrap();
        let audio = practice_audio(&text, SendSpeed::standard(20.0), 750.0, 8_000).unwrap();
        let heard = score_practice(&audio, 8_000, &text);
        let score = score_copy(&text, &heard.text).unwrap();
        assert!(score.accuracy() > 0.98, "{text}\n{}", heard.text);

        for (pitch, rate) in [
            (0.0, 8_000),
            (4_000.0, 8_000),
            (f32::NAN, 8_000),
            (600.0, 0),
        ] {
            assert_eq!(
                practice_audio("K", speed, pitch, rate),
                Err(LearnError::Tone)
            );
        }
        assert_eq!(
            practice_audio(" ", speed, 600.0, 8_000),
            Err(LearnError::Empty)
        );
        assert!(matches!(
            practice_audio("K~", speed, 600.0, 8_000),
            Err(LearnError::Send(SendError::Unsendable(_)))
        ));
        let slow = SendSpeed::farnsworth(5.0, 2.0);
        assert_eq!(
            practice_audio(&"PARIS ".repeat(200), slow, 600.0, 8_000),
            Err(LearnError::TooLong)
        );
    }
}
