use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::band::Band;
use crate::callsign::Callsign;
use crate::condition::{names_call, Condition, DistancePoints, Facts, Lists, Place, ScoreRule};
use crate::exchange::{
    fill_blanks, is_state_or_province, read_listed, ExchangePart, PartKind, SECTIONS,
};
use crate::grid::Grid;
use crate::mode::Mode;
use crate::prefix::wpx_prefix;
use crate::qso::Qso;
use crate::qtc::{QtcRule, QtcSeries};
use crate::shift::{LEFT_OUT_FIELD, TRANSMITTER_FIELD};
use crate::time::{UtcDate, UtcTime};
use crate::was::{is_us_state, ALASKA_DXCC, CANADA_DXCC, HAWAII_DXCC, USA_DXCC};

/// Carries the country prefix the country file gives, on the copy of a
/// contact that is scored. It is never saved.
pub(crate) const PREFIX_FIELD: &str = "APP_FATHOMLOGGER_PREFIX";

/// How a contest turns contacts into a score. The entry path runs this in memory
/// so a keystroke never waits on disk.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContestRules {
    /// The ADIF `CONTEST_ID` the session's contacts carry.
    pub id: String,
    /// Points for a contact whose mode group has no entry in `points_by_mode`.
    pub points_per_qso: u32,
    pub multiply_by_qsos: bool,
    /// The total is below zero, and the lowest wins. Points are amounts
    /// below zero until the total.
    pub negative: bool,
    pub double_dx_bands: Vec<String>,
    pub zone_points: Vec<Vec<u32>>,
    /// Points by Cabrillo mode group: `CW`, `PH`, `FM`, `RY`, `DG`.
    pub points_by_mode: BTreeMap<String, u32>,
    /// Every multiplier the contest counts. The score is the points times
    /// the sum of their counts; with none, it is the points.
    pub multipliers: Vec<MultiplierRule>,
    pub dupe: DupeScope,
    /// A rover may work a station again from each new location: its own
    /// county (`MY_CNTY`) or, without one, its own grid square.
    pub rover: bool,
    /// The band-change limits for the entry's category.
    pub band_limits: Vec<BandChangeLimit>,
    /// Serial numbers count up on each band by itself.
    pub serial_per_band: bool,
    /// A station counts again in each stretch of this many minutes of the
    /// UTC day.
    pub slot_minutes: Option<u32>,
    /// The minute of the UTC day at which one of those stretches starts.
    pub slot_start: u32,
    /// Minutes after which a station may be worked again.
    pub again_minutes: Option<u32>,
    /// A station may be worked again after a contact with another one.
    pub again_after_another: bool,
    pub same_station: SameStation,
    /// Which word of the exchange sent is the serial number, when no part
    /// says so.
    pub serial_at: Option<usize>,
    /// Points by where the other station is, in place of points by mode.
    pub place_points: Option<PlacePoints>,
    /// Points by place on the bands each entry names, in place of
    /// `place_points`.
    pub band_points: Vec<BandPoints>,
    /// Points by condition. The first that holds gives them, in place of
    /// every other rule for points.
    pub scoring: Vec<ScoreRule>,
    /// A contact counts when one of these holds. Empty: every contact.
    pub counts: Vec<Condition>,
    /// Why another does not, for the operator.
    pub counts_note: Option<String>,
    /// A portable or mobile station counts again from another of its places,
    /// read from its exchange by these lists.
    pub their_place: Vec<String>,
    /// The places the exchange is read against.
    pub lists: Lists,
    /// The exchange the entrant sends, for a contact without one yet.
    pub sent: Option<String>,
    /// Where the entrant is, for `place_points`.
    pub home: Option<Home>,
    /// The parts of the exchange, when the contest names them.
    pub parts: Vec<ExchangePart>,
    /// The bands that count, in ADIF spelling. Empty: every band.
    pub bands: Vec<String>,
    /// The mode groups that count. Empty: every mode.
    pub modes: Vec<String>,
    /// ADIF modes and submodes that never count.
    pub not_modes: Vec<String>,
    /// The only ADIF modes and submodes that count. Empty: every mode.
    pub only_modes: Vec<String>,
    /// The letters of a mode in the Cabrillo file, when they are its own.
    pub cabrillo_modes: BTreeMap<String, String>,
    /// FM is phone and RTTY is digital, so there are three mode groups.
    pub three_modes: bool,
    /// A digital contact is in the same group as one in CW.
    pub digital_as_cw: bool,
    /// What the entrant claims for power and objectives. 0 is no claim, as 1.
    pub factor: u64,
    /// What `factor` is divided by, for a power worth one and a half. 0 is 1.
    pub factor_over: u64,
    /// What every contact is worth with the power claimed.
    pub power_points: Option<u32>,
    /// Points added after everything is multiplied.
    pub bonus: u64,
    /// Multipliers the entrant claims, on top of those worked.
    pub claimed_multipliers: u32,
    /// Any station may count again from another of its places, not only one
    /// signing portable or mobile.
    pub every_place: bool,
    /// Any contact counts again once either station has moved this far.
    pub moved_km: Option<u32>,
    /// Hours in which the contest rests.
    pub pauses: Vec<Pause>,
    /// A station may be worked again after each pause.
    pub again_after_pause: bool,
    /// The score is the sum of the scores of the bands.
    pub band_sums: bool,
    /// The score is the sum of the scores of the contacts of each of these.
    pub sums: Vec<Condition>,
    /// Only this many of `sums` count, the best ones.
    pub best_sums: Option<u32>,
    /// Only the points of this many UTC days count, the best ones.
    pub best_days: Option<u32>,
    /// A station signing portable or mobile counts again from another US
    /// county in the record.
    pub their_county: bool,
    /// Bands that are one band, in any mode, for repeats and multipliers.
    pub bands_as_one: Vec<String>,
    /// Points more for a station worked on the band in another mode before.
    pub second_mode: u32,
    /// The hours the entry has from its first contact.
    pub stretch_hours: Option<u32>,
    /// The minute after those hours, once there is a first contact.
    pub stretch_end: Option<i64>,
    /// Stations that bring points of their own at the end.
    pub bonus_stations: Vec<BonusStation>,
    /// The most multipliers in all.
    pub most_multipliers: Option<u32>,
    /// What an entry without that many multipliers counts as having.
    pub least_multipliers: u32,
    /// Reports of contacts passed on to other stations.
    pub qtc: Option<QtcRule>,
}

/// Where the entrant is, by the country file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Home {
    /// The call the entrant signs.
    pub call: String,
    pub prefix: String,
    pub continent: String,
}

/// Points for a contact by where the other station is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlacePoints {
    pub same_country: u32,
    pub same_continent: u32,
    pub other_continent: u32,
    /// Two different countries that are both in North America, when that
    /// differs from `same_continent`.
    #[serde(default)]
    pub north_america: Option<u32>,
}

/// Points by place on some bands, where a contest gives those bands more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BandPoints {
    /// In ADIF spelling, such as `40M`.
    pub bands: Vec<String>,
    pub points: PlacePoints,
}

impl ContestRules {
    /// One point value and at most one multiplier, counted once per contest.
    pub fn simple(id: impl Into<String>, points_per_qso: u32, multiplier: Multiplier) -> Self {
        Self {
            id: id.into(),
            points_per_qso,
            points_by_mode: BTreeMap::new(),
            multipliers: match multiplier {
                Multiplier::None => Vec::new(),
                kind => vec![MultiplierRule::of(kind)],
            },
            ..Self::default()
        }
    }

    /// The mode a contact counts in, for repeats and multipliers: its own
    /// letters in the Cabrillo file, or else its mode group.
    fn mode_key<'a>(&'a self, qso: &Qso) -> &'a str {
        let own = letters_for(&self.cabrillo_modes, qso);
        own.unwrap_or_else(|| self.group(qso))
    }

    /// The band a contact counts on, and whether it is one of those that
    /// count together.
    fn band_key(&self, qso: &Qso) -> (&'static str, bool) {
        match qso.band {
            Some(band) if names_band(&self.bands_as_one, band) => ("together", true),
            band => (band.map_or("", |b| b.as_adif()), false),
        }
    }

    /// The mode group a contact counts in.
    pub fn group(&self, qso: &Qso) -> &'static str {
        match qso.mode.as_ref().map(Mode::cabrillo).unwrap_or("") {
            "FM" if self.three_modes => "PH",
            "RY" | "DG" if self.digital_as_cw => "CW",
            "RY" if self.three_modes => "DG",
            group => group,
        }
    }

    /// Points for a contact, or `None` when they depend on where the
    /// station is and that is not known.
    fn points(&self, qso: &Qso) -> Option<u32> {
        if self.power_points.is_some() {
            return self.power_points;
        }
        if !self.zone_points.is_empty() {
            let index = |s: &str| s.parse::<usize>().ok()?.checked_sub(1);
            let row = index(self.sent_in(qso).split_whitespace().last()?)?;
            let column = index(&self.received(qso, PartKind::Zone)?)?;
            let points = *self.zone_points.get(row)?.get(column)?;
            if names_band(&self.double_dx_bands, qso.band?)
                && !self
                    .home
                    .as_ref()?
                    .continent
                    .eq_ignore_ascii_case(qso.adif_value("CONT")?)
            {
                return Some(points.saturating_mul(2));
            }
            return Some(points);
        }
        for rule in &self.scoring {
            if !self.holds(&rule.when, qso)? {
                continue;
            }
            if rule.clocks {
                let clock = |exchange: &str| {
                    exchange
                        .split_whitespace()
                        .find_map(crate::exchange::clock_offset)
                };
                let mine = clock(self.sent_in(qso))?;
                let theirs = clock(qso.srx.as_deref().unwrap_or(""))?;
                let around = mine.abs_diff(theirs) % (24 * 60);
                return Some(rule.points? + around.min(24 * 60 - around) / 60);
            }
            if rule.per_number.is_some() {
                let report = qso.rst_rcvd.as_deref().filter(|_| rule.or_report);
                let received = qso.srx.as_deref().unwrap_or("");
                return rule
                    .number_points(received)
                    .or_else(|| rule.number_points(report?));
            }
            return match &rule.distance {
                Some(distance) => {
                    let named = |exchange| self.square_of_word(distance, exchange);
                    let mine = named(self.sent_in(qso)).or_else(|| self.my_grid(qso))?;
                    let theirs = named(qso.srx.as_deref().unwrap_or(""));
                    let theirs = theirs.or_else(|| their_grid(qso))?;
                    Some(distance.points(&mine, &theirs))
                }
                None if rule.degrees => {
                    let place = |exchange: &str| {
                        exchange
                            .split_whitespace()
                            .find_map(crate::exchange::degrees)
                    };
                    let mine = place(self.sent_in(qso))?;
                    let (lat, lon) = place(qso.srx.as_deref().unwrap_or(""))?;
                    // The shorter way round the world.
                    let around = mine.1.abs_diff(lon);
                    let apart = mine.0.abs_diff(lat) + around.min(360 - around);
                    Some(rule.points? + apart)
                }
                None if rule.tens => {
                    let place = |exchange: &str| {
                        exchange
                            .split_whitespace()
                            .find_map(crate::exchange::tens_of_degrees)
                    };
                    let mine = place(self.sent_in(qso))?;
                    let theirs = place(qso.srx.as_deref().unwrap_or(""))?;
                    let apart = mine.0.abs_diff(theirs.0) + mine.1.abs_diff(theirs.1);
                    Some(rule.points? + apart)
                }
                None => rule.points,
            };
        }
        if let Some(usual) = &self.place_points {
            let points = self
                .band_points
                .iter()
                .find(|b| qso.band.is_some_and(|band| names_band(&b.bands, band)))
                .map_or(usual, |b| &b.points);
            if at_sea(qso) {
                return Some(0);
            }
            let home = self.home.as_ref()?;
            let (prefix, continent) = (country(qso)?, qso.adif_value("CONT")?);
            return Some(if prefix.eq_ignore_ascii_case(&home.prefix) {
                points.same_country
            } else if !continent.eq_ignore_ascii_case(&home.continent) {
                points.other_continent
            } else if home.continent.eq_ignore_ascii_case("NA") {
                points.north_america.unwrap_or(points.same_continent)
            } else {
                points.same_continent
            });
        }
        Some(
            self.points_by_mode
                .get(self.group(qso))
                .copied()
                .unwrap_or(self.points_per_qso),
        )
    }

    /// The square a word of the exchange stands for, by `places` of a rule.
    fn square_of_word(&self, distance: &DistancePoints, exchange: &str) -> Option<Grid> {
        let exchange = self.listed_part(exchange);
        let mut places = distance.places.iter();
        let (_, square) = places.find(|(list, _)| {
            let list = std::slice::from_ref(*list);
            self.lists.in_exchange(list, &exchange).is_some()
        })?;
        grid_of(square)
    }

    /// The entrant's square, from the exchange sent or else the station.
    fn my_grid(&self, qso: &Qso) -> Option<Grid> {
        let sent = self.sent_in(qso).split_whitespace().find_map(grid_of);
        sent.or_else(|| grid_of(qso.adif_value("MY_GRIDSQUARE")?))
    }

    /// The exchange sent, or the one the entrant sends.
    fn sent_in<'a>(&'a self, qso: &'a Qso) -> &'a str {
        qso.stx
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or(self.sent.as_deref())
            .unwrap_or("")
    }

    /// Whether `condition` holds for a contact, or `None` when that is not
    /// known.
    fn holds(&self, condition: &Condition, qso: &Qso) -> Option<bool> {
        if *condition == Condition::default() {
            return Some(true);
        }
        let mine = self.home.as_ref().map_or(Place::Unknown, |home| Place::In {
            prefix: home.prefix.clone(),
            continent: Some(home.continent.clone()),
        });
        let theirs = if at_sea(qso) {
            Place::AtSea
        } else {
            qso.adif_value(PREFIX_FIELD)
                .map_or(Place::Unknown, |prefix| Place::In {
                    prefix: prefix.to_string(),
                    continent: qso.adif_value("CONT").map(str::to_string),
                })
        };
        condition.holds(&Facts {
            mine: &mine,
            theirs: &theirs,
            sent: &self.listed_part(self.sent_in(qso)),
            received: &self.listed_part(qso.srx.as_deref().unwrap_or("")),
            band: qso.band.map(|b| b.as_adif()),
            mode: self.group(qso),
            satellite: qso.via_satellite(),
            adif_modes: [qso.mode.as_ref().map(Mode::as_adif), qso.submode.as_deref()],
            call: qso.call.as_str(),
            my_call: self.home.as_ref().map_or("", |home| &home.call),
            may_be_silent: self.may_be_silent(qso.srx.as_deref().unwrap_or("")),
            i_am_silent: self.may_be_silent(self.sent_in(qso)),
            minute: minute_of(qso).rem_euclid(24 * 60) as u32,
            month: qso.qso_date.month(),
            // Julian day 0 was a Monday.
            day: qso.qso_date.julian_day().rem_euclid(7) as u32,
            grids: (self.my_grid(qso), their_grid(qso)),
            lists: &self.lists,
        })
    }

    /// Whether nothing of a list in the exchange is an answer: the whole
    /// exchange may be left out, or all of it but the name and the number.
    fn may_be_silent(&self, exchange: &str) -> bool {
        let told = !exchange.trim().is_empty();
        let optional = |p: &ExchangePart| p.optional || (told && is_plain(p));
        !self.parts.is_empty() && self.parts.iter().all(optional)
    }

    /// An exchange without the operator's name, which may read as a place:
    /// `BEN` is also Benton County. The year of a
    /// licence counts for a list that names it, not for one of any number.
    fn listed_part(&self, exchange: &str) -> String {
        let words = exchange.split_whitespace().enumerate();
        let unlisted = |p: &ExchangePart, word: &str| {
            is_plain(p) || (p.kind == PartKind::Check && !self.lists.have(word))
        };
        let kept: Vec<&str> = words
            .filter(|(at, word)| !self.parts.get(*at).is_some_and(|p| unlisted(p, word)))
            .map(|(_, word)| word)
            .collect();
        kept.join(" ")
    }

    /// The place in a received exchange that a station counts again from.
    fn their_place_in(&self, qso: &Qso) -> String {
        let received = self.listed_part(qso.srx.as_deref().unwrap_or(""));
        let place = self.lists.in_exchange(&self.their_place, &received);
        place.unwrap_or_default()
    }

    /// Where a rover is: the place it sends in a contest of `every_place`, or
    /// else its own county or grid square in the record.
    fn my_place(&self, qso: &Qso) -> String {
        let sent = self.every_place.then(|| {
            let sent = self.listed_part(self.sent_in(qso));
            self.lists.in_exchange(&self.their_place, &sent)
        });
        sent.flatten().unwrap_or_else(|| rover_place(qso))
    }

    /// The part of a kind in a received exchange, when the whole of it reads.
    fn received(&self, qso: &Qso, kind: PartKind) -> Option<String> {
        let read = read_listed(
            &self.parts,
            &self.lists,
            qso.srx.as_deref()?,
            qso.adif_value(PREFIX_FIELD),
        );
        let found = read.ok()?.into_iter().find(|(k, _)| *k == kind);
        found.map(|(_, value)| value)
    }

    /// Whether a contact at one minute is still a repeat of one at another.
    /// The part of its country a call belongs to, by the lists of `rule`. A
    /// call signed from another area says the figure alone, and a number of
    /// more than one figure says nothing.
    fn region(&self, qso: &Qso, rule: &MultiplierRule) -> Option<String> {
        let home = country(qso)?;
        let mut countries = rule.regions.iter();
        let (_, lists) = countries.find(|(prefix, _)| prefix.eq_ignore_ascii_case(&home))?;
        let call = qso.call.as_str();
        let prefix = wpx_prefix(call)?;
        let letters = prefix.trim_end_matches(|c: char| c.is_ascii_digit());
        let figure = &prefix[letters.len()..];
        if figure.len() != 1 {
            return None;
        }
        let after = call.split('/').find_map(|part| part.strip_prefix(&prefix));
        let after = after.and_then(|rest| rest.chars().next());
        let whole = after.and_then(|c| self.lists.place(lists, &format!("{figure}{c}")));
        whole.or_else(|| self.lists.place(lists, figure))
    }

    fn too_soon(&self, last: i64, now: i64) -> bool {
        self.again_minutes
            .is_none_or(|wait| (now - last).abs() < i64::from(wait))
    }

    /// Why the contest gives a contact nothing at all, if it does not.
    fn not_counted(&self, qso: &Qso) -> Option<String> {
        if qso.adif_value(LEFT_OUT_FIELD) == Some("Y") {
            return Some("you left it out of the contest".into());
        }
        if self.stretch_end.is_some_and(|end| minute_of(qso) >= end) {
            let hours = self.stretch_hours.unwrap_or(0);
            return Some(format!(
                "the {hours} hours from your first contact are over"
            ));
        }
        if let Some(pause) = self.pauses.iter().find(|p| p.holds(qso)) {
            return Some(format!(
                "the contest pauses from {} to {} UTC",
                pause.hours.from, pause.hours.until
            ));
        }
        if let Some(band) = qso.band.map(|b| b.as_adif()) {
            if !self.bands.is_empty() && !self.bands.iter().any(|b| b.eq_ignore_ascii_case(band)) {
                return Some(format!(
                    "{} is not a band of this contest",
                    band.to_lowercase()
                ));
            }
        }
        let mode = qso.mode.as_ref()?;
        let names = [Some(mode.as_adif()), qso.submode.as_deref()];
        if let Some(named) = names.into_iter().flatten().find(|name| {
            self.not_modes
                .iter()
                .any(|m| m.trim().eq_ignore_ascii_case(name.trim()))
        }) {
            return Some(format!("{named} does not count in this contest"));
        }
        let only = |name: &str| {
            let mut listed = self.only_modes.iter();
            listed.any(|m| m.trim().eq_ignore_ascii_case(name.trim()))
        };
        if !self.only_modes.is_empty() && !names.into_iter().flatten().any(only) {
            return Some(format!("{} does not count in this contest", mode.as_adif()));
        }
        let group = self.group(qso);
        if !self.modes.is_empty() && !self.modes.iter().any(|m| m == group) {
            return Some(format!("{} does not count in this contest", mode.as_adif()));
        }
        // One that may count, once the country is known, is not refused.
        let refused = !self.counts.is_empty()
            && self
                .counts
                .iter()
                .all(|condition| self.holds(condition, qso) == Some(false));
        refused.then(|| {
            self.counts_note
                .clone()
                .unwrap_or_else(|| "a station there does not count for your entry".into())
        })
    }
}

/// A name or a serial number, which is never a word of a list.
fn is_plain(part: &ExchangePart) -> bool {
    part.kind == PartKind::Name || (part.kind == PartKind::Serial && part.or.is_empty())
}

fn names_band(bands: &[String], band: Band) -> bool {
    bands.iter().any(|b| b.eq_ignore_ascii_case(band.as_adif()))
}

/// What counts as a multiplier. A state or grid comes from the record, or
/// else from the received exchange when that is a US state or a Maidenhead
/// locator. A county comes from `CNTY`, or else from the received exchange.
/// `Exchange` counts each distinct received exchange, such as a section.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Multiplier {
    None,
    Dxcc,
    State,
    Grid,
    County,
    /// A county of the United States with its state, from the record.
    #[serde(rename = "us-county")]
    UsCounty,
    Exchange,
    /// A country on the DXCC and WAE lists, by the country file's prefix.
    Country,
    /// A CQ zone, from the received exchange or else from the record.
    Zone,
    /// An ARRL or RAC section in the received exchange.
    Section,
    /// A US state, the District of Columbia, a Canadian province or
    /// territory, or another country in North America.
    Location,
    /// The prefix of the call, by the CQ WPX rules.
    Prefix,
    /// A word of the received exchange on one of the rule's lists.
    List,
    /// The first two characters of a grid square.
    Field,
    /// A grid square of all six characters.
    Subsquare,
    /// Each square the entrant has made a contact from.
    #[serde(rename = "own-grid")]
    OwnGrid,
    /// An ITU zone, from the received exchange or else from the record.
    Itu,
    /// Each station, by its call.
    Call,
    /// A call area: the country and the last figure of the prefix, so `8J20`
    /// is area 0 of Japan.
    Area,
    /// The same with the first figure of the number, so `OZ150` is area 1 of
    /// Denmark.
    #[serde(rename = "first-area")]
    FirstArea,
    Continent,
    /// The last letter or figure of the call, before any `/P`.
    #[serde(rename = "last-character")]
    LastCharacter,
    /// The figure of the call area with the last letter of the call: `7Z`
    /// for `EA7XYZ`.
    #[serde(rename = "area-character")]
    AreaCharacter,
    /// The part of its country a call belongs to, by the rule's `regions`.
    Region,
}

impl Multiplier {
    /// The nearest of the kinds the Contest Online ScoreBoard knows.
    fn board(self) -> &'static str {
        match self {
            Self::Zone | Self::Itu => "zone",
            Self::Dxcc | Self::Country | Self::Continent => "country",
            Self::Grid | Self::Field | Self::Subsquare | Self::OwnGrid => "gridsquare",
            Self::Prefix => "wpxprefix",
            Self::Area
            | Self::FirstArea
            | Self::LastCharacter
            | Self::AreaCharacter
            | Self::Region => "prefix",
            Self::None
            | Self::State
            | Self::County
            | Self::UsCounty
            | Self::Exchange
            | Self::Section
            | Self::Location
            | Self::List
            | Self::Call => "state",
        }
    }

    /// For "new zone".
    fn word(self) -> &'static str {
        match self {
            Self::Dxcc | Self::Country => "country",
            Self::Zone | Self::Itu => "zone",
            Self::State => "state",
            Self::Grid => "grid",
            Self::County | Self::UsCounty => "county",
            Self::Section => "section",
            Self::Prefix => "prefix",
            Self::Field => "field",
            Self::Subsquare => "locator",
            Self::Area | Self::FirstArea => "call area",
            Self::Continent => "continent",
            Self::Region => "region",
            Self::List
            | Self::OwnGrid
            | Self::Call
            | Self::LastCharacter
            | Self::AreaCharacter
            | Self::None
            | Self::Exchange
            | Self::Location => "multiplier",
        }
    }
}

/// Where a multiplier counts again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MultiplierScope {
    /// Once in the whole contest.
    #[default]
    Contest,
    /// Once on each band.
    Band,
    /// Once in each mode group.
    Mode,
    /// Once on each band in each mode group.
    BandMode,
    /// Once in each of the stretches of `slotMinutes`.
    Slot,
    /// Once on each band in each of those stretches.
    BandSlot,
    /// Once on each band in each mode group in each of those stretches.
    BandModeSlot,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MultiplierRule {
    pub kind: Multiplier,
    #[serde(default)]
    pub per: MultiplierScope,
    /// Credit once when this many distinct bands have been worked.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub bands_required: u32,
    /// The lists a `list` multiplier takes its words from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub list: Vec<String>,
    /// What to call it, such as `county`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The contacts it counts for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Condition>,
    /// How many multipliers each one is.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub worth: u32,
    /// The Cabrillo `CATEGORY-OPERATOR` or `CATEGORY-STATION` values it
    /// counts for, such as `ROVER`. Empty: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// Counts again from each place a rover operates from.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_place: bool,
    /// The most of them that count.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<u32>,
    /// Only the first letter of a listed word counts, such as the district
    /// `L` of `L04`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_letter: bool,
    /// The score is multiplied by the count of this one apart, and not by its
    /// sum with the others.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub factor: bool,
    /// Each one adds this many points at the end, and multiplies nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonus: Option<u32>,
    /// How many contacts bring each one, such as the first three with a call
    /// area.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub times: u32,
    /// How many different ones make one multiplier, such as three grid
    /// squares.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub group: u32,
    /// A group that is not full yet counts as well.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub round_up: bool,
    /// Two words that differ only in their last letter make one, such as
    /// `0300E` and `0300W`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pairs: bool,
    /// What the entrant sends counts as well, such as the lodge it is in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// By the country file's prefix, the lists that name the parts of a
    /// country by the figure of the call and the letter after it, such as
    /// `3L=SM`, or by the figure alone. With a country multiplier, a part
    /// counts in place of its country.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub regions: BTreeMap<String, Vec<String>>,
}

/// A stretch of one UTC day, from `0200` up to and not including `1200`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hours {
    pub from: String,
    /// `2400` is the end of the day.
    pub until: String,
}

impl Hours {
    /// The first minute of the day and the one after the last, or `None`
    /// when they are not times in that order.
    fn minutes(&self) -> Option<(u32, u32)> {
        let read = |text: &str| {
            let digits = text.len() == 4 && text.bytes().all(|b| b.is_ascii_digit());
            let (hour, minute) = digits.then(|| text.split_at(2))?;
            let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
            let at = hour * 60 + minute;
            (minute < 60 && at <= 24 * 60).then_some(at)
        };
        let (from, until) = (read(&self.from)?, read(&self.until)?);
        (from < until).then_some((from, until))
    }

    /// # Errors
    ///
    /// What is wrong with the times.
    pub fn check(&self) -> Result<(), String> {
        let wrong = || {
            format!(
                "{} to {} are not hours of a day such as 0200 to 1200",
                self.from, self.until
            )
        };
        self.minutes().map(|_| ()).ok_or_else(wrong)
    }

    /// Whether a minute of the day is in them.
    pub fn hold(&self, minute: u32) -> bool {
        self.minutes()
            .is_some_and(|(from, until)| (from..until).contains(&minute))
    }
}

/// Hours of one day of the week in which the contest rests, between two
/// periods.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    pub day: Weekday,
    pub hours: Hours,
}

impl Pause {
    fn holds(&self, qso: &Qso) -> bool {
        let minute = minute_of(qso);
        // Julian day 0 was a Monday.
        minute.div_euclid(24 * 60).rem_euclid(7) == self.day as i64
            && self.hours.hold(minute.rem_euclid(24 * 60) as u32)
    }

    /// The last minute before `minute` at which this pause ended.
    fn ended_before(&self, minute: i64) -> i64 {
        let week = 7 * 24 * 60;
        let until = self.hours.minutes().map_or(0, |(_, until)| until);
        let end = self.day as i64 * 24 * 60 + i64::from(until);
        minute - (minute - end).rem_euclid(week)
    }
}

/// A day of the UTC week.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// Points for working certain stations, added after everything is
/// multiplied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BonusStation {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<String>,
    /// In place of `calls`: every station whose exchange has a word of one of
    /// these lists.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub received: Vec<String>,
    pub points: u32,
    /// Award the bonus for every counting contact, including a rover's next county.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub per_qso: bool,
    /// How often each call brings them.
    #[serde(default)]
    pub per: MultiplierScope,
    /// The bands they are for. Empty: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<String>,
}

impl MultiplierRule {
    /// A multiplier that counts once in the contest, for everyone.
    pub fn of(kind: Multiplier) -> Self {
        Self {
            bands_required: 1,
            kind,
            per: MultiplierScope::Contest,
            list: Vec::new(),
            name: None,
            when: None,
            worth: 1,
            categories: Vec::new(),
            per_place: false,
            most: None,
            first_letter: false,
            factor: false,
            bonus: None,
            times: 1,
            group: 1,
            round_up: false,
            pairs: false,
            own: false,
            regions: BTreeMap::new(),
        }
    }

    /// For "new county".
    fn word(&self) -> &str {
        self.name.as_deref().unwrap_or_else(|| self.kind.word())
    }
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// Which repeat of a call is a dupe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DupeScope {
    /// The same call, band and mode.
    #[default]
    BandMode,
    /// Once per band and ADIF mode or submode, including distinct digital modes.
    BandAdif,
    /// The same call and band, in any mode.
    Band,
    /// The same call and band, once in the digital modes and once in the
    /// others.
    BandDigital,
    /// The same call anywhere in the contest.
    Contest,
    /// The same call, satellite, band and mode. In FM any contact through
    /// the same satellite and band, whoever it is with.
    Satellite,
}

/// Which calls are one station.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SameStation {
    /// The same call to the letter.
    #[default]
    Call,
    /// A call with any prefix or suffix, such as `N0CALL` and `N0CALL/P`.
    Plain,
    /// The same, and a British call with any letter for its country, such as
    /// `G3ABC` and `GW3ABC`.
    British,
}

impl SameStation {
    fn of(self, call: &str) -> String {
        if self == Self::Call {
            return call.to_string();
        }
        // The longest part is the call itself, not `DL/` or `/P`.
        let plain = call.split('/').max_by_key(|p| p.len()).unwrap_or(call);
        if self == Self::Plain {
            return plain.to_string();
        }
        let letters: Vec<char> = plain.chars().collect();
        match letters.as_slice() {
            // `2E0`, `2W0`: the letter is always there.
            ['2', c, rest @ ..] if c.is_ascii_alphabetic() => {
                format!("2{}", rest.iter().collect::<String>())
            }
            [first @ ('G' | 'M'), country, digit, rest @ ..]
                if "CDEHIJMNPSTUWX".contains(*country) && digit.is_ascii_digit() =>
            {
                format!("{first}{digit}{}", rest.iter().collect::<String>())
            }
            _ => plain.to_string(),
        }
    }
}

/// A limit on band changes, such as a multi-operator category's changes per
/// clock hour or a single operator's minutes on a band before changing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BandChangeLimit {
    /// The Cabrillo `CATEGORY-OPERATOR` values it binds, such as `MULTI-OP`.
    /// Empty binds every category.
    #[serde(default)]
    pub categories: Vec<String>,
    /// The Cabrillo `CATEGORY-TRANSMITTER` values it binds, such as `TWO`.
    /// Empty binds any number of transmitters.
    #[serde(default)]
    pub transmitters: Vec<String>,
    /// The most band changes in one UTC clock hour.
    #[serde(default)]
    pub per_hour: Option<u32>,
    /// Minutes the station stays on a band before it may change again.
    #[serde(default)]
    pub minutes_on_band: Option<u32>,
}

impl BandChangeLimit {
    /// Whether the limit binds an entry of `class`.
    pub fn binds(&self, class: EntryClass<'_>) -> bool {
        binds(&self.categories, class.operator) && binds(&self.transmitters, class.transmitters)
    }
}

/// The parts of an entry's Cabrillo category that change the rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EntryClass<'a> {
    /// `CATEGORY-OPERATOR`, such as `SINGLE-OP`.
    pub operator: Option<&'a str>,
    /// `CATEGORY-TRANSMITTER`, such as `TWO`.
    pub transmitters: Option<&'a str>,
    /// `CATEGORY-STATION`, such as `ROVER`.
    pub station: Option<&'a str>,
}

fn binds(categories: &[String], category: Option<&str>) -> bool {
    categories.is_empty()
        || category.is_some_and(|c| {
            categories
                .iter()
                .any(|k| k.trim().eq_ignore_ascii_case(c.trim()))
        })
}

/// A contest's rules as a file the operator loads, so a new contest needs
/// no release. Unknown keys are refused, so a misspelt rule is not ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContestDefinition {
    /// The ADIF `CONTEST_ID`.
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// What the contest exchanges, for the operator to read: `["RST", "county"]`.
    #[serde(default)]
    pub exchange: Vec<String>,
    /// Points for a contact in a mode group the `points` map lacks.
    #[serde(default = "one")]
    pub points_per_qso: u32,
    /// Points by Cabrillo mode group: `CW`, `PH`, `FM`, `RY`, `DG`.
    #[serde(default)]
    pub points: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiply_by_qsos: bool,
    /// Every point and bonus counts below zero, so the total is negative and
    /// the lowest wins. They are written without a sign.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub negative: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub double_dx_bands: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zone_points: Vec<Vec<u32>>,
    #[serde(default)]
    pub multipliers: Vec<MultiplierRule>,
    #[serde(default)]
    pub dupe: DupeScope,
    #[serde(default)]
    pub rover: bool,
    /// The shortest off period, in minutes, for on time.
    #[serde(default)]
    pub off_minutes: Option<u32>,
    /// Band-change limits, each for some or every category.
    #[serde(default)]
    pub band_changes: Vec<BandChangeLimit>,
    /// The Cabrillo `CATEGORY-TRANSMITTER` values whose serial numbers count
    /// up on each band by itself, such as `TWO`.
    #[serde(default)]
    pub serial_per_band: Vec<String>,
    /// A station may be worked again in each stretch of this many minutes,
    /// counted from 0000 UTC: 1440 for once each day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_minutes: Option<u32>,
    /// When one of those stretches starts, such as `0100`. 0000 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_start: Option<String>,
    /// A station may be worked again when this many minutes have passed since
    /// it last counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again_minutes: Option<u32>,
    /// A station may be worked again after one contact between.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again_after_another: bool,
    /// Which calls are one station, for repeats.
    #[serde(default)]
    pub same_station: SameStation,
    /// The sponsor takes the log as an EDI file, one for each band.
    #[serde(default)]
    pub edi: bool,
    /// Which running of the rules this follows, for the operator to read.
    #[serde(default)]
    pub rules: Option<String>,
    /// The parts of the exchange, so a typed one can be checked.
    #[serde(default)]
    pub parts: Vec<ExchangePart>,
    /// Whether a signal report belongs to the exchange.
    #[serde(default = "yes")]
    pub report: bool,
    #[serde(default)]
    pub place_points: Option<PlacePoints>,
    /// Points by place on some bands, in place of `place_points` there.
    #[serde(default)]
    pub band_points: Vec<BandPoints>,
    /// The bands that count, in ADIF spelling. Empty: every band.
    #[serde(default)]
    pub bands: Vec<String>,
    /// The mode groups that count. Empty: every mode.
    #[serde(default)]
    pub modes: Vec<String>,
    /// ADIF modes and submodes that never count.
    #[serde(default)]
    pub not_modes: Vec<String>,
    /// The only ADIF modes and submodes that count, such as `FT8`. Empty:
    /// every mode.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_modes: Vec<String>,
    /// FM counts as phone and RTTY as digital.
    #[serde(default)]
    pub three_modes: bool,
    /// What the Cabrillo file has for an ADIF mode or submode, such as `PS`
    /// for `PSK`. Each of these letters is a mode of its own for repeats and
    /// multipliers.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub cabrillo_modes: BTreeMap<String, String>,
    /// RTTY and digital count as CW: a station counts once on a band for them
    /// all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub digital_as_cw: bool,
    /// Words the exchange is read against, by the name of the list. `PQ=QC`
    /// takes `PQ` and counts it as `QC`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lists: BTreeMap<String, Vec<String>>,
    /// Points by condition. The first that holds gives them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scoring: Vec<ScoreRule>,
    /// A contact counts when one of these holds. Empty: every contact.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counts: Vec<Condition>,
    /// Why another does not count, for the operator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts_note: Option<String>,
    /// The lists that name the place of a station signing `/R` or `/M`,
    /// which counts again from each. `grid` is a grid square.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub their_place: Vec<String>,
    /// Any station may move and count again, not only one that signs `/R` or
    /// `/M`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub every_place: bool,
    /// A station signing portable or mobile counts again from another US
    /// county in the record.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub their_county: bool,
    /// A station counts again once either of the two has moved this many
    /// kilometres, by the squares sent and received.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_km: Option<u32>,
    /// Hours between two periods in which contacts do not count.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<Pause>,
    /// Each stretch between two pauses is a period of its own: a station may
    /// be worked again in it, and `slot` counts multipliers in each.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again_after_pause: bool,
    /// Points are multiplied on each band by itself, and the results added.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub band_sums: bool,
    /// The contacts each of these holds for are scored by themselves, and the
    /// results added. A contact none holds for brings nothing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sums: Vec<Condition>,
    /// Only this many of `sums` count, the best ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_sums: Option<u32>,
    /// Only the points of this many UTC days count, the best ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_days: Option<u32>,
    /// Bands that count as one band: a station counts once on them all, in
    /// any mode, and a multiplier once for a `per` that has the band.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands_as_one: Vec<String>,
    /// Points more for a contact with a station already worked on the band in
    /// another mode.
    #[serde(default, skip_serializing_if = "is_none_left")]
    pub second_mode: u32,
    /// Hours from the first contact, for an entry its name fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<Stretch>,
    /// Stations that bring points of their own at the end.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bonus_stations: Vec<BonusStation>,
    /// The most multipliers in all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most_multipliers: Option<u32>,
    /// What an entry with fewer multipliers counts as having.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub least_multipliers: Option<u32>,
    /// The `CONTEST` name the sponsor wants in a Cabrillo file, when it is
    /// not the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cabrillo: Option<String>,
    /// When the contest runs each year.
    #[serde(default)]
    pub dates: Vec<ContestDates>,
    /// The most time on the air, by operator category.
    #[serde(default)]
    pub on_time: Vec<OnTimeLimit>,
    /// Factors for the transmit power, of which an entry claims one.
    #[serde(default)]
    pub power: Vec<Claim>,
    /// Objectives whose values, plus one, multiply the points.
    #[serde(default)]
    pub objectives: Vec<Claim>,
    /// Points added at the end, each claimed a number of times.
    #[serde(default)]
    pub bonuses: Vec<Claim>,
    /// Points added once to the final score.
    #[serde(default, skip_serializing_if = "is_none_left")]
    pub fixed_bonus: u32,
    /// Reports of contacts passed on to other stations, a point each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qtc: Option<QtcRule>,
}

/// When a contest runs: from `start` UTC on a Saturday of the month, or some
/// days from it, or on a day the sponsor has announced, or on a day of the
/// week, for `hours` and `minutes`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContestDates {
    /// Interpret the start in the operator's time zone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// 1 to 12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub month: Option<u32>,
    /// `1` to `4`, `last`, or `last-full` when the Sunday must be in the
    /// month too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturday: Option<String>,
    /// The start's days from that Saturday: -1 for the Friday before.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub days: i32,
    /// The same day of the month every year, in place of `saturday`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<u32>,
    /// One announced day, such as `2027-03-14`, in place of the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// A day of the week, such as `wednesday`, in place of the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<Weekday>,
    /// Which one of the month, 1 to 4. Without it, every week.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub week: Option<u32>,
    /// The months of a `weekday`. Empty: all.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub months: Vec<u32>,
    /// `1800`.
    pub start: String,
    #[serde(default)]
    pub hours: u32,
    /// Besides the hours.
    #[serde(default, skip_serializing_if = "is_none_left")]
    pub minutes: u32,
}

fn is_none_left(n: &u32) -> bool {
    *n == 0
}

fn is_zero(n: &i32) -> bool {
    *n == 0
}

impl ContestDates {
    fn check(&self) -> Result<(), String> {
        let month = self.month.is_some_and(|m| (1..=12).contains(&m));
        let weekly = self.week.is_none() && self.months.is_empty();
        let named = match (&self.date, self.day, &self.saturday) {
            (None, None, None) if self.weekday.is_some() => {
                self.month.is_none()
                    && self.week.is_none_or(|w| (1..=4).contains(&w))
                    && self.months.iter().all(|m| (1..=12).contains(m))
            }
            _ if self.weekday.is_some() || !weekly => false,
            (Some(date), None, None) => {
                self.month.is_none()
                    && date.len() == 10
                    && UtcDate::parse_adif(&date.replace('-', "")).is_ok()
            }
            (None, Some(day), None) => month && (1..=31).contains(&day),
            (None, None, Some(saturday)) => {
                month && ["1", "2", "3", "4", "last", "last-full"].contains(&saturday.as_str())
            }
            _ => false,
        };
        if !named || self.hours + self.minutes == 0 || !(-7..=7).contains(&self.days) {
            return Err(
                "dates need hours and a month from 1 to 12 with a saturday of 1 to 4, last or \
                 last-full, or with a day; or a date such as 2027-03-14; or a weekday"
                    .into(),
            );
        }
        if self.start.len() != 4 || UtcTime::parse_adif(&self.start).is_err() {
            return Err(format!("{} is not a start time such as 1800", self.start));
        }
        Ok(())
    }
}

/// The most hours on the air for some categories.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OnTimeLimit {
    /// The Cabrillo `CATEGORY-OPERATOR` values it binds. Empty binds all.
    #[serde(default)]
    pub categories: Vec<String>,
    /// The Cabrillo `CATEGORY-OVERLAY` values it binds, such as `CLASSIC`.
    /// Empty binds an entry with any overlay or none.
    #[serde(default)]
    pub overlays: Vec<String>,
    pub hours: u32,
}

/// Something an entrant may claim, and what it is worth.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Claim {
    pub name: String,
    pub value: u32,
    /// The most times it counts. 1 when left out.
    #[serde(default = "one")]
    pub most: u32,
    /// What the value is divided by: 3 over 2 is one and a half. For `power`
    /// alone.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub over: u32,
    /// What every contact is worth with it, in place of the usual points. For
    /// `power` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<u32>,
    /// The value is added to the multipliers, in place of a factor for a
    /// power or points for a bonus.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub multiplier: bool,
}

/// What an entrant claims, by the names in the definition.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claims {
    #[serde(default)]
    pub power: Option<String>,
    #[serde(default)]
    pub objectives: Vec<String>,
    /// Each bonus and how many times.
    #[serde(default)]
    pub bonuses: BTreeMap<String, u32>,
    /// Whether what `stretch` names is so.
    #[serde(default)]
    pub stretch: bool,
}

/// A shorter time for some entries, such as those of Field Day that set up
/// early.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stretch {
    /// What the entrant says is so.
    pub name: String,
    /// How long contacts count, from the first one.
    pub hours: u32,
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

impl ContestDefinition {
    /// Refuses a definition the scorer could not use, naming the problem.
    pub fn check(&self) -> Result<(), String> {
        let id = self.id.trim();
        if id.is_empty() || id.contains(char::is_whitespace) {
            return Err(format!(
                "the contest id `{id}` must be one word, such as ARRL-SS-CW"
            ));
        }
        for group in self.points.keys() {
            if !["CW", "PH", "FM", "RY", "DG"].contains(&group.as_str()) {
                return Err(format!("points are by CW, PH, FM, RY or DG, not {group}"));
            }
        }
        if self.multipliers.iter().any(|m| m.kind == Multiplier::None) {
            return Err("leave out a multiplier of none".into());
        }
        if self.parts.iter().enumerate().any(|(i, p)| {
            p.local
                && (i + 1 != self.parts.len()
                    || self.parts[..i].iter().any(|earlier| earlier.optional)
                    || !p.optional
                    || p.blank.is_some()
                    || p.kind != PartKind::List)
        }) {
            return Err(
                "a local scoring mark must be a final optional list after required parts, without a Cabrillo blank".into(),
            );
        }
        self.check_lists()?;
        if self.scoring.iter().any(|rule| {
            let ways = [
                rule.points.is_some(),
                rule.distance.is_some(),
                rule.per_number.is_some(),
            ];
            let by_number = rule.per_number.is_some();
            ways.into_iter().filter(|way| *way).count() != 1
                || ((rule.or_report || rule.besides > 0) && !by_number)
                || ((rule.degrees || rule.clocks || rule.tens) && rule.points.is_none())
                || (rule.last_number && rule.per_number.is_none())
                || (rule.distance.as_ref()).is_some_and(|d| {
                    let beyond = d.beyond.as_ref().is_some_and(|b| b.per_km == 0);
                    let rising = d.table.windows(2).all(|rows| rows[0].0 < rows[1].0);
                    d.per_km == 0 || d.over == 0 || beyond || !rising
                })
        }) {
            return Err(
                "each scoring rule needs points, perNumber or a distance with perKm".into(),
            );
        }
        if self.negative && self.edi {
            return Err("negative goes without edi".into());
        }
        if self.again_after_pause && (self.pauses.is_empty() || self.slot_minutes.is_some()) {
            return Err("againAfterPause needs pauses, and goes without slotMinutes".into());
        }
        if self.slot_minutes.is_some_and(|m| m == 0 || 1440 % m != 0) {
            return Err("slotMinutes must divide a day, such as 30, 60 or 1440".into());
        }
        let started = self.slot_start.is_some();
        if started && (self.slot_minutes.is_none() || self.slot_start_minute().is_none()) {
            return Err("slotStart is a time such as 0100, for slotMinutes".into());
        }
        if let Some(rule) = &self.qtc {
            rule.check()?;
            if self.band_sums || !self.sums.is_empty() {
                return Err("qtc goes without bandSums and sums".into());
            }
        }
        if self.band_sums && !self.sums.is_empty() {
            return Err("bandSums and sums do not go together".into());
        }
        if self
            .best_sums
            .is_some_and(|best| best == 0 || best as usize >= self.sums.len())
        {
            return Err("bestSums is at least 1 and fewer than sums".into());
        }
        let apart = self.band_sums || !self.sums.is_empty() || !self.multipliers.is_empty();
        if self.best_days == Some(0) || (self.best_days.is_some() && apart) {
            return Err("bestDays is at least 1, without multipliers, bandSums or sums".into());
        }
        if !self.bands_as_one.is_empty() && self.band_sums {
            return Err("bandsAsOne goes without bandSums".into());
        }
        if self.off_minutes == Some(0) || self.again_minutes == Some(0) {
            return Err("offMinutes and againMinutes must be at least 1".into());
        }
        for limit in &self.band_changes {
            if limit.per_hour.is_none() && limit.minutes_on_band.is_none() {
                return Err("a band-change limit needs perHour or minutesOnBand".into());
            }
            if limit.minutes_on_band == Some(0) {
                return Err("minutesOnBand must be at least 1".into());
            }
        }
        if !self.band_points.is_empty() && self.place_points.is_none() {
            return Err("bandPoints needs placePoints for the other bands".into());
        }
        if (!self.zone_points.is_empty() || !self.double_dx_bands.is_empty())
            && (self.zone_points.len() != 40 || self.zone_points.iter().any(|r| r.len() != 40))
        {
            return Err("zonePoints needs 40 sent zones by 40 received zones".into());
        }
        for rule in &self.multipliers {
            if rule.bands_required == 0
                || (rule.bands_required > 1
                    && (rule.per != MultiplierScope::Band
                        || rule.times != 1
                        || rule.per_place
                        || rule.pairs))
            {
                return Err("bandsRequired needs a once-per-band multiplier".into());
            }
        }
        let mut given = BTreeSet::new();
        for entry in &self.band_points {
            if entry.bands.is_empty() {
                return Err("bandPoints needs the bands it is for".into());
            }
            for band in &entry.bands {
                if !given.insert(band.to_ascii_uppercase()) {
                    return Err(format!("bandPoints names {band} twice"));
                }
            }
        }
        for band in self
            .bands
            .iter()
            .chain(self.band_points.iter().flat_map(|b| &b.bands))
            .chain(&self.bands_as_one)
        {
            if Band::parse(band).is_err() {
                return Err(format!("{band} is not a band this logbook keeps"));
            }
        }
        for mode in &self.modes {
            if !["CW", "PH", "FM", "RY", "DG"].contains(&mode.as_str()) {
                return Err(format!("modes are CW, PH, FM, RY or DG, not {mode}"));
            }
        }
        for (mode, own) in &self.cabrillo_modes {
            let word = !own.is_empty() && own.chars().all(|c| c.is_ascii_alphanumeric());
            if mode.trim().is_empty() || !word {
                return Err("cabrilloModes needs a mode and its letters, such as PS".into());
            }
        }
        if self
            .scoring
            .iter()
            .flat_map(|r| r.when.each())
            .any(|c| c.months.iter().any(|m| !(1..=12).contains(m)))
        {
            return Err("months are 1 to 12".into());
        }
        for d in &self.dates {
            d.check()?;
        }
        for pause in &self.pauses {
            pause.hours.check()?;
        }
        if self.every_place && self.their_place.is_empty() {
            return Err("everyPlace needs theirPlace".into());
        }
        let places = self.rover || !self.their_place.is_empty() || self.their_county;
        if self.their_county && !self.their_place.is_empty() {
            return Err("theirCounty goes without theirPlace".into());
        }
        if self.moved_km == Some(0) || (self.moved_km.is_some() && places) {
            return Err("movedKm is a distance, without rover or theirPlace".into());
        }
        for bonus in &self.bonus_stations {
            if bonus.calls.is_empty() == bonus.received.is_empty() || bonus.points == 0 {
                return Err("a bonus station needs calls or received, and points".into());
            }
            if let Some(band) = bonus.bands.iter().find(|b| Band::parse(b).is_err()) {
                return Err(format!("{band} is not a band this logbook keeps"));
            }
        }
        let stretch = self.stretch.as_ref();
        if stretch.is_some_and(|s| s.hours == 0 || s.name.trim().is_empty()) {
            return Err("stretch needs a name and at least 1 hour".into());
        }
        if self.on_time.iter().any(|t| t.hours == 0) {
            return Err("onTime needs at least 1 hour".into());
        }
        let others = self.objectives.iter().chain(&self.bonuses);
        if others.into_iter().any(|c| c.points.is_some())
            || self.power.iter().any(|c| c.points == Some(0))
        {
            return Err("points of at least 1 are for a power".into());
        }
        let added = |claims: &[Claim]| claims.iter().any(|c| c.multiplier);
        let parts = self.band_sums || !self.sums.is_empty();
        if added(&self.objectives) || parts && (added(&self.power) || added(&self.bonuses)) {
            return Err("multiplier is for a power or bonus, in a score with no parts".into());
        }
        for claims in [&self.power, &self.objectives, &self.bonuses] {
            let mut names = BTreeSet::new();
            for claim in claims {
                if claim.name.trim().is_empty() || !names.insert(&claim.name) {
                    return Err("each claim needs a name of its own".into());
                }
                if claim.value == 0 || claim.most == 0 || claim.over == 0 {
                    return Err(format!("{} must be worth something", claim.name));
                }
            }
        }
        Ok(())
    }

    /// Refuses a list that is not there, and a condition or a list
    /// multiplier that could never do anything.
    fn check_lists(&self) -> Result<(), String> {
        let lists = Lists::new(&self.lists);
        for (name, words) in &self.lists {
            if Lists::is_reserved(name) {
                return Err(format!("{name} is a list every contest has already"));
            }
            if words.is_empty() {
                return Err(format!("the list {name} is empty"));
            }
            if let Some(word) = words.iter().find(|w| w.contains(char::is_whitespace)) {
                return Err(format!("{word} in the list {name} must be one word"));
            }
        }
        let forms: Vec<&ExchangePart> = self.parts.iter().flat_map(|p| p.forms()).collect();
        if forms
            .iter()
            .any(|p| (p.kind == PartKind::List) == p.list.is_empty())
        {
            return Err("a list part needs a list, and no other part takes one".into());
        }
        if self
            .multipliers
            .iter()
            .any(|m| (m.kind == Multiplier::List) == m.list.is_empty())
        {
            return Err("a list multiplier needs a list, and no other takes one".into());
        }
        let letter = |m: &MultiplierRule| m.first_letter && m.kind != Multiplier::List;
        if self.multipliers.iter().any(letter) {
            return Err("firstLetter is for a list multiplier alone".into());
        }
        let regions = |m: &MultiplierRule| match m.kind {
            Multiplier::Region => m.regions.is_empty(),
            Multiplier::Dxcc | Multiplier::Country => false,
            _ => !m.regions.is_empty(),
        };
        if self.multipliers.iter().any(regions) {
            return Err("regions is for a region multiplier, or for a dxcc or country one".into());
        }
        let pairs = |m: &MultiplierRule| {
            m.pairs && (m.kind != Multiplier::List || m.group != 1 || m.factor || m.bonus.is_some())
        };
        if self.multipliers.iter().any(pairs) {
            return Err("pairs is for a list multiplier that is part of the sum".into());
        }
        if self.multipliers.iter().any(|m| m.worth == 0) {
            return Err("a multiplier must be worth at least 1".into());
        }
        if self
            .multipliers
            .iter()
            .any(|m| m.times == 0 || m.bonus == Some(0) || (m.bonus.is_some() && m.factor))
        {
            return Err("a multiplier's bonus and times must be at least 1".into());
        }
        if self
            .multipliers
            .iter()
            .any(|m| m.times > 1 && m.bonus.is_none() && self.again_minutes.is_none())
        {
            return Err("times needs a bonus or a contest allowing timed repeats".into());
        }
        let grouped = |m: &MultiplierRule| m.group != 1 || m.round_up;
        let alone = |m: &MultiplierRule| m.group > 1 && !m.factor && m.bonus.is_none();
        if self.multipliers.iter().any(|m| grouped(m) && !alone(m)) {
            return Err("group is for 2 or more of a multiplier that is part of the sum".into());
        }
        let scoring = self.scoring.iter().map(|rule| &rule.when);
        let multipliers = self.multipliers.iter().filter_map(|m| m.when.as_ref());
        let conditions: Vec<&Condition> = scoring
            .chain(multipliers)
            .chain(&self.counts)
            .chain(&self.sums)
            .flat_map(Condition::each)
            .collect();
        let named = forms
            .iter()
            .flat_map(|p| &p.list)
            .chain(self.multipliers.iter().flat_map(|m| &m.list))
            .chain(&self.their_place)
            .chain(self.bonus_stations.iter().flat_map(|b| &b.received))
            .chain(
                conditions
                    .iter()
                    .flat_map(|c| c.sent.iter().chain(&c.received)),
            );
        let distances = self.scoring.iter().filter_map(|r| r.distance.as_ref());
        let places: Vec<_> = distances.flat_map(|d| &d.places).collect();
        if let Some((_, square)) = places.iter().find(|(_, square)| grid_of(square).is_none()) {
            return Err(format!("{square} in places is not a grid square"));
        }
        for name in named.chain(places.into_iter().map(|(list, _)| list)) {
            if !lists.knows(name) {
                return Err(format!("there is no list called {name}"));
            }
        }
        for condition in conditions {
            if let Some(band) = condition.bands.iter().find(|b| Band::parse(b).is_err()) {
                return Err(format!("{band} is not a band this logbook keeps"));
            }
            for mode in &condition.modes {
                if !["CW", "PH", "FM", "RY", "DG"].contains(&mode.as_str()) {
                    return Err(format!("modes are CW, PH, FM, RY or DG, not {mode}"));
                }
            }
            for hours in &condition.hours {
                hours.check()?;
            }
        }
        Ok(())
    }

    /// The `CONTEST` name of a Cabrillo file.
    pub fn cabrillo_name(&self) -> &str {
        self.cabrillo.as_deref().unwrap_or(&self.id).trim()
    }

    /// The contacts as a Cabrillo file has them, with the word it wants for
    /// a part of the exchange a station leaves out.
    pub fn for_cabrillo(&self, qsos: &[Qso]) -> Vec<Qso> {
        let mut written = qsos.to_vec();
        let island = |p: &ExchangePart| p.list.iter().any(|l| l == "iota");
        let forms = || self.parts.iter().flat_map(|p| p.forms());
        if self.parts.iter().any(|p| p.local || p.blank.is_some()) || forms().any(island) {
            let lists = Lists::new(&self.lists);
            for qso in &mut written {
                for exchange in [&mut qso.stx, &mut qso.srx].into_iter().flatten() {
                    *exchange = fill_blanks(&self.parts, &lists, exchange);
                }
            }
        }
        written
    }

    /// The most minutes on the air for an entry in `category` with `overlay`.
    pub fn on_minutes(&self, category: Option<&str>, overlay: Option<&str>) -> Option<u32> {
        self.on_time
            .iter()
            .filter(|t| binds(&t.categories, category) && binds(&t.overlays, overlay))
            .map(|t| t.hours * 60)
            .min()
    }

    /// The rules with what the entrant claims. A claim the definition does
    /// not know counts for nothing.
    pub fn rules_claiming(&self, class: EntryClass<'_>, claims: &Claims) -> ContestRules {
        let named = |list: &[Claim], name: &str| {
            list.iter()
                .find(|c| c.name == name)
                .map_or(0, |c| u64::from(c.value))
        };
        let claimed = claims.power.as_deref();
        let chosen = self.power.iter().find(|c| Some(c.name.as_str()) == claimed);
        let factor = chosen.filter(|c| !c.multiplier);
        let power = factor.map_or(1, |c| u64::from(c.value).max(1));
        let over = chosen.map_or(1, |c| u64::from(c.over));
        let objectives: BTreeSet<&String> = claims.objectives.iter().collect();
        let objectives: u64 = objectives
            .into_iter()
            .map(|name| named(&self.objectives, name))
            .sum();
        let times = |b: &Claim| {
            let times = claims.bonuses.get(&b.name).copied().unwrap_or(0);
            times.min(b.most)
        };
        let points = self.bonuses.iter().filter(|b| !b.multiplier);
        let bonus: u64 = points
            .map(|b| u64::from(times(b)) * u64::from(b.value))
            .sum();
        let added = self.bonuses.iter().filter(|b| b.multiplier);
        let by_power = chosen.filter(|c| c.multiplier).map_or(0, |c| c.value);
        let claimed_multipliers = added
            .map(|b| times(b).saturating_mul(b.value))
            .fold(by_power, u32::saturating_add);
        ContestRules {
            factor: power * (1 + objectives),
            factor_over: over,
            power_points: chosen.and_then(|c| c.points),
            bonus: bonus + u64::from(self.fixed_bonus),
            claimed_multipliers,
            stretch_hours: self
                .stretch
                .as_ref()
                .filter(|_| claims.stretch)
                .map(|s| s.hours),
            ..self.rules_for(class)
        }
    }

    /// The rules for an entry of `class`.
    pub fn rules_for(&self, class: EntryClass<'_>) -> ContestRules {
        ContestRules {
            band_limits: self
                .band_changes
                .iter()
                .filter(|l| l.binds(class))
                .cloned()
                .collect(),
            slot_minutes: self.slot_minutes,
            slot_start: self.slot_start_minute().unwrap_or(0),
            serial_per_band: !self.serial_per_band.is_empty()
                && (binds(&self.serial_per_band, class.transmitters)
                    || self.serial_per_band.iter().any(|t| t == "ALL")),
            multipliers: self
                .multipliers
                .iter()
                .filter(|m| {
                    binds(&m.categories, class.operator) || binds(&m.categories, class.station)
                })
                .cloned()
                .collect(),
            ..self.rules()
        }
    }

    /// The minute of the day `slotStart` names, if it is a time.
    fn slot_start_minute(&self) -> Option<u32> {
        let from = self.slot_start.clone()?;
        let until = "2400".to_string();
        Hours { from, until }.minutes().map(|(start, _)| start)
    }

    /// The rules with no band-change limit.
    pub fn rules(&self) -> ContestRules {
        ContestRules {
            id: self.id.trim().to_ascii_uppercase(),
            points_per_qso: self.points_per_qso,
            multiply_by_qsos: self.multiply_by_qsos,
            negative: self.negative,
            double_dx_bands: self.double_dx_bands.clone(),
            zone_points: self.zone_points.clone(),
            points_by_mode: self.points.clone(),
            multipliers: self.multipliers.clone(),
            dupe: self.dupe,
            rover: self.rover,
            again_minutes: self.again_minutes,
            again_after_another: self.again_after_another,
            same_station: self.same_station,
            place_points: self.place_points.clone(),
            band_points: self.band_points.clone(),
            parts: self.parts.clone(),
            bands: self.bands.clone(),
            modes: self.modes.clone(),
            not_modes: self.not_modes.clone(),
            only_modes: self.only_modes.clone(),
            cabrillo_modes: self.cabrillo_modes.clone(),
            three_modes: self.three_modes,
            digital_as_cw: self.digital_as_cw,
            scoring: self.scoring.clone(),
            counts: self.counts.clone(),
            counts_note: self.counts_note.clone(),
            their_place: self.their_place.clone(),
            every_place: self.every_place,
            moved_km: self.moved_km,
            pauses: self.pauses.clone(),
            again_after_pause: self.again_after_pause,
            band_sums: self.band_sums,
            sums: self.sums.clone(),
            best_sums: self.best_sums,
            best_days: self.best_days,
            their_county: self.their_county,
            bands_as_one: self.bands_as_one.clone(),
            second_mode: self.second_mode,
            stretch_hours: None,
            stretch_end: None,
            bonus_stations: self.bonus_stations.clone(),
            most_multipliers: self.most_multipliers,
            least_multipliers: self.least_multipliers.unwrap_or(0),
            qtc: self.qtc.clone(),
            lists: Lists::new(&self.lists),
            ..ContestRules::default()
        }
    }
}

/// The definitions that come with the logbook, each from its sponsor's rules.
pub fn builtin_contests() -> Vec<ContestDefinition> {
    [
        include_str!("../contests/arrl-field-day.json"),
        include_str!("../contests/winter-field-day.json"),
        include_str!("../contests/naqp-cw.json"),
        include_str!("../contests/naqp-ssb.json"),
        include_str!("../contests/naqp-rtty.json"),
        include_str!("../contests/cq-ww-cw.json"),
        include_str!("../contests/cq-ww-ssb.json"),
        include_str!("../contests/cq-wpx-cw.json"),
        include_str!("../contests/cq-wpx-ssb.json"),
        include_str!("../contests/arrl-ss-cw.json"),
        include_str!("../contests/arrl-ss-ssb.json"),
        include_str!("../contests/arrl-160.json"),
        include_str!("../contests/arrl-10.json"),
        include_str!("../contests/arrl-dx-cw.json"),
        include_str!("../contests/arrl-dx-ssb.json"),
        include_str!("../contests/arrl-rtty.json"),
        include_str!("../contests/arrl-digi.json"),
        include_str!("../contests/arrl-vhf-jan.json"),
        include_str!("../contests/arrl-vhf-jun.json"),
        include_str!("../contests/arrl-vhf-sep.json"),
        include_str!("../contests/arrl-222.json"),
        include_str!("../contests/arrl-eme.json"),
        include_str!("../contests/iaru-hf.json"),
        include_str!("../contests/arrl-rr-ssb.json"),
        include_str!("../contests/arrl-rr-rtty.json"),
        include_str!("../contests/arrl-rr-cw.json"),
        include_str!("../contests/arrl-scr.json"),
        include_str!("../contests/cq-160-cw.json"),
        include_str!("../contests/cq-160-ssb.json"),
        include_str!("../contests/cq-ww-rtty.json"),
        include_str!("../contests/cq-wpx-rtty.json"),
        include_str!("../contests/cq-vhf-ssbcw.json"),
        include_str!("../contests/cq-vhf-digi.json"),
        include_str!("../contests/ww-digi.json"),
        include_str!("../contests/ft-challenge.json"),
        include_str!("../contests/na-sprint-cw.json"),
        include_str!("../contests/na-sprint-rtty.json"),
        include_str!("../contests/na-sprint-ssb.json"),
        include_str!("../contests/stew-perry.json"),
        include_str!("../contests/fl-qso-party.json"),
        include_str!("../contests/ga-qso-party.json"),
        include_str!("../contests/ky-qso-party.json"),
        include_str!("../contests/la-qso-party.json"),
        include_str!("../contests/nc-qso-party.json"),
        include_str!("../contests/neqp.json"),
        include_str!("../contests/ny-qso-party.json"),
        include_str!("../contests/wa-salmon-run.json"),
        include_str!("../contests/sc-qso-party.json"),
        include_str!("../contests/tn-qso-party.json"),
        include_str!("../contests/ac-qso-party.json"),
        include_str!("../contests/az-qso-party.json"),
        include_str!("../contests/ca-qso-party.json"),
        include_str!("../contests/nm-qso-party.json"),
        include_str!("../contests/bc-qso-party.json"),
        include_str!("../contests/on-qso-party.json"),
        include_str!("../contests/tx-qso-party.json"),
        include_str!("../contests/mn-qso-party.json"),
        include_str!("../contests/pa-qso-party.json"),
        include_str!("../contests/oh-qso-party.json"),
        include_str!("../contests/mi-qso-party.json"),
        include_str!("../contests/ia-qso-party.json"),
        include_str!("../contests/al-qso-party.json"),
        include_str!("../contests/va-qso-party.json"),
        include_str!("../contests/wi-qso-party.json"),
        include_str!("../contests/mo-qso-party.json"),
        include_str!("../contests/rac-canada-day.json"),
        include_str!("../contests/rac-canada-winter.json"),
        include_str!("../contests/cwops-cwt.json"),
        include_str!("../contests/cwops-cw-open.json"),
        include_str!("../contests/icwc-mst.json"),
        include_str!("../contests/nccc-sprint-cw.json"),
        include_str!("../contests/nccc-sprint-ft4.json"),
        include_str!("../contests/wwsac.json"),
        include_str!("../contests/skcc-sks.json"),
        include_str!("../contests/skcc-skse.json"),
        include_str!("../contests/skcc-wes.json"),
        include_str!("../contests/naqcc-sprint.json"),
        include_str!("../contests/1010-winter-phone.json"),
        include_str!("../contests/1010-summer-phone.json"),
        include_str!("../contests/1010-sprint.json"),
        include_str!("../contests/070-pskfest.json"),
        include_str!("../contests/070-valentine-sprint.json"),
        include_str!("../contests/070-st-pats-day.json"),
        include_str!("../contests/070-3-day.json"),
        include_str!("../contests/070-40m-sprint.json"),
        include_str!("../contests/070-80m-sprint.json"),
        include_str!("../contests/070-160m-sprint.json"),
        include_str!("../contests/070-triple-play.json"),
        include_str!("../contests/jidx-cw.json"),
        include_str!("../contests/jidx-ssb.json"),
        include_str!("../contests/sac-cw.json"),
        include_str!("../contests/sac-ssb.json"),
        include_str!("../contests/oceania-dx-cw.json"),
        include_str!("../contests/oceania-dx-ssb.json"),
        include_str!("../contests/all-asian-dx-cw.json"),
        include_str!("../contests/all-asian-dx-phone.json"),
        include_str!("../contests/jarl-ww-rtty.json"),
        include_str!("../contests/uba-dx-ssb.json"),
        include_str!("../contests/uba-dx-cw.json"),
        include_str!("../contests/uba-psk63.json"),
        include_str!("../contests/uba-on-2m.json"),
        include_str!("../contests/uba-on-6m.json"),
        include_str!("../contests/uba-on-cw.json"),
        include_str!("../contests/uba-on-ssb.json"),
        include_str!("../contests/uba-spring-2m.json"),
        include_str!("../contests/uba-spring-6m.json"),
        include_str!("../contests/uba-spring-cw.json"),
        include_str!("../contests/uba-spring-ssb.json"),
        include_str!("../contests/darc-10.json"),
        include_str!("../contests/easter.json"),
        include_str!("../contests/darc-xmas.json"),
        include_str!("../contests/darc-wag.json"),
        include_str!("../contests/darc-ft4.json"),
        include_str!("../contests/k1usn-sst.json"),
        include_str!("../contests/k1usn-sso.json"),
        include_str!("../contests/bartg-rtty.json"),
        include_str!("../contests/bartg-sprint.json"),
        include_str!("../contests/bartg-sprint75.json"),
        include_str!("../contests/bartg-sprint-psk63.json"),
        include_str!("../contests/sartg-rtty.json"),
        include_str!("../contests/sartg-ny-rtty.json"),
        include_str!("../contests/ea-psk63.json"),
        include_str!("../contests/ea-ww-rtty.json"),
        include_str!("../contests/ea-majestad-cw.json"),
        include_str!("../contests/ea-majestad-ssb.json"),
        include_str!("../contests/ha-dx.json"),
        include_str!("../contests/ok-om-dx-cw.json"),
        include_str!("../contests/ok-om-dx-ssb.json"),
        include_str!("../contests/nrau-baltic-ssb.json"),
        include_str!("../contests/nrau-baltic-cw.json"),
        include_str!("../contests/9a-dx.json"),
        include_str!("../contests/spdxcontest.json"),
        include_str!("../contests/ukei-dx-cw.json"),
        include_str!("../contests/ukei-dx-ssb.json"),
        include_str!("../contests/ukeicc-80mssb.json"),
        include_str!("../contests/ukeicc-80mcw.json"),
        include_str!("../contests/agcw-hnyc.json"),
        include_str!("../contests/agcw-qrp-party.json"),
        include_str!("../contests/agcw-qrp.json"),
        include_str!("../contests/dtc.json"),
        include_str!("../contests/wia-australia-day.json"),
        include_str!("../contests/wia-australia-day-digital.json"),
        include_str!("../contests/eudx.json"),
        include_str!("../contests/yodxhf.json"),
        include_str!("../contests/lz-dx.json"),
        include_str!("../contests/eu-hf.json"),
        include_str!("../contests/sa10m.json"),
        include_str!("../contests/turkiye-hf.json"),
        include_str!("../contests/cqmmdx.json"),
        include_str!("../contests/africa-dx.json"),
        include_str!("../contests/awt.json"),
        include_str!("../contests/ap-sprint-cw.json"),
        include_str!("../contests/ap-sprint-ssb.json"),
        include_str!("../contests/yota.json"),
        include_str!("../contests/epc-ww-dx.json"),
        include_str!("../contests/rdxc.json"),
        include_str!("../contests/un-dx.json"),
        include_str!("../contests/trc-dx.json"),
        include_str!("../contests/trc-digi.json"),
        include_str!("../contests/dig-qso-party-cw.json"),
        include_str!("../contests/dig-qso-party-ssb.json"),
        include_str!("../contests/pacc.json"),
        include_str!("../contests/paccdigi.json"),
        include_str!("../contests/baltic-contest.json"),
        include_str!("../contests/kcj-topband.json"),
        include_str!("../contests/kcj.json"),
        include_str!("../contests/uft-qrp.json"),
        include_str!("../contests/eucw-160m.json"),
        include_str!("../contests/raem.json"),
        include_str!("../contests/yb-dx-ssb.json"),
        include_str!("../contests/yb-dx-rtty.json"),
        include_str!("../contests/mwc.json"),
        include_str!("../contests/rep-portugal-day-hf.json"),
        include_str!("../contests/labre-dx.json"),
        include_str!("../contests/moscow-champ-cw.json"),
        include_str!("../contests/moscow-champ-mixed.json"),
        include_str!("../contests/smolensk-cup.json"),
        include_str!("../contests/smolensk-cup-home.json"),
        include_str!("../contests/r6h-champ.json"),
        include_str!("../contests/r6h-champ-mixed.json"),
        include_str!("../contests/sp-pk.json"),
        include_str!("../contests/dig-pa.json"),
        include_str!("../contests/yo-digital-psk.json"),
        include_str!("../contests/yo-digital-rtty.json"),
        include_str!("../contests/vrza-wap.json"),
        include_str!("../contests/popov-cup-vhf.json"),
        include_str!("../contests/labre-rs-digi.json"),
        include_str!("../contests/nd-qso-party.json"),
        include_str!("../contests/yv-hf-ntl.json"),
        include_str!("../contests/was-county-qso-party.json"),
        include_str!("../contests/wia-ross-hull.json"),
        include_str!("../contests/batalha-do-jenipapo.json"),
        include_str!("../contests/gagarin.json"),
        include_str!("../contests/sangster-shield.json"),
        include_str!("../contests/nzart-memorial.json"),
        include_str!("../contests/jock-white-fd.json"),
        include_str!("../contests/wia-harry-angel.json"),
        include_str!("../contests/usi-qso-party.json"),
        include_str!("../contests/rdac.json"),
        include_str!("../contests/rsgb-afs-cw.json"),
        include_str!("../contests/rsgb-afs-ssb.json"),
        include_str!("../contests/rsgb-80m-cc-cw.json"),
        include_str!("../contests/rsgb-80m-cc-ssb.json"),
        include_str!("../contests/rsgb-80m-cc-data.json"),
        include_str!("../contests/rsgb-80m-aut-cw.json"),
        include_str!("../contests/rsgb-80m-aut-ssb.json"),
        include_str!("../contests/rsgb-80m-aut-data.json"),
        include_str!("../contests/rsgb-club-calls.json"),
        include_str!("../contests/rsgb-160-1st.json"),
        include_str!("../contests/rsgb-160-2nd.json"),
        include_str!("../contests/rsgb-commonwealth.json"),
        include_str!("../contests/rsgb-ft4.json"),
        include_str!("../contests/rsgb-ft4-international.json"),
        include_str!("../contests/rsgb-iota.json"),
        include_str!("../contests/rsgb-low-power.json"),
        include_str!("../contests/rsgb-nfd.json"),
        include_str!("../contests/rsgb-ssb-fd.json"),
        include_str!("../contests/rsgb-rolo-ssb.json"),
        include_str!("../contests/rsgb-rolo-cw.json"),
        include_str!("../contests/rsgb-eclipse-cw.json"),
        include_str!("../contests/pcc.json"),
        include_str!("../contests/psc.json"),
        include_str!("../contests/pdc.json"),
        include_str!("../contests/arsi-vu-dx.json"),
        include_str!("../contests/tmc-rtty.json"),
        include_str!("../contests/ha3ns-sprint.json"),
        include_str!("../contests/old-new-year.json"),
        include_str!("../contests/popov-memorial.json"),
        include_str!("../contests/russian-yl-om.json"),
        include_str!("../contests/rcc-cup.json"),
        include_str!("../contests/tisza-cup.json"),
        include_str!("../contests/rus-ww-psk.json"),
        include_str!("../contests/rus-ww-mm.json"),
        include_str!("../contests/rus-ww-digi.json"),
        include_str!("../contests/r3a-cup-digi.json"),
        include_str!("../contests/boanc.json"),
        include_str!("../contests/marconi-memorial.json"),
        include_str!("../contests/ntc-qp.json"),
        include_str!("../contests/agcw-ntc-qp.json"),
        include_str!("../contests/qrp-afield.json"),
        include_str!("../contests/cbnr.json"),
        include_str!("../contests/iaru-fd-r1-darc-cw.json"),
        include_str!("../contests/iaru-fd-r1-darc-ssb.json"),
        include_str!("../contests/russian-rtty.json"),
        include_str!("../contests/ntc-ap.json"),
        include_str!("../contests/rf-cup-ssb.json"),
        include_str!("../contests/rf-cup-cw.json"),
        include_str!("../contests/fareast-champ.json"),
        include_str!("../contests/mcd.json"),
        include_str!("../contests/rtc.json"),
        include_str!("../contests/ft8-activity-2m.json"),
        include_str!("../contests/ft8-activity-70cm.json"),
        include_str!("../contests/ft8-activity-23cm.json"),
        include_str!("../contests/fobb.json"),
        include_str!("../contests/microwave-sprint.json"),
        include_str!("../contests/iaru-r1-50.json"),
        include_str!("../contests/iaru-r1-70.json"),
        include_str!("../contests/iaru-r1-145.json"),
        include_str!("../contests/iaru-r1-uhf.json"),
        include_str!("../contests/iaru-r1-50-mgm.json"),
        include_str!("../contests/iaru-r1-70-mgm.json"),
        include_str!("../contests/marconi-memorial-vhf.json"),
        include_str!("../contests/agcw-vhf-uhf.json"),
        include_str!("../contests/rsgb-ukac-50.json"),
        include_str!("../contests/rsgb-ukac-70.json"),
        include_str!("../contests/rsgb-ukac-144.json"),
        include_str!("../contests/rsgb-ukac-432.json"),
        include_str!("../contests/rsgb-ukac-1296.json"),
        include_str!("../contests/rsgb-ukac-shf.json"),
        include_str!("../contests/rsgb-fmac-144.json"),
        include_str!("../contests/rsgb-fmac-432.json"),
        include_str!("../contests/rsgb-ftac-144.json"),
        include_str!("../contests/rsgb-ftac-432.json"),
        include_str!("../contests/rsgb-mgm.json"),
        include_str!("../contests/rsgb-afs-432.json"),
        include_str!("../contests/rsgb-afs-70.json"),
        include_str!("../contests/rsgb-afs-50.json"),
        include_str!("../contests/rsgb-afs-144.json"),
        include_str!("../contests/rsgb-trophy-432.json"),
        include_str!("../contests/rsgb-trophy-10g.json"),
        include_str!("../contests/rsgb-trophy-50.json"),
        include_str!("../contests/rsgb-trophy-70.json"),
        include_str!("../contests/rsgb-trophy-144.json"),
        include_str!("../contests/rsgb-trophy-1.2g.json"),
        include_str!("../contests/rsgb-trophy-2.3g.json"),
        include_str!("../contests/rsgb-cw-70.json"),
        include_str!("../contests/rsgb-cw-50.json"),
        include_str!("../contests/rsgb-cw-144.json"),
        include_str!("../contests/rsgb-may-144.json"),
        include_str!("../contests/rsgb-low-power-144.json"),
        include_str!("../contests/rsgb-low-power-432.json"),
        include_str!("../contests/rsgb-backpackers-1.json"),
        include_str!("../contests/rsgb-backpackers-2.json"),
        include_str!("../contests/rsgb-backpackers-3.json"),
        include_str!("../contests/rsgb-backpackers-4.json"),
        include_str!("../contests/rsgb-backpackers-5.json"),
        include_str!("../contests/rsgb-christmas-50.json"),
        include_str!("../contests/rsgb-christmas-70.json"),
        include_str!("../contests/rsgb-christmas-144.json"),
        include_str!("../contests/rsgb-christmas-432.json"),
        include_str!("../contests/rsgb-march.json"),
        include_str!("../contests/rsgb-may-uhf.json"),
        include_str!("../contests/rsgb-october-uhf.json"),
        include_str!("../contests/rsgb-vhf-nfd.json"),
        include_str!("../contests/rsgb-vhf-fixed.json"),
        include_str!("../contests/vrza-locator.json"),
        include_str!("../contests/spring-sprint-144.json"),
        include_str!("../contests/spring-sprint-222.json"),
        include_str!("../contests/spring-sprint-432.json"),
        include_str!("../contests/spring-sprint-50.json"),
        include_str!("../contests/spring-sprint-microwave.json"),
        include_str!("../contests/wia-vhf-uhf-fd.json"),
        include_str!("../contests/ward-hf.json"),
        include_str!("../contests/ward-vhf.json"),
        include_str!("../contests/inc.json"),
        include_str!("../contests/sral-christmas-cw.json"),
        include_str!("../contests/sral-christmas-ssb.json"),
        include_str!("../contests/sral-christmas-rtty.json"),
        include_str!("../contests/sral-autumn-cw.json"),
        include_str!("../contests/sral-autumn-ssb.json"),
        include_str!("../contests/sral-autumn-rtty.json"),
        include_str!("../contests/sral-easter-cw.json"),
        include_str!("../contests/sral-easter-ssb.json"),
        include_str!("../contests/sral-easter-rtty.json"),
        include_str!("../contests/sral-sainio-cw.json"),
        include_str!("../contests/sral-sainio-ssb.json"),
        include_str!("../contests/sral-sainio-rtty.json"),
        include_str!("../contests/sral-summer-cw.json"),
        include_str!("../contests/sral-summer-ssb.json"),
        include_str!("../contests/sral-summer-rtty.json"),
        include_str!("../contests/ssa-jultest.json"),
        include_str!("../contests/ssa-mt-cw.json"),
        include_str!("../contests/ssa-mt-ssb.json"),
        include_str!("../contests/nac-50.json"),
        include_str!("../contests/nac-70.json"),
        include_str!("../contests/nac-144.json"),
        include_str!("../contests/nac-432.json"),
        include_str!("../contests/nac-1296.json"),
        include_str!("../contests/nac-micro.json"),
        include_str!("../contests/nac-28.json"),
        include_str!("../contests/oz-nac-50.json"),
        include_str!("../contests/oz-nac-70.json"),
        include_str!("../contests/oz-nac-144.json"),
        include_str!("../contests/oz-nac-432.json"),
        include_str!("../contests/oz-nac-1296.json"),
        include_str!("../contests/oz-nac-micro.json"),
        include_str!("../contests/irts-80.json"),
        include_str!("../contests/aoee.json"),
        include_str!("../contests/wal.json"),
        include_str!("../contests/vmc.json"),
        include_str!("../contests/telefonitest.json"),
        include_str!("../contests/nrrl-winter-cw.json"),
        include_str!("../contests/nrrl-winter-ssb.json"),
        include_str!("../contests/cncw.json"),
        include_str!("../contests/cme.json"),
        include_str!("../contests/cnf.json"),
        include_str!("../contests/cns.json"),
        include_str!("../contests/sp-rop.json"),
        include_str!("../contests/cnus-cw.json"),
        include_str!("../contests/cnus-ssb.json"),
        include_str!("../contests/gacw-wwsa-cw.json"),
        include_str!("../contests/sp-dx-rtty.json"),
        include_str!("../contests/ig-ww-ry.json"),
        include_str!("../contests/scry.json"),
        include_str!("../contests/skmc.json"),
        include_str!("../contests/tesla.json"),
        include_str!("../contests/hsc-cw.json"),
        include_str!("../contests/latvian-open-mkey.json"),
        include_str!("../contests/rencontres-uft.json"),
        include_str!("../contests/wrt.json"),
        include_str!("../contests/nccc-sprint-rtty.json"),
        include_str!("../contests/darc-rtty.json"),
        include_str!("../contests/darc-hsw-cw.json"),
        include_str!("../contests/darc-hsw-ssb.json"),
        include_str!("../contests/darc-hsw-2m.json"),
        include_str!("../contests/darc-hsw-70cm.json"),
        include_str!("../contests/darc-thr-80-cw.json"),
        include_str!("../contests/darc-thr-80-ssb.json"),
        include_str!("../contests/darc-thr-2m.json"),
        include_str!("../contests/darc-thr-2m-fm.json"),
        include_str!("../contests/darc-thr-70cm.json"),
        include_str!("../contests/darc-thr-70cm-fm.json"),
        include_str!("../contests/darc-thr-micro.json"),
        include_str!("../contests/darc-thr-rtty.json"),
        include_str!("../contests/darc-thr-ft4.json"),
        include_str!("../contests/darc-hessen.json"),
        include_str!("../contests/darc-hessen-2m.json"),
        include_str!("../contests/darc-hessen-uhf.json"),
        include_str!("../contests/darc-bb-hf.json"),
        include_str!("../contests/darc-bb-vhf.json"),
        include_str!("../contests/darc-mvp-hf.json"),
        include_str!("../contests/darc-mvp-vhf.json"),
        include_str!("../contests/darc-rga.json"),
        include_str!("../contests/iparc-cw.json"),
        include_str!("../contests/iparc-ssb.json"),
        include_str!("../contests/co-qso-party.json"),
        include_str!("../contests/wv-qso-party.json"),
        include_str!("../contests/il-qso-party.json"),
        include_str!("../contests/nh-qso-party.json"),
        include_str!("../contests/hi-qso-party.json"),
        include_str!("../contests/sd-qso-party.json"),
        include_str!("../contests/de-qso-party.json"),
        include_str!("../contests/nj-qso-party.json"),
        include_str!("../contests/id-qso-party.json"),
        include_str!("../contests/vt-qso-party.json"),
        include_str!("../contests/ms-qso-party.json"),
        include_str!("../contests/yl-om-ssb.json"),
        include_str!("../contests/yl-om-cw.json"),
        include_str!("../contests/club-qso-party.json"),
        include_str!("../contests/skeeter-hunt.json"),
        include_str!("../contests/epc-qso-party.json"),
        include_str!("../contests/wia-jmmfd.json"),
        include_str!("../contests/wia-rd-east.json"),
        include_str!("../contests/wia-rd-central.json"),
        include_str!("../contests/wia-rd-west.json"),
        include_str!("../contests/wia-rd-zl.json"),
        include_str!("../contests/wia-vk-shires.json"),
        include_str!("../contests/alara.json"),
        include_str!("../contests/cq-we.json"),
        include_str!("../contests/mlota.json"),
        include_str!("../contests/wtzc.json"),
        include_str!("../contests/uksmg-summer-es.json"),
        include_str!("../contests/agcw-yl.json"),
        include_str!("../contests/srr-jr.json"),
        include_str!("../contests/popov-cup-youth.json"),
        include_str!("../contests/druzhba.json"),
        include_str!("../contests/ff.json"),
        include_str!("../contests/rus-champ-ssb.json"),
        include_str!("../contests/rus-champ-cw.json"),
        include_str!("../contests/asia-rus-champ.json"),
        include_str!("../contests/cq-m.json"),
        include_str!("../contests/4sqrp-sss.json"),
        include_str!("../contests/minitest-cw.json"),
        include_str!("../contests/ural-cup.json"),
        include_str!("../contests/ta-vhf-uhf.json"),
        include_str!("../contests/uksmg-winter-legacy.json"),
        include_str!("../contests/uksmg-winter-digital.json"),
        include_str!("../contests/hg-urh-ob.json"),
        include_str!("../contests/nzart-vhf-dx.json"),
        include_str!("../contests/nzart-vhf-low.json"),
        include_str!("../contests/nzart-vhf-microwave.json"),
        include_str!("../contests/nzart-vhf-field-day.json"),
        include_str!("../contests/darc-waedc-cw.json"),
        include_str!("../contests/darc-waedc-ssb.json"),
        include_str!("../contests/darc-waedc-rtty.json"),
        include_str!("../contests/pabekercw.json"),
        include_str!("../contests/pabekerssb.json"),
        include_str!("../contests/sarl-hf-phone.json"),
        include_str!("../contests/sarl-hf-digital.json"),
        include_str!("../contests/sarl-hf-cw.json"),
        include_str!("../contests/sarl-field-day.json"),
        include_str!("../contests/sarl-vhf-uhf-fm.json"),
        include_str!("../contests/sarl-80m-club.json"),
        include_str!("../contests/sarl-40m-club.json"),
        include_str!("../contests/sarl-20m-club.json"),
        include_str!("../contests/sarl-80m-qso.json"),
        include_str!("../contests/sarl-top-band.json"),
        include_str!("../contests/africa-ft4-dx.json"),
        include_str!("../contests/zs1-qso-party.json"),
        include_str!("../contests/zs2-qso-party.json"),
        include_str!("../contests/zs3-qso-party.json"),
        include_str!("../contests/zs4-qso-party.json"),
        include_str!("../contests/zs5-qso-party.json"),
        include_str!("../contests/sarl-youth.json"),
        include_str!("../contests/sarl-yl.json"),
        include_str!("../contests/sarl-newbie.json"),
        include_str!("../contests/qrp-arci-fall-qso.json"),
        include_str!("../contests/qrp-arci-spring-qso.json"),
        include_str!("../contests/qrp-arci-hoot-owl.json"),
        include_str!("../contests/qrp-arci-summer-homebrew.json"),
        include_str!("../contests/qrp-arci-holiday-homebrew.json"),
        include_str!("../contests/qrp-arci-topband.json"),
        include_str!("../contests/mi-qrp-labor-day.json"),
        include_str!("../contests/sp-otc.json"),
        include_str!("../contests/wwa.json"),
        include_str!("../contests/13-colonies.json"),
        include_str!("../contests/lda-40m.json"),
        include_str!("../contests/wab-1.8-phone.json"),
        include_str!("../contests/wab-3.5-phone.json"),
        include_str!("../contests/wab-7-phone.json"),
        include_str!("../contests/wab-50-phone.json"),
        include_str!("../contests/wab-144-phone.json"),
        include_str!("../contests/wab-dx.json"),
        include_str!("../contests/moon-145-mhz.json"),
        include_str!("../contests/moon-435-mhz.json"),
        include_str!("../contests/moon-50-mhz.json"),
        include_str!("../contests/moon-1.3-ghz.json"),
        include_str!("../contests/scwc.json"),
        include_str!("../contests/vidovdan.json"),
        include_str!("../contests/feld-hell.json"),
        include_str!("../contests/arrl-kids-day.json"),
        include_str!("../contests/ari-40-80.json"),
        include_str!("../contests/ari-sezioni.json"),
        include_str!("../contests/cqbbi.json"),
        include_str!("../contests/es-open-hf.json"),
        include_str!("../contests/es-ll-kv.json"),
        include_str!("../contests/rh-ob.json"),
        include_str!("../contests/r4w-champ.json"),
        include_str!("../contests/belarus-champ.json"),
        include_str!("../contests/istra-open.json"),
        include_str!("../contests/r0l-hf.json"),
        include_str!("../contests/ww-pmc.json"),
        include_str!("../contests/farroupilha.json"),
        include_str!("../contests/aram-50.json"),
        include_str!("../contests/ari-eme.json"),
        include_str!("../contests/rrtc.json"),
        include_str!("../contests/pga-test.json"),
        include_str!("../contests/arki-ukf.json"),
        include_str!("../contests/darc-r-hf.json"),
        include_str!("../contests/darc-r-vhf.json"),
        include_str!("../contests/fall-sprint-50.json"),
        include_str!("../contests/fall-sprint-144.json"),
        include_str!("../contests/fall-sprint-222.json"),
        include_str!("../contests/fall-sprint-432.json"),
        include_str!("../contests/mrai.json"),
        include_str!("../contests/tspota.json"),
        include_str!("../contests/wipota.json"),
        include_str!("../contests/qo100-sprint.json"),
        include_str!("../contests/sl-testen-cw.json"),
        include_str!("../contests/sl-testen-ssb.json"),
        include_str!("../contests/all-kanagawa.json"),
        include_str!("../contests/kanham.json"),
        include_str!("../contests/zimski-kup.json"),
        include_str!("../contests/hrk.json"),
        include_str!("../contests/kup-jadrana.json"),
        include_str!("../contests/holicky-pohar.json"),
        include_str!("../contests/qc-qso-party.json"),
        include_str!("../contests/edr-jul-ssb.json"),
        include_str!("../contests/edr-jul-cw.json"),
        include_str!("../contests/edr-nyt-ssb.json"),
        include_str!("../contests/edr-nyt-cw.json"),
        include_str!("../contests/zavod-cav.json"),
        include_str!("../contests/tawwdx-cw.json"),
        include_str!("../contests/tawwdx-rtty.json"),
        include_str!("../contests/tawwdx-ssb.json"),
        include_str!("../contests/xe-rtty.json"),
        include_str!("../contests/parla-cw.json"),
        include_str!("../contests/ea-qrp.json"),
        include_str!("../contests/ylac-50.json"),
        include_str!("../contests/ylac-70.json"),
        include_str!("../contests/ylac-144.json"),
        include_str!("../contests/ylac-432.json"),
        include_str!("../contests/ylac-1296.json"),
        include_str!("../contests/amsat-field-day.json"),
        include_str!("../contests/arrl-10-ghz.json"),
        include_str!("../contests/r4c-champ.json"),
        include_str!("../contests/inorc.json"),
        include_str!("../contests/omiss.json"),
        include_str!("../contests/bwqp.json"),
        include_str!("../contests/foc-mdqp.json"),
        include_str!("../contests/bccparty.json"),
        include_str!("../contests/rus-160.json"),
        include_str!("../contests/zombie.json"),
        include_str!("../contests/sasquatch.json"),
        include_str!("../contests/volta-rtty.json"),
        include_str!("../contests/wrtc.json"),
        include_str!("../contests/rcwc-rpx.json"),
        include_str!("../contests/firac-cw.json"),
        include_str!("../contests/firac-ssb.json"),
        include_str!("../contests/firac-vhf.json"),
        include_str!("../contests/bcc-ms.json"),
        include_str!("../contests/am-rally.json"),
        include_str!("../contests/skcc-k3y.json"),
        include_str!("../contests/fists-g3zqs.json"),
        include_str!("../contests/jlrs-hina.json"),
        include_str!("../contests/jlrs-party.json"),
        include_str!("../contests/minitest-rcwc.json"),
        include_str!("../contests/fspota.json"),
        include_str!("../contests/ok-dx-rtty.json"),
        include_str!("../contests/pw-144.json"),
        include_str!("../contests/pw-70.json"),
        include_str!("../contests/rttyops-weekend.json"),
        include_str!("../contests/agb-nemiga.json"),
        include_str!("../contests/agb-nysb.json"),
        include_str!("../contests/agb-party.json"),
        include_str!("../contests/ks-qso-party.json"),
        include_str!("../contests/ks-qso-party-ft.json"),
        include_str!("../contests/ar-qso-party.json"),
        include_str!("../contests/ur-dx.json"),
        include_str!("../contests/yudx.json"),
        include_str!("../contests/ref-cw.json"),
        include_str!("../contests/ref-ssb.json"),
        include_str!("../contests/ref-thf.json"),
        include_str!("../contests/ref-ddfm-50.json"),
        include_str!("../contests/nv-qso-party.json"),
        include_str!("../contests/7qp.json"),
        include_str!("../contests/in-qso-party.json"),
        include_str!("../contests/ok-qso-party.json"),
        include_str!("../contests/cp-qso-party.json"),
        include_str!("../contests/smirk.json"),
        include_str!("../contests/wapc-cw.json"),
        include_str!("../contests/wapc-ssb.json"),
        include_str!("../contests/rcwc-4-seasons.json"),
        include_str!("../contests/ua1dz-cup.json"),
        include_str!("../contests/wakeup-qrp-sprint.json"),
        include_str!("../contests/original-qrp.json"),
        include_str!("../contests/cqws.json"),
        include_str!("../contests/omac.json"),
        include_str!("../contests/holyland.json"),
        include_str!("../contests/sacw.json"),
        include_str!("../contests/samuel-morse.json"),
        include_str!("../contests/phone-weekly-test.json"),
        include_str!("../contests/ybdxpi-ft8.json"),
        include_str!("../contests/arlhs-christmas.json"),
        include_str!("../contests/arlhs-spring.json"),
        include_str!("../contests/ne-qso-party.json"),
        include_str!("../contests/du3my.json"),
    ]
    .iter()
    .map(|text| serde_json::from_str(text).expect("a tested definition"))
    .collect()
}

/// Write the parts of a received exchange into the fields ADIF has for them:
/// `CLASS`, `ARRL_SECT`, the zones, the name, the US state and the grid. A
/// field that is already filled in stays. An exchange that cannot be read adds
/// nothing.
pub fn fill_exchange_fields(qso: &mut Qso, definition: &ContestDefinition) {
    let typed = qso.srx.clone().unwrap_or_default();
    let lists = Lists::new(&definition.lists);
    let Ok(read) = read_listed(&definition.parts, &lists, &typed, None) else {
        return;
    };
    let forms = definition.parts.iter().flat_map(|p| p.forms());
    let mut taken = forms.flat_map(|p| &p.list);
    let states = taken.any(|list| list.starts_with("states"));
    for (kind, value) in read {
        match kind {
            PartKind::Class if qso.adif_value("CLASS").is_none() => {
                qso.set_adif_value("CLASS", Some(&value));
            }
            PartKind::Section
                if SECTIONS.contains(&value.as_str()) && qso.adif_value("ARRL_SECT").is_none() =>
            {
                qso.set_adif_value("ARRL_SECT", Some(&value));
            }
            PartKind::Zone => qso.cqz = qso.cqz.or(value.parse().ok()),
            PartKind::Name => qso.name = qso.name.take().or(Some(value)),
            PartKind::Location if is_us_state(&value) => {
                qso.state = qso.state.take().or(Some(value));
            }
            PartKind::List if states && is_us_state(&value) => {
                qso.state = qso.state.take().or(Some(value));
            }
            PartKind::Itu => qso.ituz = qso.ituz.or(value.parse().ok()),
            PartKind::Grid => qso.grid = qso.grid.take().or(Grid::parse(&value).ok()),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryPreview {
    pub dupe: bool,
    pub points: u32,
    pub new_multiplier: bool,
    /// The band-change limit logging the contact would break, worded for
    /// the operator. The logbook still logs it; the sponsor judges.
    pub band_change: Option<String>,
    /// What is missing or wrong in the received exchange.
    pub exchange: Option<String>,
    /// Why the contact would count for nothing, or for fewer points.
    pub not_counted: Option<String>,
}

/// What a spotted station would bring to the contest, as far as its call and
/// the spot tell. The exchange is not known before the contact.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SpotStanding {
    pub dupe: bool,
    /// The band and the mode count in this contest.
    pub counts: bool,
    /// Multipliers it would add, such as `new zone`.
    pub needs: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContestScore {
    pub qsos: usize,
    pub dupes: usize,
    pub points: u64,
    /// QTCs that count, a point each beside `points`.
    pub qtcs: u32,
    pub multipliers: usize,
    /// Contacts on a band or in a mode the contest does not have.
    pub not_counted: usize,
    /// Contacts whose points depend on a country that is not known. They
    /// have no points yet.
    pub unplaced: usize,
    /// What the points and multipliers are multiplied by for power and
    /// objectives, and the points added after that.
    pub factor: u64,
    /// What `factor` is divided by.
    pub factor_over: u64,
    pub bonus: u64,
    /// Below zero when the rules count that way. The parts of it above have
    /// no sign.
    pub total: i64,
}

/// One band's part of the score. Dupes and contacts that do not count are
/// left out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BandScore {
    /// `20M`, or empty for contacts without a band.
    pub band: &'static str,
    pub qsos: usize,
    pub points: u64,
    pub multipliers: usize,
}

/// The part of the score made on one band in one kind of mode, as a live
/// scoreboard has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardRow {
    /// `20M`, or empty for contacts without a band.
    pub band: &'static str,
    /// `CW`, `PH`, `RTTY` or `DIGI`.
    pub mode: &'static str,
    pub qsos: usize,
    pub points: u64,
    /// How many of each kind the contacts were the first to bring, by the
    /// scoreboard's words for them.
    pub multipliers: BTreeMap<&'static str, usize>,
}

/// One contact as a log for the sponsor has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Judged {
    pub dupe: bool,
    /// `None` when it does not count, or something for the points is missing.
    pub points: Option<u32>,
    pub new_square: bool,
    pub new_country: bool,
    pub new_exchange: bool,
    pub sent: Told,
    pub received: Told,
}

/// An exchange in its parts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub number: Option<u32>,
    pub grid: Option<Grid>,
    /// All but the report, the number and the locator.
    pub rest: String,
}

#[derive(Clone, Debug)]
pub struct ContestSession {
    rules: ContestRules,
    qsos: Vec<Qso>,
    qtcs: Vec<QtcSeries>,
}

impl ContestSession {
    pub fn new(rules: ContestRules) -> Self {
        Self {
            rules,
            qsos: Vec::new(),
            qtcs: Vec::new(),
        }
    }

    pub fn rules(&self) -> &ContestRules {
        &self.rules
    }

    fn push(&mut self, qso: Qso) {
        if let Some(hours) = self.rules.stretch_hours {
            // One that the operator left out did not start the entry.
            if qso.adif_value(LEFT_OUT_FIELD) != Some("Y") {
                let end = minute_of(&qso) + i64::from(hours) * 60;
                let before = self.rules.stretch_end.unwrap_or(end);
                self.rules.stretch_end = Some(before.min(end));
            }
        }
        self.qsos.push(qso);
    }

    pub fn qsos(&self) -> &[Qso] {
        &self.qsos
    }

    /// The QTC series sent and received.
    pub fn qtcs(&self) -> &[QtcSeries] {
        &self.qtcs
    }

    pub fn add_qtc(&mut self, series: QtcSeries) {
        self.qtcs.push(series);
    }

    /// The contacts that count, without repeats.
    pub(crate) fn countable(&self) -> impl Iterator<Item = &Qso> {
        let mut worked = Worked::default();
        self.qsos
            .iter()
            .filter(move |qso| self.rules.not_counted(qso).is_none() && worked.add(self, qso))
    }

    /// What a contact is worth after those in `worked`.
    fn points(&self, worked: &Worked, qso: &Qso) -> Option<u32> {
        let points = self.rules.points(qso)?;
        let again = self.rules.second_mode > 0 && worked.in_another_mode(self, qso);
        Some(points + if again { self.rules.second_mode } else { 0 })
    }

    pub fn check(&self, qso: &Qso) -> EntryPreview {
        let dupe = self.dupe_of(qso).is_some();
        let refused = self.rules.not_counted(qso);
        let counts = !dupe && refused.is_none();
        let points = if self.rules.second_mode > 0 {
            self.points(&self.so_far().0, qso)
        } else {
            self.rules.points(qso)
        };
        EntryPreview {
            dupe,
            points: if counts { points.unwrap_or(0) } else { 0 },
            new_multiplier: counts && self.multiplier_is_new(qso),
            band_change: self.band_change_warning(qso),
            exchange: (!self.rules.parts.is_empty())
                .then(|| {
                    let typed = qso.srx.as_deref().unwrap_or("");
                    let prefix = qso.adif_value(PREFIX_FIELD);
                    read_listed(&self.rules.parts, &self.rules.lists, typed, prefix).err()
                })
                .flatten(),
            not_counted: refused.or_else(|| {
                (counts && points.is_none()).then(|| {
                    if self.rules.scoring.iter().any(|r| r.distance.is_some()) {
                        "no points yet: needs both grid squares".into()
                    } else if self.rules.scoring.iter().any(|r| r.degrees) {
                        "no points yet: needs the coordinates of both stations, such as 57N85O"
                            .into()
                    } else if self.rules.scoring.iter().any(|r| r.tens) {
                        "no points yet: needs the number of both stations, such as 69001".into()
                    } else if self.rules.scoring.iter().any(|r| r.per_number.is_some()) {
                        "no points yet: needs the number the other station sends".into()
                    } else if self.rules.home.is_none() {
                        "no points yet: needs the station call and a country file".into()
                    } else {
                        "no points yet: the country of this call is not known".into()
                    }
                })
            }),
        }
    }

    /// The limit `qso` would break by changing band, if any. Dupes count:
    /// they were transmissions on the band. Each transmitter has a limit of
    /// its own.
    pub fn band_change_warning(&self, qso: &Qso) -> Option<String> {
        if self.rules.band_limits.is_empty() {
            return None;
        }
        let band = qso.band?;
        let at = minute_of(qso);
        let transmitter = qso.adif_value(TRANSMITTER_FIELD);
        let mut before: Vec<&Qso> = self
            .qsos
            .iter()
            .filter(|q| q.band.is_some() && minute_of(q) <= at)
            .filter(|q| q.adif_value(TRANSMITTER_FIELD) == transmitter)
            .collect();
        before.sort_by_key(|q| minute_of(q));
        let last = before.last()?;
        if last.band == Some(band) {
            return None;
        }
        for limit in &self.rules.band_limits {
            if let Some(stay) = limit.minutes_on_band {
                // When the station arrived on the band it is leaving.
                let arrived = before
                    .iter()
                    .rev()
                    .take_while(|q| q.band == last.band)
                    .last()
                    .map(|q| minute_of(q))
                    .unwrap_or(at);
                if at - arrived < i64::from(stay) {
                    let free = arrived + i64::from(stay);
                    return Some(format!(
                        "{stay}-minute rule: on {} since {}, so change band at {} or later",
                        last.band
                            .map(|b| b.as_adif().to_ascii_lowercase())
                            .unwrap_or_default(),
                        clock(arrived),
                        clock(free),
                    ));
                }
            }
            if let Some(most) = limit.per_hour {
                let hour = at.div_euclid(60);
                let earlier = before
                    .windows(2)
                    .filter(|w| w[0].band != w[1].band && minute_of(w[1]).div_euclid(60) == hour)
                    .count() as u32;
                if earlier >= most {
                    return Some(format!(
                        "band change {} in the {:02}00 hour; the limit is {most}",
                        earlier + 1,
                        hour.rem_euclid(24),
                    ));
                }
            }
        }
        None
    }

    /// Add a contact without looking at what it brings.
    pub fn add(&mut self, qso: Qso) {
        self.push(qso);
    }

    /// The indexes of the contacts the contest gives nothing for, on a band
    /// or in a mode it does not have.
    pub fn not_counted(&self) -> Vec<usize> {
        (0..self.qsos.len())
            .filter(|&i| self.rules.not_counted(&self.qsos[i]).is_some())
            .collect()
    }

    /// The exchange of the latest contact that has one.
    pub fn last_received(&self) -> Option<String> {
        let told = self.qsos.iter().enumerate().filter_map(|(i, q)| {
            let said = q.srx.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
            Some(((q.qso_date, q.time_on, i), said))
        });
        told.max().map(|(_, said)| said.to_ascii_uppercase())
    }

    /// One more than the highest serial number sent, when the exchange has
    /// one.
    pub fn next_serial(&self) -> Option<u32> {
        let sent = self.serial_reader()?;
        Some(self.qsos.iter().filter_map(sent).max().unwrap_or(0) + 1)
    }

    /// The next serial number of each band that has one, when every band
    /// counts by itself. A band that is not here starts at 1.
    pub fn next_serials(&self) -> Option<BTreeMap<&'static str, u32>> {
        let sent = self
            .serial_reader()
            .filter(|_| self.rules.serial_per_band)?;
        let mut next = BTreeMap::new();
        for qso in &self.qsos {
            if let Some((band, number)) = qso.band.zip(sent(qso)) {
                let known = next.entry(band.as_adif()).or_insert(0);
                *known = (*known).max(number + 1);
            }
        }
        Some(next)
    }

    /// Reads the serial number a contact was sent.
    fn serial_reader(&self) -> Option<impl Fn(&Qso) -> Option<u32>> {
        let at = self
            .rules
            .parts
            .iter()
            .position(|p| p.forms().iter().any(|f| f.kind == PartKind::Serial))
            .or(self.rules.serial_at)?;
        let forms = self.rules.parts.get(at).map(|p| p.forms());
        let figures = forms.and_then(|f| f.iter().find_map(|f| f.figures));
        // Figures of the entrant's own before the number, as the zone in `3#`.
        let sent = self.rules.sent.as_deref().unwrap_or("");
        let sent = sent.split_whitespace().nth(at).unwrap_or("");
        let own = sent.split_once('#').map_or("", |(own, _)| own);
        let own = own.bytes().all(|b| b.is_ascii_digit()).then_some(own);
        let own = own.unwrap_or("").to_string();
        Some(move |q: &Qso| {
            let word = q.stx.as_deref()?.split_whitespace().nth(at)?;
            let word = word.strip_prefix(own.as_str())?;
            word.get(..figures.unwrap_or(word.len()))?.parse().ok()
        })
    }

    /// What each band has brought, lowest band first. A multiplier that counts
    /// once in the contest belongs to the band it was first worked on.
    pub fn by_band(&self) -> Vec<BandScore> {
        let (mut worked, mut mults) = (Worked::default(), Multipliers::default());
        let mut bands: BTreeMap<Option<Band>, BandScore> = BTreeMap::new();
        for qso in &self.qsos {
            if self.rules.not_counted(qso).is_some() || !worked.add(self, qso) {
                continue;
            }
            let row = bands.entry(qso.band).or_insert_with(|| BandScore {
                band: qso.band.map_or("", |b| b.as_adif()),
                ..BandScore::default()
            });
            row.qsos += 1;
            row.points += u64::from(self.points(&worked, qso).unwrap_or(0));
            for key in self.multiplier_keys(qso) {
                row.multipliers += mults.add(&self.rules, key);
            }
        }
        bands.into_values().collect()
    }

    /// The same by band and kind of mode, for a live scoreboard. Multipliers
    /// that only add points are left out.
    pub fn board(&self) -> Vec<BoardRow> {
        let (mut worked, mut mults) = (Worked::default(), Multipliers::default());
        let mut rows: BTreeMap<(Option<Band>, &str), BoardRow> = BTreeMap::new();
        for qso in &self.qsos {
            if self.rules.not_counted(qso).is_some() || !worked.add(self, qso) {
                continue;
            }
            let mode = match qso.mode.as_ref().map_or("DG", |m| m.cabrillo()) {
                "CW" => "CW",
                "PH" | "FM" => "PH",
                "RY" => "RTTY",
                _ => "DIGI",
            };
            let row = rows.entry((qso.band, mode)).or_insert_with(|| BoardRow {
                band: qso.band.map_or("", |b| b.as_adif()),
                mode,
                ..BoardRow::default()
            });
            row.qsos += 1;
            row.points += u64::from(self.points(&worked, qso).unwrap_or(0));
            for key in self.multiplier_keys(qso) {
                let brought = rule_at(&self.rules, &key)
                    .filter(|(_, rule)| rule.bonus.is_none())
                    .map(|(_, rule)| (rule.kind.board(), rule.worth as usize, rule.group));
                let new = mults.wants(&self.rules, &key);
                let more = mults.add(&self.rules, key);
                let brought = brought.filter(|&(_, _, group)| new && (group == 1 || more > 0));
                if let Some((kind, worth, _)) = brought {
                    *row.multipliers.entry(kind).or_insert(0) += worth;
                }
            }
        }
        rows.into_values().collect()
    }

    pub fn log(&mut self, qso: Qso) -> EntryPreview {
        let preview = self.check(&qso);
        self.push(qso);
        preview
    }

    pub fn score(&self) -> ContestScore {
        self.amounts().0
    }

    /// The score, and its total without a sign.
    fn amounts(&self) -> (ContestScore, u64) {
        let (mut worked, mut mults) = (Worked::default(), Multipliers::default());
        let (mut points, mut extra) = (0u64, BTreeMap::new());
        let mut days: BTreeMap<_, u64> = BTreeMap::new();
        let (mut dupes, mut not_counted, mut unplaced) = (0usize, 0usize, 0usize);
        for (index, qso) in self.qsos.iter().enumerate() {
            if self.rules.not_counted(qso).is_some() {
                not_counted += 1;
                continue;
            }
            if !worked.add(self, qso) {
                dupes += 1;
                continue;
            }
            match self.points(&worked, qso) {
                Some(p) => {
                    points += u64::from(p);
                    *days.entry(qso.qso_date).or_insert(0) += u64::from(p);
                }
                None => unplaced += 1,
            }
            for key in self.multiplier_keys(qso) {
                mults.add(&self.rules, key);
            }
            extra.extend(self.station_bonuses(qso, index));
        }
        let multipliers = mults.count.max(self.rules.least_multipliers as usize)
            + self.rules.claimed_multipliers as usize;
        let qtcs = self.qtc_points();
        let counted = self.rules.best_days.map_or(points, |best| {
            let mut days: Vec<u64> = days.into_values().collect();
            days.sort_unstable_by(|a, b| b.cmp(a));
            days.into_iter().take(best as usize).sum()
        });
        let worth = counted + u64::from(qtcs);
        let total = if self.rules.multipliers.iter().all(|m| m.bonus.is_some()) {
            worth
        } else {
            worth.saturating_mul(multipliers as u64)
        };
        let apart = self.rules.multipliers.iter().enumerate();
        let total = apart
            .filter(|(_, rule)| rule.factor)
            .fold(total, |t, (i, rule)| {
                let count = mults.by_rule.get(&i).copied().unwrap_or(0);
                t.saturating_mul(u64::from(count * rule.worth))
            });
        let qsos = self.qsos.len() - dupes - not_counted;
        let mut factor = self.rules.factor.max(1);
        if self.rules.multiply_by_qsos && !self.rules.band_sums && self.rules.sums.is_empty() {
            factor = factor.saturating_mul(qsos.max(1) as u64);
        }
        let bonus = self.rules.bonus + mults.bonus + extra.values().sum::<u64>();
        let factor_over = self.rules.factor_over.max(1);
        let total = if self.rules.band_sums || !self.rules.sums.is_empty() {
            self.sum_of_parts()
        } else {
            total
        };
        let total = (total.saturating_mul(factor) / factor_over).saturating_add(bonus);
        let signed = i64::try_from(total).unwrap_or(i64::MAX);
        let score = ContestScore {
            qsos,
            dupes,
            points,
            qtcs,
            multipliers,
            not_counted,
            unplaced,
            factor,
            factor_over,
            bonus,
            total: if self.rules.negative { -signed } else { signed },
        };
        (score, total)
    }

    /// What the bands, or the parts the rules name, score by themselves,
    /// without claims and bonuses.
    fn sum_of_parts(&self) -> u64 {
        let bands: BTreeSet<Band> = self.qsos.iter().filter_map(|q| q.band).collect();
        let parts: Vec<Self> = if self.rules.band_sums {
            bands.into_iter().map(|band| self.on_band(band)).collect()
        } else {
            let sums = self.rules.sums.iter();
            sums.map(|sum| self.where_holds(sum)).collect()
        };
        let alone = |mut session: Self| {
            session.rules.band_sums = false;
            session.rules.sums.clear();
            (session.rules.factor, session.rules.factor_over) = (0, 0);
            session.rules.bonus = 0;
            let (score, total) = session.amounts();
            total - score.bonus
        };
        let mut scores: Vec<u64> = parts.into_iter().map(alone).collect();
        if let Some(best) = self.rules.best_sums {
            scores.sort_unstable_by(|a, b| b.cmp(a));
            scores.truncate(best as usize);
        }
        scores.into_iter().sum()
    }

    /// The contacts a condition holds for as an entry of their own.
    fn where_holds(&self, condition: &Condition) -> Self {
        let held = |q: &&Qso| self.rules.holds(condition, q) == Some(true);
        Self {
            rules: self.rules.clone(),
            qsos: self.qsos.iter().filter(held).cloned().collect(),
            qtcs: Vec::new(),
        }
    }

    /// The contacts of one band as an entry of their own, by the same rules.
    pub fn on_band(&self, band: Band) -> Self {
        let on = |q: &&Qso| q.band == Some(band);
        Self {
            rules: self.rules.clone(),
            qsos: self.qsos.iter().filter(on).cloned().collect(),
            qtcs: Vec::new(),
        }
    }

    /// What each contact is worth and what it was the first to bring, in the
    /// order of the session.
    pub fn judged(&self) -> Vec<Judged> {
        let mut worked = Worked::default();
        let (mut squares, mut countries) = (BTreeSet::new(), BTreeSet::new());
        let mut exchanges = BTreeSet::new();
        let judge = |qso: &Qso| {
            let counts = self.rules.not_counted(qso).is_none();
            let dupe = counts && !worked.add(self, qso);
            let points = self.points(&worked, qso);
            let points = points.filter(|_| counts && !dupe);
            let sent = self.told(self.rules.sent_in(qso), None);
            let prefix = qso.adif_value(PREFIX_FIELD);
            let received = self.told(qso.srx.as_deref().unwrap_or(""), prefix);
            let first = |seen: &mut BTreeSet<String>, what: Option<String>| {
                let what = what.filter(|w| !w.is_empty() && points.is_some());
                what.is_some_and(|w| seen.insert(w))
            };
            let square = received.grid.as_ref().map(|g| g.square().to_string());
            let country = qso.dxcc.map(|n| n.to_string());
            Judged {
                dupe,
                points,
                new_square: first(&mut squares, square),
                new_country: first(&mut countries, country),
                new_exchange: first(&mut exchanges, Some(received.rest.clone())),
                sent,
                received,
            }
        };
        self.qsos.iter().map(judge).collect()
    }

    /// The points a new one of a kind of multiplier adds, when it adds
    /// points.
    pub fn bonus_for(&self, kinds: &[Multiplier]) -> u32 {
        let mut rules = self.rules.multipliers.iter();
        let rule = rules.find(|m| kinds.contains(&m.kind) && m.bonus.is_some());
        rule.and_then(|m| m.bonus).unwrap_or(0)
    }

    /// What the kilometres of a band are multiplied by.
    pub fn band_times(&self, band: Band) -> u32 {
        let mut rules = self.rules.scoring.iter();
        let on = |c: &Condition| c.bands.is_empty() || names_band(&c.bands, band);
        let rule = rules.find(|r| on(&r.when) && r.distance.is_some());
        let whole = rule.and_then(|r| r.distance.as_ref().filter(|d| d.over == 1));
        whole.map_or(1, |d| d.times)
    }

    /// The number, the locator and the rest of an exchange.
    fn told(&self, exchange: &str, prefix: Option<&str>) -> Told {
        let mut told = Told::default();
        let read = read_listed(&self.rules.parts, &self.rules.lists, exchange, prefix);
        let words: Vec<(PartKind, String)> = read.unwrap_or_else(|_| {
            // One that does not read whole still has its number and locator.
            let kind = |word: &str| {
                if grid_of(word).is_some() {
                    PartKind::Grid
                } else if word.bytes().all(|b| b.is_ascii_digit()) {
                    PartKind::Serial
                } else {
                    PartKind::Word
                }
            };
            let words = exchange.split_whitespace();
            words.map(|w| (kind(w), w.to_ascii_uppercase())).collect()
        });
        for (kind, word) in words {
            match kind {
                PartKind::Serial if told.number.is_none() => told.number = word.parse().ok(),
                PartKind::Grid if told.grid.is_none() => told.grid = grid_of(&word),
                _ => {
                    if !told.rest.is_empty() {
                        told.rest.push(' ');
                    }
                    told.rest.push_str(&word);
                }
            }
        }
        told
    }

    /// The bonus stations a contact is with, each as what it may count for
    /// only once, and its points.
    fn station_bonuses(&self, qso: &Qso, index: usize) -> Vec<(String, u64)> {
        let call = qso.call.as_str();
        let on = |bands: &[String]| {
            bands.is_empty() || qso.band.is_some_and(|band| names_band(bands, band))
        };
        let mut brought = Vec::new();
        for (i, bonus) in self.rules.bonus_stations.iter().enumerate() {
            let mut calls = bonus.calls.iter().map(String::as_str);
            let named = calls.find(|c| names_call(&[c.to_string()], call));
            let received = self.rules.listed_part(qso.srx.as_deref().unwrap_or(""));
            let sent = self.rules.lists.in_exchange(&bonus.received, &received);
            let named = named.or(sent.map(|_| call));
            if let Some(named) = named.filter(|_| on(&bonus.bands)) {
                let scope = if bonus.per_qso {
                    index.to_string()
                } else {
                    self.scope(qso, bonus.per)
                };
                let key = format!("{i}|{scope}|{named}");
                brought.push((key, u64::from(bonus.points)));
            }
        }
        brought
    }

    /// What of the band and the mode group makes something count again.
    fn scope(&self, qso: &Qso, per: MultiplierScope) -> String {
        let (band, _) = self.rules.band_key(qso);
        match per {
            MultiplierScope::Contest => String::new(),
            MultiplierScope::Band => band.to_string(),
            MultiplierScope::Mode => self.rules.mode_key(qso).to_string(),
            MultiplierScope::BandMode => format!("{band} {}", self.rules.mode_key(qso)),
            MultiplierScope::Slot => self.time_slot(qso),
            MultiplierScope::BandSlot => format!("{band} {}", self.time_slot(qso)),
            MultiplierScope::BandModeSlot => {
                let mode = self.rules.mode_key(qso);
                format!("{band} {mode} {}", self.time_slot(qso))
            }
        }
    }

    /// Look at many spots at once, with one pass over the log.
    pub fn standings(&self, spots: &[Qso]) -> Vec<SpotStanding> {
        let (worked, known) = self.so_far();
        spots
            .iter()
            .map(|spot| {
                let counts = self.rules.not_counted(spot).is_none();
                let dupe = worked.has(self, spot);
                let mut needs = Vec::new();
                for key in self.multiplier_keys(spot) {
                    let rule = rule_at(&self.rules, &key).map(|(_, rule)| rule);
                    let need = format!("new {}", rule.map_or("multiplier", MultiplierRule::word));
                    let new = counts && !dupe && known.wants(&self.rules, &key);
                    if new && !needs.contains(&need) {
                        needs.push(need);
                    }
                }
                SpotStanding {
                    dupe,
                    counts,
                    needs,
                }
            })
            .collect()
    }

    /// The earlier contact `qso` would repeat under the contest's dupe rule.
    pub fn dupe_of(&self, qso: &Qso) -> Option<&Qso> {
        let (key, place) = (self.dupe_key(qso), self.their_place(qso));
        let again = self.rules.again_minutes.is_some() || self.rules.again_after_another;
        if again && !self.so_far().0.has(self, qso) {
            return None;
        }
        self.qsos.iter().find(|q| {
            self.dupe_key(q) == key
                && self.rules.too_soon(minute_of(q), minute_of(qso))
                && self.same_place(&self.their_place(q), &place, qso)
                && self.rules.not_counted(q).is_none()
        })
    }

    /// What has been worked, and the multipliers it brought.
    fn so_far(&self) -> (Worked, Multipliers) {
        let (mut worked, mut known) = (Worked::default(), Multipliers::default());
        for logged in &self.qsos {
            if self.rules.not_counted(logged).is_none() && worked.add(self, logged) {
                for key in self.multiplier_keys(logged) {
                    known.add(&self.rules, key);
                }
            }
        }
        (worked, known)
    }

    /// The stretch of `slotMinutes` the contact is in, or the period between
    /// two pauses.
    fn time_slot(&self, qso: &Qso) -> String {
        if self.rules.again_after_pause {
            let minute = minute_of(qso);
            let ends = self.rules.pauses.iter().map(|p| p.ended_before(minute));
            return ends.max().map_or(String::new(), |end| end.to_string());
        }
        self.rules.slot_minutes.map_or(String::new(), |minutes| {
            let minute = minute_of(qso) - i64::from(self.rules.slot_start);
            minute.div_euclid(i64::from(minutes)).to_string()
        })
    }

    /// What makes a contact a repeat, before the other station's place.
    fn dupe_key(&self, qso: &Qso) -> String {
        let (band, together) = self.rules.band_key(qso);
        let mode = self.rules.mode_key(qso);
        let slot = match self.rules.dupe {
            _ if together => band.to_string(),
            DupeScope::BandMode => format!("{band}|{mode}"),
            DupeScope::BandAdif => {
                let mode = qso
                    .submode
                    .as_deref()
                    .or_else(|| qso.mode.as_ref().map(Mode::as_adif))
                    .unwrap_or("");
                format!("{band}|{}", mode.to_ascii_uppercase())
            }
            DupeScope::Band => band.to_string(),
            DupeScope::BandDigital => {
                let digital = matches!(self.rules.group(qso), "DG" | "RY");
                format!("{band}|{digital}")
            }
            DupeScope::Contest => String::new(),
            DupeScope::Satellite => {
                let name = qso.satellite().unwrap_or("").to_ascii_uppercase();
                if qso.mode.as_ref().is_some_and(|m| m.as_adif() == "FM") {
                    return format!("|{name} {band}|FM");
                }
                format!("{name} {band}|{mode}")
            }
        };
        let place = if self.rules.rover {
            self.rules.my_place(qso)
        } else {
            String::new()
        };
        let time = self.time_slot(qso);
        let call = self.rules.same_station.of(qso.call.as_str());
        format!("{call}|{slot}|{place}|{time}")
    }

    /// The place the other station counts from, when it may move. One
    /// signing portable or mobile that has not given its place yet may be
    /// anywhere.
    fn their_place(&self, qso: &Qso) -> String {
        if self.rules.moved_km.is_some() {
            let square = |grid: Option<Grid>| grid.map_or(String::new(), |g| g.as_str().into());
            let (mine, theirs) = (self.rules.my_grid(qso), their_grid(qso));
            return format!("{}|{}", square(mine), square(theirs));
        }
        if self.rules.their_county {
            let county = qso.adif_value("CNTY").filter(|_| signs_portable(qso));
            return county.and_then(crate::county_key).unwrap_or_default();
        }
        let moves = self.rules.every_place || signs_portable(qso);
        if self.rules.their_place.is_empty() || !moves {
            return String::new();
        }
        self.rules.their_place_in(qso)
    }

    /// Whether a contact from `place` is from where an earlier one was. A
    /// fixed station whose place is not typed yet may be in any of them.
    fn same_place(&self, worked: &str, place: &str, qso: &Qso) -> bool {
        let anywhere = |place: &str| place.is_empty() && !signs_portable(qso);
        let Some(km) = self.rules.moved_km else {
            return worked == place || anywhere(place);
        };
        let near = |(worked, now): (&str, &str)| match (grid_of(worked), grid_of(now)) {
            (Some(worked), Some(now)) => worked.km_to(&now) < f64::from(km),
            _ => worked == now || anywhere(now),
        };
        let both = worked.split_once('|').zip(place.split_once('|'));
        both.is_some_and(|(w, p)| near((w.0, p.0)) && near((w.1, p.1)))
    }

    /// Every multiplier `qso` counts toward, each tagged with its rule and scope.
    fn multiplier_keys(&self, qso: &Qso) -> Vec<String> {
        self.rules
            .multipliers
            .iter()
            .enumerate()
            .filter(|(_, rule)| {
                let when = rule.when.as_ref();
                when.is_none_or(|when| self.rules.holds(when, qso) == Some(true))
            })
            .flat_map(|(i, rule)| {
                let scope = self.scope(qso, rule.per);
                let scope = if rule.per_place {
                    format!("{scope} {}", self.rules.my_place(qso))
                } else {
                    scope
                };
                let mut found = self.counted(qso, rule);
                if rule.own {
                    let mut mine = qso.clone();
                    mine.srx = Some(self.rules.sent_in(qso).to_string());
                    if rule.kind == Multiplier::LastCharacter {
                        // Nothing is known of the entrant's letter without a call.
                        let home = self.rules.home.as_ref();
                        match home.and_then(|home| Callsign::parse(&home.call).ok()) {
                            Some(call) => mine.call = call,
                            None => mine = qso.clone(),
                        }
                    }
                    found.extend(self.counted(&mine, rule));
                }
                found
                    .into_iter()
                    .map(move |key| format!("{i}|{scope}|{key}"))
            })
            .collect()
    }

    /// What the contact counts as for one multiplier.
    fn counted(&self, qso: &Qso, rule: &MultiplierRule) -> Vec<String> {
        let rules = &self.rules;
        match rule.kind {
            Multiplier::List => {
                let received = rules.listed_part(qso.srx.as_deref().unwrap_or(""));
                let words = received.split(|c: char| c.is_whitespace() || "/,".contains(c));
                // A grid square has letters, but is no DOK or other word.
                let squares = !rules.parts.iter().any(|p| p.kind == PartKind::Grid)
                    || rule.list.iter().any(|name| name == "grid");
                let words = words.filter(|word| squares || grid_of(word).is_none());
                let found = words.filter_map(|word| rules.lists.place(&rule.list, word));
                if rule.first_letter {
                    let first = |word: String| word.chars().find(char::is_ascii_alphabetic);
                    return found.filter_map(first).map(String::from).collect();
                }
                found.collect()
            }
            Multiplier::OwnGrid => {
                let sent = rules.sent_in(qso).split_whitespace().find_map(grid_of);
                let mine = || grid_of(qso.adif_value("MY_GRIDSQUARE")?);
                let mine = sent.or_else(mine);
                mine.iter().map(|g| g.square().to_string()).collect()
            }
            Multiplier::Itu => {
                let sent = rules.received(qso, PartKind::Itu);
                // A headquarters station sends its society, not its zone.
                let told = qso.srx.as_deref().is_some_and(|s| !s.trim().is_empty());
                let zone = sent.and_then(|z| z.parse::<u8>().ok());
                let zone = zone.or(qso.ituz.filter(|_| !told));
                zone.iter().map(u8::to_string).collect()
            }
            // With the exchange described, the zone is where it says.
            Multiplier::Zone if rules.parts.len() > 1 => {
                let sent = rules.received(qso, PartKind::Zone);
                let zone = sent.and_then(|z| z.parse::<u8>().ok()).or(qso.cqz);
                zone.iter().map(u8::to_string).collect()
            }
            Multiplier::Region => rules.region(qso, rule).into_iter().collect(),
            Multiplier::Call => vec![rules.same_station.of(qso.call.as_str())],
            Multiplier::Dxcc | Multiplier::Country if !rule.regions.is_empty() => {
                match rules.region(qso, rule) {
                    Some(region) => vec![format!("region {region}")],
                    None => multiplier_keys(qso, rule.kind),
                }
            }
            kind => multiplier_keys(qso, kind),
        }
    }

    fn multiplier_is_new(&self, qso: &Qso) -> bool {
        let keys = self.multiplier_keys(qso);
        if keys.is_empty() {
            return false;
        }
        let (_, known) = self.so_far();
        keys.iter().any(|key| known.wants(&self.rules, key))
    }
}

/// Whether the call says the station is portable or mobile.
fn signs_portable(qso: &Qso) -> bool {
    qso.call.as_str().contains('/')
}

/// The stations worked, each with the places it was worked in and the minute
/// it last counted there.
#[derive(Default)]
struct Worked {
    stations: BTreeMap<String, BTreeMap<String, i64>>,
    /// The station and band of the last contact.
    last: String,
    /// The modes each station was worked in on each band, when more than one
    /// is worth more.
    modes: BTreeMap<(String, &'static str), BTreeSet<String>>,
}

impl Worked {
    /// Whether a contact repeats one of these. A fixed station whose place is
    /// not typed yet repeats a contact with it from any place.
    fn has(&self, session: &ContestSession, qso: &Qso) -> bool {
        let key = session.dupe_key(qso);
        if session.rules.again_after_another && self.last != key {
            return false;
        }
        let Some(places) = self.stations.get(&key) else {
            return false;
        };
        let place = session.their_place(qso);
        places.iter().any(|(worked, last)| {
            session.same_place(worked, &place, qso) && session.rules.too_soon(*last, minute_of(qso))
        })
    }

    fn station(session: &ContestSession, qso: &Qso) -> (String, &'static str) {
        let call = session.rules.same_station.of(qso.call.as_str());
        (call, session.rules.band_key(qso).0)
    }

    /// Whether the station was worked on the band in a mode that is not the
    /// one of this contact.
    fn in_another_mode(&self, session: &ContestSession, qso: &Qso) -> bool {
        let modes = self.modes.get(&Self::station(session, qso));
        modes.is_some_and(|modes| modes.iter().any(|m| m != session.rules.mode_key(qso)))
    }

    /// Adds a contact, unless it is a repeat.
    fn add(&mut self, session: &ContestSession, qso: &Qso) -> bool {
        let new = !self.has(session, qso);
        if new {
            let key = session.dupe_key(qso);
            self.last.clone_from(&key);
            let places = self.stations.entry(key).or_default();
            places.insert(session.their_place(qso), minute_of(qso));
            if session.rules.second_mode > 0 {
                let modes = self.modes.entry(Self::station(session, qso)).or_default();
                modes.insert(session.rules.mode_key(qso).to_string());
            }
        }
        new
    }
}

/// The rule a multiplier key belongs to, and which it is.
fn rule_at<'a>(rules: &'a ContestRules, key: &str) -> Option<(usize, &'a MultiplierRule)> {
    let at = key.split('|').next()?.parse::<usize>().ok()?;
    Some((at, rules.multipliers.get(at)?))
}

/// The multipliers found, up to the most that count.
#[derive(Default)]
struct Multipliers {
    // The band is already part of each key. Track progress across bands separately.
    bands: BTreeMap<(usize, String), u32>,
    /// Each with how many contacts brought it.
    keys: BTreeMap<String, u32>,
    /// How many multipliers they are.
    count: usize,
    /// How many each rule has brought.
    by_rule: BTreeMap<usize, u32>,
    /// The points of those that add points.
    bonus: u64,
}

impl Multipliers {
    /// Whether a multiplier is new and there is room for it.
    fn wants(&self, rules: &ContestRules, key: &str) -> bool {
        if let Some((at, rule)) = rule_at(rules, key) {
            if rule.bands_required > 1 {
                let value = key.splitn(3, '|').nth(2).unwrap_or_default();
                if self
                    .bands
                    .get(&(at, value.to_string()))
                    .copied()
                    .unwrap_or(0)
                    + 1
                    != rule.bands_required
                {
                    return false;
                }
            }
        }
        let full = |most: Option<u32>, has: usize| most.is_some_and(|m| has >= m as usize);
        let rule_full = rule_at(rules, key).is_some_and(|(at, rule)| {
            let has = self.by_rule.get(&at).copied().unwrap_or(0);
            full(rule.most, has as usize)
        });
        let paired = rule_at(rules, key).is_none_or(|(_, rule)| !rule.pairs || self.pairs(key));
        let times = rule_at(rules, key).map_or(1, |(_, rule)| rule.times);
        let has = self.keys.get(key).copied().unwrap_or(0);
        has < times && paired && !rule_full && !full(rules.most_multipliers, self.count)
    }

    /// Whether the other half of a pair is there.
    fn pairs(&self, key: &str) -> bool {
        let Some((at, _)) = key.char_indices().next_back() else {
            return false;
        };
        let halves = self.keys.range(key[..at].to_string()..);
        let mut halves = halves.take_while(|(k, _)| k.starts_with(&key[..at]));
        halves.any(|(k, _)| k != key && k.len() == key.len())
    }

    /// Adds a multiplier and says how many more there are.
    fn add(&mut self, rules: &ContestRules, key: String) -> usize {
        let wanted = self.wants(rules, &key);
        if let Some((at, rule)) = rule_at(rules, &key) {
            if rule.bands_required > 1 && !self.keys.contains_key(&key) {
                let value = key.splitn(3, '|').nth(2).unwrap_or_default();
                *self.bands.entry((at, value.to_string())).or_default() += 1;
                if !wanted {
                    self.keys.insert(key, 1);
                    return 0;
                }
            }
        }
        if !wanted {
            // The first half of a pair waits for the other.
            if rule_at(rules, &key).is_some_and(|(_, rule)| rule.pairs) {
                self.keys.entry(key).or_insert(1);
            }
            return 0;
        }
        let (at, worth, bonus) = rule_at(rules, &key).map_or((0, 1, 0), |(at, rule)| {
            let apart = rule.factor || rule.bonus.is_some();
            // Of a group, the last one brings the multiplier, or the first
            // when a group that is not full counts.
            let has = self.by_rule.get(&at).copied().unwrap_or(0);
            let brings = if rule.round_up { 0 } else { rule.group - 1 };
            (
                at,
                if apart || has % rule.group != brings {
                    0
                } else {
                    rule.worth
                },
                rule.bonus.unwrap_or(0),
            )
        });
        *self.keys.entry(key).or_insert(0) += 1;
        self.bonus += u64::from(bonus);
        self.count += worth as usize;
        *self.by_rule.entry(at).or_insert(0) += 1;
        worth as usize
    }
}

/// The letters a definition's `cabrilloModes` has for a contact, by its
/// submode or else its mode.
pub fn letters_for<'a>(letters: &'a BTreeMap<String, String>, qso: &Qso) -> Option<&'a str> {
    let names = [
        qso.submode.as_deref(),
        qso.mode.as_ref().map(|m| m.as_adif()),
    ];
    let mut named = names.into_iter().flatten().filter_map(|name| {
        let own = |(mode, _): &(&String, &String)| mode.trim().eq_ignore_ascii_case(name.trim());
        letters.iter().find(own)
    });
    named.next().map(|(_, own)| own.trim())
}

fn minute_of(qso: &Qso) -> i64 {
    qso.qso_date.julian_day() * 24 * 60
        + i64::from(qso.time_on.hour()) * 60
        + i64::from(qso.time_on.minute())
}

/// `1912` for a minute count.
fn clock(minute: i64) -> String {
    let m = minute.rem_euclid(24 * 60);
    format!("{:02}{:02}", m / 60, m % 60)
}

/// Where a rover is: its own county, or else its own grid square.
fn rover_place(qso: &Qso) -> String {
    qso.adif_value("MY_CNTY")
        .map(str::to_ascii_uppercase)
        .or_else(|| {
            qso.adif_value("MY_GRIDSQUARE")
                .and_then(|g| Grid::parse(g).ok())
                .map(|g| g.square().to_string())
        })
        .unwrap_or_default()
}

/// Each multiplier of `kind` the contact counts for. A station on a county
/// or grid line sends both, such as `ESS/MID` or `FN31/FN42`, and counts
/// for each.
fn multiplier_keys(qso: &Qso, kind: Multiplier) -> Vec<String> {
    let received = || qso.srx.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let line = |text: &str| -> Vec<String> {
        text.split(['/', ','])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_uppercase)
            .collect()
    };
    match kind {
        Multiplier::County => {
            // ADIF writes CNTY as `MA,Middlesex`: the state is not a county.
            if let Some(cnty) = qso.adif_value("CNTY") {
                let county = cnty.split_once(',').map_or(cnty, |(_, c)| c);
                return line(county);
            }
            received().map(line).unwrap_or_default()
        }
        // What the station sent, not what a lookup said of its home.
        Multiplier::Grid
            if received().is_some_and(|s| line(s).iter().any(|g| grid_of(g).is_some())) =>
        {
            received()
                .map(|s| {
                    let squares: Vec<String> = line(s)
                        .iter()
                        .filter_map(|g| Grid::parse(g).ok())
                        .map(|g| g.square().to_string())
                        .collect();
                    squares
                })
                .unwrap_or_default()
        }
        _ => multiplier_key(qso, kind).into_iter().collect(),
    }
}

/// Whether the station signs from the water or the air, in no country.
fn at_sea(qso: &Qso) -> bool {
    qso.in_no_entity() || crate::country::mobile_note(qso.call.as_str()).is_some()
}

/// The country a contact counts for: the country file's prefix, or else the
/// DXCC number in the record.
fn country(qso: &Qso) -> Option<String> {
    if at_sea(qso) {
        return None;
    }
    qso.adif_value(PREFIX_FIELD)
        .map(str::to_ascii_uppercase)
        .or_else(|| qso.dxcc.map(|n| n.to_string()))
}

/// A state, province or North American country. A call in another country
/// there never counts as the state its prefix looks like: `HI` is Hawaii only
/// from a United States call.
fn location(qso: &Qso) -> Option<String> {
    let stated = matches!(
        qso.dxcc,
        None | Some(USA_DXCC | CANADA_DXCC | ALASKA_DXCC | HAWAII_DXCC)
    );
    if stated {
        return qso
            .srx
            .as_deref()
            .and_then(|s| s.split_whitespace().last())
            .filter(|s| is_state_or_province(s))
            .map(str::to_ascii_uppercase);
    }
    let north = qso
        .adif_value("CONT")
        .is_some_and(|c| c.eq_ignore_ascii_case("NA"));
    north
        .then(|| country(qso))
        .flatten()
        .map(|c| format!("country {c}"))
}

fn grid_of(raw: &str) -> Option<Grid> {
    Grid::parse(raw).ok()
}

/// The other station's grid, as sent or else as in the record.
fn their_grid(qso: &Qso) -> Option<Grid> {
    let sent = qso.srx.as_deref().unwrap_or("");
    let sent = sent.split_whitespace().find_map(grid_of);
    sent.or_else(|| qso.grid.clone())
}

fn multiplier_key(qso: &Qso, kind: Multiplier) -> Option<String> {
    let received = || qso.srx.as_deref().map(str::trim).filter(|s| !s.is_empty());
    match kind {
        Multiplier::None => None,
        Multiplier::Dxcc => qso.dxcc.map(|n| n.to_string()),
        Multiplier::State => qso
            .state
            .as_deref()
            .or_else(|| received().filter(|s| is_us_state(s)))
            .map(str::to_ascii_uppercase),
        Multiplier::Grid => their_grid(qso).map(|g| g.square().to_string()),
        Multiplier::County => qso
            .adif_value("CNTY")
            .or_else(received)
            .map(str::to_ascii_uppercase),
        Multiplier::UsCounty => qso.adif_value("CNTY").and_then(crate::county_key),
        Multiplier::Field => their_grid(qso).map(|g| g.square()[..2].to_string()),
        Multiplier::Subsquare => their_grid(qso)
            .map(|g| g.as_str().to_string())
            .filter(|g| g.len() == 6),
        Multiplier::Call => Some(qso.call.as_str().to_string()),
        Multiplier::LastCharacter => {
            // The longest part is the call itself, not `OK1/` or `/P`.
            let parts = qso.call.as_str().split('/');
            let own = parts.max_by_key(|part| part.len())?;
            own.chars().next_back().map(String::from)
        }
        Multiplier::AreaCharacter => {
            let area = wpx_prefix(qso.call.as_str())?.chars().next_back()?;
            let last = multiplier_key(qso, Multiplier::LastCharacter)?;
            Some(format!("{area}{last}"))
        }
        Multiplier::Continent => qso.adif_value("CONT").map(str::to_ascii_uppercase),
        Multiplier::Area | Multiplier::FirstArea => {
            let prefix = wpx_prefix(qso.call.as_str())?;
            let letters = prefix.trim_end_matches(|c: char| c.is_ascii_digit());
            let mut figures = prefix[letters.len()..].chars();
            let figure = match kind {
                Multiplier::FirstArea => figures.next(),
                _ => figures.next_back(),
            };
            Some(format!("{} {}", country(qso)?, figure?))
        }
        Multiplier::List | Multiplier::OwnGrid | Multiplier::Itu | Multiplier::Region => None,
        Multiplier::Country => country(qso),
        Multiplier::Zone => received()
            .and_then(|s| s.split_whitespace().last())
            .and_then(|z| z.parse::<u8>().ok())
            .filter(|z| (1..=40).contains(z))
            .or(qso.cqz)
            .map(|z| z.to_string()),
        Multiplier::Section => received()
            .and_then(|s| s.split_whitespace().last())
            .map(str::to_ascii_uppercase)
            .filter(|s| SECTIONS.contains(&s.as_str())),
        Multiplier::Location => location(qso),
        Multiplier::Prefix => wpx_prefix(qso.call.as_str()),
        Multiplier::Exchange => received()
            .filter(|s| !s.chars().all(|c| c.is_ascii_digit()))
            .map(str::to_ascii_uppercase),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::band::Band;

    use crate::mode::Mode;
    use crate::time::{UtcDate, UtcTime};

    fn qso(call: &str, band: Band, dxcc: u16) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261217").unwrap(),
            UtcTime::parse_adif("194400").unwrap(),
        );
        qso.band = Some(band);
        qso.mode = Some(Mode::Cw);
        qso.dxcc = Some(dxcc);
        qso.freq_hz = Some(14_025_000);
        qso
    }

    #[test]
    fn same_call_on_another_band_is_not_a_dupe_and_scores_a_new_entity() {
        let rules = ContestRules::simple("TEST", 1, Multiplier::Dxcc);
        let mut session = ContestSession::new(rules);
        let first = session.log(qso("N0CALL", Band::M20, 291));
        assert!(!first.dupe);
        assert!(first.new_multiplier);
        let other_band = session.check(&qso("N0CALL", Band::M40, 291));
        assert!(!other_band.dupe);
        assert!(!other_band.new_multiplier);
        let second = session.log(qso("N0CALL", Band::M20, 291));
        assert!(second.dupe);
        assert_eq!(second.points, 0);
        session.log(qso("K1AMXT", Band::M20, 1));
        let score = session.score();
        assert_eq!(score.qsos, 2);
        assert_eq!(score.dupes, 1);
        assert_eq!(score.multipliers, 2);
        assert_eq!(score.total, 4);
    }

    #[test]
    fn takes_a_state_or_grid_multiplier_from_the_received_exchange() {
        let rules = |multiplier| ContestRules::simple("TEST", 2, multiplier);
        let mut states = ContestSession::new(rules(Multiplier::State));
        let mut ma = qso("K1ABC", Band::M40, 291);
        ma.srx = Some("ma".into());
        assert!(states.log(ma.clone()).new_multiplier);
        let mut also_ma = qso("W1AMXY", Band::M40, 291);
        also_ma.srx = Some("MA".into());
        assert!(!states.check(&also_ma).new_multiplier);
        // A serial number is not a state.
        let mut serial = qso("K1AMXT", Band::M40, 291);
        serial.srx = Some("001".into());
        assert!(!states.check(&serial).new_multiplier);
        assert_eq!(states.dupe_of(&ma).map(|q| q.call.as_str()), Some("K1ABC"));
        assert!(states.dupe_of(&also_ma).is_none());

        let mut grids = ContestSession::new(rules(Multiplier::Grid));
        let mut fn31 = qso("K1ABC", Band::M2, 291);
        fn31.srx = Some("FN31pr".into());
        grids.log(fn31);
        assert_eq!(grids.score().multipliers, 1);
        assert_eq!(grids.score().total, 2);
    }

    #[test]
    fn a_definition_scores_by_mode_band_multipliers_and_rover_places() {
        let def: ContestDefinition = example_definition();
        def.check().unwrap();
        let mut session = ContestSession::new(def.rules());
        let mut cw = qso("K1ABC", Band::M40, 291);
        cw.srx = Some("ess".into());
        cw.adif_fields = vec![crate::AdifField::new("MY_CNTY", "MID")];
        assert_eq!(session.log(cw.clone()).points, 2);
        // The same county on another band is a new band multiplier.
        let mut other_band = cw.clone();
        other_band.band = Some(Band::M20);
        let preview = session.check(&other_band);
        assert!(!preview.dupe && preview.new_multiplier);
        session.log(other_band);
        // Phone scores one point, and the same call on the same band is a
        // dupe in any mode: the rule is per band.
        let mut phone = cw.clone();
        phone.mode = Some(Mode::Ssb);
        assert!(session.check(&phone).dupe);
        // A rover in a new county may work the station again.
        let mut moved = phone.clone();
        moved.adif_fields = vec![crate::AdifField::new("MY_CNTY", "WOR")];
        let again = session.check(&moved);
        assert!(!again.dupe);
        assert_eq!(again.points, 1);
        session.log(moved);
        let score = session.score();
        // 2 + 2 + 1 points; ESS on 40 m and 20 m.
        assert_eq!(
            (score.qsos, score.points, score.multipliers, score.total),
            (3, 5, 2, 10)
        );
    }

    fn example_definition() -> ContestDefinition {
        ContestDefinition {
            id: "example-qp".into(),
            name: Some("Example QSO party".into()),
            exchange: vec!["RST".into(), "county".into()],
            points_per_qso: 1,
            points: [("CW".to_string(), 2), ("DG".to_string(), 2)]
                .into_iter()
                .collect(),
            multipliers: vec![MultiplierRule {
                per: MultiplierScope::Band,
                ..MultiplierRule::of(Multiplier::County)
            }],
            dupe: DupeScope::Band,
            rover: true,
            off_minutes: Some(30),
            ..serde_json::from_str(r#"{ "id": "X" }"#).unwrap()
        }
    }

    #[test]
    fn a_definition_the_scorer_cannot_use_is_refused() {
        let mut def = example_definition();
        def.id = "two words".into();
        assert!(def.check().unwrap_err().contains("one word"));
        let mut def = example_definition();
        def.points.insert("SSB".into(), 1);
        assert!(def.check().unwrap_err().contains("not SSB"));
        let mut def = example_definition();
        def.off_minutes = Some(0);
        assert!(def.check().is_err());
    }

    #[test]
    fn band_change_limits_bind_by_category_and_warn_before_logging() {
        let mut def = example_definition();
        def.band_changes = vec![
            BandChangeLimit {
                categories: vec!["SINGLE-OP".into()],
                transmitters: Vec::new(),
                per_hour: None,
                minutes_on_band: Some(10),
            },
            BandChangeLimit {
                categories: vec!["multi-op".into()],
                transmitters: Vec::new(),
                per_hour: Some(2),
                minutes_on_band: None,
            },
        ];
        def.check().unwrap();
        assert!(def.rules_for(EntryClass::default()).band_limits.is_empty());
        assert_eq!(def.rules_for(operator("MULTI-OP")).band_limits.len(), 1);

        let at = |call: &str, band: Band, time: &str| {
            let mut q = qso(call, band, 0);
            q.time_on = crate::UtcTime::parse_adif(time).unwrap();
            q
        };
        let mut single = ContestSession::new(def.rules_for(operator("SINGLE-OP")));
        single.log(at("K1ABC", Band::M40, "190200"));
        single.log(at("K1ABD", Band::M40, "190500"));
        let early = single.check(&at("W1AMXY", Band::M20, "191000"));
        assert_eq!(
            early.band_change.as_deref(),
            Some("10-minute rule: on 40m since 1902, so change band at 1912 or later")
        );
        assert!(single
            .check(&at("W1AMXY", Band::M40, "191000"))
            .band_change
            .is_none());
        assert!(single
            .check(&at("W1AMXY", Band::M20, "191200"))
            .band_change
            .is_none());

        let mut multi = ContestSession::new(def.rules_for(operator("MULTI-OP")));
        for (call, band, time) in [
            ("K1ABC", Band::M40, "185900"),
            ("K1ABD", Band::M20, "190100"),
            ("K1AMXT", Band::M40, "190200"),
        ] {
            assert!(multi.log(at(call, band, time)).band_change.is_none());
        }
        let third = multi.check(&at("W1AMXY", Band::M20, "190300"));
        assert_eq!(
            third.band_change.as_deref(),
            Some("band change 3 in the 1900 hour; the limit is 2")
        );
        // A new hour starts the count again.
        assert!(multi
            .check(&at("W1AMXY", Band::M20, "200000"))
            .band_change
            .is_none());

        def.band_changes = vec![BandChangeLimit {
            categories: Vec::new(),
            transmitters: Vec::new(),
            per_hour: None,
            minutes_on_band: None,
        }];
        assert!(def.check().is_err());
    }

    #[test]
    fn a_county_or_grid_line_counts_for_each_side() {
        let rules = |kind| ContestRules::simple("TEST", 1, kind);
        let mut counties = ContestSession::new(rules(Multiplier::County));
        let mut on_line = qso("K1ABC", Band::M40, 0);
        on_line.srx = Some("ess/mid".into());
        let preview = counties.log(on_line);
        assert!(preview.new_multiplier);
        // MID is already counted from the line, so it is not new.
        let mut mid = qso("K1ABD", Band::M40, 0);
        mid.srx = Some("MID".into());
        assert!(!counties.check(&mid).new_multiplier);
        counties.log(mid);
        // A CNTY field names the state first; only the county counts.
        let mut recorded = qso("W1AMXY", Band::M40, 0);
        recorded.adif_fields = vec![crate::AdifField::new("CNTY", "MA,Worcester")];
        counties.log(recorded);
        let score = counties.score();
        assert_eq!((score.multipliers, score.total), (3, 9));

        let mut grids = ContestSession::new(rules(Multiplier::Grid));
        let mut corner = qso("K1AMXT", Band::M6, 0);
        corner.srx = Some("FN31/FN42".into());
        grids.log(corner);
        assert_eq!(grids.score().multipliers, 2);
    }

    /// A contact as the desk hands it to the session, with what a country
    /// file would say.
    fn placed(call: &str, band: Band, mode: Mode, got: &str, at: (&str, &str, u16)) -> Qso {
        let mut q = qso(call, band, at.2);
        q.freq_hz = None;
        q.mode = Some(mode);
        q.srx = Some(got.into());
        q.set_adif_value(PREFIX_FIELD, Some(at.0));
        q.set_adif_value("CONT", Some(at.1));
        q
    }

    fn builtin(id: &str) -> ContestDefinition {
        let mut all = builtin_contests();
        all.retain(|d| d.id == id);
        all.remove(0)
    }

    const USA: (&str, &str, u16) = ("K", "NA", 291);

    #[test]
    fn spots_show_what_they_bring_to_the_contest() {
        let mut session = ContestSession::new(builtin("CQ-WW-CW").rules());
        let zone = |call: &str, band, mode, zone: &str| placed(call, band, mode, zone, USA);
        session.log(zone("K1ABC", Band::M20, Mode::Cw, "05"));
        let spots = [
            zone("K1ABC", Band::M20, Mode::Cw, "05"),
            zone("K1ABD", Band::M20, Mode::Cw, "05"),
            zone("K1ABD", Band::M20, Mode::Cw, "03"),
            zone("K1ABC", Band::M40, Mode::Cw, "05"),
            zone("K1ABD", Band::M30, Mode::Cw, "05"),
        ];
        let told: Vec<_> = session
            .standings(&spots)
            .into_iter()
            .map(|s| (s.dupe, s.counts, s.needs.join(", ")))
            .collect();
        let row = |dupe, counts, needs: &str| (dupe, counts, needs.to_string());
        let mut both = told[3].2.split(", ").collect::<Vec<_>>();
        both.sort_unstable();
        assert_eq!(both, ["new country", "new zone"], "each band counts again");
        assert_eq!(told[0], row(true, true, ""));
        assert_eq!(told[1], row(false, true, ""));
        assert_eq!(told[2], row(false, true, "new zone"));
        assert_eq!(told[4], row(false, false, ""), "no contest on 30 m");
    }

    #[test]
    fn an_early_set_up_has_24_hours_from_the_first_contact() {
        let fd = builtin("ARRL-FIELD-DAY");
        let at = |call: &str, day: u8, hour: u8, minute: u8| {
            let mut qso = placed(call, Band::M20, Mode::Cw, "3A CT", USA);
            qso.qso_date = UtcDate::new(2026, 6, day).unwrap();
            qso.time_on = UtcTime::new(hour, minute, 0).unwrap();
            qso
        };
        let session = |stretch: bool| {
            let claims = Claims {
                stretch,
                ..Claims::default()
            };
            ContestSession::new(fd.rules_claiming(EntryClass::default(), &claims))
        };
        let mut early = session(true);
        // The log may bring them in any order.
        assert!(early.log(at("K1ABD", 28, 18, 29)).not_counted.is_none());
        early.log(at("K1ABC", 27, 18, 30));
        assert!(early.check(&at("K1ABE", 28, 18, 29)).not_counted.is_none());
        let late = early.log(at("K1ABE", 28, 18, 30));
        assert_eq!(
            late.not_counted.as_deref(),
            Some("the 24 hours from your first contact are over")
        );
        let score = early.score();
        assert_eq!((score.qsos, score.not_counted), (2, 1));
        // Everyone else has all 27 hours.
        let mut others = session(false);
        others.log(at("K1ABC", 27, 18, 30));
        assert!(others.log(at("K1ABE", 28, 20, 59)).not_counted.is_none());
    }

    #[test]
    fn field_day_counts_three_modes_power_and_bonuses() {
        let fd = builtin("ARRL-FIELD-DAY");
        let claims = Claims {
            power: Some("5 W or less, no mains or motor generator".into()),
            objectives: Vec::new(),
            bonuses: [
                ("Emergency power, for each transmitter".to_string(), 3),
                ("Web submission".to_string(), 9),
                ("Not a bonus".to_string(), 1),
            ]
            .into(),
            stretch: false,
        };
        let mut session = ContestSession::new(fd.rules_claiming(EntryClass::default(), &claims));
        session.log(placed("K1ABC", Band::M20, Mode::Ssb, "3A CT", USA));
        session.log(placed("K1ABC", Band::M20, Mode::Cw, "3A CT", USA));
        session.log(placed("K1ABC", Band::M20, Mode::Ft8, "3A CT", USA));
        // FM is phone and RTTY is digital here.
        assert!(
            session
                .check(&placed("K1ABC", Band::M20, Mode::Fm, "3A CT", USA))
                .dupe
        );
        assert!(
            session
                .check(&placed("K1ABC", Band::M20, Mode::Rtty, "3A CT", USA))
                .dupe
        );
        assert!(
            !session
                .check(&placed("K1ABC", Band::M40, Mode::Fm, "3A CT", USA))
                .dupe
        );
        let off = session.log(placed("K1ABD", Band::M30, Mode::Cw, "1D EMA", USA));
        assert_eq!(
            off.not_counted.as_deref(),
            Some("30m is not a band of this contest")
        );
        let bad = session.check(&placed("K1ABD", Band::M20, Mode::Cw, "1D MA", USA));
        assert_eq!(
            bad.exchange.as_deref(),
            Some("MA is not an ARRL or RAC section")
        );
        let score = session.score();
        assert_eq!((score.qsos, score.points, score.not_counted), (3, 5, 1));
        assert_eq!((score.factor, score.bonus, score.total), (5, 350, 375));
    }

    #[test]
    fn winter_field_day_multiplies_by_the_objectives_plus_one() {
        let wfd = builtin("WFD");
        let claims = Claims {
            objectives: vec![
                "Away from home".into(),
                "Multiple modes".into(),
                "Away from home".into(),
            ],
            ..Claims::default()
        };
        let mut session = ContestSession::new(wfd.rules_claiming(EntryClass::default(), &claims));
        session.log(placed("K1ABC", Band::M20, Mode::Ssb, "1H EMA", USA));
        session.log(placed("K1ABC", Band::M20, Mode::Cw, "1H EMA", USA));
        let ft8 = session.log(placed("K1ABD", Band::M20, Mode::Ft8, "1H EMA", USA));
        assert_eq!(
            ft8.not_counted.as_deref(),
            Some("FT8 does not count in this contest")
        );
        let mut ft4 = placed("K1ABD", Band::M20, Mode::parse("MFSK"), "1H EMA", USA);
        assert_eq!(session.check(&ft4).points, 2);
        ft4.submode = Some("FT4".into());
        assert_eq!(session.check(&ft4).points, 0);
        assert_eq!(session.score().total, 3 * 6);
        let plain =
            ContestSession::new(wfd.rules_claiming(EntryClass::default(), &Claims::default()));
        assert_eq!(plain.score().factor, 1);
    }

    #[test]
    fn naqp_counts_places_once_a_band_and_never_a_country_as_a_state() {
        let mut session = ContestSession::new(builtin("NAQP-CW").rules());
        let log = |s: &mut ContestSession, call: &str, band, got: &str, at| {
            s.log(placed(call, band, Mode::Cw, got, at))
        };
        assert!(log(&mut session, "K1ABC", Band::M20, "AVERY MA", USA).new_multiplier);
        assert!(!log(&mut session, "K1ABD", Band::M20, "KIM MA", USA).new_multiplier);
        assert!(log(&mut session, "K1ABD", Band::M40, "KIM MA", USA).new_multiplier);
        assert!(
            log(
                &mut session,
                "KH6/N0CALL",
                Band::M20,
                "SAM HI",
                ("KH6", "OC", 110)
            )
            .new_multiplier
        );
        // The Dominican Republic is not Hawaii.
        let mut hi = placed(
            "HI8/N0CALL",
            Band::M20,
            Mode::Cw,
            "SAM HI",
            ("HI", "NA", 72),
        );
        assert!(session.check(&hi).new_multiplier);
        hi.srx = Some("SAM DX".into());
        assert!(session.check(&hi).new_multiplier);
        // A contact outside North America has points and no multiplier.
        let far = log(
            &mut session,
            "G/N0CALL",
            Band::M20,
            "LEE DX",
            ("G", "EU", 223),
        );
        assert_eq!((far.points, far.new_multiplier), (1, false));
        let score = session.score();
        assert_eq!((score.points, score.multipliers, score.total), (5, 3, 15));
        let ssb = session.check(&placed("W1AMXY", Band::M20, Mode::Ssb, "LEE CT", USA));
        assert!(ssb.not_counted.is_some());
    }

    #[test]
    fn cq_ww_scores_by_continent_and_counts_zones_and_countries() {
        let mut session = ContestSession::new(ContestRules {
            home: Some(Home {
                call: "N0CALL".into(),
                prefix: "K".into(),
                continent: "NA".into(),
            }),
            ..builtin("CQ-WW-CW").rules()
        });
        let ve = ("VE", "NA", 1);
        let g = ("G", "EU", 223);
        let at = |call, got, place| placed(call, Band::M20, Mode::Cw, got, place);
        // The same country: no points, still zone and country.
        let own = session.log(at("K1ABC", "5", USA));
        assert_eq!((own.points, own.new_multiplier), (0, true));
        assert_eq!(session.log(at("VE3/N0CALL", "4", ve)).points, 2);
        assert_eq!(session.log(at("G/N0CALL", "14", g)).points, 3);
        // `05` and `5` are one zone.
        assert!(!session.log(at("K1ABD", "05", USA)).new_multiplier);
        // At sea there is a zone and no country.
        let mut sea = at("W1AMXY/MM", "33", USA);
        sea.dxcc = None;
        let sea = session.log(sea);
        assert_eq!((sea.points, sea.new_multiplier), (0, true));
        // A WAE country is not the one it belongs to for DXCC.
        assert!(
            session
                .check(&at("GM/N0CALL", "14", ("GM/s", "EU", 279)))
                .new_multiplier
        );
        let score = session.score();
        assert_eq!((score.points, score.multipliers, score.total), (5, 7, 35));

        let mut unknown = qso("W1AMXT", Band::M20, 291);
        (unknown.dxcc, unknown.srx) = (None, Some("5".into()));
        assert!(session
            .log(unknown)
            .not_counted
            .unwrap()
            .contains("country"));
        assert_eq!(session.score().unplaced, 1);
    }

    fn operator(category: &str) -> EntryClass<'_> {
        EntryClass {
            operator: Some(category),
            transmitters: None,
            ..EntryClass::default()
        }
    }

    #[test]
    fn two_transmitters_have_limits_and_numbers_of_their_own() {
        let class = |transmitters| EntryClass {
            operator: Some("MULTI-OP"),
            transmitters: Some(transmitters),
            ..EntryClass::default()
        };
        let wpx = builtin("CQ-WPX-CW");
        let limit = |class| {
            let rules = wpx.rules_for(class);
            rules
                .band_limits
                .iter()
                .filter_map(|l| l.per_hour)
                .collect::<Vec<_>>()
        };
        assert_eq!(limit(class("ONE")), [10]);
        assert_eq!(limit(class("TWO")), [8]);
        assert!(limit(class("UNLIMITED")).is_empty());
        assert!(limit(operator("SINGLE-OP")).is_empty());

        let mut session = ContestSession::new(wpx.rules_for(class("TWO")));
        let at = |call: &str, band, minute: u32, transmitter: &str, sent: &str| {
            let mut q = placed(call, band, Mode::Cw, "001", USA);
            q.time_on = UtcTime::parse_adif(&format!("19{minute:02}00")).unwrap();
            q.stx = Some(sent.into());
            q.set_adif_value(TRANSMITTER_FIELD, Some(transmitter));
            q
        };
        // Transmitter 0 changes band eight times. Transmitter 1 stays on 40 m.
        for n in 0..9 {
            let band = if n % 2 == 0 { Band::M20 } else { Band::M15 };
            let sent = (n / 2 + 1).to_string();
            let own = at(&format!("K{n}ABC"), band, n, "0", &sent);
            assert!(session.log(own).band_change.is_none(), "change {n}");
            session.log(at(
                &format!("W{n}AMXY"),
                Band::M40,
                n,
                "1",
                &(n + 1).to_string(),
            ));
        }
        let ninth = session.check(&at("N0CALL", Band::M15, 30, "0", ""));
        assert!(ninth.band_change.unwrap().contains("the limit is 8"));
        let other = session.check(&at("N0CALL", Band::M15, 30, "1", ""));
        assert!(other.band_change.is_none());
        let next = session.next_serials().unwrap();
        let next: Vec<_> = next.into_iter().collect();
        assert_eq!(next, [("15M", 5), ("20M", 6), ("40M", 10)]);
        // One transmitter counts through the whole log.
        let one = ContestSession::new(wpx.rules_for(class("ONE")));
        assert_eq!((one.next_serials(), one.next_serial()), (None, Some(1)));
    }

    #[test]
    fn a_contact_left_out_brings_nothing_and_is_no_dupe() {
        let mut session = ContestSession::new(prefix_contest().rules());
        let mut out = placed("K1ABC", Band::M20, Mode::Cw, "001", USA);
        out.set_adif_value(LEFT_OUT_FIELD, Some("Y"));
        session.log(out);
        let score = session.score();
        assert_eq!((score.qsos, score.points, score.not_counted), (0, 0, 1));
        assert_eq!(session.not_counted(), [0]);
        let again = placed("K1ABC", Band::M20, Mode::Cw, "002", USA);
        assert!(session.dupe_of(&again).is_none());
        assert!(session.log(again).new_multiplier);
        assert_eq!(session.score().qsos, 1);
    }

    #[test]
    fn the_bands_add_up_to_the_score() {
        let mut session = ContestSession::new(prefix_contest().rules());
        for (call, band) in [
            ("K1ABC", Band::M40),
            ("K1ABD", Band::M20),
            ("W1AMXY", Band::M20),
            ("W1AMXY", Band::M20),
            ("N0CALL", Band::M80),
        ] {
            session.log(placed(call, band, Mode::Cw, "001", USA));
        }
        let rows = session.by_band();
        let brief: Vec<_> = rows
            .iter()
            .map(|r| (r.band, r.qsos, r.multipliers))
            .collect();
        assert_eq!(brief, [("80M", 1, 1), ("40M", 1, 1), ("20M", 2, 1)]);
        let score = session.score();
        assert_eq!(rows.iter().map(|r| r.qsos).sum::<usize>(), score.qsos);
        assert_eq!(rows.iter().map(|r| r.points).sum::<u64>(), score.points);
        assert_eq!(
            rows.iter().map(|r| r.multipliers).sum::<usize>(),
            score.multipliers
        );
    }

    /// Made-up values, all different, so that a mix-up shows.
    fn prefix_contest() -> ContestDefinition {
        serde_json::from_str(
            r#"{ "id": "X", "dupe": "band", "parts": [{ "kind": "serial" }],
                 "multipliers": [{ "kind": "prefix" }],
                 "placePoints": { "sameCountry": 1, "sameContinent": 2, "northAmerica": 3, "otherContinent": 4 },
                 "bandPoints": [{ "bands": ["80M", "40m"],
                   "points": { "sameCountry": 10, "sameContinent": 20, "northAmerica": 30, "otherContinent": 40 } }] }"#,
        )
        .unwrap()
    }

    #[test]
    fn points_by_place_can_differ_by_band() {
        let def = prefix_contest();
        def.check().unwrap();
        let points = |home: (&str, &str), at, band| {
            let session = ContestSession::new(ContestRules {
                home: Some(Home {
                    call: "N0CALL".into(),
                    prefix: home.0.into(),
                    continent: home.1.into(),
                }),
                ..def.rules()
            });
            session
                .check(&placed("N0CALL", band, Mode::Cw, "001", at))
                .points
        };
        let (k, f) = (("K", "NA"), ("F", "EU"));
        let (ve, g) = (("VE", "NA", 1), ("G", "EU", 223));
        for (home, at, high, low) in [
            (k, USA, 1, 10),
            (k, ve, 3, 30),
            (k, g, 4, 40),
            (f, g, 2, 20),
        ] {
            assert_eq!(points(home, at, Band::M20), high);
            assert_eq!(points(home, at, Band::M40), low);
            assert_eq!(points(home, at, Band::M80), low);
        }
    }

    #[test]
    fn a_prefix_counts_once_in_the_contest_on_any_band() {
        let mut session = ContestSession::new(ContestRules {
            home: Some(Home {
                call: "N0CALL".into(),
                prefix: "K".into(),
                continent: "NA".into(),
            }),
            ..prefix_contest().rules()
        });
        let at = |call, band, sent: &str| {
            let mut q = placed(call, band, Mode::Cw, "007", USA);
            q.stx = Some(sent.into());
            q
        };
        assert!(session.log(at("K1ABC", Band::M20, "001")).new_multiplier);
        // The same prefix from another call, and on another band.
        assert!(!session.log(at("K1AMXT", Band::M20, "002")).new_multiplier);
        assert!(!session.log(at("K1ABC", Band::M40, "003")).new_multiplier);
        // Working away from home gives another prefix.
        assert!(session.log(at("K1ABC/4", Band::M20, "004")).new_multiplier);
        assert!(session.log(at("W1AMXY", Band::M20, "005")).new_multiplier);
        let dupe = session.log(at("K1ABC", Band::M20, "006"));
        assert_eq!((dupe.dupe, dupe.points), (true, 0));
        assert_eq!(session.next_serial(), Some(7));
        let score = session.score();
        assert_eq!((score.points, score.multipliers, score.total), (14, 3, 42));
        let spots = session.standings(&[at("K1AMXR", Band::M20, ""), at("N0CALL", Band::M20, "")]);
        assert!(spots[0].needs.is_empty());
        assert_eq!(spots[1].needs, ["new prefix"]);
    }

    #[test]
    fn cq_wpx_scores_by_the_2026_rules() {
        let at_home = |id: &str, prefix: &str, continent: &str| {
            ContestSession::new(ContestRules {
                home: Some(Home {
                    call: "N0CALL".into(),
                    prefix: prefix.into(),
                    continent: continent.into(),
                }),
                ..builtin(id).rules()
            })
        };
        let (ve, g, f) = (("VE", "NA", 1), ("G", "EU", 223), ("F", "EU", 227));
        let high = [Band::M20, Band::M15, Band::M10];
        let low = [Band::M160, Band::M80, Band::M40];
        for (id, mode) in [("CQ-WPX-CW", Mode::Cw), ("CQ-WPX-SSB", Mode::Ssb)] {
            // Rule V.B, from both sides of the ocean.
            for (home, at, upper, lower) in [
                (("K", "NA"), g, 3, 6),
                (("K", "NA"), ve, 2, 4),
                (("K", "NA"), USA, 1, 1),
                (("F", "EU"), g, 1, 2),
                (("F", "EU"), f, 1, 1),
                (("F", "EU"), USA, 3, 6),
            ] {
                let session = at_home(id, home.0, home.1);
                for (bands, points) in [(high, upper), (low, lower)] {
                    for band in bands {
                        let q = placed("N0CALL", band, mode.clone(), "001", at);
                        assert_eq!(session.check(&q).points, points, "{id} {home:?} {band:?}");
                    }
                }
            }
        }
        let mut session = at_home("CQ-WPX-CW", "K", "NA");
        let cw = |call, band, got, at| placed(call, band, Mode::Cw, got, at);
        session.log(cw("G/N0CALL", Band::M40, "012", g));
        session.log(cw("G/N0CALL", Band::M20, "077", g));
        session.log(cw("VE3/N0CALL", Band::M20, "5", ve));
        session.log(cw("K1ABC", Band::M80, "1234", USA));
        let score = session.score();
        // 6 + 3 + 2 + 1 points; G0, VE3 and K1.
        assert_eq!((score.points, score.multipliers, score.total), (12, 3, 36));
        let zone = session.check(&cw("K1ABD", Band::M20, "MA", USA));
        assert!(zone.exchange.unwrap().contains("serial number"));
        let warc = session.check(&cw("K1ABD", Band::M30, "001", USA));
        assert!(warc.not_counted.is_some());
        let hours = |category, overlay| {
            let limit = builtin("CQ-WPX-SSB").on_minutes(Some(category), overlay);
            limit.map(|minutes| minutes / 60)
        };
        assert_eq!(hours("SINGLE-OP", None), Some(36));
        assert_eq!(hours("SINGLE-OP", Some("ROOKIE")), Some(36));
        assert_eq!(hours("SINGLE-OP", Some("classic")), Some(24));
        assert_eq!(hours("MULTI-OP", None), None);
    }

    #[test]
    fn a_read_exchange_fills_its_adif_fields_and_keeps_what_is_there() {
        let mut q = qso("K1ABC", Band::M20, 291);
        q.srx = Some("2o ema".into());
        fill_exchange_fields(&mut q, &builtin("WFD"));
        assert_eq!(q.adif_value("CLASS"), Some("2O"));
        assert_eq!(q.adif_value("ARRL_SECT"), Some("EMA"));
        let mut q = qso("K1ABC", Band::M20, 291);
        (q.srx, q.state) = (Some("Avery MA".into()), Some("NH".into()));
        fill_exchange_fields(&mut q, &builtin("NAQP-CW"));
        assert_eq!(
            (q.name.as_deref(), q.state.as_deref()),
            (Some("AVERY"), Some("NH"))
        );
    }

    #[test]
    fn a_wrong_definition_is_refused() {
        let refuse = |json: &str| {
            serde_json::from_str::<ContestDefinition>(json)
                .map_err(|e| e.to_string())
                .and_then(|d| d.check())
                .unwrap_err()
        };
        assert!(refuse(r#"{"id":"X","bands":["11M"]}"#).contains("11M"));
        assert!(refuse(r#"{"id":"X","modes":["SSB"]}"#).contains("SSB"));
        assert!(refuse(
            r#"{"id":"X","dates":[{"month":13,"saturday":"1","start":"0000","hours":1}]}"#
        )
        .contains("month"));
        assert!(refuse(
            r#"{"id":"X","dates":[{"month":1,"saturday":"1","start":"2500","hours":1}]}"#
        )
        .contains("2500"));
        let place = r#"{"sameCountry":1,"sameContinent":1,"otherContinent":1}"#;
        let low = |bands: &str| format!(r#"{{"bands":{bands},"points":{place}}}"#);
        let banded = |entries: &str| {
            refuse(&format!(
                r#"{{"id":"X","placePoints":{place},"bandPoints":[{entries}]}}"#
            ))
        };
        assert!(banded(&low(r#"["11M"]"#)).contains("11M"));
        assert!(banded(&low("[]")).contains("bands"));
        assert!(banded(&low(r#"["40M","40m"]"#)).contains("twice"));
        let alone = format!(r#"{{"id":"X","bandPoints":[{}]}}"#, low(r#"["40M"]"#));
        assert!(refuse(&alone).contains("placePoints"));
        assert!(refuse(r#"{"id":"X","bonuses":[{"name":"A","value":0}]}"#).contains("worth"));
    }
}
