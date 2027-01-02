//! `--control stdin`: changes to a running receiver, one on each line of
//! standard input. What came of each is told on standard error.

use std::io::BufRead;
use std::sync::mpsc::Sender;

use fathomsdr_core::Control;

use crate::live::gain_words;

/// What the receiver itself does not do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Turn {
    /// Listen at another frequency, Hz.
    Dial(f64),
    Mute(bool),
}

#[derive(Debug, PartialEq)]
enum Ask {
    Gain(Option<f64>),
    Center(f64),
    Turn(Turn),
}

/// What a program can be asked for.
#[derive(Clone)]
pub enum Takes {
    /// The receiver's gain. It is moved by the program.
    Gain,
    /// And its centre.
    Center,
    /// And what one signal is heard at.
    Dial(Sender<Turn>),
}

impl Takes {
    fn words(&self) -> &'static str {
        match self {
            Self::Gain => "gain DB or gain auto",
            Self::Center => "gain DB, gain auto or center HZ",
            Self::Dial(_) => "gain DB, gain auto, center HZ, dial HZ, mute or unmute",
        }
    }
}

fn parse(line: &str) -> Option<Ask> {
    let number = |text: &str| text.parse::<f64>().ok().filter(|v| v.is_finite());
    let hz = |text: &str| number(text).filter(|hz| *hz > 0.0);
    let words: Vec<&str> = line.split_whitespace().collect();
    Some(match words[..] {
        ["gain", "auto"] => Ask::Gain(None),
        ["gain", db] => Ask::Gain(Some(number(db)?)),
        ["center", at] => Ask::Center(hz(at)?),
        ["dial", at] => Ask::Turn(Turn::Dial(hz(at)?)),
        ["mute"] => Ask::Turn(Turn::Mute(true)),
        ["unmute"] => Ask::Turn(Turn::Mute(false)),
        _ => return None,
    })
}

/// Do what `line` asks for and say what came of it.
fn answer(line: &str, control: &Control, takes: &Takes) -> Option<String> {
    let no = |err: String| format!("not changed: {err}");
    match (parse(line), takes) {
        (Some(Ask::Gain(db)), _) => Some(control.try_gain(db).map_or_else(no, gain_words)),
        (Some(Ask::Center(hz)), Takes::Center | Takes::Dial(_)) => {
            let to = |hz| format!("the middle of the capture is at {hz} Hz");
            Some(control.try_tune(hz).map_or_else(no, to))
        }
        // The one that listens answers.
        (Some(Ask::Turn(turn)), Takes::Dial(to)) => {
            let _ = to.send(turn);
            None
        }
        _ => Some(format!("write {}", takes.words())),
    }
}

/// Take changes until standard input ends. The receiver goes on after that.
pub fn listen(control: Control, takes: Takes) {
    eprintln!("to change it, write {}", takes.words());
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { return };
            if line.trim().is_empty() {
                continue;
            }
            if let Some(answer) = answer(&line, &control, &takes) {
                eprintln!("{answer}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_line_asks_for_one_change() {
        for (line, ask) in [
            ("gain 28.5", Ask::Gain(Some(28.5))),
            ("  gain auto ", Ask::Gain(None)),
            ("center 7100000", Ask::Center(7_100_000.0)),
            ("dial 7.03e6", Ask::Turn(Turn::Dial(7_030_000.0))),
            ("mute", Ask::Turn(Turn::Mute(true))),
            ("unmute", Ask::Turn(Turn::Mute(false))),
        ] {
            assert_eq!(parse(line), Some(ask), "{line}");
        }
        for line in ["gain", "gain NaN", "dial -5", "center x", "send", "mute 1"] {
            assert_eq!(parse(line), None, "{line}");
        }
    }
}
