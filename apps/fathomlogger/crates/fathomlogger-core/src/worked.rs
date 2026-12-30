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
    /// World Wide Flora and Fauna areas hunted.
    pub flora: BTreeSet<String>,
    /// US counties, as [`county_key`](crate::county_key) writes them.
    pub counties: BTreeSet<String>,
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
    /// Count the county, ITU zone, continent, prefix and WWFF areas of a contact.
    pub fn add_region(&mut self, qso: &Qso) {
        self.itu_zones
            .extend(qso.ituz.filter(|zone| (1..=90).contains(zone)));
        self.counties
            .extend(qso.adif_value("CNTY").and_then(crate::county_key));
        let continent = qso.adif_value("CONT").map(|c| c.trim().to_uppercase());
        self.continents.extend(continent.filter(|c| c.len() == 2));
        let flora = Chase::flora(qso);
        self.flora
            .extend(flora.iter().map(|r| r.as_str().to_string()));
        self.prefixes.extend(wpx_prefix(qso.call.as_str()));
    }
}
