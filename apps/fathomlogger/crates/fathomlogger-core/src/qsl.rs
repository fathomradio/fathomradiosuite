//! Paper QSL cards going out and coming in. The state lives in the ADIF
//! fields themselves: `QSL_SENT` (`Q` queued, `R` requested, `Y` sent),
//! `QSL_SENT_VIA` and `QSLSDATE` going out, `QSL_RCVD`, `QSL_RCVD_VIA` and
//! `QSLRDATE` coming in, and `QSL_VIA` for a manager. Every other field
//! stays as it was.

use serde::{Deserialize, Serialize};

use crate::adif_field::AdifField;
use crate::qso::Qso;
use crate::time::UtcDate;

/// How a card travels, as the ADIF `QSL_SENT_VIA` / `QSL_RCVD_VIA` letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QslRoute {
    Bureau,
    Direct,
    /// Through the station's QSL manager (`QSL_VIA`).
    Manager,
    Electronic,
}

impl QslRoute {
    pub fn as_adif(self) -> &'static str {
        match self {
            Self::Bureau => "B",
            Self::Direct => "D",
            Self::Manager => "M",
            Self::Electronic => "E",
        }
    }

    pub fn parse_adif(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_uppercase().as_str() {
            "B" => Self::Bureau,
            "D" => Self::Direct,
            "M" => Self::Manager,
            "E" => Self::Electronic,
            _ => return None,
        })
    }
}

impl Qso {
    /// Set an ADIF field kept in the lossless record, or remove it with
    /// `None`. For fields this type does not model, such as the QSL fields.
    pub fn set_adif_value(&mut self, name: &str, value: Option<&str>) {
        let at = self
            .adif_fields
            .iter()
            .position(|f| f.name.eq_ignore_ascii_case(name));
        match (at, value) {
            (Some(i), Some(v)) => self.adif_fields[i].value = v.to_string(),
            (None, Some(v)) => self.adif_fields.push(AdifField::new(name, v)),
            (Some(i), None) => {
                self.adif_fields.remove(i);
            }
            (None, None) => {}
        }
    }

    /// Waiting for a card to go out: `QSL_SENT` is `Q` or `R`.
    pub fn qsl_waiting(&self) -> bool {
        matches!(
            self.adif_value("QSL_SENT")
                .map(str::to_ascii_uppercase)
                .as_deref(),
            Some("Q" | "R")
        )
    }

    /// The route a waiting card goes by: `QSL_SENT_VIA`, else the manager
    /// when `QSL_VIA` names one, else the bureau.
    pub fn qsl_route(&self) -> QslRoute {
        self.adif_value("QSL_SENT_VIA")
            .and_then(QslRoute::parse_adif)
            .unwrap_or(if self.adif_value("QSL_VIA").is_some() {
                QslRoute::Manager
            } else {
                QslRoute::Bureau
            })
    }
}

/// A change to the card state of contacts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum QslMark {
    /// Put a card in the queue to send by `route`.
    Queue { route: QslRoute },
    /// Take a card out of the queue without sending it.
    Unqueue,
    /// The card went out on `date`.
    Sent { date: UtcDate },
    /// The station's card arrived on `date` by `route`.
    Received { date: UtcDate, route: QslRoute },
}

impl QslMark {
    /// `qso` with this mark. A card already sent is not queued again, and
    /// unqueue leaves a sent card alone.
    pub fn apply(&self, qso: &Qso) -> Qso {
        let mut q = qso.clone();
        let sent = q
            .adif_value("QSL_SENT")
            .is_some_and(|v| v.eq_ignore_ascii_case("Y"));
        match self {
            QslMark::Queue { route } if !sent => {
                q.set_adif_value("QSL_SENT", Some("Q"));
                q.set_adif_value("QSL_SENT_VIA", Some(route.as_adif()));
            }
            QslMark::Queue { .. } => {}
            QslMark::Unqueue if q.qsl_waiting() => {
                q.set_adif_value("QSL_SENT", Some("N"));
            }
            QslMark::Unqueue => {}
            QslMark::Sent { date } => {
                if q.adif_value("QSL_SENT_VIA").is_none() {
                    let route = q.qsl_route();
                    q.set_adif_value("QSL_SENT_VIA", Some(route.as_adif()));
                }
                q.set_adif_value("QSL_SENT", Some("Y"));
                q.set_adif_value("QSLSDATE", Some(&date.to_adif()));
            }
            QslMark::Received { date, route } => {
                q.set_adif_value("QSL_RCVD", Some("Y"));
                q.set_adif_value("QSL_RCVD_VIA", Some(route.as_adif()));
                q.set_adif_value("QSLRDATE", Some(&date.to_adif()));
            }
        }
        q
    }
}

/// One card to print: every waiting contact with one station by one route,
/// oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct QslCard<'a> {
    pub call: String,
    /// The manager from `QSL_VIA`, when there is one.
    pub via: Option<String>,
    pub route: QslRoute,
    pub qsos: Vec<&'a Qso>,
}

/// Waiting contacts grouped into cards, by `route` when given, in call
/// order. `per_card` caps the contacts on one card; more start another.
pub fn qsl_cards<'a>(
    qsos: &'a [Qso],
    route: Option<QslRoute>,
    per_card: usize,
) -> Vec<QslCard<'a>> {
    let mut waiting: Vec<&Qso> = qsos
        .iter()
        .filter(|q| q.qsl_waiting() && route.is_none_or(|r| q.qsl_route() == r))
        .collect();
    let key = |q: &Qso| {
        (
            q.call.as_str().to_string(),
            q.adif_value("QSL_VIA").map(str::to_ascii_uppercase),
            q.qsl_route(),
        )
    };
    waiting.sort_by_key(|q| (key(q), q.qso_date, q.time_on));
    let mut cards: Vec<QslCard> = Vec::new();
    for q in waiting {
        let (call, via, route) = key(q);
        match cards.last_mut() {
            Some(c)
                if c.call == call
                    && c.via == via
                    && c.route == route
                    && c.qsos.len() < per_card.max(1) =>
            {
                c.qsos.push(q)
            }
            _ => cards.push(QslCard {
                call,
                via,
                route,
                qsos: vec![q],
            }),
        }
    }
    cards
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::QslSource;

    fn q(call: &str, time: &str, extra: &[(&str, &str)]) -> Qso {
        let mut fields = vec![
            AdifField::new("CALL", call),
            AdifField::new("QSO_DATE", "20261217"),
            AdifField::new("TIME_ON", time),
            AdifField::new("BAND", "20M"),
            AdifField::new("MODE", "CW"),
            AdifField::new("APP_EXAMPLE_NOTE", "kept"),
        ];
        fields.extend(extra.iter().map(|(n, v)| AdifField::new(*n, *v)));
        Qso::from_fields(&fields).unwrap()
    }

    fn day() -> UtcDate {
        UtcDate::parse_adif("20261220").unwrap()
    }

    #[test]
    fn three_contacts_with_one_station_make_one_card_and_are_marked_sent() {
        let queue = QslMark::Queue {
            route: QslRoute::Bureau,
        };
        let log: Vec<Qso> = [
            q("K1ABC", "194400", &[]),
            q("K1ABC", "194600", &[]),
            q("K1ABC", "194800", &[]),
            q("W1AMXY", "195000", &[("QSL_VIA", "K1AMXT")]),
            q("N0CALL", "195200", &[]),
        ]
        .iter()
        .map(|c| {
            if c.call.as_str() == "N0CALL" {
                c.clone()
            } else {
                queue.apply(c)
            }
        })
        .collect();
        let cards = qsl_cards(&log, None, 6);
        assert_eq!(cards.len(), 2);
        assert_eq!((cards[0].call.as_str(), cards[0].qsos.len()), ("K1ABC", 3));
        assert_eq!(cards[1].via.as_deref(), Some("K1AMXT"));
        assert_eq!(qsl_cards(&log, Some(QslRoute::Direct), 6).len(), 0);
        assert_eq!(
            qsl_cards(&log, None, 2).len(),
            3,
            "a fourth line starts another card"
        );

        let sent = QslMark::Sent { date: day() }.apply(cards[0].qsos[0]);
        assert_eq!(sent.adif_value("QSL_SENT"), Some("Y"));
        assert_eq!(sent.adif_value("QSLSDATE"), Some("20261220"));
        assert_eq!(sent.adif_value("QSL_SENT_VIA"), Some("B"));
        assert_eq!(sent.adif_value("APP_EXAMPLE_NOTE"), Some("kept"));
        assert!(!sent.qsl_waiting());
        // A sent card is not queued again.
        assert_eq!(queue.apply(&sent), sent);
        assert_eq!(QslMark::Unqueue.apply(&sent), sent);
    }

    #[test]
    fn a_received_card_confirms_by_paper() {
        let c = q("K1ABC", "194400", &[]);
        assert!(!c.confirmed_by(QslSource::Card));
        let got = QslMark::Received {
            date: day(),
            route: QslRoute::Direct,
        }
        .apply(&c);
        assert!(got.confirmed_by(QslSource::Card));
        assert_eq!(
            (got.adif_value("QSL_RCVD_VIA"), got.adif_value("QSLRDATE")),
            (Some("D"), Some("20261220"))
        );
        let fields = got.to_fields();
        assert!(fields
            .iter()
            .any(|f| f.name == "QSL_RCVD" && f.value == "Y"));
    }

    #[test]
    fn unqueue_takes_a_waiting_card_out() {
        let queued = QslMark::Queue {
            route: QslRoute::Direct,
        }
        .apply(&q("K1ABC", "194400", &[]));
        assert_eq!(queued.qsl_route(), QslRoute::Direct);
        let out = QslMark::Unqueue.apply(&queued);
        assert_eq!(out.adif_value("QSL_SENT"), Some("N"));
        assert!(!out.qsl_waiting());
    }
}
