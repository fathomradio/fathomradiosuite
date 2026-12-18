//! When a decode is allowed to become a published spot.
//!
//! A call is confirmed after enough independent copies land near the same
//! frequency inside a time window. Repeating the call in one transmission
//! counts. Decoding that same audio again a second later does not. Calls in
//! a Super Check Partial `MASTER.SCP` file can be confirmed sooner. A
//! one-character miss at the same frequency is folded into the likelier call
//! instead of being spotted on its own.

use fathom_callsign::MasterScp;
use std::path::Path;

use crate::callsign::{
    base_call, call_occurrences, is_event_shape, is_one_by_one, is_plausible_callsign,
};
use crate::decode::levenshtein;
use crate::morse::encode_morse;
use crate::spot::{activity_tag, band_name, SkimQuality, Spot};

/// A copy of a call this far from a louder copy of the same call, heard at
/// the same time, is that station bleeding into another channel: key clicks
/// and splatter from a loud signal decode as the same text kilohertz away.
/// One station is on one frequency at a time, so across a receiver's slice
/// the louder copy is the real one.
const BLEED_KHZ: f64 = 25.0;
/// How recently the louder copy has to have been heard. The decoder only
/// reports a call when it copies one cleanly, so a running station can go a
/// minute between reports while its clicks keep decoding next door.
const BLEED_SECS: u64 = 120;
/// How much weaker than the real copy a bleed copy is.
const BLEED_DB: f32 = 6.0;

/// A confirmed call this close to where it was last confirmed on the same
/// band is tagged QSY, in kHz.
const QSY_KHZ: f64 = 5.0;

/// How many copies it takes to publish.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "camelCase"))]
pub struct ConfirmConfig {
    /// Copies required for a call that is not in Master.scp.
    pub copies: u32,
    /// Copies required for a call that is in Master.scp.
    pub master_copies: u32,
    /// How long a copy still counts, in seconds. Ten minutes.
    pub window_secs: u64,
    /// Two decodes farther apart than this are different spots, in kHz.
    pub tolerance_khz: f64,
    /// A later decode inside this gap is the same transmission, not a new copy.
    pub independent_secs: u64,
}

impl Default for ConfirmConfig {
    fn default() -> Self {
        Self {
            copies: 2,
            master_copies: 1,
            window_secs: 600,
            tolerance_khz: 0.2,
            independent_secs: 20,
        }
    }
}

/// Callsigns from a Super Check Partial `MASTER.SCP` file.
#[derive(Clone, Debug, Default)]
pub struct MasterList {
    calls: MasterScp,
}

impl MasterList {
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut calls = String::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(['!', '#', ';', '/']) {
                continue;
            }
            let token = line.split_whitespace().next().unwrap_or("");
            let call = base_call(&token.to_ascii_uppercase()).to_string();
            if is_plausible_callsign(&call) {
                calls.push_str(&call);
                calls.push('\n');
            }
        }
        Self {
            calls: MasterScp::parse(&calls),
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|err| format!("Master.scp {}: {err}", path.display()))?;
        let list = Self::parse(&text);
        if list.is_empty() {
            return Err(format!("Master.scp {} has no callsigns", path.display()));
        }
        Ok(list)
    }

    /// An explicit path must exist and contain calls. With no path, load
    /// `data/MASTER.SCP` when that file is present, otherwise an empty list.
    /// Nothing is downloaded.
    pub fn open(path: Option<&Path>) -> Result<Self, String> {
        if let Some(path) = path {
            return Self::load(path);
        }
        let bundled = Path::new("data/MASTER.SCP");
        if bundled.is_file() {
            return Self::load(bundled);
        }
        Ok(Self::default())
    }

    #[must_use]
    pub fn contains(&self, call: &str) -> bool {
        let up = call.to_ascii_uppercase();
        self.calls.contains(base_call(&up))
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.calls.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.calls.is_empty()
    }
}

#[derive(Clone, Debug)]
struct Sighting {
    spot: Spot,
    at_secs: u64,
    /// The last time a copy was credited to this sighting.
    last_secs: u64,
    copies: u32,
    published: bool,
}

#[derive(Clone, Debug)]
struct PendingBust {
    heard: String,
    freq: f64,
    at_secs: u64,
    spot: Spot,
    emitted: bool,
}

/// Copies heard so far. One ledger per receiver.
#[derive(Clone, Debug, Default)]
pub struct CopyLedger {
    sightings: Vec<Sighting>,
    /// Last confirmed frequency of a call, kept after the copy window expires.
    homes: Vec<(String, f64)>,
    busts: Vec<PendingBust>,
    /// When each call was last published on each frequency. Kept for a full
    /// copy window, after the sightings that confirmed it have expired.
    sent: Vec<(String, f64, u64)>,
    /// The RF the receiver hears now, in kHz, when the caller knows it.
    heard_span_khz: Option<(f64, f64)>,
}

/// Spots to show, and the ones that just became publishable.
#[derive(Clone, Debug)]
pub struct QualityUpdate {
    pub spots: Vec<Spot>,
    pub publish: Vec<Spot>,
}

impl CopyLedger {
    /// The RF range the receiver hears now, low and high in kHz. A call is
    /// only published while its frequency is inside this range. `None`
    /// publishes anywhere, for callers that do not track the dial.
    pub fn set_heard_span(&mut self, span_khz: Option<(f64, f64)>) {
        self.heard_span_khz = span_khz.map(|(a, b)| (a.min(b), a.max(b)));
    }

    pub fn observe(
        &mut self,
        incoming: &[Spot],
        at_secs: u64,
        master: &MasterList,
        cfg: &ConfirmConfig,
    ) -> QualityUpdate {
        self.sightings
            .retain(|sighting| at_secs.saturating_sub(sighting.at_secs) <= cfg.window_secs);
        self.busts
            .retain(|bust| at_secs.saturating_sub(bust.at_secs) <= cfg.window_secs);
        self.sent
            .retain(|(_, _, sent)| at_secs.saturating_sub(*sent) < cfg.window_secs);
        let mut batch: Vec<Spot> = incoming
            .iter()
            .filter(|spot| is_plausible_callsign(&spot.callsign))
            .cloned()
            .collect();
        batch.sort_by(|a, b| b.snr_db.total_cmp(&a.snr_db));
        let mut claimed: Vec<(String, f64)> = Vec::new();
        for spot in &batch {
            let call = self.canonical(spot, at_secs, master, cfg, &claimed);
            let heard = spot.callsign.to_ascii_uppercase();
            if base_call(&call) != base_call(&heard) {
                self.note_bust(spot, at_secs);
            }
            if call.contains('/') {
                self.adopt_designator(&call, spot.frequency_khz, cfg);
            }
            if self.is_bleed(&call, spot, at_secs, cfg) {
                continue;
            }
            let copies = call_occurrences(&spot.text, &spot.callsign).max(1);
            self.credit(call.clone(), spot, copies, at_secs, cfg);
            claimed.push((call, spot.frequency_khz));
        }
        self.snapshot(at_secs, master, cfg)
    }

    fn canonical(
        &self,
        spot: &Spot,
        at_secs: u64,
        master: &MasterList,
        cfg: &ConfirmConfig,
        claimed: &[(String, f64)],
    ) -> String {
        let call = spot.callsign.to_ascii_uppercase();
        // `W1AMXY` and `W1AMXY/4` on one frequency are one station. A copy that
        // caught the designator names it.
        if let Some(full) = self.designated(&call, spot.frequency_khz, at_secs, cfg, claimed) {
            return full;
        }
        if master.contains(&call) {
            return call;
        }
        let mut partners: Vec<String> = Vec::new();
        let mut add = |other: String| {
            if other != call
                && one_slip(&call, &other)
                && !partners.iter().any(|have| have == &other)
            {
                partners.push(other);
            }
        };
        for (other, freq) in claimed {
            if near(spot.frequency_khz, *freq, cfg.tolerance_khz) {
                add(other.clone());
            }
        }
        for sighting in &self.sightings {
            if at_secs.saturating_sub(sighting.at_secs) > cfg.window_secs {
                continue;
            }
            if near(
                spot.frequency_khz,
                sighting.spot.frequency_khz,
                cfg.tolerance_khz,
            ) {
                add(sighting.spot.callsign.clone());
            }
        }
        let in_master: Vec<String> = partners
            .iter()
            .filter(|other| master.contains(other))
            .cloned()
            .collect();
        if in_master.len() == 1 {
            return in_master[0].clone();
        }
        if let Some(winner) = unique_leader(&in_master, &self.sightings) {
            return winner;
        }
        // Outside Master.scp each reading keeps its own copies. Readings of
        // one signal are weighed against each other when the spots are
        // formed, and a miss never adds to another call's count.
        call
    }

    /// The portable form of `call` (`W1AMXY/4` for `W1AMXY`) already heard on this frequency.
    fn designated(
        &self,
        call: &str,
        freq: f64,
        at_secs: u64,
        cfg: &ConfirmConfig,
        claimed: &[(String, f64)],
    ) -> Option<String> {
        if call.contains('/') {
            return None;
        }
        let recent = self
            .sightings
            .iter()
            .filter(|sighting| at_secs.saturating_sub(sighting.at_secs) <= cfg.window_secs)
            .map(|sighting| (&sighting.spot.callsign, sighting.spot.frequency_khz));
        claimed
            .iter()
            .map(|(other, f)| (other, *f))
            .chain(recent)
            .find(|(other, f)| {
                other.contains('/') && base_call(other) == call && near(freq, *f, cfg.tolerance_khz)
            })
            .map(|(other, _)| other.clone())
    }

    /// Bare copies of `call`'s home call on this frequency take its designator.
    fn adopt_designator(&mut self, call: &str, freq: f64, cfg: &ConfirmConfig) {
        let home = base_call(call);
        for sighting in &mut self.sightings {
            if sighting.spot.callsign == home
                && near(freq, sighting.spot.frequency_khz, cfg.tolerance_khz)
            {
                sighting.spot.callsign = call.to_string();
            }
        }
    }

    /// The same call, away from where it is being heard much louder right now.
    /// A loud signal leaks into other channels, and that copy is not a second
    /// station or a QSY. A real move stops on the
    /// old frequency, so once that copy ages out the new one counts.
    fn is_bleed(&self, call: &str, spot: &Spot, at_secs: u64, cfg: &ConfirmConfig) -> bool {
        self.sightings.iter().any(|sighting| {
            let gap = (sighting.spot.frequency_khz - spot.frequency_khz).abs();
            sighting.spot.callsign == call
                && !near(
                    sighting.spot.frequency_khz,
                    spot.frequency_khz,
                    cfg.tolerance_khz,
                )
                && gap <= BLEED_KHZ
                && at_secs.saturating_sub(sighting.at_secs) <= BLEED_SECS
                && sighting.spot.snr_db >= spot.snr_db + BLEED_DB
        })
    }

    fn credit(
        &mut self,
        call: String,
        spot: &Spot,
        copies: u32,
        at_secs: u64,
        cfg: &ConfirmConfig,
    ) {
        if let Some(prev) = self.sightings.iter_mut().rev().find(|sighting| {
            sighting.spot.callsign == call
                && near(
                    sighting.spot.frequency_khz,
                    spot.frequency_khz,
                    cfg.tolerance_khz,
                )
                && at_secs.saturating_sub(sighting.at_secs) < cfg.independent_secs
        }) {
            if copies > prev.copies {
                prev.copies = copies;
            }
            prev.last_secs = prev.last_secs.max(at_secs);
            prev.spot = stronger_copy(&prev.spot, &labeled(spot, &call));
            return;
        }
        let mut stored = labeled(spot, &call);
        stored.frequency_khz = spot.frequency_khz;
        self.sightings.push(Sighting {
            spot: stored,
            at_secs,
            last_secs: at_secs,
            copies,
            published: false,
        });
    }

    fn snapshot(
        &mut self,
        at_secs: u64,
        master: &MasterList,
        cfg: &ConfirmConfig,
    ) -> QualityUpdate {
        let mut groups: Vec<Group> = Vec::new();
        for (index, sighting) in self.sightings.iter().enumerate() {
            if at_secs.saturating_sub(sighting.at_secs) > cfg.window_secs {
                continue;
            }
            if let Some(group) = groups.iter_mut().find(|group| {
                group.call == sighting.spot.callsign
                    && near(
                        group.freq_khz,
                        sighting.spot.frequency_khz,
                        cfg.tolerance_khz,
                    )
            }) {
                group.copies += sighting.copies;
                group.published |= sighting.published;
                group.last_secs = group.last_secs.max(sighting.last_secs);
                group.indexes.push(index);
                if sighting.spot.snr_db > group.spot.snr_db {
                    group.freq_khz = sighting.spot.frequency_khz;
                }
                group.spot = stronger_copy(&group.spot, &sighting.spot);
            } else {
                groups.push(Group {
                    call: sighting.spot.callsign.clone(),
                    freq_khz: sighting.spot.frequency_khz,
                    copies: sighting.copies,
                    published: sighting.published,
                    last_secs: sighting.last_secs,
                    spot: sighting.spot.clone(),
                    indexes: vec![index],
                });
            }
        }
        let mut spots = Vec::new();
        let mut publish = Vec::new();
        // Confirmed calls being heard right now. A BUSTED line only goes
        // out beside one of these.
        let mut live_confirmed: Vec<f64> = Vec::new();
        for (group, variants) in readings_of_one_signal(groups, master, cfg) {
            let rival = variants
                .iter()
                .map(|variant| variant.copies)
                .max()
                .unwrap_or(0);
            let in_master = master.contains(&group.call);
            let needed = if in_master {
                cfg.master_copies
            } else {
                cfg.copies
            }
            .max(1)
                + u32::from(is_one_by_one(&group.call) || is_event_shape(&group.call));
            // Outside Master.scp a reading is only confirmed while it has
            // more copies than any other reading of the signal.
            let outvoted = !in_master && group.copies <= rival;
            let confirmed = group.copies >= needed && !outvoted;
            // A spot goes out when a copy is credited to it now, on a
            // frequency the receiver is tuned to. Copies left over after
            // older ones expire, or a station the receiver has tuned away
            // from, are not news.
            let heard_now = self.heard_now(&group, at_secs, cfg);
            let fresh = confirmed
                && heard_now
                && !group.published
                && !self.sent_recently(&group.call, group.freq_khz, cfg);
            if confirmed && heard_now {
                live_confirmed.push(group.freq_khz);
            }
            if fresh {
                for index in &group.indexes {
                    self.sightings[*index].published = true;
                }
                self.note_sent(&group.call, group.freq_khz, at_secs, cfg);
            }
            let mut spot = group.spot;
            spot.callsign = group.call.clone();
            spot.confirmed = confirmed;
            spot.copies = group.copies;
            spot.copies_needed = needed;
            spot.in_master = in_master;
            spot.stale = !heard_now;
            if confirmed {
                // The other readings go out as BUSTED once, beside it.
                for variant in &variants {
                    if !master.contains(&variant.call) && self.heard_now(variant, at_secs, cfg) {
                        self.note_bust(&variant.spot, at_secs);
                    }
                }
            }
            if fresh {
                spot.quality = self.classify(&group.call, group.freq_khz, cfg);
                self.note_home(&group.call, group.freq_khz, cfg);
                publish.push(spot.clone());
            }
            spots.push(spot);
        }
        for bust in &mut self.busts {
            if bust.emitted {
                continue;
            }
            let confirmed_near = live_confirmed
                .iter()
                .any(|freq| near(*freq, bust.freq, cfg.tolerance_khz));
            if !confirmed_near {
                continue;
            }
            bust.emitted = true;
            let mut spot = bust.spot.clone();
            spot.callsign = bust.heard.clone();
            spot.confirmed = true;
            spot.quality = SkimQuality::Busted;
            publish.push(spot);
        }
        spots.sort_by(|a, b| a.frequency_khz.total_cmp(&b.frequency_khz));
        QualityUpdate { spots, publish }
    }

    /// A copy was credited to the group within one independent-copy
    /// interval of now, and its frequency is inside the heard span.
    fn heard_now(&self, group: &Group, at_secs: u64, cfg: &ConfirmConfig) -> bool {
        let recent = at_secs.saturating_sub(group.last_secs) <= cfg.independent_secs;
        let tuned = self.heard_span_khz.is_none_or(|(low, high)| {
            group.freq_khz >= low - cfg.tolerance_khz && group.freq_khz <= high + cfg.tolerance_khz
        });
        recent && tuned
    }

    /// The call was published on this frequency within the copy window.
    fn sent_recently(&self, call: &str, freq: f64, cfg: &ConfirmConfig) -> bool {
        self.sent
            .iter()
            .any(|(sent, old, _)| sent == call && near(*old, freq, cfg.tolerance_khz))
    }

    fn note_sent(&mut self, call: &str, freq: f64, at_secs: u64, cfg: &ConfirmConfig) {
        self.sent
            .retain(|(sent, old, _)| sent != call || !near(*old, freq, cfg.tolerance_khz));
        self.sent.push((call.to_string(), freq, at_secs));
    }

    /// QSY when the call was last confirmed elsewhere on the same band,
    /// within [`QSY_KHZ`]. A station heard on another band, or far up the
    /// band, is a new spot: one receiver cannot tell a move from a second
    /// operating position, and a copy that far off is more often old audio.
    fn classify(&self, call: &str, freq: f64, cfg: &ConfirmConfig) -> SkimQuality {
        let band = band_name(freq);
        let homes: Vec<f64> = self
            .homes
            .iter()
            .filter(|(home, old)| home == call && band_name(*old) == band)
            .map(|(_, old)| *old)
            .collect();
        let here = homes.iter().any(|old| near(*old, freq, cfg.tolerance_khz));
        let moved = homes.iter().any(|old| (old - freq).abs() <= QSY_KHZ);
        if moved && !here {
            SkimQuality::Qsy
        } else {
            SkimQuality::Valid
        }
    }

    /// One home per call per band.
    fn note_home(&mut self, call: &str, freq: f64, cfg: &ConfirmConfig) {
        if let Some(home) = self
            .homes
            .iter_mut()
            .find(|(home, old)| home == call && near(*old, freq, cfg.tolerance_khz))
        {
            home.1 = freq;
            return;
        }
        let band = band_name(freq);
        self.homes
            .retain(|(home, old)| home != call || band_name(*old) != band);
        self.homes.push((call.to_string(), freq));
    }

    fn note_bust(&mut self, spot: &Spot, at_secs: u64) {
        let heard = spot.callsign.to_ascii_uppercase();
        // One BUSTED line per bust per window. A recording or a station
        // that repeats itself makes the same bust every time round.
        let already = self
            .busts
            .iter()
            .any(|bust| bust.heard == heard && (bust.freq - spot.frequency_khz).abs() < 1.0);
        if already {
            return;
        }
        self.busts.push(PendingBust {
            heard,
            freq: spot.frequency_khz,
            at_secs,
            spot: spot.clone(),
            emitted: false,
        });
    }
}

/// Two spellings one copying slip apart: one character added, dropped, or
/// changed (`N7AXZR`/`N7AXZX`), or the same dits and dahs with a letter space
/// in a different place. A long gap inside `L` (`.-..`) reads `RE`
/// (`.-. .`), so `K8AXLR` comes out `K8AXRER`; a short one between `K` and
/// `1` reads `KWM`, so `K1ABC` comes out `KWMABC`.
fn one_slip(a: &str, b: &str) -> bool {
    a != b && (levenshtein(a, b) == 1 || same_keying(a, b))
}

fn same_keying(a: &str, b: &str) -> bool {
    let keying = |call: &str| -> String {
        encode_morse(call)
            .chars()
            .filter(|ch| matches!(ch, '.' | '-'))
            .collect()
    };
    let (ka, kb) = (keying(a), keying(b));
    !ka.is_empty() && ka == kb
}

/// Busted readings of one signal (`K1AMXT`, `K1AMXE`, `K1ANXT`, `K1AMXN`) are
/// one spot. Groups within the frequency tolerance whose calls are a couple
/// of copying slips apart are clustered, and only the best-supported
/// reading is kept: a call in Master.scp first, then the most copies, then
/// the loudest. Each kept group comes with its variants. A variant's copies
/// never count for the kept reading.
/// Two calls that are both in Master.scp stay apart.
fn readings_of_one_signal(
    mut groups: Vec<Group>,
    master: &MasterList,
    cfg: &ConfirmConfig,
) -> Vec<(Group, Vec<Group>)> {
    groups.sort_by(|a, b| {
        master
            .contains(&b.call)
            .cmp(&master.contains(&a.call))
            .then(b.copies.cmp(&a.copies))
            .then(b.spot.snr_db.total_cmp(&a.spot.snr_db))
    });
    let mut kept: Vec<(Group, Vec<Group>)> = Vec::new();
    for group in groups {
        let leader = kept.iter_mut().find(|(leader, _)| {
            near(leader.freq_khz, group.freq_khz, cfg.tolerance_khz)
                && variant_reading(&leader.call, &group.call)
                // Two calls both in Master.scp are two stations.
                && !(master.contains(&leader.call) && master.contains(&group.call))
        });
        match leader {
            Some((_, variants)) => variants.push(group),
            None => kept.push((group, Vec::new())),
        }
    }
    kept
}

/// Two readings of one call: up to two characters apart (one for calls of
/// three characters or fewer), or the same dits and dahs.
fn variant_reading(a: &str, b: &str) -> bool {
    let (a, b) = (base_call(a), base_call(b));
    if a == b {
        return true;
    }
    let slips = if a.len().min(b.len()) >= 4 { 2 } else { 1 };
    levenshtein(a, b) <= slips || same_keying(a, b)
}

struct Group {
    call: String,
    freq_khz: f64,
    copies: u32,
    published: bool,
    /// The newest copy in the group.
    last_secs: u64,
    spot: Spot,
    indexes: Vec<usize>,
}

/// The louder of two copies of one station. A slow CQ is longer than the
/// live window, so the louder copy can start after the `CQ`. The text that
/// still shows the station calling is kept, so the spot keeps its CQ tag.
fn stronger_copy(old: &Spot, new: &Spot) -> Spot {
    let (mut best, other) = if new.snr_db > old.snr_db {
        (new.clone(), old)
    } else {
        (old.clone(), new)
    };
    if !shows_calling(&best.text) && shows_calling(&other.text) {
        best.text = other.text.clone();
    }
    best
}

/// `CQ`, `TEST`, `DX` or a beacon marker in the text.
fn shows_calling(text: &str) -> bool {
    if !activity_tag(text, "").is_empty() {
        return true;
    }
    text.to_ascii_uppercase()
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|token| token == "TEST")
}

fn labeled(spot: &Spot, call: &str) -> Spot {
    let mut spot = spot.clone();
    spot.callsign = call.to_string();
    spot
}

fn near(a: f64, b: f64, tolerance_khz: f64) -> bool {
    (a - b).abs() <= tolerance_khz + 1e-6
}

fn unique_leader(calls: &[String], sightings: &[Sighting]) -> Option<String> {
    let mut best: Option<(String, u32)> = None;
    let mut tie = false;
    for call in calls {
        let copies = sightings
            .iter()
            .filter(|sighting| sighting.spot.callsign == *call)
            .map(|sighting| sighting.copies)
            .sum();
        match &best {
            Some((_, n)) if copies == *n => tie = true,
            Some((_, n)) if copies > *n => {
                best = Some((call.clone(), copies));
                tie = false;
            }
            None => best = Some((call.clone(), copies)),
            _ => {}
        }
    }
    if tie {
        None
    } else {
        best.map(|(call, _)| call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(call: &str, khz: f64, snr: f32, text: &str) -> Spot {
        Spot {
            callsign: call.into(),
            frequency_khz: khz,
            rf_hz: khz * 1000.0,
            frequency_hz: 600.0,
            wpm: 22.0,
            snr_db: snr,
            time_utc: "1200".into(),
            text: text.into(),
            confirmed: false,
            copies: 0,
            copies_needed: 0,
            in_master: false,
            stale: false,
            quality: SkimQuality::Valid,
        }
    }

    fn cfg() -> ConfirmConfig {
        ConfirmConfig::default()
    }

    #[test]
    fn a_bare_copy_and_a_portable_copy_are_one_station() {
        let master = MasterList::default();
        // First window heard the call before the /4, the next caught it.
        let mut ledger = CopyLedger::default();
        let first = ledger.observe(
            &[spot("K1AMXT", 7030.0, 15.0, "CQ DE K1AMXT K")],
            100,
            &master,
            &cfg(),
        );
        assert!(first.publish.is_empty());
        let second = ledger.observe(
            &[spot("K1AMXT/4", 7030.0, 16.0, "CQ DE K1AMXT/4 K")],
            140,
            &master,
            &cfg(),
        );
        assert_eq!(second.spots.len(), 1, "{:?}", second.spots);
        assert_eq!(second.spots[0].callsign, "K1AMXT/4");
        assert!(second.spots[0].confirmed);
        assert_eq!(second.publish.len(), 1);
        // And the other way round: once /4 is known, a bare copy counts toward it.
        let mut ledger = CopyLedger::default();
        ledger.observe(
            &[spot("K1AMXT/4", 7030.0, 15.0, "CQ DE K1AMXT/4 K")],
            100,
            &master,
            &cfg(),
        );
        let later = ledger.observe(
            &[spot("K1AMXT", 7030.0, 15.0, "CQ DE K1AMXT K")],
            140,
            &master,
            &cfg(),
        );
        assert_eq!(later.spots.len(), 1);
        assert_eq!(later.spots[0].callsign, "K1AMXT/4");
        assert!(later.spots[0].confirmed);
        // A busted spot is never filed for the bare call.
        assert!(later
            .publish
            .iter()
            .all(|s| s.quality != SkimQuality::Busted));
    }

    #[test]
    fn one_copy_stays_unconfirmed_and_is_not_published() {
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[spot("W1AMXY", 7000.4, 20.0, "CQ DE W1AMXY K")],
            1_000,
            &MasterList::default(),
            &cfg(),
        );
        assert_eq!(update.spots.len(), 1);
        assert!(!update.spots[0].confirmed);
        assert_eq!(update.spots[0].copies, 1);
        assert_eq!(update.spots[0].copies_needed, 2);
        assert!(update.publish.is_empty());
    }

    #[test]
    fn a_repeated_call_in_one_transmission_confirms() {
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[spot("W1AMXY", 7000.4, 20.0, "CQ CQ DE W1AMXY W1AMXY K")],
            1_000,
            &MasterList::default(),
            &cfg(),
        );
        assert!(update.spots[0].confirmed, "{:?}", update.spots[0]);
        assert_eq!(update.spots[0].copies, 2);
        assert_eq!(update.publish.len(), 1);
        let again = ledger.observe(
            &[spot("W1AMXY", 7000.4, 20.0, "CQ CQ DE W1AMXY W1AMXY K")],
            1_005,
            &MasterList::default(),
            &cfg(),
        );
        assert!(
            again.publish.is_empty(),
            "the same audio must not be spotted twice"
        );
        assert!(again.spots[0].confirmed);
    }

    #[test]
    fn a_second_independent_copy_inside_the_window_publishes() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let first = ledger.observe(
            &[spot("N7AXZR", 14025.0, 15.0, "CQ DE N7AXZR K")],
            10_000,
            &master,
            &cfg(),
        );
        assert!(first.publish.is_empty());
        let second = ledger.observe(
            &[spot("N7AXZR", 14025.1, 16.0, "CQ DE N7AXZR K")],
            10_040,
            &master,
            &cfg(),
        );
        assert_eq!(second.spots.len(), 1);
        assert!(second.spots[0].confirmed);
        assert_eq!(second.spots[0].copies, 2);
        assert_eq!(second.publish.len(), 1);
        assert!((second.publish[0].frequency_khz - 14025.1).abs() < 1e-6);
    }

    /// Copies of a station keep arriving after it is published. When the
    /// copies that published it expire, the later ones are still enough to
    /// confirm it, but nothing new was heard, so nothing goes out again.
    #[test]
    fn leftover_copies_are_not_published_again_after_the_first_ones_expire() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let text = "CQ TEST K1AMXT";
        let mut sent = Vec::new();
        for at in [1_000, 1_040, 1_100, 1_200, 1_300] {
            let update =
                ledger.observe(&[spot("K1AMXT", 28051.0, 18.0, text)], at, &master, &cfg());
            sent.extend(update.publish.into_iter().map(|s| (at, s.callsign)));
        }
        assert_eq!(sent, vec![(1_040, "K1AMXT".to_string())]);
        // Tuned away: only other stations are heard from here on.
        for at in (1_310..=1_900).step_by(10) {
            let update = ledger.observe(
                &[spot("W1AMXY", 28076.0, 18.0, "CQ TEST W1AMXY W1AMXY")],
                at,
                &master,
                &cfg(),
            );
            assert!(
                update.publish.iter().all(|s| s.callsign != "K1AMXT"),
                "K1AMXT published again at {at} s with no new copy"
            );
        }
    }

    #[test]
    fn a_station_still_heard_a_window_later_is_spotted_again() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let text = "CQ TEST K1AMXT";
        let mut sent = Vec::new();
        for at in (1_000..=1_700).step_by(50) {
            let update =
                ledger.observe(&[spot("K1AMXT", 28051.0, 18.0, text)], at, &master, &cfg());
            sent.extend(update.publish.into_iter().map(|_| at));
        }
        assert_eq!(sent, vec![1_050, 1_700]);
    }

    #[test]
    fn a_call_outside_the_heard_span_is_not_published() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        ledger.set_heard_span(Some((14_024.7, 14_027.7)));
        let update = ledger.observe(
            &[
                spot("K1AMXT", 28051.0, 18.0, "CQ TEST K1AMXT K1AMXT"),
                spot("W1AMXY", 14025.5, 18.0, "CQ TEST W1AMXY W1AMXY"),
            ],
            1_000,
            &master,
            &cfg(),
        );
        let calls: Vec<&str> = update.publish.iter().map(|s| s.callsign.as_str()).collect();
        assert_eq!(calls, vec!["W1AMXY"]);
        ledger.set_heard_span(None);
        let later = ledger.observe(
            &[spot("K1AMXT", 28051.0, 18.0, "CQ TEST K1AMXT")],
            1_005,
            &master,
            &cfg(),
        );
        assert_eq!(later.publish.len(), 1);
    }

    #[test]
    fn a_copy_outside_ten_minutes_does_not_count() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        ledger.observe(
            &[spot("K8AXLR", 7001.6, 18.0, "CQ DE K8AXLR")],
            1_000,
            &master,
            &cfg(),
        );
        let later = ledger.observe(
            &[spot("K8AXLR", 7001.6, 18.0, "CQ DE K8AXLR")],
            1_000 + 601,
            &master,
            &cfg(),
        );
        assert!(!later.spots[0].confirmed);
        assert_eq!(later.spots[0].copies, 1);
        assert!(later.publish.is_empty());
    }

    #[test]
    fn a_different_frequency_is_a_different_spot() {
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[
                spot("K6AXSS", 7002.1, 18.0, "CQ DE K6AXSS K6AXSS"),
                // Close in strength, so not one station bleeding into the next.
                spot("K6AXSS", 7002.5, 16.0, "CQ DE K6AXSS"),
            ],
            5_000,
            &MasterList::default(),
            &cfg(),
        );
        assert_eq!(update.spots.len(), 2);
        assert!(update
            .spots
            .iter()
            .any(|spot| spot.confirmed && (spot.frequency_khz - 7002.1).abs() < 1e-6));
        assert!(update
            .spots
            .iter()
            .any(|spot| !spot.confirmed && (spot.frequency_khz - 7002.5).abs() < 1e-6));
    }

    #[test]
    fn a_one_by_one_call_needs_a_copy_more() {
        assert!(is_one_by_one("T7X"));
        assert!(is_one_by_one("K1A/P"));
        assert!(!is_one_by_one("K1AB"));
        assert!(!is_one_by_one("9A1X"));
        let master = MasterList::parse("K1A\n");
        let mut ledger = CopyLedger::default();
        // Seen twice: enough for another unknown call, not for a 1x1 one.
        let update = ledger.observe(
            &[spot("T7X", 7010.0, 20.0, "CQ DE T7X T7X")],
            1_000,
            &MasterList::default(),
            &cfg(),
        );
        assert!(!update.spots[0].confirmed);
        assert_eq!(update.spots[0].copies_needed, 3);
        // In the call list, one copy is not enough either.
        let update = CopyLedger::default().observe(
            &[spot("K1A", 7012.0, 20.0, "CQ DE K1A")],
            1_000,
            &master,
            &cfg(),
        );
        assert!(!update.spots[0].confirmed);
        assert_eq!(update.spots[0].copies_needed, 2);
    }

    #[test]
    fn master_scp_confirms_on_one_copy_and_unknown_calls_need_two() {
        let master = MasterList::parse(
            "! sample\nW1AMXY\n# comment\nN0CALL/P\n; ignore\n/K8AXLR\nkh6/w1amxy note\n",
        );
        assert!(master.contains("W1AMXY"));
        assert_eq!(master.len(), 2);
        assert!(master.contains("kh6/w1amxy"));
        assert!(master.contains("N0CALL"));
        assert!(!master.contains("K8AXLR"));
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[
                spot("W1AMXY", 7000.4, 20.0, "CQ DE W1AMXY K"),
                spot("K8AXLR", 7001.6, 18.0, "CQ DE K8AXLR K"),
            ],
            2_000,
            &master,
            &cfg(),
        );
        let w1amxy = update
            .spots
            .iter()
            .find(|spot| spot.callsign == "W1AMXY")
            .unwrap();
        let k8axlr = update
            .spots
            .iter()
            .find(|spot| spot.callsign == "K8AXLR")
            .unwrap();
        assert!(w1amxy.confirmed && w1amxy.in_master);
        assert_eq!(w1amxy.copies_needed, 1);
        assert!(!k8axlr.confirmed && !k8axlr.in_master);
        assert_eq!(k8axlr.copies_needed, 2);
        assert_eq!(update.publish.len(), 1);
        assert_eq!(update.publish[0].callsign, "W1AMXY");
    }

    #[test]
    fn garbage_calls_are_dropped() {
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[spot("E1EEEE", 7010.0, 30.0, "DE E1EEEE E1EEEE")],
            3_000,
            &MasterList::default(),
            &cfg(),
        );
        assert!(update.spots.is_empty());
        assert!(update.publish.is_empty());
    }

    #[test]
    fn a_one_character_miss_on_the_same_frequency_joins_the_master_call() {
        let master = MasterList::parse("W1AMXY\n");
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[
                spot("W1AMXY", 7000.4, 22.0, "CQ DE W1AMXY K"),
                spot("W1AMXZ", 7000.5, 9.0, "CQ DE W1AMXZ K"),
            ],
            4_000,
            &master,
            &cfg(),
        );
        assert_eq!(
            update.spots.len(),
            1,
            "{:?}",
            update.spots.iter().map(|s| &s.callsign).collect::<Vec<_>>()
        );
        assert_eq!(update.spots[0].callsign, "W1AMXY");
        assert!(update.spots[0].confirmed);
    }

    #[test]
    fn two_real_master_calls_one_character_apart_both_stay() {
        let master = MasterList::parse("K1AMXT\nK1AMXD\n");
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[
                spot("K1AMXT", 14070.0, 20.0, "CQ DE K1AMXT K1AMXT"),
                spot("K1AMXD", 14070.1, 19.0, "CQ DE K1AMXD K1AMXD"),
            ],
            6_000,
            &master,
            &cfg(),
        );
        let calls: Vec<_> = update
            .spots
            .iter()
            .map(|spot| spot.callsign.as_str())
            .collect();
        assert!(
            calls.contains(&"K1AMXT") && calls.contains(&"K1AMXD"),
            "{calls:?}"
        );
    }

    #[test]
    fn a_weaker_near_miss_without_a_master_joins_the_stronger_copy() {
        let mut ledger = CopyLedger::default();
        let update = ledger.observe(
            &[
                spot("N7AXZR", 14025.0, 20.0, "CQ DE N7AXZR N7AXZR"),
                spot("N7AXZX", 14025.1, 8.0, "CQ DE N7AXZX"),
            ],
            7_000,
            &MasterList::default(),
            &cfg(),
        );
        assert_eq!(update.spots.len(), 1);
        assert_eq!(update.spots[0].callsign, "N7AXZR");
        assert!(update.spots[0].confirmed);
        let bust = update
            .publish
            .iter()
            .find(|spot| spot.callsign == "N7AXZX")
            .expect("the miss is published as busted");
        assert_eq!(bust.quality, SkimQuality::Busted);
        assert_eq!(
            update
                .publish
                .iter()
                .find(|spot| spot.callsign == "N7AXZR")
                .unwrap()
                .quality,
            SkimQuality::Valid
        );
    }

    /// One strong CQ read several ways over a few windows: one spot, the
    /// best-supported reading, and no variant confirming another.
    #[test]
    fn busted_readings_of_one_signal_are_one_spot() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let mut sent = Vec::new();
        let mut last = None;
        for (at, call, khz) in [
            (1_000, "K1AMXT", 28019.68),
            (1_012, "K1ANXT", 28019.70),
            (1_024, "K1AMXE", 28019.67),
            (1_036, "K1AMXN", 28019.68),
            (1_048, "K1AMXT", 28019.69),
            (1_060, "K1AMXN", 28019.68),
            (1_072, "K1AMXT", 28019.68),
        ] {
            let text = format!("CQ TEST {call}");
            let update = ledger.observe(&[spot(call, khz, 25.0, &text)], at, &master, &cfg());
            sent.extend(update.publish);
            last = Some(update.spots);
        }
        let spots = last.unwrap();
        assert_eq!(spots.len(), 1, "{spots:?}");
        assert_eq!(spots[0].callsign, "K1AMXT");
        assert_eq!(spots[0].copies, 3, "variants do not add copies");
        let valid: Vec<_> = sent
            .iter()
            .filter(|spot| spot.quality != SkimQuality::Busted)
            .map(|spot| spot.callsign.as_str())
            .collect();
        assert_eq!(valid, ["K1AMXT"]);
    }

    /// Two readings of one signal with as many copies each: neither goes
    /// out until one of them has more.
    #[test]
    fn a_tie_between_readings_is_held() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let mut sent = Vec::new();
        for (at, calls) in [
            (1_000, vec!["K1AMXE"]),
            (1_030, vec!["K1AMXT"]),
            (1_060, vec!["K1AMXE", "K1AMXT"]),
        ] {
            let batch: Vec<Spot> = calls
                .iter()
                .map(|call| spot(call, 28019.7, 25.0, &format!("CQ {call}")))
                .collect();
            sent.extend(ledger.observe(&batch, at, &master, &cfg()).publish);
        }
        assert!(sent.is_empty(), "two copies against two: {sent:?}");
        let update = ledger.observe(
            &[spot("K1AMXT", 28019.7, 25.0, "CQ K1AMXT")],
            1_090,
            &master,
            &cfg(),
        );
        let valid: Vec<_> = update
            .publish
            .iter()
            .filter(|spot| spot.quality != SkimQuality::Busted)
            .map(|spot| spot.callsign.as_str())
            .collect();
        assert_eq!(valid, ["K1AMXT"]);
        assert_eq!(update.spots.len(), 1);
    }

    #[test]
    fn a_letter_split_by_a_long_gap_is_the_same_station() {
        assert!(same_keying("K8AXLR", "K8AXRER"));
        assert!(same_keying("K1ABC", "KWMABC"));
        assert!(!same_keying("K8AXLR", "K8AXLT"));
        assert!(!one_slip("K8AXLR", "K8AXLR"));
    }

    /// A looping recording where K8AXLR is always copied twice and once as
    /// K8AXRER. The split-letter bust must never go out VALID.
    #[test]
    fn a_repeating_split_letter_bust_is_never_valid() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let mut valid = Vec::new();
        let mut busted = 0;
        for lap in 0..40_u64 {
            let t = 1_000 + lap * 52;
            for (offset, batch) in [
                (0, vec![spot("K8AXLR", 7026.6, 18.0, "TEST K8AXLR K8AXLR")]),
                (9, vec![spot("K8AXRER", 7026.6, 12.0, "TEST K8AXRER")]),
            ] {
                let update = ledger.observe(&batch, t + offset, &master, &cfg());
                for published in update.publish {
                    if published.quality == SkimQuality::Busted {
                        busted += 1;
                    } else {
                        valid.push(published.callsign);
                    }
                }
            }
        }
        assert!(!valid.iter().any(|call| call == "K8AXRER"), "{valid:?}");
        assert!(valid.iter().any(|call| call == "K8AXLR"));
        // About 35 minutes: at most one BUSTED line per ten-minute window.
        assert!(busted <= 4, "{busted} busted lines");
    }

    /// The bust can be heard before the real call has any copies.
    #[test]
    fn a_split_letter_bust_heard_first_is_still_folded() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let mut valid = Vec::new();
        for lap in 0..20_u64 {
            let t = 1_000 + lap * 52;
            for (offset, batch) in [
                (0, vec![spot("K8AXRER", 7026.6, 12.0, "TEST K8AXRER")]),
                (9, vec![spot("K8AXLR", 7026.6, 18.0, "TEST K8AXLR K8AXLR")]),
            ] {
                let update = ledger.observe(&batch, t + offset, &master, &cfg());
                for published in update.publish {
                    if published.quality != SkimQuality::Busted {
                        valid.push(published.callsign);
                    }
                }
            }
        }
        assert!(!valid.iter().any(|call| call == "K8AXRER"), "{valid:?}");
    }

    #[test]
    fn a_confirmed_call_on_a_new_frequency_is_a_qsy() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let first = ledger.observe(
            &[spot("W1AMXY", 14025.0, 20.0, "CQ DE W1AMXY W1AMXY")],
            1_000,
            &master,
            &cfg(),
        );
        assert_eq!(first.publish.len(), 1);
        assert_eq!(first.publish[0].quality, SkimQuality::Valid);
        let moved = ledger.observe(
            &[spot("W1AMXY", 14026.0, 18.0, "CQ DE W1AMXY W1AMXY")],
            1_100,
            &master,
            &cfg(),
        );
        assert_eq!(moved.publish.len(), 1);
        assert_eq!(moved.publish[0].quality, SkimQuality::Qsy);
        assert!((moved.publish[0].frequency_khz - 14026.0).abs() < 1e-6);
    }

    #[test]
    fn a_call_on_another_band_or_far_up_the_band_is_not_a_qsy() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let text = "CQ TEST W1AMXY W1AMXY";
        ledger.observe(
            &[spot("W1AMXY", 28019.7, 20.0, text)],
            1_000,
            &master,
            &cfg(),
        );
        for (at, khz) in [(1_100, 7021.7), (1_200, 28030.7)] {
            let update = ledger.observe(&[spot("W1AMXY", khz, 20.0, text)], at, &master, &cfg());
            assert_eq!(update.publish.len(), 1, "{khz}");
            assert_eq!(update.publish[0].quality, SkimQuality::Valid, "{khz}");
        }
        // The 10 m home is now 28030.7, and a small move from there is a QSY.
        let back = ledger.observe(
            &[spot("W1AMXY", 28031.5, 20.0, text)],
            1_300,
            &master,
            &cfg(),
        );
        assert_eq!(back.publish.len(), 1);
        assert_eq!(back.publish[0].quality, SkimQuality::Qsy);
    }

    /// A loud K8AXLR leaks into the weak station 300 Hz up. That copy must not
    /// be confirmed and sent to the logger as a second, `QSY` spot.
    #[test]
    fn a_weak_copy_beside_a_loud_one_is_not_a_qsy() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let mut sent = Vec::new();
        for n in 0..8u64 {
            let at = 1_000 + n * 12;
            let update = ledger.observe(
                &[
                    spot("K8AXLR", 14025.4, 23.0, "CQ TEST K8AXLR K8AXLR"),
                    spot("K8AXLR", 14025.7, 5.0, "TEST K8AXLR K8AXLR"),
                ],
                at,
                &master,
                &cfg(),
            );
            sent.extend(update.publish);
        }
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].quality, SkimQuality::Valid);
        assert!((sent[0].frequency_khz - 14025.4).abs() < 1e-6);
    }

    /// The bleed rule leaves a real move alone: the call stopped on the old
    /// frequency and turns up 400 Hz away at a similar strength.
    #[test]
    fn a_nearby_move_at_the_same_strength_is_still_a_qsy() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        let first = ledger.observe(
            &[spot("K8AXLR", 14025.4, 20.0, "CQ TEST K8AXLR K8AXLR")],
            1_000,
            &master,
            &cfg(),
        );
        assert_eq!(first.publish.len(), 1);
        let moved = ledger.observe(
            &[spot("K8AXLR", 14025.8, 18.0, "CQ TEST K8AXLR K8AXLR")],
            1_010,
            &master,
            &cfg(),
        );
        assert_eq!(moved.publish.len(), 1);
        assert_eq!(moved.publish[0].quality, SkimQuality::Qsy);
    }

    /// 12 WPM: the first window holds `CQ DE W8IXAA`, the louder one a few
    /// seconds later starts after the CQ. The spot keeps its CQ tag.
    #[test]
    fn a_slow_cq_keeps_its_cq_tag() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        ledger.observe(
            &[spot("W8IXAA", 14025.1, 25.0, "CQ DE W8IXAA E")],
            1_009,
            &master,
            &cfg(),
        );
        let update = ledger.observe(
            &[spot("W8IXAA", 14025.1, 26.0, "K DE W8IXAA W8IXAA")],
            1_013,
            &master,
            &cfg(),
        );
        assert_eq!(update.publish.len(), 1);
        let line = crate::format_cluster_spot("N0CALL", &update.publish[0]);
        assert!(line.contains(" CQ "), "{line}");
    }

    /// Two separate copies a minute apart, the louder one without the CQ.
    #[test]
    fn the_cq_tag_survives_across_copies() {
        let mut ledger = CopyLedger::default();
        let master = MasterList::default();
        ledger.observe(
            &[spot("W8IXAA", 14025.1, 12.0, "CQ DE W8IXAA")],
            1_000,
            &master,
            &cfg(),
        );
        let update = ledger.observe(
            &[spot("W8IXAA", 14025.1, 20.0, "DE W8IXAA K")],
            1_060,
            &master,
            &cfg(),
        );
        assert_eq!(update.publish.len(), 1);
        assert_eq!(crate::activity_tag(&update.publish[0].text, "W8IXAA"), "CQ");
        assert!((update.publish[0].snr_db - 20.0).abs() < 1e-6);
    }
}

#[cfg(test)]
mod fade_busts {
    use super::*;
    fn sp(call: &str, text: &str) -> Spot {
        Spot {
            callsign: call.into(),
            frequency_khz: 7001.0,
            rf_hz: 7_001_000.0,
            frequency_hz: 1000.0,
            wpm: 22.0,
            snr_db: 10.0,
            time_utc: "1200".into(),
            text: text.into(),
            confirmed: false,
            copies: 0,
            copies_needed: 0,
            in_master: false,
            stale: false,
            quality: SkimQuality::Valid,
        }
    }
    #[test]
    fn a_bust_heard_once_does_not_take_the_real_calls_copy() {
        let mut l = CopyLedger::default();
        let m = MasterList::default();
        let c = ConfirmConfig::default();
        let mut valid = Vec::new();
        let mut busted = Vec::new();
        for (t, call, text) in [
            (1000, "N7AXZR", "CQ DE N7AXZR T7AXZR"),
            (1025, "N7AXZH", "ENQ DE N7AXZH N7AXG"),
            (1050, "N7AXZR", "CQ DE N7AXZR N7AXG"),
        ] {
            for p in l.observe(&[sp(call, text)], t, &m, &c).publish {
                if p.quality == SkimQuality::Busted {
                    busted.push(p.callsign);
                } else {
                    valid.push(p.callsign);
                }
            }
        }
        assert_eq!(valid, vec!["N7AXZR".to_string()], "busted: {busted:?}");
    }
}
