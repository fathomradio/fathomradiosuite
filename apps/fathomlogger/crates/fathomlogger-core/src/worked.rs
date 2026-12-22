use std::collections::BTreeSet;

use crate::activation::Chase;

/// Entities already in the log, used to mark a spot as needed.
///
/// `parks` are parks hunted (the other station's `SIG_INFO`), which is what a
/// POTA spot means. Activator credits stay on the award tracker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkedSet {
    pub dxcc: BTreeSet<u16>,
    pub states: BTreeSet<String>,
    pub grids: BTreeSet<String>,
    pub zones: BTreeSet<u8>,
    pub iota: BTreeSet<String>,
    pub parks: BTreeSet<String>,
    /// Summits chased.
    pub summits: BTreeSet<String>,
    /// Contacts with activators today. The caller fills it, since only it
    /// knows the date.
    pub chases: BTreeSet<Chase>,
}
