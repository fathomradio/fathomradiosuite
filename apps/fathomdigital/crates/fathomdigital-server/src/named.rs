//! Who calls in keyboard text. A station counts only when it gave its own
//! call twice in a row, the same both times: after a CQ, or after `DE` in an
//! answer to someone. Noise and half a call do not do that.

use std::collections::HashMap;

use crate::receive::Heard;

/// Text kept of each signal. A CQ is much shorter.
const TAIL: usize = 240;
/// The same call is told again after this long.
const AGAIN_MS: i64 = 60_000;

/// A station that named itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Named {
    /// `PSK31`, `QPSK31`, `RTTY`, `DOMINO`, `THOR`, `OLIVIA`, `CONTESTI`, `MT63` or `MFSK16`.
    pub(crate) mode: String,
    pub(crate) center_hz: f64,
    pub(crate) snr_db: Option<f32>,
    pub(crate) call: String,
    /// Whom it answers. Empty for a CQ.
    pub(crate) to: String,
    /// The words that said so.
    pub(crate) text: String,
    pub(crate) at_ms: i64,
}

struct Signal {
    mode: String,
    center_hz: f64,
    snr_db: Option<f32>,
    tail: String,
    told: Option<(String, String, i64)>,
}

/// The signals that are read now.
#[derive(Default)]
pub(crate) struct Names {
    signals: HashMap<u32, Signal>,
}

/// The name that logs and lists use, for the modes whose text is read here.
fn name_of(mode: &str) -> Option<String> {
    if mode.starts_with("rtty-") {
        return Some("RTTY".into());
    }
    if mode.starts_with("dominoex-") {
        return Some("DOMINO".into());
    }
    if mode.starts_with("thor-") {
        return Some("THOR".into());
    }
    if mode.starts_with("olivia-") {
        return Some("OLIVIA".into());
    }
    if mode.starts_with("contestia-") {
        return Some("CONTESTI".into());
    }
    if mode.starts_with("mt63-") {
        return Some("MT63".into());
    }
    let psk = mode.trim_start_matches('q').starts_with("psk");
    let psk = psk || mode.starts_with("mfsk");
    psk.then(|| mode.to_uppercase())
}

impl Names {
    pub(crate) fn hear(&mut self, heard: &Heard) -> Option<Named> {
        match heard {
            Heard::Started { .. } => self.signals.clear(),
            Heard::Lost { id } => drop(self.signals.remove(id)),
            Heard::Signal {
                id,
                mode,
                center_hz,
                snr_db,
                ..
            } => match name_of(mode) {
                Some(mode) => {
                    let old = self.signals.remove(id).filter(|s| s.mode == mode);
                    let (tail, told) = old.map(|s| (s.tail, s.told)).unwrap_or_default();
                    let signal = Signal {
                        mode,
                        center_hz: *center_hz,
                        snr_db: *snr_db,
                        tail,
                        told,
                    };
                    self.signals.insert(*id, signal);
                }
                None => drop(self.signals.remove(id)),
            },
            Heard::Text { id, text, at_ms } => return self.signals.get_mut(id)?.read(text, *at_ms),
            _ => {}
        }
        None
    }
}

impl Signal {
    fn read(&mut self, text: &str, at_ms: i64) -> Option<Named> {
        let plain = |c: char| {
            if c.is_ascii_alphanumeric() || c == '/' {
                c.to_ascii_uppercase()
            } else {
                ' '
            }
        };
        self.tail.extend(text.chars().map(plain));
        if self.tail.len() > TAIL {
            self.tail.drain(..self.tail.len() - TAIL);
        }
        // The last word may still grow.
        let whole = self.tail.rfind(' ')?;
        let words: Vec<&str> = self.tail[..whole].split(' ').collect();
        let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
        let (start, end, to) = (0..words.len()).rev().find_map(|n| calling(&words, n))?;
        let (call, text) = (words[end - 1].to_string(), words[start..end].join(" "));
        self.tail.drain(..whole);
        let same = |(c, t, at): &(String, String, i64)| {
            *c == call && *t == to && (0..AGAIN_MS).contains(&(at_ms - at))
        };
        if self.told.as_ref().is_some_and(same) {
            return None;
        }
        self.told = Some((call.clone(), to.clone(), at_ms));
        Some(Named {
            mode: self.mode.clone(),
            center_hz: self.center_hz,
            snr_db: self.snr_db,
            call,
            to,
            text,
            at_ms,
        })
    }
}

/// Whether the words `n` and the next are a station's call, given in a CQ or
/// in an answer: where that starts and ends, and whom it is to.
fn calling(words: &[&str], n: usize) -> Option<(usize, usize, String)> {
    let call = *words.get(n)?;
    if words.get(n + 1) != Some(&call) || !is_call(call) {
        return None;
    }
    let de = n > 0 && words[n - 1] == "DE";
    let before = if de { n - 1 } else { n };
    // `CQ DX DE`, `CQ TEST` and the like.
    let near = before.saturating_sub(3);
    if let Some(cq) = (near..before).rev().find(|&at| words[at] == "CQ") {
        // Its first `CQ`, and nobody's call between.
        let clear = !words[cq..before].iter().any(|w| is_call(w));
        let first = (0..=cq).rev().take_while(|&at| words[at] == "CQ").last();
        return clear.then(|| (first.unwrap_or(cq), n + 2, String::new()));
    }
    let to = de.then(|| before.checked_sub(1)).flatten()?;
    let other = is_call(words[to]) && words[to] != call;
    other.then(|| (to, n + 2, words[to].to_string()))
}

/// A usual callsign, with or without a stroke: one or two characters with a
/// letter, a digit, and one to four letters.
fn is_call(word: &str) -> bool {
    let plain = |part: &str| {
        let b = part.as_bytes();
        [1, 2].into_iter().any(|at| {
            b.len() > at + 1
                && b.len() <= at + 5
                && b[at].is_ascii_digit()
                && b[..at].iter().any(u8::is_ascii_uppercase)
                && b[at + 1..].iter().all(u8::is_ascii_uppercase)
        })
    };
    let parts: Vec<&str> = word.split('/').collect();
    word.len() <= 12
        && parts.len() <= 3
        && parts.iter().all(|p| !p.is_empty())
        && parts.iter().any(|p| plain(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(mode: &str) -> Names {
        let mut names = Names::default();
        let signal = Heard::Signal {
            id: 7,
            mode: mode.into(),
            center_hz: 1_200.0,
            width_hz: 62.5,
            snr_db: Some(12.0),
            reversed: false,
        };
        assert_eq!(names.hear(&signal), None);
        names
    }

    /// Everybody named while `text` comes one letter at a time.
    fn said(text: &str) -> Vec<(String, String, String)> {
        let mut names = names("psk31");
        let one = |c: char| {
            let text = c.to_string();
            names.hear(&Heard::Text {
                id: 7,
                text,
                at_ms: 1_000,
            })
        };
        let all = text.chars().filter_map(one);
        all.map(|n| (n.call, n.to, n.text)).collect()
    }

    fn one(call: &str, to: &str, text: &str) -> Vec<(String, String, String)> {
        vec![(call.into(), to.into(), text.into())]
    }

    #[test]
    fn a_station_that_names_itself_twice_is_told_once() {
        let cq = "CQ CQ DE K1ABC K1ABC";
        assert_eq!(
            said("e t cq cq de k1abc k1abc pse k\r\n"),
            one("K1ABC", "", cq)
        );
        assert_eq!(said("CQ CQ DE K1ABC K1ABC K1ABC\n"), one("K1ABC", "", cq));
        assert_eq!(
            said("CQ TEST K1ABC/P K1ABC/P CQ"),
            one("K1ABC/P", "", "CQ TEST K1ABC/P K1ABC/P")
        );
        let answer = "K1ABD DE K1ABC K1ABC";
        assert_eq!(
            said("K1ABD K1ABD DE K1ABC K1ABC KN "),
            one("K1ABC", "K1ABD", answer)
        );
        // Again within the minute is the same CQ.
        assert_eq!(said(&format!("{cq} K\n{cq} K\n")).len(), 1);
    }

    #[test]
    fn nobody_is_named_by_half_a_call_noise_or_talk() {
        for text in [
            "CQ CQ DE K1ABC K1ABC",
            "CQ CQ DE K1ABC K1ABD K ",
            "CQ CQ DE K1ABC PSE K ",
            "CQ DE K1ABD THEN DE K1ABC K1ABC ",
            "MY RIG IS K1ABC K1ABC ",
            "CQ CQ DE 599 599 K ",
            "CQ CQ DE TEST TEST K ",
            "K1ABC DE K1ABC K1ABC K ",
        ] {
            assert_eq!(said(text), [], "{text}");
        }
    }

    #[test]
    fn only_keyboard_modes_are_read_and_a_lost_signal_is_forgotten() {
        let text = |text: &str| Heard::Text {
            id: 7,
            text: text.into(),
            at_ms: 0,
        };
        assert_eq!(
            names("rtty-45")
                .hear(&text("CQ K1ABC K1ABC "))
                .unwrap()
                .mode,
            "RTTY"
        );
        assert_eq!(
            names("qpsk31").hear(&text("CQ K1ABC K1ABC ")).unwrap().mode,
            "QPSK31"
        );
        for (mode, name) in [
            ("dominoex-11", "DOMINO"),
            ("thor-4", "THOR"),
            ("mfsk16", "MFSK16"),
            ("olivia-8-250", "OLIVIA"),
            ("contestia-8-250", "CONTESTI"),
            ("mt63-1000-long", "MT63"),
        ] {
            assert_eq!(name_of(mode).as_deref(), Some(name));
        }
        assert_eq!(names("sitor-b").hear(&text("CQ K1ABC K1ABC ")), None);
        let mut names = names("psk63");
        names.hear(&text("CQ K1ABC "));
        names.hear(&Heard::Lost { id: 7 });
        assert_eq!(names.hear(&text("K1ABC ")), None);
    }
}
