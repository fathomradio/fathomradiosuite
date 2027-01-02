//! What is known of a message before it is read.
//!
//! Section 6 of the QEX article: whoever answers a station knows both calls
//! and the kind of message that comes back, which leaves few bits to find.

use super::exchange::Contest;
use super::message::{pack, MESSAGE_BITS};
use super::wave::{FtMode, GROUP};

/// Whom a message at the chosen place is expected to name.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub struct Expected {
    /// The operator's own call.
    #[serde(default)]
    pub mine: Option<String>,
    /// The station the operator is in contact with.
    #[serde(default)]
    pub other: Option<String>,
    /// The contest that is on.
    #[serde(default)]
    pub contest: Option<Contest>,
}

/// Bits of a message that are taken as given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Known {
    /// A 1 for each bit that is known.
    pub mask: u128,
    pub bits: u128,
}

/// The first call and its mark, the second with its own, and the kind.
const FIRST: u128 = ((1 << 29) - 1) << 48;
const SECOND: u128 = ((1 << 29) - 1) << 19;
const KIND: u128 = 0b111;
/// Both calls, and the kind with its second part.
const FIELD_DAY: u128 = ((1 << 56) - 1) << 21 | 0b11_1111;
/// Both calls after the bit for thanks, and the kind.
const ROUNDUP: u128 = ((1 << 56) - 1) << 20 | KIND;

impl Known {
    /// Every bit is known, and only whether it was sent is not.
    pub fn is_whole(&self) -> bool {
        self.mask == (1 << MESSAGE_BITS) - 1
    }

    /// It holds the call of the other station too.
    pub fn names_both(&self) -> bool {
        self.mask & SECOND == SECOND
    }

    /// Symbols of the transmission that depend on more than whom it is for,
    /// whom it is from and its kind. The known tones are none of them.
    pub fn open_symbols(&self, mode: FtMode) -> Vec<usize> {
        let given = if self.is_whole() {
            FIRST | SECOND | KIND
        } else {
            self.mask
        };
        let bits = mode.bits();
        let starts = mode.data().iter();
        let symbols = starts.flat_map(|&start| start..start + GROUP);
        symbols
            .enumerate()
            .filter(|(n, _)| {
                (n * bits..(n + 1) * bits).any(|at| {
                    let place = (MESSAGE_BITS as usize - 1).checked_sub(at);
                    place.is_none_or(|place| given >> place & 1 == 0)
                })
            })
            .map(|(_, symbol)| symbol)
            .collect()
    }
}

impl Expected {
    /// What to try, the most likely first.
    pub(super) fn known(&self) -> Vec<Known> {
        let clean = |call: &Option<String>| {
            let call = call.as_deref().unwrap_or("").trim().to_uppercase();
            (!call.is_empty()).then_some(call)
        };
        let Some(mine) = clean(&self.mine) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(other) = clean(&self.other).filter(|other| *other != mine) {
            // A long call goes as a code, in brackets.
            let ways = [
                format!("{mine} {other}"),
                format!("<{mine}> {other}"),
                format!("{mine} <{other}>"),
            ];
            let usual = |text: &str| pack(text).ok().filter(|bits| matches!(bits & KIND, 1 | 2));
            // The exchange of a contest has its own form, with both calls in full.
            let form = match self.contest {
                Some(Contest::FieldDay) => Some(("1A CT", FIELD_DAY)),
                Some(Contest::Roundup) => Some(("599 CT", ROUNDUP)),
                Some(Contest::Grid | Contest::EuVhf) | None => None,
            };
            if let Some((example, mask)) = form {
                let bits = pack(&format!("{mine} {other} {example}")).ok();
                let bits = bits.filter(|bits| bits & KIND != 1);
                out.extend(bits.map(|bits| Known {
                    mask,
                    bits: bits & mask,
                }));
            }
            if let Some(calls) = ways.iter().find(|calls| usual(calls).is_some()) {
                let mask = FIRST | SECOND | KIND;
                out.extend(usual(calls).map(|bits| Known {
                    mask,
                    bits: bits & mask,
                }));
                out.extend(
                    ["RR73", "73", "RRR"]
                        .iter()
                        .filter_map(|end| usual(&format!("{calls} {end}")))
                        .map(|bits| Known {
                            mask: (1 << MESSAGE_BITS) - 1,
                            bits,
                        }),
                );
            }
        }
        // Anyone may be the other one in the example.
        if let Ok(bits) = pack(&format!("{mine} K1ABC -10")) {
            if matches!(bits & KIND, 1 | 2) {
                let mask = FIRST | KIND;
                out.push(Known {
                    mask,
                    bits: bits & mask,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expected(mine: &str, other: &str, contest: Option<Contest>) -> Vec<Known> {
        let call = |call: &str| (!call.is_empty()).then(|| call.to_string());
        let expected = Expected {
            mine: call(mine),
            other: call(other),
            contest,
        };
        expected.known()
    }

    /// Whether one of `known` leaves room for `text`.
    fn allows(known: &[Known], text: &str) -> bool {
        let bits = pack(text).unwrap();
        known.iter().any(|k| (bits ^ k.bits) & k.mask == 0)
    }

    #[test]
    fn what_comes_back_in_a_contact_is_expected() {
        let known = expected("k1abc ", "K1ABD", None);
        let of_both = &known[..known.len() - 1];
        for end in ["", " FN42", " -13", " R-13", " RRR", " RR73", " 73"] {
            assert!(allows(of_both, &format!("K1ABC K1ABD{end}")), "{end}");
            assert!(!allows(&known, &format!("K1ABD K1ABC{end}")), "{end}");
        }
        assert!(allows(&known, "K1ABC K1ABD/R -13"));
        assert!(!allows(of_both, "K1ABC K1ABD/R -13"));
        assert_eq!(known.iter().filter(|k| k.is_whole()).count(), 3);
        assert_eq!(expected("K1ABC", "", None).len(), 1);
        assert_eq!(expected("K1ABC", "K1ABC", None).len(), 1);
        assert!(expected("", "K1ABD", None).is_empty());
        assert!(expected("K1ABC", "PJ4/K1ABD", None).len() > 1);
    }

    #[test]
    fn a_contest_exchange_is_expected_only_in_its_contest() {
        for (contest, text) in [
            (Contest::FieldDay, "K1ABC K1ABD R 14B EMA"),
            (Contest::Roundup, "K1ABC K1ABD 559 0012"),
            (Contest::Roundup, "TU; K1ABC K1ABD R 599 CT"),
        ] {
            assert!(
                allows(&expected("K1ABC", "K1ABD", Some(contest)), text),
                "{text}"
            );
            assert!(!allows(&expected("K1ABC", "K1ABD", None), text), "{text}");
        }
    }
}
