//! Sending practice: an iambic keyer for paddles, and a reader that turns
//! the learner's keying into text and timing.
//!
//! Both work on times in microseconds. They have no way to reach a radio.
//! A straight key needs no keyer: its presses go straight to
//! [`read_keying`].

use crate::morse::{char_for, prosign_for, UNKNOWN};
use crate::send::SendSpeed;

/// The key goes down (`true`) or up at a time, microseconds.
pub type KeyEdge = (u64, bool);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paddle {
    Dit,
    Dah,
}

/// What happens when a squeeze is released during an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IambicMode {
    /// The keyer finishes the element and stops.
    A,
    /// The keyer finishes the element and adds the opposite one.
    B,
}

#[derive(Debug, Clone, Copy)]
struct Element {
    paddle: Paddle,
    up_at: u64,
    done_at: u64,
}

/// Paddle presses to key timing at a fixed speed.
#[derive(Debug, Clone)]
pub struct PaddleKeyer {
    dit_us: u64,
    mode: IambicMode,
    held: [bool; 2],
    /// Pressed since that paddle's last element began.
    asked: [bool; 2],
    current: Option<Element>,
    key_down: bool,
}

impl PaddleKeyer {
    #[must_use]
    pub fn new(speed: SendSpeed, mode: IambicMode) -> Self {
        Self {
            dit_us: speed.dit_us(),
            mode,
            held: [false; 2],
            asked: [false; 2],
            current: None,
            key_down: false,
        }
    }

    /// A paddle is pressed or released at `now_us`. Returns the key edges up
    /// to that time.
    pub fn paddle(&mut self, now_us: u64, paddle: Paddle, down: bool) -> Vec<KeyEdge> {
        let mut edges = self.advance(now_us);
        let p = paddle as usize;
        if down && !self.held[p] {
            self.asked[p] = true;
        }
        self.held[p] = down;
        match self.current {
            None => self.next(now_us, &mut edges),
            Some(e) => self.note_squeeze(e.paddle),
        }
        edges
    }

    /// The key edges up to `now_us`.
    pub fn advance(&mut self, now_us: u64) -> Vec<KeyEdge> {
        let mut edges = Vec::new();
        while let Some(e) = self.current {
            if self.key_down && now_us >= e.up_at {
                self.key_down = false;
                edges.push((e.up_at, false));
            }
            if now_us < e.done_at {
                break;
            }
            self.current = None;
            self.after(e.paddle, e.done_at, &mut edges);
        }
        edges
    }

    fn wanted(&self, paddle: Paddle) -> bool {
        self.held[paddle as usize] || self.asked[paddle as usize]
    }

    /// Mode B remembers that both paddles were held during this element.
    fn note_squeeze(&mut self, sending: Paddle) {
        if self.mode == IambicMode::B && self.held == [true; 2] {
            self.asked[opposite(sending) as usize] = true;
        }
    }

    fn after(&mut self, last: Paddle, at: u64, edges: &mut Vec<KeyEdge>) {
        if self.wanted(opposite(last)) {
            self.start(opposite(last), at, edges);
        } else if self.wanted(last) {
            self.start(last, at, edges);
        }
    }

    fn next(&mut self, at: u64, edges: &mut Vec<KeyEdge>) {
        for paddle in [Paddle::Dit, Paddle::Dah] {
            if self.wanted(paddle) {
                self.start(paddle, at, edges);
                return;
            }
        }
    }

    fn start(&mut self, paddle: Paddle, at: u64, edges: &mut Vec<KeyEdge>) {
        let dits = if paddle == Paddle::Dit { 1 } else { 3 };
        let up_at = at + dits * self.dit_us;
        self.asked[paddle as usize] = false;
        self.current = Some(Element {
            paddle,
            up_at,
            done_at: up_at + self.dit_us,
        });
        self.key_down = true;
        edges.push((at, true));
        self.note_squeeze(paddle);
    }
}

fn opposite(paddle: Paddle) -> Paddle {
    match paddle {
        Paddle::Dit => Paddle::Dah,
        Paddle::Dah => Paddle::Dit,
    }
}

/// What the learner sent.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyedCopy {
    /// `*` stands for a run of elements that spells nothing.
    pub text: String,
    /// Speed of the characters themselves.
    pub wpm: f32,
    /// Mean dah over mean dit; 3 is ideal. `None` without both.
    pub dah_ratio: Option<f32>,
    /// Typical error of an element's length, as a share of a dit.
    pub unevenness: f32,
}

/// Read keying aimed at `speed`. The learner's own dit length is measured
/// first, so sending faster or slower than asked still reads. `None` when
/// the key was never pressed and released.
///
/// Repeated edges in the same direction are ignored, as is a key still down
/// at the end.
#[must_use]
pub fn read_keying(edges: &[KeyEdge], speed: SendSpeed) -> Option<KeyedCopy> {
    let mut marks: Vec<(f64, f64)> = Vec::new();
    let mut down_at = None;
    for &(at, down) in edges {
        match (down, down_at) {
            (true, None) => down_at = Some(at),
            (false, Some(from)) if at > from => {
                marks.push((from as f64, at as f64));
                down_at = None;
            }
            (false, _) => down_at = None,
            (true, Some(_)) => {}
        }
    }
    if marks.is_empty() {
        return None;
    }
    let lengths: Vec<f64> = marks.iter().map(|(from, to)| to - from).collect();
    let dit = measure_dit(&lengths, speed.dit_us() as f64);

    let scale = dit / speed.dit_us() as f64;
    let letter_gap = speed.letter_gap_us() as f64 * scale;
    let word_gap = speed.word_gap_us() as f64 * scale;
    // Half way between the ideal gaps on each side.
    let new_letter = (dit + letter_gap) / 2.0;
    let new_word = (letter_gap + word_gap) / 2.0;

    let mut text = String::new();
    let mut pattern = String::new();
    for (i, length) in lengths.iter().enumerate() {
        pattern.push(if *length < 2.0 * dit { '.' } else { '-' });
        let gap = marks.get(i + 1).map(|next| next.0 - marks[i].1);
        if gap.is_none_or(|g| g > new_letter) {
            match (char_for(&pattern), prosign_for(&pattern)) {
                (Some(ch), None) => text.push(ch),
                (_, Some(name)) => text.push_str(name),
                (None, None) => text.push(UNKNOWN),
            }
            pattern.clear();
            if gap.is_some_and(|g| g > new_word) {
                text.push(' ');
            }
        }
    }

    let (dits, dahs): (Vec<f64>, Vec<f64>) = lengths.iter().partition(|l| **l < 2.0 * dit);
    let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len() as f64;
    let error = lengths
        .iter()
        .map(|l| {
            let ideal = if *l < 2.0 * dit { dit } else { 3.0 * dit };
            ((l - ideal) / dit).powi(2)
        })
        .sum::<f64>()
        / lengths.len() as f64;
    Some(KeyedCopy {
        text,
        wpm: (1.2e6 / dit) as f32,
        dah_ratio: (!dits.is_empty() && !dahs.is_empty())
            .then(|| (mean(&dahs) / mean(&dits)) as f32),
        unevenness: error.sqrt() as f32,
    })
}

/// The dit length that best explains the elements, starting from the speed
/// asked for.
fn measure_dit(lengths: &[f64], asked: f64) -> f64 {
    let (lo, hi) = lengths
        .iter()
        .fold((f64::MAX, 0.0f64), |(lo, hi), &l| (lo.min(l), hi.max(l)));
    // Clearly two lengths: the shorter is the dit, whatever was asked for.
    // One length alone can only be told from the speed asked for.
    let mut dit = if hi > 2.0 * lo { lo } else { asked };
    for _ in 0..20 {
        let sum: f64 = lengths
            .iter()
            .map(|&l| if l < 2.0 * dit { l } else { l / 3.0 })
            .sum();
        dit = sum / lengths.len() as f64;
    }
    dit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learn::score_copy;
    use crate::send::{SendEvent, Sender};

    const D: u64 = 60_000;

    fn send(text: &str, speed: SendSpeed) -> Vec<KeyEdge> {
        let mut sender = Sender::new(speed).unwrap();
        sender.type_text(text, 1_000_000).unwrap();
        sender
            .advance(u64::MAX)
            .into_iter()
            .filter_map(|e| match e {
                SendEvent::Key { at_us, down } => Some((at_us, down)),
                _ => None,
            })
            .collect()
    }

    /// Press and release times in dits, to the text the keyer sends.
    fn iambic(mode: IambicMode, presses: &[(f64, Paddle, bool)]) -> String {
        let speed = SendSpeed::standard(20.0);
        let mut keyer = PaddleKeyer::new(speed, mode);
        let mut edges = Vec::new();
        for &(t, paddle, down) in presses {
            edges.extend(keyer.paddle((t * D as f64) as u64, paddle, down));
        }
        edges.extend(keyer.advance(1_000 * D));
        assert!(edges
            .windows(2)
            .all(|w| w[0].0 < w[1].0 && w[0].1 != w[1].1));
        assert!(!edges.last().unwrap().1, "the key ends up");
        edges
            .chunks(2)
            .map(|e| if e[1].0 - e[0].0 == D { '.' } else { '-' })
            .collect()
    }

    #[test]
    fn the_keyer_repeats_alternates_and_remembers() {
        use Paddle::{Dah, Dit};
        for mode in [IambicMode::A, IambicMode::B] {
            assert_eq!(iambic(mode, &[(0.0, Dit, true), (4.5, Dit, false)]), "...");
            assert_eq!(iambic(mode, &[(0.0, Dah, true), (5.0, Dah, false)]), "--");
            // A dit tapped inside a dah is sent after it.
            assert_eq!(
                iambic(
                    mode,
                    &[
                        (0.0, Dah, true),
                        (0.5, Dah, false),
                        (1.0, Dit, true),
                        (1.5, Dit, false)
                    ]
                ),
                "-."
            );
        }
        // A squeeze from the dah side, released inside the second dah.
        let squeeze = [
            (0.0, Dah, true),
            (0.5, Dit, true),
            (7.0, Dah, false),
            (7.0, Dit, false),
        ];
        assert_eq!(iambic(IambicMode::A, &squeeze), "-.-");
        assert_eq!(iambic(IambicMode::B, &squeeze), "-.-.");
    }

    #[test]
    fn keyed_text_reads_back() {
        let text = "CQ CQ DE N0CALL <SK> 73 = 5NN +";
        for speed in [
            SendSpeed::standard(20.0),
            SendSpeed::standard(35.0),
            SendSpeed::farnsworth(18.0, 6.0),
        ] {
            let copy = read_keying(&send(text, speed), speed).unwrap();
            assert_eq!(copy.text, text);
            assert!((copy.wpm - speed.char_wpm).abs() < 0.1, "{copy:?}");
            assert!((copy.dah_ratio.unwrap() - 3.0).abs() < 0.01);
            assert!(copy.unevenness < 0.01);
        }
        // Half and double the speed asked for.
        for actual in [10.0, 40.0] {
            let edges = send(text, SendSpeed::standard(actual));
            let copy = read_keying(&edges, SendSpeed::standard(20.0)).unwrap();
            assert_eq!(copy.text, text);
            assert!((copy.wpm - actual).abs() < 0.1, "{copy:?}");
        }
    }

    #[test]
    fn an_uneven_fist_still_reads_and_is_measured() {
        let speed = SendSpeed::standard(15.0);
        let mut seed = 5u32;
        let edges: Vec<KeyEdge> = send("THE QUICK STATION SENDS WELL", speed)
            .into_iter()
            .map(|(at, down)| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Up to a tenth of a dit early or late.
                let off = i64::from(seed >> 16) * 16_000 / 65_536 - 8_000;
                (at.saturating_add_signed(off), down)
            })
            .collect();
        let copy = read_keying(&edges, speed).unwrap();
        assert_eq!(copy.text, "THE QUICK STATION SENDS WELL");
        assert!((0.03..0.15).contains(&copy.unevenness), "{copy:?}");
    }

    #[test]
    fn mistakes_are_scored_and_odd_input_is_safe() {
        let speed = SendSpeed::standard(20.0);
        let copy = read_keying(&send("PARIH", speed), speed).unwrap();
        let score = score_copy("PARIS", &copy.text).unwrap();
        assert_eq!(score.confused, [(("S".into(), "H".into()), 1)]);
        // Eight dits spell nothing.
        let run: Vec<KeyEdge> = (0..16).map(|i| (i * D, i % 2 == 0)).collect();
        assert_eq!(read_keying(&run, speed).unwrap().text, "*");
        assert_eq!(read_keying(&[], speed), None);
        assert_eq!(read_keying(&[(5, true)], speed), None);
        assert_eq!(
            read_keying(&[(5, false), (9, true), (9, false)], speed),
            None
        );
        let one = read_keying(&[(0, true), (10, true), (D, false), (D + 9, false)], speed);
        let one = one.unwrap();
        assert_eq!((one.text.as_str(), one.dah_ratio), ("E", None));
        assert_eq!(
            read_keying(&[(0, true), (3 * D, false)], speed)
                .unwrap()
                .text,
            "T"
        );
    }
}
