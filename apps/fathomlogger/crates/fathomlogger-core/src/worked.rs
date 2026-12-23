use std::collections::BTreeSet;

use crate::activation::Chase;
use crate::prefix::wpx_prefix;
use crate::Qso;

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
    pub itu_zones: BTreeSet<u8>,
    /// `NA` and so on.
    pub continents: BTreeSet<String>,
    /// Prefixes by the CQ WPX rules.
    pub prefixes: BTreeSet<String>,
    /// Contacts with activators today. The caller fills it, since only it
    /// knows the date.
    pub chases: BTreeSet<Chase>,
}

impl WorkedSet {
    /// Count the ITU zone, continent and prefix of a contact.
    pub fn add_region(&mut self, qso: &Qso) {
        self.itu_zones
            .extend(qso.ituz.filter(|zone| (1..=90).contains(zone)));
        let continent = qso.adif_value("CONT").map(|c| c.trim().to_uppercase());
        self.continents.extend(continent.filter(|c| c.len() == 2));
        self.prefixes.extend(wpx_prefix(qso.call.as_str()));
    }
}
