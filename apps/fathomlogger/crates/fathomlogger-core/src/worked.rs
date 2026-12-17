use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Entities already in the log, used to mark a spot as needed.
///
/// `parks` are parks hunted (the other station's `SIG_INFO`), which is what a
/// POTA spot means. Activator credits stay on the award tracker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkedSet {
    pub dxcc: BTreeSet<u16>,
    pub states: BTreeSet<String>,
    pub grids: BTreeSet<String>,
    pub zones: BTreeSet<u8>,
    pub iota: BTreeSet<String>,
    pub parks: BTreeSet<String>,
}
