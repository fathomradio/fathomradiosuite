//! Spot handoff and replay-safe contact intake.
//!
//! A spot is evidence that a station was heard. [`draft_from_spot`] turns it
//! into a draft the operator reviews before saving. Nothing here saves.
//!
//! Every saved contact that came from outside the entry line carries a
//! [`SourceKey`]. [`crate::LogbookStore::insert_qso_once`] stores one contact
//! per key, so a replayed or relayed event leaves one record.

use std::fmt;

use crate::band::Band;
use crate::callsign::Callsign;
use crate::error::DomainError;
use crate::grid::Grid;
use crate::mode::Mode;
use crate::qso::{Qso, QsoId};
use crate::time::{UtcDate, UtcTime};

/// A rig reading older than this does not fill a new contact. It matches the
/// station's own staleness rule.
pub const CAT_FRESH_MS: i64 = 2_000;

/// A dial further than this from the spot gets a note on the draft.
pub const DIAL_TOLERANCE_HZ: u64 = 1_000;

const MAX_EVENT_ID: usize = 128;
const DAY_MS: i64 = 86_400_000;
/// Julian day of 1970-01-01.
const UNIX_EPOCH_JD: i64 = 2_440_588;

/// Identity of a contact that came from another app, or of a draft. The same
/// key always names the same contact.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceKey(String);

impl SourceKey {
    /// The key for a suite event id. `None` for an empty or malformed id.
    pub fn event(event_id: &str) -> Option<Self> {
        valid_id(event_id).then(|| Self(format!("event:{event_id}")))
    }

    /// A key from the fields that define a contact: call, UTC date and
    /// minute, band and mode. Used when the sender gave no event id.
    pub fn fingerprint(qso: &Qso) -> Self {
        let band = qso
            .band
            .or_else(|| qso.freq_hz.and_then(Band::from_hz))
            .map_or("-", Band::as_adif);
        let mode = qso.mode.as_ref().map_or("-", Mode::as_adif);
        Self(format!(
            "contact:{}|{}|{:02}{:02}|{}|{}",
            qso.call.as_str().to_ascii_uppercase(),
            qso.qso_date.to_adif(),
            qso.time_on.hour(),
            qso.time_on.minute(),
            band.to_ascii_uppercase(),
            mode.to_ascii_uppercase(),
        ))
    }

    /// The event id when there is a usable one, else the fingerprint.
    pub fn for_contact(event_id: Option<&str>, qso: &Qso) -> Self {
        event_id
            .and_then(Self::event)
            .unwrap_or_else(|| Self::fingerprint(qso))
    }

    /// A stored key, as read back from the database.
    pub fn from_stored(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_EVENT_ID && id.bytes().all(|b| b.is_ascii_graphic())
}

/// What [`crate::LogbookStore::insert_qso_once`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    /// A new contact was stored.
    Inserted(QsoId),
    /// The key was already stored and the offer agreed with it, but carried
    /// fields the stored contact lacked. Those were added; nothing stored was
    /// changed. WSJT-X sends a contact twice this way: once without the ADIF
    /// record, once with it and without the frequency.
    Filled(QsoId),
    /// The key was already stored. Nothing changed. `differs` says the offer
    /// disagrees with a stored value, so the operator should review it.
    AlreadyStored { id: QsoId, differs: bool },
}

impl Saved {
    pub fn id(self) -> QsoId {
        match self {
            Self::Inserted(id) | Self::Filled(id) | Self::AlreadyStored { id, .. } => id,
        }
    }

    pub fn inserted(self) -> bool {
        matches!(self, Self::Inserted(_))
    }
}

/// True when `stored` is the contact `offered`, ignoring the stored id.
pub fn same_contact(stored: &Qso, offered: &Qso) -> bool {
    let mut stored = stored.clone();
    stored.id = offered.id;
    stored == *offered
}

/// How an offer under a stored key compares with the stored contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reconcile {
    /// Nothing new.
    Same,
    /// No value disagrees, and the offer fills fields the stored contact
    /// lacks. The merged contact keeps every stored value.
    Fills(Box<Qso>),
    /// A field set on both sides has different values.
    Conflict,
}

/// Compare an offer with the stored contact. A field only one side has is
/// not a conflict.
pub fn reconcile(stored: &Qso, offered: &Qso) -> Reconcile {
    if stored.call != offered.call
        || stored.qso_date != offered.qso_date
        || stored.time_on != offered.time_on
    {
        return Reconcile::Conflict;
    }
    let mut merged = stored.clone();
    let mut filled = false;
    macro_rules! fields {
        ($($f:ident),*) => {$(
            match (&stored.$f, &offered.$f) {
                (Some(a), Some(b)) if a != b => return Reconcile::Conflict,
                (None, Some(b)) => {
                    merged.$f = Some(b.clone());
                    filled = true;
                }
                _ => {}
            }
        )*};
    }
    fields!(
        station_call,
        operator,
        time_off,
        band,
        mode,
        submode,
        freq_hz,
        rst_sent,
        rst_rcvd,
        grid,
        dxcc,
        state,
        cqz,
        ituz,
        iota,
        sig,
        sig_info,
        my_sig,
        my_sig_info,
        comment,
        name,
        contest_id,
        stx,
        srx,
        tx_pwr
    );
    match (
        stored.adif_fields.is_empty(),
        offered.adif_fields.is_empty(),
    ) {
        (true, false) => {
            merged.adif_fields = offered.adif_fields.clone();
            filled = true;
        }
        (false, false) if stored.adif_fields != offered.adif_fields => {
            // Standard fields were compared above through the struct, where
            // `14.025` and `14.025000` are the same frequency. Other fields
            // conflict only when both carry one with a different value; a
            // field only the offer has is added.
            for field in offered
                .adif_fields
                .iter()
                .filter(|f| !crate::qso::is_known(&f.name))
            {
                match merged
                    .adif_fields
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&field.name))
                {
                    Some(s) if s.value != field.value => return Reconcile::Conflict,
                    Some(_) => {}
                    None => {
                        merged.adif_fields.push(field.clone());
                        filled = true;
                    }
                }
            }
        }
        _ => {}
    }
    if filled {
        Reconcile::Fills(Box::new(merged))
    } else {
        Reconcile::Same
    }
}

/// The last dial and mode the station reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RigReading {
    pub freq_hz: u64,
    pub mode: Option<Mode>,
    /// When this reading arrived, in UTC milliseconds.
    pub read_at_ms: i64,
    /// The station said the reading is stale, for example in `cat_health`.
    pub stale: bool,
}

impl RigReading {
    /// Usable to fill a new contact at `now_ms`.
    pub fn is_fresh(&self, now_ms: i64) -> bool {
        !self.stale && (0..=CAT_FRESH_MS).contains(&(now_ms - self.read_at_ms))
    }
}

/// A heard station, from a skimmer, a decoder, a cluster or the station bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotEvidence {
    pub call: Callsign,
    pub freq_hz: u64,
    pub mode: Option<Mode>,
    pub grid: Option<Grid>,
    /// When the station was heard, in UTC milliseconds.
    pub heard_at_ms: i64,
    /// Who reported it, such as `fathom_cw` or a cluster spotter.
    pub reporter: String,
    /// The suite event id, when the spot carried one.
    pub event_id: Option<String>,
}

/// Where the draft's frequency came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreqSource {
    /// A fresh rig reading.
    Rig,
    /// The spot, because there was no fresh rig reading. Check the dial.
    Spot,
}

/// Something the operator should see before saving a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DraftNote {
    /// No rig reading at all.
    NoRig,
    /// The rig reading was stale, so the spot frequency was used.
    RigStale { age_ms: i64 },
    /// The dial is away from the spotted frequency.
    DialAwayFromSpot { offset_hz: i64 },
    /// The spot was heard this long ago.
    SpotAge { age_ms: i64 },
}

impl fmt::Display for DraftNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRig => f.write_str("no rig reading; frequency from the spot"),
            Self::RigStale { age_ms } => write!(
                f,
                "rig reading {} s old; frequency from the spot",
                age_ms / 1000
            ),
            Self::DialAwayFromSpot { offset_hz } => {
                write!(f, "dial is {offset_hz:+} Hz from the spot")
            }
            Self::SpotAge { age_ms } => write!(f, "heard {} s ago", age_ms / 1000),
        }
    }
}

/// A contact for the operator to review. It is not saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub qso: Qso,
    pub freq_from: FreqSource,
    pub notes: Vec<DraftNote>,
    /// Saving the same draft twice, for example on a retry, stores one contact.
    pub key: SourceKey,
    pub evidence: SpotEvidence,
}

/// Build a draft from a spot at `now_ms`. The contact starts now, not when the
/// station was heard. Frequency and mode come from the rig only when its
/// reading is fresh; otherwise from the spot, with a note.
pub fn draft_from_spot(
    spot: &SpotEvidence,
    rig: Option<&RigReading>,
    now_ms: i64,
) -> Result<Draft, DomainError> {
    let (date, time) = utc_from_ms(now_ms)?;
    let mut qso = Qso::new(spot.call.clone(), date, time);
    let mut notes = Vec::new();
    let fresh = rig.filter(|r| r.is_fresh(now_ms));
    let freq_from = match (rig, fresh) {
        (_, Some(r)) => {
            qso.freq_hz = Some(r.freq_hz);
            qso.mode = r.mode.clone().or_else(|| spot.mode.clone());
            let offset = r.freq_hz as i64 - spot.freq_hz as i64;
            if offset.unsigned_abs() > DIAL_TOLERANCE_HZ {
                notes.push(DraftNote::DialAwayFromSpot { offset_hz: offset });
            }
            FreqSource::Rig
        }
        (Some(r), None) => {
            notes.push(DraftNote::RigStale {
                age_ms: now_ms - r.read_at_ms,
            });
            FreqSource::Spot
        }
        (None, None) => {
            notes.push(DraftNote::NoRig);
            FreqSource::Spot
        }
    };
    if freq_from == FreqSource::Spot {
        qso.freq_hz = Some(spot.freq_hz);
        qso.mode = spot.mode.clone();
    }
    qso.band = qso.freq_hz.and_then(Band::from_hz);
    qso.grid = spot.grid.clone();
    notes.push(DraftNote::SpotAge {
        age_ms: (now_ms - spot.heard_at_ms).max(0),
    });
    let key = match spot.event_id.as_deref().filter(|id| valid_id(id)) {
        Some(id) => SourceKey(format!("draft:{id}")),
        None => SourceKey(format!(
            "draft:{}|{}|{}",
            spot.call.as_str().to_ascii_uppercase(),
            spot.freq_hz,
            spot.heard_at_ms
        )),
    };
    Ok(Draft {
        qso,
        freq_from,
        notes,
        key,
        evidence: spot.clone(),
    })
}

/// UTC date and time for milliseconds since the Unix epoch.
pub fn utc_from_ms(ms: i64) -> Result<(UtcDate, UtcTime), DomainError> {
    let date = UtcDate::from_julian_day(UNIX_EPOCH_JD + ms.div_euclid(DAY_MS))?;
    let time = UtcTime::from_millis(ms.rem_euclid(DAY_MS) as u32)?;
    Ok((date, time))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-17 19:44:15 UTC
    const NOW: i64 = 1_797_536_655_000;

    fn spot(event_id: Option<&str>) -> SpotEvidence {
        SpotEvidence {
            call: Callsign::parse("K1ABC").unwrap(),
            freq_hz: 14_025_000,
            mode: Some(Mode::Cw),
            grid: Some(Grid::parse("FN31").unwrap()),
            heard_at_ms: NOW - 30_000,
            reporter: "fathom_cw".into(),
            event_id: event_id.map(str::to_string),
        }
    }

    fn rig(freq_hz: u64, age_ms: i64, stale: bool) -> RigReading {
        RigReading {
            freq_hz,
            mode: Some(Mode::Cw),
            read_at_ms: NOW - age_ms,
            stale,
        }
    }

    #[test]
    fn a_fresh_rig_reading_fills_the_draft() {
        let d = draft_from_spot(&spot(None), Some(&rig(14_025_400, 500, false)), NOW).unwrap();
        assert_eq!(d.freq_from, FreqSource::Rig);
        assert_eq!(d.qso.freq_hz, Some(14_025_400));
        assert_eq!(d.qso.band, Some(Band::M20));
        assert_eq!(d.qso.qso_date.to_adif(), "20261217");
        assert_eq!(d.qso.time_on.to_adif(), "194415");
        assert_eq!(d.notes, vec![DraftNote::SpotAge { age_ms: 30_000 }]);
        assert_eq!(d.qso.grid.as_ref().map(Grid::as_str), Some("FN31"));
    }

    #[test]
    fn a_stale_or_old_or_missing_reading_falls_back_to_the_spot() {
        for (reading, note) in [
            (
                Some(rig(7_030_000, 2_001, false)),
                DraftNote::RigStale { age_ms: 2_001 },
            ),
            (
                Some(rig(7_030_000, 100, true)),
                DraftNote::RigStale { age_ms: 100 },
            ),
            (None, DraftNote::NoRig),
        ] {
            let d = draft_from_spot(&spot(None), reading.as_ref(), NOW).unwrap();
            assert_eq!(d.freq_from, FreqSource::Spot);
            assert_eq!(d.qso.freq_hz, Some(14_025_000));
            assert_eq!(d.qso.band, Some(Band::M20));
            assert_eq!(d.notes[0], note);
        }
    }

    #[test]
    fn a_reading_from_the_future_is_not_fresh() {
        assert!(!rig(14_025_000, -1, false).is_fresh(NOW));
        assert!(rig(14_025_000, 0, false).is_fresh(NOW));
        assert!(rig(14_025_000, CAT_FRESH_MS, false).is_fresh(NOW));
    }

    #[test]
    fn a_dial_away_from_the_spot_is_noted_both_ways() {
        let up = draft_from_spot(&spot(None), Some(&rig(14_026_500, 0, false)), NOW).unwrap();
        assert!(up
            .notes
            .contains(&DraftNote::DialAwayFromSpot { offset_hz: 1_500 }));
        let down = draft_from_spot(&spot(None), Some(&rig(14_023_000, 0, false)), NOW).unwrap();
        assert!(down
            .notes
            .contains(&DraftNote::DialAwayFromSpot { offset_hz: -2_000 }));
    }

    #[test]
    fn a_draft_keeps_its_key_across_rebuilds() {
        let a = draft_from_spot(&spot(Some("abc123")), None, NOW).unwrap();
        let b = draft_from_spot(&spot(Some("abc123")), None, NOW + 5_000).unwrap();
        assert_eq!(a.key, b.key);
        assert_eq!(a.key.as_str(), "draft:abc123");
        let c = draft_from_spot(&spot(None), None, NOW).unwrap();
        assert_eq!(c.key.as_str(), "draft:K1ABC|14025000|1797536625000");
    }

    #[test]
    fn event_keys_reject_empty_and_malformed_ids() {
        assert_eq!(SourceKey::event("").map(|k| k.0), None);
        assert_eq!(SourceKey::event("has space").map(|k| k.0), None);
        assert_eq!(SourceKey::event(&"x".repeat(129)).map(|k| k.0), None);
        assert_eq!(
            SourceKey::event("wsjtx-qso-0011").unwrap().as_str(),
            "event:wsjtx-qso-0011"
        );
    }

    #[test]
    fn the_fingerprint_ignores_seconds_and_case_but_not_band_or_mode() {
        let (date, time) = utc_from_ms(NOW).unwrap();
        let mut a = Qso::new(Callsign::parse("k1abc").unwrap(), date, time);
        a.freq_hz = Some(14_074_000);
        a.mode = Some(Mode::parse("FT8"));
        let mut b = a.clone();
        b.call = Callsign::parse("K1ABC").unwrap();
        b.time_on = UtcTime::new(19, 44, 59).unwrap();
        assert_eq!(SourceKey::fingerprint(&a), SourceKey::fingerprint(&b));
        assert_eq!(
            SourceKey::fingerprint(&a).as_str(),
            "contact:K1ABC|20261217|1944|20M|FT8"
        );
        let mut c = a.clone();
        c.freq_hz = Some(7_074_000);
        assert_ne!(SourceKey::fingerprint(&a), SourceKey::fingerprint(&c));
        let mut d = a.clone();
        d.mode = Some(Mode::Cw);
        assert_ne!(SourceKey::fingerprint(&a), SourceKey::fingerprint(&d));
        assert_eq!(
            SourceKey::for_contact(Some(""), &a),
            SourceKey::fingerprint(&a)
        );
        assert_eq!(SourceKey::for_contact(Some("e1"), &a).as_str(), "event:e1");
    }

    #[test]
    fn reconcile_fills_gaps_and_flags_only_real_disagreements() {
        let (date, time) = utc_from_ms(NOW).unwrap();
        let mut from_udp = Qso::new(Callsign::parse("K1ABC").unwrap(), date, time);
        from_udp.freq_hz = Some(14_074_000);
        from_udp.mode = Some(Mode::parse("FT8"));
        from_udp.rst_rcvd = Some("+02".into());
        let mut from_adif = from_udp.clone();
        from_adif.freq_hz = None;
        from_adif.grid = Some(Grid::parse("FN31").unwrap());
        from_adif.adif_fields = vec![crate::AdifField::new("CALL", "K1ABC")];

        let Reconcile::Fills(merged) = reconcile(&from_udp, &from_adif) else {
            panic!("expected a fill");
        };
        assert_eq!(merged.freq_hz, Some(14_074_000), "stored value kept");
        assert_eq!(merged.grid.as_ref().map(Grid::as_str), Some("FN31"));
        assert_eq!(merged.adif_fields.len(), 1);
        assert_eq!(reconcile(&merged, &from_adif), Reconcile::Same);
        assert_eq!(reconcile(&merged, &from_udp), Reconcile::Same);

        let mut other = from_udp.clone();
        other.rst_rcvd = Some("-03".into());
        assert_eq!(reconcile(&from_udp, &other), Reconcile::Conflict);
        let mut later = from_udp.clone();
        later.time_on = UtcTime::new(19, 46, 0).unwrap();
        assert_eq!(reconcile(&from_udp, &later), Reconcile::Conflict);
        // Records compare field by field: an application field with another
        // value conflicts, one the stored record lacks is added.
        let mut noted = merged.as_ref().clone();
        noted.adif_fields = vec![crate::AdifField::new("APP_EXAMPLE_NOTE", "first")];
        let mut other_note = noted.clone();
        other_note.adif_fields = vec![
            crate::AdifField::new("CALL", "K1ABC"),
            crate::AdifField::new("APP_EXAMPLE_NOTE", "second"),
        ];
        assert_eq!(reconcile(&noted, &other_note), Reconcile::Conflict);
        let mut fuller = noted.clone();
        fuller.adif_fields = vec![
            crate::AdifField::new("CALL", "K1ABC"),
            crate::AdifField::new("APP_EXAMPLE_NOTE", "first"),
            crate::AdifField::new("MY_GRIDSQUARE", "FN31"),
        ];
        let Reconcile::Fills(filled) = reconcile(&noted, &fuller) else {
            panic!("expected a fill");
        };
        assert!(filled
            .adif_fields
            .iter()
            .any(|f| f.name == "MY_GRIDSQUARE" && f.value == "FN31"));
        assert_eq!(reconcile(&filled, &fuller), Reconcile::Same);
    }

    #[test]
    fn utc_conversion_handles_midnight_and_before_the_epoch() {
        let (d, t) = utc_from_ms(0).unwrap();
        assert_eq!(
            (d.to_adif().as_str(), t.to_adif().as_str()),
            ("19700101", "000000")
        );
        let (d, t) = utc_from_ms(-1_000).unwrap();
        assert_eq!(
            (d.to_adif().as_str(), t.to_adif().as_str()),
            ("19691231", "235959")
        );
    }
}
