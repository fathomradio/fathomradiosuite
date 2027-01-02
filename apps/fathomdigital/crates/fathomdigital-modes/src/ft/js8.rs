//! JS8: free text and commands, a frame of 75 bits in each period.
//!
//! The signal follows section 3 of `JS8_SPEC.md` in the js8 project by Pieter
//! Ibelings (<https://github.com/ibelinp/js8>), under the MIT License. It is
//! that of FT8 with other known tones, another code and no smoothing. What the
//! frames say is in `fathomdigital-js8`.

use fathomdigital_core::ModeError;
use fathomdigital_js8::{frames_for, read, Frame};

use super::exchange::Reply;
use super::wave::FtMode;

/// Whether these bits can be a frame in this speed.
pub(super) fn is_frame(mode: FtMode, bits: u128) -> bool {
    let frame = Frame::of_whole(bits);
    !(frame.is_data() && mode == FtMode::Js8Normal) && !read(frame).text.trim().is_empty()
}

/// The frames for `text`, which begins with the own call, a grid if it should be
/// told, and a colon.
pub(super) fn frames(mode: FtMode, text: &str) -> Result<Vec<u128>, ModeError> {
    let refused = |why: &str| ModeError::Message(why.into());
    let text = text.trim().to_uppercase();
    let (call, grid, text) = text
        .split_once(':')
        .map(|(own, text)| {
            let (call, grid) = own.trim().split_once(' ').unwrap_or((own.trim(), ""));
            (call, grid.trim(), text.trim())
        })
        .filter(|(call, grid, text)| {
            let sound = |c: char| c.is_ascii_alphanumeric() || c == '/';
            (3..=11).contains(&call.len())
                && call.chars().all(sound)
                && call.contains(|c: char| c.is_ascii_digit())
                && (grid.is_empty() || is_grid(grid))
                && !text.is_empty()
        })
        .ok_or_else(|| refused("begin with your call and a colon, as in N0CALL FN31: CQ CQ CQ"))?;
    if !text.chars().all(|c| (c as u32) < 256) {
        return Err(refused("JS8 cannot send these letters"));
    }
    // A heartbeat and a CQ name the grid themselves.
    let calls_all = text.starts_with("CQ") || text == "HB" || text == "HEARTBEAT";
    let ends = text.split_whitespace().next_back().is_some_and(is_grid);
    let text = if calls_all && !ends && !grid.is_empty() {
        format!("{text} {}", &grid[..4])
    } else {
        text.to_string()
    };
    let frames = frames_for(call, grid, &text, mode == FtMode::Js8Normal);
    if frames.is_empty() {
        return Err(refused("this cannot be sent"));
    }
    Ok(frames.into_iter().map(Frame::whole).collect())
}

/// The own call and the grid, as every text begins.
fn own(call: &str, grid: &str) -> Result<(String, String), String> {
    let call = call.trim().to_uppercase();
    if call.is_empty() {
        return Err("set your callsign first".into());
    }
    let grid: String = grid.trim().to_uppercase().chars().take(4).collect();
    let begins = if is_grid(&grid) {
        format!("{call} {grid}:")
    } else {
        format!("{call}:")
    };
    let sound = frames(FtMode::Js8Normal, &format!("{begins} CQ"));
    sound.map_err(|_| format!("{call} is not a callsign JS8 can send"))?;
    Ok((call, begins))
}

/// A call to anyone.
///
/// # Errors
///
/// The call cannot be sent.
pub fn cq(call: &str, grid: &str) -> Result<String, String> {
    Ok(format!("{} CQ CQ CQ", own(call, grid)?.1))
}

/// The beginning of an answer to `heard`, which came in at `snr_db`. A station
/// that called others gets its report. One that wrote to this station gets
/// what it asked for, or an answer that the operator has to finish.
///
/// # Errors
///
/// Why there is none.
pub fn reply(call: &str, grid: &str, heard: &str, snr_db: f32) -> Result<Reply, String> {
    let (call, begins) = own(call, grid)?;
    let (to, said) = heard
        .split_once(':')
        .filter(|(to, _)| !to.is_empty() && !to.contains([' ', '…', '<']))
        .ok_or("who sent this was not read, so write the answer")?;
    if to == call {
        return Err("this message is your own".into());
    }
    let mut words = said.split_whitespace();
    let for_us = words.next() == Some(call.as_str());
    let what = match words.next() {
        Some("GRID?") if for_us => match begins.split_once(' ') {
            Some((_, grid)) => format!("GRID {}", grid.trim_end_matches(':')),
            None => return Err("set your grid first".into()),
        },
        Some("SNR?") if for_us => report(snr_db),
        _ if for_us => String::new(),
        _ => report(snr_db),
    };
    Ok(Reply {
        to: to.into(),
        text: format!("{begins} {to} {what}"),
    })
}

fn report(snr_db: f32) -> String {
    format!("SNR {:+03.0}", snr_db.round().clamp(-30.0, 30.0))
}

/// Four characters of a grid, or more.
fn is_grid(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.is_ascii()
        && matches!(bytes.len(), 4 | 6)
        && bytes[..2].iter().all(|b| (b'A'..=b'R').contains(b))
        && bytes[2..4].iter().all(u8::is_ascii_digit)
}

/// A message that goes on in the next period.
#[derive(Debug)]
struct Begun {
    base_hz: f64,
    /// Number of the period of its last frame.
    period: i64,
    text: String,
}

/// Puts the frames of each station together.
#[derive(Debug)]
pub(super) struct Joiner {
    near_hz: f64,
    period: i64,
    begun: Vec<Begun>,
}

/// Said in the place of frames that were not read, and of those to come.
const MISSING: &str = "…";
/// A message with more periods than this missing in a row is given up.
const MOST_MISSING: i64 = 3;

impl Joiner {
    pub(super) fn new(mode: FtMode) -> Self {
        let near_hz = match mode {
            FtMode::Js8Fast => 16.0,
            FtMode::Js8Turbo => 32.0,
            _ => 10.0,
        };
        Self {
            near_hz,
            period: 0,
            begun: Vec::new(),
        }
    }

    /// The frames that follow are of the period with this number, or of the
    /// one after the last.
    pub(super) fn next(&mut self, period: Option<i64>) {
        self.period = period.unwrap_or(self.period + 1);
        let now = self.period;
        self.begun
            .retain(|begun| (0..=MOST_MISSING + 1).contains(&(now - begun.period)));
    }

    /// All of the message so far that the frame `bits` belongs to.
    pub(super) fn add(&mut self, bits: u128, base_hz: f64) -> String {
        let frame = Frame::of_whole(bits);
        let said = read(frame).text;
        let now = self.period;
        let near = (self.begun.iter().enumerate())
            .filter(|(_, b)| b.period < now && (b.base_hz - base_hz).abs() <= self.near_hz)
            .min_by(|a, b| {
                let far = |b: &Begun| (b.base_hz - base_hz).abs();
                far(a.1).total_cmp(&far(b.1))
            })
            .map(|(at, _)| at);
        let old = near.map(|at| self.begun.swap_remove(at));
        let mut text = match old {
            _ if frame.is_first() => String::new(),
            None => MISSING.into(),
            Some(old) if old.period + 1 < now => format!("{}{MISSING}", old.text),
            Some(old) => old.text,
        };
        text += &said;
        if frame.is_last() {
            return text.trim().into();
        }
        let shown = format!("{} {MISSING}", text.trim());
        self.begun.push(Begun {
            base_hz,
            period: now,
            text,
        });
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(mode: FtMode, text: &str) -> Vec<String> {
        let mut joiner = Joiner::new(mode);
        let frames = frames(mode, text).unwrap();
        let each = frames.into_iter().enumerate().map(|(n, bits)| {
            assert!(is_frame(mode, bits));
            joiner.next(Some(100 + n as i64));
            joiner.add(bits, 1_000.0 + n as f64)
        });
        each.collect()
    }

    #[test]
    fn a_message_grows_period_by_period() {
        for mode in FtMode::JS8 {
            let shown = joined(mode, "K1ABC: K1ABD HELLO THE BAND IS OPEN TO THE WEST");
            assert!(shown.len() > 1);
            assert_eq!(shown[0], "K1ABC: K1ABD …");
            let last = shown.last().unwrap();
            assert_eq!(last, "K1ABC: K1ABD  HELLO THE BAND IS OPEN TO THE WEST");
        }
        let shown = joined(FtMode::Js8Normal, "N0CALL: CQ CQ CQ FN31");
        assert_eq!(shown, ["N0CALL: @ALLCALL CQ CQ CQ FN31"]);
        let shown = joined(FtMode::Js8Normal, "N0CALL FN31: CQ DX");
        assert_eq!(shown, ["N0CALL: @ALLCALL CQ DX FN31"]);
        let shown = joined(FtMode::Js8Normal, "N0CALL FN31: K1ABC SNR -12");
        assert_eq!(shown, ["N0CALL: …", "N0CALL: K1ABC SNR -12"]);
        let shown = joined(FtMode::Js8Normal, "N0CALL: K1ABC SNR -12");
        assert_eq!(shown, ["N0CALL: …", "N0CALL: K1ABC SNR -12"]);
        let shown = joined(FtMode::Js8Normal, "N0CALL: HB FN31");
        assert_eq!(shown, ["N0CALL: @HB HEARTBEAT FN31"]);
    }

    #[test]
    fn an_answer_begins_with_both_calls() {
        assert_eq!(cq("n0call", "fn31pr").unwrap(), "N0CALL FN31: CQ CQ CQ");
        assert_eq!(cq("N0CALL", "").unwrap(), "N0CALL: CQ CQ CQ");
        assert!(cq("", "FN31").is_err() && cq("NOBODY", "FN31").is_err());
        let answer = |heard| reply("N0CALL", "FN31", heard, -12.3).map(|r| (r.to, r.text));
        for (heard, text) in [
            ("K1ABC: @ALLCALL CQ CQ CQ FN42", "K1ABC SNR -12"),
            ("K1ABC: @HB HEARTBEAT FN42", "K1ABC SNR -12"),
            ("K1ABC: N0CALL SNR?", "K1ABC SNR -12"),
            ("K1ABC: N0CALL GRID?", "K1ABC GRID FN31"),
            ("K1ABC: N0CALL  HELLO", "K1ABC "),
        ] {
            let text = format!("N0CALL FN31: {text}");
            assert_eq!(answer(heard), Ok(("K1ABC".into(), text.clone())));
            let sent = frames(FtMode::Js8Normal, &text).unwrap();
            assert!(!sent.is_empty());
        }
        let shown = joined(FtMode::Js8Fast, "N0CALL FN31: K1ABC GRID FN31");
        assert_eq!(shown.last().unwrap(), "N0CALL: K1ABC GRID FN31");
        let shown = joined(FtMode::Js8Fast, "N0CALL: K1ABC SNR +05");
        assert_eq!(shown.last().unwrap(), "N0CALL: K1ABC SNR +05");
        assert!(answer("… OPEN TO THE WEST").is_err());
        assert!(answer("N0CALL: K1ABC SNR -12").is_err());
    }

    #[test]
    fn what_was_not_read_is_marked() {
        let mode = FtMode::Js8Normal;
        let text = "K1ABC: K1ABD HELLO THE BAND IS OPEN TO THE WEST AND NORTH TODAY";
        let sent = frames(mode, text).unwrap();
        assert!(sent.len() > 3);
        let mut joiner = Joiner::new(mode);
        joiner.next(None);
        let shown = joiner.add(sent[1], 700.0);
        assert!(shown.starts_with('…') && shown.ends_with('…'), "{shown}");
        // Two periods later, and another station meanwhile.
        joiner.next(None);
        joiner.add(sent[0], 900.0);
        joiner.next(None);
        let shown = joiner.add(sent[3], 702.0);
        assert_eq!(shown.matches('…').count(), 2 + usize::from(sent.len() > 4));
        // Much later it is something else.
        for _ in 0..6 {
            joiner.next(None);
        }
        assert!(!joiner.add(sent[2], 702.0).contains("HELLO"));
    }

    #[test]
    fn a_text_without_a_call_is_refused() {
        for text in [
            "CQ CQ CQ",
            "HELLO: YOU",
            "K1ABC:",
            "K1ABC: ŁÓDŹ",
            ": HI",
            "K1ABC NOW: HI",
        ] {
            assert!(frames(FtMode::Js8Normal, text).is_err(), "{text}");
        }
    }
}
