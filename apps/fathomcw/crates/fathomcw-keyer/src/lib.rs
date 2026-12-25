//! Armed CW sending through the station owner.
//!
//! [`Keyer`] sends typed text and message requests from other suite apps as a
//! keyed tone, or with the radio's own key, while the station holds push-to-talk. It starts unarmed. While
//! it is unarmed it opens no sound device, asks for no lease and sends
//! nothing.
//!
//! For each message it takes the station's transmit lease, keys once, plays
//! the message, unkeys and gives the lease back. A message ends at once when
//! the operator or the app that asked stops it, when the lease or the station
//! goes away, when the sound card stalls, or at the time limit. An ended
//! message is never resumed or sent again.
//!
//! The decoders and the skimmer do not depend on this crate.

mod card;
mod keyer;
mod line;
mod session;
mod station;
mod tone;

pub use card::{open_card, outputs};
pub use fathom_rig::install_tx_release;
pub use keyer::{Event, KeyLine, Keyer, KeyerConfig, Message, Source, Taken, ToneOut};
pub use line::{key_ports, open_line, open_output, KeyOn};
pub use session::{SendStatus, Sending};
pub use station::{Requests, StationSource};

/// Client id on the station bus. It differs between running copies, so two
/// keyers cannot share one transmit lease.
#[must_use]
pub fn identity() -> fathom_client::Identity {
    fathom_client::Identity::new(
        fathom_client::SuitePeer::FathomCw,
        format!("fathomcw-keyer-{}", std::process::id()),
        env!("CARGO_PKG_VERSION"),
    )
}
