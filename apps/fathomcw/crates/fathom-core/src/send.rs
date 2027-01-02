//! Sending controls: typed text to key timing, with speed, Farnsworth
//! spacing, prosigns, pause and abort.
//!
//! [`Sender`] turns queued text into key-down and key-up edges at exact
//! times. It produces timing only. It never opens a radio, a sound device or
//! the station, and nothing here asks for a transmit lease. A keyer that
//! drives a station must still be separately armed, hold the station
//! owner's lease and stop locally, as the roadmap requires.
//!
//! Timing follows the PARIS standard: a dit lasts 1.2 / WPM seconds, a dah
//! three dits, the gap inside a character one dit, between characters three
//! and between words seven. With Farnsworth spacing the characters keep
//! their own speed and only the gaps between characters and words stretch,
//! by the method in the ARRL's published Farnsworth timing standard: the
//! delay added per PARIS word is `(60 c - 37.2 s) / (s c)` seconds for
//! character speed `c` and overall speed `s`, shared 3 : 7 between the four
//! character gaps and the word gap. A PARIS word then takes exactly
//! `60 / s` seconds.
//!
//! Times are whole microseconds, so a script gives the same edges every
//! time.

use std::collections::VecDeque;
use std::fmt;

use crate::morse::pattern_for;

/// Slowest and fastest character speeds accepted, WPM.
pub const SEND_WPM_RANGE: (f32, f32) = (5.0, 60.0);
/// Slowest overall Farnsworth speed accepted, WPM.
pub const MIN_EFFECTIVE_WPM: f32 = 2.0;

const US: f64 = 1e6;

/// Character speed and overall speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SendSpeed {
    /// Speed of each character's dits and dahs, WPM.
    pub char_wpm: f32,
    /// Overall speed. Equal to `char_wpm` for standard spacing; lower for
    /// Farnsworth spacing.
    pub effective_wpm: f32,
}

impl SendSpeed {
    /// Standard spacing at `wpm`.
    #[must_use]
    pub fn standard(wpm: f32) -> Self {
        Self {
            char_wpm: wpm,
            effective_wpm: wpm,
        }
    }

    /// Farnsworth spacing: characters at `char_wpm`, overall `effective_wpm`.
    #[must_use]
    pub fn farnsworth(char_wpm: f32, effective_wpm: f32) -> Self {
        Self {
            char_wpm,
            effective_wpm,
        }
    }

    /// # Errors
    ///
    /// [`SendError::Speed`] when the character speed is outside
    /// [`SEND_WPM_RANGE`] or the overall speed is below
    /// [`MIN_EFFECTIVE_WPM`] or above the character speed.
    pub fn check(self) -> Result<Self, SendError> {
        let (lo, hi) = SEND_WPM_RANGE;
        let ok = self.char_wpm.is_finite()
            && (lo..=hi).contains(&self.char_wpm)
            && self.effective_wpm.is_finite()
            && self.effective_wpm >= MIN_EFFECTIVE_WPM
            && self.effective_wpm <= self.char_wpm;
        if ok {
            Ok(self)
        } else {
            Err(SendError::Speed)
        }
    }

    /// A dit, microseconds.
    #[must_use]
    pub fn dit_us(self) -> u64 {
        (1.2 / f64::from(self.char_wpm) * US).round() as u64
    }

    /// Farnsworth delay added per PARIS word, seconds; zero for standard
    /// spacing.
    fn added_per_word_s(self) -> f64 {
        let (c, s) = (f64::from(self.char_wpm), f64::from(self.effective_wpm));
        ((60.0 * c - 37.2 * s) / (s * c)).max(0.0)
    }

    /// Gap between characters, microseconds.
    #[must_use]
    pub fn letter_gap_us(self) -> u64 {
        if self.effective_wpm >= self.char_wpm {
            3 * self.dit_us()
        } else {
            (3.0 * self.added_per_word_s() / 19.0 * US).round() as u64
        }
    }

    /// Gap between words, microseconds.
    #[must_use]
    pub fn word_gap_us(self) -> u64 {
        if self.effective_wpm >= self.char_wpm {
            7 * self.dit_us()
        } else {
            (7.0 * self.added_per_word_s() / 19.0 * US).round() as u64
        }
    }
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum SendError {
    /// See [`SendSpeed::check`].
    Speed,
    /// The text holds characters with no Morse code, or a prosign that is
    /// not closed or is empty. Nothing was queued.
    Unsendable(Vec<char>),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Speed => write!(
                f,
                "character speed must be {}-{} WPM and overall speed at least {} WPM and no faster",
                SEND_WPM_RANGE.0, SEND_WPM_RANGE.1, MIN_EFFECTIVE_WPM
            ),
            Self::Unsendable(chars) => {
                let list: String = chars.iter().collect();
                write!(f, "no Morse code for: {list}")
            }
        }
    }
}

impl std::error::Error for SendError {}

/// One thing to send.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    /// A character, or a prosign sent as one run with no letter gap.
    Symbol { pattern: String, text: String },
    /// A gap between words.
    Space,
}

/// Punctuation the decoder does not print, so it is only sent. `'` is in
/// ITU-R M.1677-1; the others are the signals in common use.
fn sent_only(ch: char) -> Option<&'static str> {
    Some(match ch {
        '\'' => ".----.",
        ';' => "-.-.-.",
        '!' => "-.-.--",
        '&' => ".-...",
        '_' => "..--.-",
        '$' => "...-..-",
        _ => return None,
    })
}

/// Turn typed text into items. `<AR>`, `<SK>`, `<KN>`, `<BT>` and any other
/// letters or digits in angle brackets are sent as one run; `=` and `+`
/// are BT and AR. Whitespace separates words. Letters are case-insensitive.
fn parse(text: &str) -> Result<Vec<Item>, SendError> {
    let mut items = Vec::new();
    let mut bad = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            // Kept even at the start: text typed while sending may begin
            // a new word. `Sender::type_text` drops what does not.
            if items.last() != Some(&Item::Space) {
                items.push(Item::Space);
            }
            continue;
        }
        if ch == '<' {
            let mut pattern = String::new();
            let mut name = String::new();
            let mut closed = false;
            for inner in chars.by_ref() {
                if inner == '>' {
                    closed = true;
                    break;
                }
                let up = inner.to_ascii_uppercase();
                match pattern_for(up) {
                    Some(p) if up.is_ascii_alphanumeric() => {
                        pattern.push_str(p);
                        name.push(up);
                    }
                    _ => bad.push(inner),
                }
            }
            if !closed || name.is_empty() {
                bad.push('<');
                continue;
            }
            items.push(Item::Symbol {
                pattern,
                text: format!("<{name}>"),
            });
            continue;
        }
        let up = ch.to_ascii_uppercase();
        match pattern_for(up).or_else(|| sent_only(up)) {
            Some(p) => items.push(Item::Symbol {
                pattern: p.to_owned(),
                text: up.to_string(),
            }),
            None => bad.push(ch),
        }
    }
    if bad.is_empty() {
        Ok(items)
    } else {
        bad.dedup();
        Err(SendError::Unsendable(bad))
    }
}

/// What the sender did, at the microsecond it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendEvent {
    /// The key goes down (`true`) or up.
    Key { at_us: u64, down: bool },
    /// A character or prosign finished; for echoing what was sent.
    Sent { at_us: u64, text: String },
    /// Pause took effect after the character in progress.
    Paused { at_us: u64 },
    /// Everything queued has been sent, including the last gap.
    Idle { at_us: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// Sending the elements of a character.
    Keying,
    /// In a gap after a character or word; the next item starts at `until`.
    Gap,
    /// Held after a character; resumes no earlier than `until`.
    Paused,
}

/// Queued text to key timing.
#[derive(Debug, Clone)]
pub struct Sender {
    default: SendSpeed,
    speed: SendSpeed,
    queue: VecDeque<Item>,
    state: State,
    /// Remaining (key down, duration) runs of the character in progress.
    runs: VecDeque<(bool, u64)>,
    text: String,
    key_down: bool,
    /// When the current run or gap ends.
    until: u64,
    pause_requested: bool,
}

impl Sender {
    /// A sender at `default` speed.
    ///
    /// # Errors
    ///
    /// [`SendError::Speed`] for an invalid speed.
    pub fn new(default: SendSpeed) -> Result<Self, SendError> {
        let default = default.check()?;
        Ok(Self {
            default,
            speed: default,
            queue: VecDeque::new(),
            state: State::Idle,
            runs: VecDeque::new(),
            text: String::new(),
            key_down: false,
            until: 0,
            pause_requested: false,
        })
    }

    #[must_use]
    pub fn speed(&self) -> SendSpeed {
        self.speed
    }

    #[must_use]
    pub fn default_speed(&self) -> SendSpeed {
        self.default
    }

    /// Change speed from the next character on; the one in progress keeps
    /// its timing so it is not sent broken.
    ///
    /// # Errors
    ///
    /// [`SendError::Speed`] for an invalid speed; the speed is unchanged.
    pub fn set_speed(&mut self, speed: SendSpeed) -> Result<(), SendError> {
        self.speed = speed.check()?;
        Ok(())
    }

    /// Switch back to the default speed, from the next character on.
    pub fn restore_default(&mut self) {
        self.speed = self.default;
    }

    /// Make `speed` the default and switch to it.
    ///
    /// # Errors
    ///
    /// [`SendError::Speed`] for an invalid speed; nothing changes.
    pub fn set_default(&mut self, speed: SendSpeed) -> Result<(), SendError> {
        self.default = speed.check()?;
        self.speed = self.default;
        Ok(())
    }

    /// True while the key is down.
    #[must_use]
    pub fn key_down(&self) -> bool {
        self.key_down
    }

    /// True when nothing is queued or in progress.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.state == State::Idle
    }

    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.state == State::Paused || self.pause_requested
    }

    /// Text still to send, in the form it was queued.
    #[must_use]
    pub fn pending(&self) -> String {
        let mut out = String::new();
        for item in &self.queue {
            match item {
                Item::Symbol { text, .. } => out.push_str(text),
                Item::Space => out.push(' '),
            }
        }
        out
    }

    /// Queue typed text. When idle, sending starts at `now_us`. A typed
    /// space after earlier text is a word gap.
    ///
    /// # Errors
    ///
    /// [`SendError::Unsendable`] lists characters with no code; nothing is
    /// queued then.
    pub fn type_text(&mut self, text: &str, now_us: u64) -> Result<(), SendError> {
        let items = parse(text)?;
        let was_idle = self.state == State::Idle;
        for item in items {
            if item == Item::Space {
                // Repeated spaces are one word gap. A space typed while the
                // last character is still going out separates words; one
                // typed with nothing sent or queued does nothing.
                let repeated = self.queue.back() == Some(&Item::Space);
                let leading = was_idle && self.queue.is_empty();
                if repeated || leading {
                    continue;
                }
            }
            self.queue.push_back(item);
        }
        if was_idle && !self.queue.is_empty() {
            self.state = State::Gap;
            self.until = now_us;
        }
        Ok(())
    }

    /// Make the message `was`, which this sender was given, the message `to`.
    /// The character in progress is finished. False, and nothing changes, when
    /// what went out already is not the start of `to`, or all of it is out.
    ///
    /// # Errors
    ///
    /// [`SendError::Unsendable`] lists characters with no code; nothing
    /// changes then.
    pub fn change_text(&mut self, was: &str, to: &str) -> Result<bool, SendError> {
        let items = |text: &str| -> Result<VecDeque<Item>, SendError> {
            let mut whole = Self::new(self.default)?;
            whole.type_text(text, 0)?;
            Ok(whole.queue)
        };
        let (was, mut to) = (items(was)?, items(to)?);
        let out = was.len().saturating_sub(self.queue.len());
        if self.state == State::Idle || !to.iter().take(out).eq(was.iter().take(out)) {
            return Ok(false);
        }
        self.queue = to.split_off(out);
        Ok(true)
    }

    /// Stop after the character in progress, or at once between
    /// characters. Already-queued text stays.
    pub fn pause(&mut self) {
        match self.state {
            State::Keying => self.pause_requested = true,
            State::Gap => self.state = State::Paused,
            State::Idle | State::Paused => {}
        }
    }

    /// Continue after a pause; the next character starts no earlier than
    /// `now_us` and no earlier than its gap allows.
    pub fn resume(&mut self, now_us: u64) {
        self.pause_requested = false;
        if self.state == State::Paused {
            self.state = State::Gap;
            self.until = self.until.max(now_us);
        }
    }

    /// Stop at once: release the key, drop the character in progress and
    /// everything queued. Returns the key-up edge if the key was down.
    pub fn abort(&mut self, now_us: u64) -> Option<SendEvent> {
        self.queue.clear();
        self.runs.clear();
        self.text.clear();
        self.pause_requested = false;
        self.state = State::Idle;
        std::mem::take(&mut self.key_down).then_some(SendEvent::Key {
            at_us: now_us,
            down: false,
        })
    }

    /// Everything that happens up to and including `now_us`, in order.
    pub fn advance(&mut self, now_us: u64) -> Vec<SendEvent> {
        let mut events = Vec::new();
        while self.state != State::Idle && self.state != State::Paused && self.until <= now_us {
            let at = self.until;
            match self.state {
                State::Keying => {
                    if let Some((down, len)) = self.runs.pop_front() {
                        if down != self.key_down {
                            self.key_down = down;
                            events.push(SendEvent::Key { at_us: at, down });
                        }
                        self.until = at + len;
                    } else {
                        // Character done: the key is up and its gap begins.
                        events.push(SendEvent::Sent {
                            at_us: at,
                            text: std::mem::take(&mut self.text),
                        });
                        let mut gap = self.speed.letter_gap_us();
                        if self.queue.front() == Some(&Item::Space) {
                            self.queue.pop_front();
                            gap = self.speed.word_gap_us();
                        }
                        self.until = at + gap;
                        if self.pause_requested {
                            self.pause_requested = false;
                            self.state = State::Paused;
                            events.push(SendEvent::Paused { at_us: at });
                        } else {
                            self.state = State::Gap;
                        }
                    }
                }
                State::Gap => match self.queue.pop_front() {
                    Some(Item::Symbol { pattern, text }) => {
                        self.start_symbol(&pattern, text);
                        self.state = State::Keying;
                        self.until = at;
                    }
                    // Typed after the last character's gap had begun: make
                    // that gap up to a word gap.
                    Some(Item::Space) => {
                        self.until = at
                            + self
                                .speed
                                .word_gap_us()
                                .saturating_sub(self.speed.letter_gap_us());
                    }
                    None => {
                        self.state = State::Idle;
                        events.push(SendEvent::Idle { at_us: at });
                    }
                },
                State::Idle | State::Paused => unreachable!("loop condition"),
            }
        }
        events
    }

    fn start_symbol(&mut self, pattern: &str, text: String) {
        let dit = self.speed.dit_us();
        self.runs.clear();
        for (i, element) in pattern.chars().enumerate() {
            if i > 0 {
                self.runs.push_back((false, dit));
            }
            let len = if element == '-' { 3 * dit } else { dit };
            self.runs.push_back((true, len));
        }
        // The key goes up at the end of the last element.
        self.runs.push_back((false, 0));
        self.text = text;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_all(sender: &mut Sender, until_us: u64) -> Vec<SendEvent> {
        sender.advance(until_us)
    }

    fn keyed(events: &[SendEvent]) -> Vec<(u64, bool)> {
        events
            .iter()
            .filter_map(|e| match e {
                SendEvent::Key { at_us, down } => Some((*at_us, *down)),
                _ => None,
            })
            .collect()
    }

    fn idle_at(events: &[SendEvent]) -> u64 {
        events
            .iter()
            .find_map(|e| match e {
                SendEvent::Idle { at_us } => Some(*at_us),
                _ => None,
            })
            .expect("finished")
    }

    #[test]
    fn a_message_changes_from_the_next_character_on() {
        // Changed once `after` characters are out and the next is on the air
        // (`begun`) or not yet.
        let sent = |after: usize, begun: bool, to: &str, taken: bool| {
            let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
            s.type_text("K1AB 5NN", 0).unwrap();
            let (mut text, mut at, mut asked) = (String::new(), 0, false);
            while !s.is_idle() {
                if !asked && text.len() == after && s.key_down() == begun {
                    asked = true;
                    assert_eq!(s.change_text("K1AB 5NN", to), Ok(taken), "{to}");
                }
                for event in s.advance(at) {
                    if let SendEvent::Sent { text: t, .. } = event {
                        text.push_str(&t);
                    }
                }
                at += 1_000;
            }
            text
        };
        assert_eq!(sent(1, true, "K1ABC 5NN", true), "K1ABC5NN");
        assert_eq!(sent(2, false, "K1", true), "K1");
        assert_eq!(sent(2, true, "K1", false), "K1AB5NN", "A has begun");
        assert_eq!(sent(3, true, "K1ABC 5NN", true), "K1ABC5NN");
        assert_eq!(sent(4, false, "K1ABC 5NN", false), "K1AB5NN");
        assert_eq!(sent(4, false, "K1AB 599", true), "K1AB599");
        assert_eq!(sent(6, true, "K1AB 5NN MA", true), "K1AB5NNMA");
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        s.type_text("E", 0).unwrap();
        assert!(s.change_text("E", "E%").is_err());
        s.advance(u64::MAX);
        assert_eq!(s.change_text("E", "EE"), Ok(false), "it is over");
    }

    #[test]
    fn paris_takes_one_minute_over_wpm() {
        for wpm in [5.0, 12.0, 20.0, 25.0, 40.0] {
            let mut s = Sender::new(SendSpeed::standard(wpm)).unwrap();
            // PARIS and its word gap: 50 dits.
            s.type_text("PARIS ", 0).unwrap();
            let events = run_all(&mut s, 60_000_000);
            let dit = SendSpeed::standard(wpm).dit_us();
            let total = idle_at(&events);
            assert_eq!(total, 50 * dit, "{wpm}");
            assert!((total as f64 / US - 60.0 / f64::from(wpm)).abs() < 1e-5);
        }
    }

    #[test]
    fn farnsworth_paris_takes_one_minute_over_effective_speed() {
        for (c, eff) in [(18.0, 5.0), (18.0, 10.0), (20.0, 13.0), (25.0, 15.0)] {
            let speed = SendSpeed::farnsworth(c, eff);
            let mut s = Sender::new(speed).unwrap();
            s.type_text("PARIS PARIS", 0).unwrap();
            let events = run_all(&mut s, 120_000_000);
            // The second PARIS starts one full PARIS word after the first.
            let downs: Vec<u64> = keyed(&events)
                .into_iter()
                .filter(|(_, d)| *d)
                .map(|(t, _)| t)
                .collect();
            let second = downs[downs.len() / 2];
            assert!(
                (second as f64 / US - 60.0 / f64::from(eff)).abs() < 1e-4,
                "{c}/{eff}: {second}"
            );
            // Characters keep their own speed.
            assert_eq!(downs[1] - downs[0], 2 * speed.dit_us(), "P is .--.");
            assert!(speed.letter_gap_us() > 3 * speed.dit_us());
            // Gaps share the added delay 3 : 7.
            let ratio = speed.word_gap_us() as f64 / speed.letter_gap_us() as f64;
            assert!((ratio - 7.0 / 3.0).abs() < 1e-5, "{ratio}");
        }
    }

    #[test]
    fn element_timing_for_one_letter() {
        // 20 WPM: dit 60 ms. K is -.-
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        s.type_text("k", 1_000).unwrap();
        let events = run_all(&mut s, 10_000_000);
        assert_eq!(
            keyed(&events),
            vec![
                (1_000, true),
                (181_000, false),
                (241_000, true),
                (301_000, false),
                (361_000, true),
                (541_000, false),
            ]
        );
        assert!(events.contains(&SendEvent::Sent {
            at_us: 541_000,
            text: "K".into()
        }));
        assert_eq!(idle_at(&events), 541_000 + 180_000);
        assert!(!s.key_down());
    }

    #[test]
    fn prosigns_are_one_run() {
        let speed = SendSpeed::standard(20.0);
        let dit = speed.dit_us();
        // <SK> is ...-.- with no letter gap; "S K" style spacing would add 2 dits.
        let mut s = Sender::new(speed).unwrap();
        s.type_text("<sk>", 0).unwrap();
        let events = run_all(&mut s, 10_000_000);
        let sent: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                SendEvent::Sent { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(sent, vec!["<SK>".to_owned()]);
        // Six elements, 3 dits + dah... : . . . - . -  = 1+1+1+3+1+3 = 10,
        // plus five 1-dit gaps.
        assert_eq!(idle_at(&events), 15 * dit + 3 * dit);
        // = and + are BT and AR.
        let mut s = Sender::new(speed).unwrap();
        s.type_text("=+<BT><AR>", 0).unwrap();
        let p = s.pending();
        assert_eq!(p, "=+<BT><AR>");
        let events = run_all(&mut s, 10_000_000);
        let keys = keyed(&events);
        // BT -...- is 5 elements either way, so = and <BT> take as long.
        let downs: Vec<u64> = keys.iter().filter(|k| k.1).map(|k| k.0).collect();
        assert_eq!(downs.len(), 5 + 5 + 5 + 5);
    }

    #[test]
    fn unsendable_text_is_refused_whole() {
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        assert_eq!(
            s.type_text("CQ #1 é", 0),
            Err(SendError::Unsendable(vec!['#', 'é']))
        );
        assert!(s.is_idle());
        assert_eq!(s.pending(), "");
        for bad in ["<SK", "<>", "<S#>"] {
            assert!(s.type_text(bad, 0).is_err(), "{bad}");
        }
        assert!(s.is_idle());
    }

    #[test]
    fn speed_changes_wait_for_the_next_character() {
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        s.type_text("TT", 0).unwrap();
        // During the first T's dah, change to 10 WPM.
        s.advance(10_000);
        s.set_speed(SendSpeed::standard(10.0)).unwrap();
        let events = s.advance(10_000_000);
        // First T: 180 ms dah at 20 WPM; gap at the new speed (360 ms); second
        // T at 10 WPM: 360 ms dah.
        assert_eq!(
            keyed(&events),
            vec![(180_000, false), (540_000, true), (900_000, false)]
        );
        s.restore_default();
        assert_eq!(s.speed(), SendSpeed::standard(20.0));
        assert_eq!(
            s.set_speed(SendSpeed::standard(80.0)),
            Err(SendError::Speed)
        );
        assert_eq!(
            s.set_speed(SendSpeed::farnsworth(15.0, 20.0)),
            Err(SendError::Speed)
        );
        assert_eq!(s.speed(), SendSpeed::standard(20.0));
        s.set_default(SendSpeed::standard(25.0)).unwrap();
        assert_eq!(s.default_speed(), SendSpeed::standard(25.0));
    }

    #[test]
    fn pause_finishes_the_character_and_resume_continues() {
        let speed = SendSpeed::standard(20.0);
        let mut s = Sender::new(speed).unwrap();
        s.type_text("TEST", 0).unwrap();
        s.advance(50_000); // inside T's dah
        s.pause();
        let events = s.advance(5_000_000);
        assert!(events.contains(&SendEvent::Key {
            at_us: 180_000,
            down: false
        }));
        assert!(events.contains(&SendEvent::Paused { at_us: 180_000 }));
        assert_eq!(keyed(&events).len(), 1, "nothing after T: {events:?}");
        assert!(s.is_paused());
        assert_eq!(s.pending(), "EST");
        s.resume(6_000_000);
        let events = s.advance(6_000_000);
        assert_eq!(keyed(&events), vec![(6_000_000, true)]);
        // Resuming before the gap is over waits for it.
        let mut s = Sender::new(speed).unwrap();
        s.type_text("TT", 0).unwrap();
        s.advance(10_000);
        s.pause();
        s.advance(200_000);
        s.resume(200_000);
        let events = s.advance(10_000_000);
        assert_eq!(keyed(&events)[0], (360_000, true));
        // Pausing between characters holds before the next one.
        let mut s = Sender::new(speed).unwrap();
        s.type_text("TT", 0).unwrap();
        s.pause();
        assert!(s.advance(1_000_000).is_empty());
        s.resume(1_000_000);
        assert_eq!(keyed(&s.advance(1_000_000)), vec![(1_000_000, true)]);
    }

    #[test]
    fn abort_releases_at_once_and_clears() {
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        s.type_text("CQ CQ DE N0CALL", 0).unwrap();
        s.advance(100_000);
        assert!(s.key_down(), "inside C's first dah");
        assert_eq!(
            s.abort(100_001),
            Some(SendEvent::Key {
                at_us: 100_001,
                down: false
            })
        );
        assert!(!s.key_down());
        assert!(s.is_idle());
        assert_eq!(s.pending(), "");
        assert!(s.advance(u64::MAX / 2).is_empty());
        // Aborting with the key up returns nothing.
        assert_eq!(s.abort(200_000), None);
        // A new message after abort starts fresh.
        s.type_text("E", 300_000).unwrap();
        assert_eq!(
            keyed(&s.advance(1_000_000)),
            vec![(300_000, true), (360_000, false)]
        );
    }

    #[test]
    fn typing_while_sending_keeps_word_gaps() {
        let speed = SendSpeed::standard(20.0);
        let dit = speed.dit_us();
        let mut a = Sender::new(speed).unwrap();
        a.type_text("CQ DE", 0).unwrap();
        let one = a.advance(60_000_000);
        let mut b = Sender::new(speed).unwrap();
        b.type_text("CQ", 0).unwrap();
        let mut two = b.advance(100_000);
        b.type_text(" DE", 100_000).unwrap();
        two.extend(b.advance(60_000_000));
        assert_eq!(keyed(&one), keyed(&two));
        // A space typed after the last letter's gap began still gives a
        // full word gap, not a letter gap plus a word gap.
        let mut d = Sender::new(speed).unwrap();
        d.type_text("CQ", 0).unwrap();
        let mut three = d.advance(1_300_000);
        d.type_text(" DE", 1_300_000).unwrap();
        three.extend(d.advance(60_000_000));
        assert_eq!(keyed(&three), keyed(&one));
        // Doubled spaces are one word gap.
        let mut c = Sender::new(speed).unwrap();
        c.type_text("CQ   DE", 0).unwrap();
        assert_eq!(keyed(&c.advance(60_000_000)), keyed(&one));
        // Word gap: 7 dits between Q's last element and D. C and Q have
        // four elements each, so Q's key-up is edge 15.
        let k = keyed(&one);
        assert_eq!(k[15], (1_620_000, false));
        assert_eq!(k[16].0 - k[15].0, 7 * dit);
    }

    #[test]
    fn same_edges_every_time() {
        let script = |s: &mut Sender| {
            s.type_text("5NN TU <KN>", 7).unwrap();
            let mut e = s.advance(400_000);
            s.set_speed(SendSpeed::farnsworth(22.0, 12.0)).unwrap();
            e.extend(s.advance(30_000_000));
            e
        };
        let a = script(&mut Sender::new(SendSpeed::standard(28.0)).unwrap());
        let b = script(&mut Sender::new(SendSpeed::standard(28.0)).unwrap());
        assert_eq!(a, b);
    }

    #[test]
    fn every_character_the_station_bus_allows_can_be_sent() {
        let text = ".,?/=+-'():;@\"!&_$";
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        s.type_text(text, 0).unwrap();
        // An apostrophe, by its dits and dahs.
        let mut s = Sender::new(SendSpeed::standard(20.0)).unwrap();
        s.type_text("'", 0).unwrap();
        let edges: Vec<u64> = s
            .advance(u64::MAX)
            .iter()
            .filter_map(|e| match e {
                SendEvent::Key { at_us, .. } => Some(at_us / 60_000),
                _ => None,
            })
            .collect();
        assert_eq!(edges, [0, 1, 2, 5, 6, 9, 10, 13, 14, 17, 18, 19]);
        assert!(s.type_text("~", 0).is_err());
    }
}
