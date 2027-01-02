//! Serial numbers for a contest that several computers log. One computer hands
//! them out, so no two send the same.

use std::collections::BTreeMap;
use std::sync::Arc;

use fathom_pairing::client::Client;
use serde::{Deserialize, Serialize};

use crate::host::Inner;

/// More sequences than one contest has bands.
const MOST: usize = 256;
const HIGHEST: u32 = 999_999;

/// Ask for the next number of `series`, which is at least `least`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Ask {
    pub series: String,
    pub least: u32,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Given {
    pub number: u32,
}

/// The next number of each sequence. It is not saved: every computer says what
/// its log needs, so the count goes on after a restart.
#[derive(Default)]
pub(crate) struct Counters(BTreeMap<String, u32>);

impl Counters {
    /// None when what was asked makes no sense.
    pub(crate) fn give(&mut self, ask: &Ask) -> Option<u32> {
        let named = (1..=80).contains(&ask.series.len())
            && ask.series.bytes().all(|b| (b' '..=b'~').contains(&b));
        let room = self.0.len() < MOST || self.0.contains_key(&ask.series);
        if !named || !room || ask.least > HIGHEST {
            return None;
        }
        let next = self.0.entry(ask.series.clone()).or_insert(1);
        let number = (*next).max(ask.least).max(1);
        *next = number + 1;
        Some(number)
    }
}

enum From {
    Here(Arc<Inner>),
    There(Box<Client>),
}

/// The computer that hands out the numbers now.
pub struct Numbers(From);

impl Numbers {
    pub(crate) fn here(inner: &Arc<Inner>) -> Self {
        Self(From::Here(Arc::clone(inner)))
    }

    pub(crate) fn there(client: Client) -> Self {
        Self(From::There(Box::new(client)))
    }

    /// The next number of `series`, which is at least `least`. No other
    /// computer gets the same. This may wait for the network.
    ///
    /// # Errors
    ///
    /// The other computer does not answer, or its version cannot do this.
    pub fn next(self, series: &str, least: u32) -> Result<u32, String> {
        let ask = Ask {
            series: series.into(),
            least,
        };
        match self.0 {
            From::Here(inner) => inner
                .give(&ask)
                .ok_or_else(|| "this is not a serial number to count".into()),
            From::There(mut client) => client
                .post::<Given>("/serial", &ask)
                .map(|given| given.number)
                .map_err(|e| e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_given_once_and_follows_the_logs() {
        let mut counters = Counters::default();
        let mut give = |series: &str, least| {
            counters.give(&Ask {
                series: series.into(),
                least,
            })
        };
        assert_eq!(give("X 20M", 0), Some(1));
        assert_eq!(give("X 20M", 1), Some(2));
        // A log that knows of more is right.
        assert_eq!(give("X 20M", 40), Some(40));
        assert_eq!(give("X 20M", 3), Some(41));
        assert_eq!(give("X 40M", 1), Some(1));
        assert_eq!(give("", 1), None);
        assert_eq!(give("X\n", 1), None);
        assert_eq!(give("X", u32::MAX), None);
        for n in 0..MOST {
            give(&format!("many {n}"), 1);
        }
        assert_eq!(give("one more", 1), None);
        assert_eq!(give("X 40M", 1), Some(2));
    }
}
