//! Download orbital elements and transmitter data, only when the operator
//! asks or has turned daily refresh on, and keep the last good copy.
//!
//! The sites are run by volunteers for everyone, so the rules are strict:
//! no site is asked more often than every two hours, whoever asks. When one
//! refuses or fails, it is not asked again until the operator does. A file
//! that cannot be used never replaces one that can.
//!
//! Announcements can also be sent to one address that the operator sets up.
//!
//! A request for a file says only which file is wanted. It never holds the
//! station's location, the call or what the operator does with the data.

mod feed;
mod folder;
mod get;
mod keeper;
mod push;
mod site;
mod store;

pub use feed::{Feed, Holds, Login, NewFeed, Push};
pub use get::{Answer, Failure, Get, Https, Want, MAX_BYTES};
pub use keeper::{Clock, Keeper, View};
pub use push::{Sent, MAX_TEXT, STALE};
pub use site::{App, Records};
pub use store::{default_dir, Standing, Store, DAY, GAP, MAX_ADDED, OFFLINE_GAP};
