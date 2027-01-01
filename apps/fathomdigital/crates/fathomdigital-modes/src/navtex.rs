//! NAVTEX messages, from the characters of [`crate::sitor`].
//!
//! Written from ITU-R Recommendation M.540-2. A message is `ZCZC`, a space,
//! the station's letter, the subject's letter, a two-digit number, a new line,
//! the text and `NNNN`. What the letters mean is from the IMO NAVTEX manual,
//! MSC.1/Circ.1403/Rev.2.
//!
//! A message is never left out here, whatever is wrong with it. What is
//! missing is said instead.

use fathomdigital_core::{ModeError, SampleRate};

use crate::sitor::{Heard, SitorConfig, SitorReceiver, LOST};

/// A signal that is away for longer than this ends its message.
const AWAY_SECONDS: f64 = 60.0;
/// Text without a heading shorter than this is not worth a message.
const SHORTEST: usize = 10;
/// Longest text kept for one message.
const LONGEST: usize = 20_000;
/// How long a message is known, and how many. Numbers are used again.
const KNOWN_MS: i64 = 72 * 3_600_000;
const KNOWN: usize = 500;

/// What `ZCZC` is followed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Heading {
    pub station: char,
    pub subject: char,
    /// 0 is for messages that every receiver must show.
    pub number: u8,
}

impl Heading {
    /// `XA07`, or nothing when a character is missing or lost.
    fn parse(text: &str) -> Option<Self> {
        let mut chars = text.trim().chars();
        let (station, subject) = (chars.next()?, chars.next()?);
        let rest = chars.as_str();
        let letters = station.is_ascii_uppercase() && subject.is_ascii_uppercase();
        let digits = rest.len() == 2 && rest.bytes().all(|b| b.is_ascii_digit());
        (letters && digits).then(|| Self {
            station,
            subject,
            number: rest.parse().unwrap_or(0),
        })
    }

    /// What the subject's letter means. The other letters are not in use, or
    /// each service gives them a meaning of its own.
    #[must_use]
    pub fn subject_name(&self) -> Option<&'static str> {
        match self.subject {
            'A' => Some("navigational warning"),
            'B' => Some("meteorological warning"),
            'C' => Some("ice report"),
            'D' => Some("search and rescue, piracy or tsunami warning"),
            'E' => Some("weather forecast"),
            'F' => Some("pilot and vessel traffic service"),
            'G' => Some("AIS"),
            'H' => Some("LORAN"),
            'J' => Some("satellite navigation"),
            'K' => Some("other electronic navigation aid"),
            'L' => Some("additional navigational warning"),
            'Z' => Some("no messages on hand"),
            _ => None,
        }
    }
}

impl std::fmt::Display for Heading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}{:02}", self.station, self.subject, self.number)
    }
}

/// How far a message got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Receiving,
    /// From `ZCZC` to `NNNN`. Characters can still be lost.
    Complete,
    /// The start or the end was missed.
    Incomplete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    /// Counts up from 1.
    pub id: u32,
    /// None when it was missed or a character of it was lost.
    pub heading: Option<Heading>,
    /// Without the heading and the end. Lost characters are [`LOST`].
    pub text: String,
    /// Characters received and those lost, the heading and the end included.
    pub characters: u32,
    pub lost: u32,
    pub state: State,
    /// A clean copy of the same came before.
    pub repeat: bool,
    pub started_ms: i64,
    pub ended_ms: i64,
}

impl Message {
    /// Lost characters in a hundred.
    #[must_use]
    pub fn lost_percent(&self) -> f64 {
        100.0 * f64::from(self.lost) / f64::from(self.characters.max(1))
    }

    /// One line on what this is.
    #[must_use]
    pub fn title(&self) -> String {
        let mut title = match &self.heading {
            Some(heading) => {
                let subject = heading.subject_name().map(|name| format!(" ({name})"));
                format!(
                    "{heading} | station {} | subject {}{} | number {:02}",
                    heading.station,
                    heading.subject,
                    subject.unwrap_or_default(),
                    heading.number
                )
            }
            None => "heading missed".into(),
        };
        title += match self.state {
            State::Receiving => " | receiving",
            State::Complete => " | complete",
            State::Incomplete => " | incomplete",
        };
        if self.lost > 0 {
            title += &format!(" | {:.1}% lost", self.lost_percent());
        }
        if self.repeat {
            title += " | repeat";
        }
        title
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Heading,
    Text,
}

#[derive(Clone, Debug)]
struct Open {
    message: Message,
    part: Part,
    heading: String,
    /// Text began after a `ZCZC`.
    begun: bool,
}

/// Audio to NAVTEX messages.
#[derive(Clone, Debug)]
pub struct NavtexReceiver {
    sitor: SitorReceiver,
    open: Option<Open>,
    /// Last four characters, and how many of a new message they are.
    tail: Vec<char>,
    away: Option<f64>,
    next: u32,
    known: Vec<(i64, Heading, String)>,
}

impl NavtexReceiver {
    #[must_use]
    pub fn new(config: SitorConfig) -> Self {
        Self {
            sitor: SitorReceiver::new(config),
            open: None,
            tail: Vec::new(),
            away: None,
            next: 1,
            known: Vec::new(),
        }
    }

    /// Start over after a gap or a retune. The message ends there.
    pub fn reset(&mut self, at_ms: i64, out: &mut Vec<Message>) {
        self.sitor.reset();
        self.end(State::Incomplete, at_ms, out);
    }

    /// Nothing more will come.
    pub fn finish(&mut self, at_ms: i64, out: &mut Vec<Message>) {
        self.reset(at_ms, out);
    }

    /// Read `samples`, which ended at `at_ms`. A message comes out each time a
    /// line of it ends, and once more when it is over.
    ///
    /// # Errors
    ///
    /// The tones do not fit in audio at `rate`.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        at_ms: i64,
        out: &mut Vec<Message>,
    ) -> Result<(), ModeError> {
        let mut heard = Vec::new();
        self.sitor.push(samples, rate, &mut heard)?;
        if let Some(away) = &mut self.away {
            *away += samples.len() as f64 / f64::from(rate.hz());
            if *away > AWAY_SECONDS {
                self.end(State::Incomplete, at_ms, out);
            }
        }
        for item in heard {
            match item {
                Heard::Character(ch) => self.character(ch, at_ms, out),
                Heard::Pause => self.away = None,
                Heard::End => self.end(State::Incomplete, at_ms, out),
                Heard::Gone => {
                    if self.open.is_some() {
                        self.away = Some(0.0);
                        // At least one character is missing here.
                        self.write(LOST, at_ms);
                    }
                }
            }
        }
        Ok(())
    }

    fn character(&mut self, ch: char, at_ms: i64, out: &mut Vec<Message>) {
        self.away = None;
        if self.open.is_none() && ch.is_whitespace() {
            return;
        }
        self.write(ch, at_ms);
        self.tail.push(ch);
        if self.tail.len() > 4 {
            self.tail.remove(0);
        }
        if self.tail_is("ZCZC") {
            // What came before had no end.
            let before = self.open.as_mut().expect("just written to");
            cut(&mut before.message.text, 4);
            before.message.characters = before.message.characters.saturating_sub(4);
            let lost = self.tail.iter().filter(|c| **c == LOST).count() as u32;
            before.message.lost = before.message.lost.saturating_sub(lost);
            self.end(State::Incomplete, at_ms, out);
            let mut open = self.begin(at_ms, Part::Heading);
            open.begun = true;
            open.message.characters = 4;
            open.message.lost = lost;
            self.open = Some(open);
        } else if self.tail_is("NNNN") {
            let open = self.open.as_mut().expect("just written to");
            let state = if open.begun {
                State::Complete
            } else {
                State::Incomplete
            };
            cut(&mut open.message.text, 4);
            self.end(state, at_ms, out);
        } else if ch == '\n' {
            let open = self.open.as_ref().expect("just written to");
            if open.message.heading.is_some() || open.message.text.len() >= SHORTEST {
                out.push(open.message.clone());
            }
        }
    }

    /// The last four characters are `word`, one of them lost at most.
    fn tail_is(&self, word: &str) -> bool {
        let same = |(a, b): (&char, char)| *a == b || *a == LOST;
        self.tail.len() == 4
            && self.tail.iter().zip(word.chars()).all(same)
            && self.tail.iter().filter(|c| **c == LOST).count() <= 1
    }

    fn begin(&mut self, at_ms: i64, part: Part) -> Open {
        let id = self.next;
        self.next += 1;
        Open {
            message: Message {
                id,
                heading: None,
                text: String::new(),
                characters: 0,
                lost: 0,
                state: State::Receiving,
                repeat: false,
                started_ms: at_ms,
                ended_ms: at_ms,
            },
            part,
            heading: String::new(),
            begun: false,
        }
    }

    fn write(&mut self, ch: char, at_ms: i64) {
        if self.open.is_none() {
            self.open = Some(self.begin(at_ms, Part::Text));
        }
        let open = self.open.as_mut().expect("opened above");
        let message = &mut open.message;
        message.characters += 1;
        message.lost += u32::from(ch == LOST);
        message.ended_ms = at_ms;
        match open.part {
            Part::Heading if ch != '\n' && open.heading.len() < 6 => open.heading.push(ch),
            Part::Heading => {
                message.heading = Heading::parse(&open.heading);
                if message.heading.is_none() {
                    // It is shown as it came.
                    message.text = open.heading.trim_start().to_string();
                }
                open.part = Part::Text;
                if ch != '\n' || !message.text.is_empty() {
                    message.text.push(ch);
                }
            }
            Part::Text if message.text.len() < LONGEST => message.text.push(ch),
            Part::Text => {}
        }
    }

    fn end(&mut self, state: State, at_ms: i64, out: &mut Vec<Message>) {
        self.tail.clear();
        self.away = None;
        let Some(open) = self.open.take() else {
            return;
        };
        let mut message = open.message;
        message.text.truncate(message.text.trim_end().len());
        message.state = state;
        if message.heading.is_none() && message.text.trim().len() < SHORTEST {
            return;
        }
        self.known.retain(|(at, ..)| at_ms - at < KNOWN_MS);
        if let Some(heading) = message.heading {
            message.repeat = heading.number != 0
                && self
                    .known
                    .iter()
                    .any(|(_, h, text)| *h == heading && covers(text, &message.text));
            if state == State::Complete && message.lost == 0 && !message.repeat {
                if self.known.len() == KNOWN {
                    self.known.remove(0);
                }
                self.known.push((at_ms, heading, message.text.clone()));
            }
        }
        out.push(message);
    }
}

fn cut(text: &mut String, characters: usize) {
    for _ in 0..characters {
        text.pop();
    }
}

/// `text` says nothing that `clean` does not, apart from lost characters.
fn covers(clean: &str, text: &str) -> bool {
    clean.chars().count() == text.chars().count()
        && clean
            .chars()
            .zip(text.chars())
            .all(|(a, b)| a == b || b == LOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(parts: &[&str]) -> Vec<Message> {
        let mut receiver = NavtexReceiver::new(SitorConfig::default());
        let mut out = Vec::new();
        for (n, part) in parts.iter().enumerate() {
            for ch in part.chars() {
                receiver.character(ch, n as i64 * 3_600_000, &mut out);
            }
        }
        receiver.finish(0, &mut out);
        out.retain(|m| m.state != State::Receiving);
        out
    }

    const FULL: &str = "ZCZC XA07\nTEST BUOY UNLIT\n41-30N\nNNNN\n\n";

    #[test]
    fn a_whole_message() {
        let all = read(&[FULL]);
        assert_eq!(all.len(), 1);
        let m = &all[0];
        assert_eq!(m.heading.unwrap().to_string(), "XA07");
        assert_eq!(m.text, "TEST BUOY UNLIT\n41-30N");
        assert_eq!((m.state, m.lost, m.repeat), (State::Complete, 0, false));
        assert_eq!(m.characters as usize, FULL.trim_end().len());
        assert_eq!(
            m.title(),
            "XA07 | station X | subject A (navigational warning) | number 07 | complete"
        );
    }

    #[test]
    fn what_is_missing_is_said() {
        // Tuned in late, then a message whose end was lost.
        let all = read(&["OLD TEXT GOES ON\nNNNN\n\nZCZC XB01\nGALE\n", FULL]);
        let seen: Vec<_> = all
            .iter()
            .map(|m| (m.heading.map(|h| h.to_string()), m.text.as_str(), m.state))
            .collect();
        assert_eq!(
            seen,
            [
                (None, "OLD TEXT GOES ON", State::Incomplete),
                (Some("XB01".into()), "GALE", State::Incomplete),
                (
                    Some("XA07".into()),
                    "TEST BUOY UNLIT\n41-30N",
                    State::Complete
                ),
            ]
        );
        // One lost character in each marker, and one in the heading.
        let all = read(&["ZC*C X*07\nTEST BUOY\nN*NN"]);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].heading, all[0].lost), (None, 3));
        assert_eq!(all[0].text, "X*07\nTEST BUOY");
        assert_eq!(all[0].state, State::Complete);
        assert!(all[0]
            .title()
            .starts_with("heading missed | complete | 12.5% lost"));
    }

    #[test]
    fn only_a_message_that_says_nothing_new_is_a_repeat() {
        let damaged = FULL.replace("BUOY", "B*OY");
        let other = FULL.replace("41-30N", "42-30N");
        let vital = FULL.replace("XA07", "XA00");
        let repeats =
            |parts: &[&str]| -> Vec<bool> { read(parts).into_iter().map(|m| m.repeat).collect() };
        assert_eq!(repeats(&[FULL, FULL, &damaged]), [false, true, true]);
        assert_eq!(repeats(&[&damaged, FULL, FULL]), [false, false, true]);
        assert_eq!(repeats(&[FULL, &other]), [false, false]);
        assert_eq!(repeats(&[&vital, &vital]), [false, false]);
        // Numbers are used again after some days.
        let mut late = vec![""; 80];
        (late[0], late[73]) = (FULL, FULL);
        assert_eq!(repeats(&late), [false, false]);
    }
}
