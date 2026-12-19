//! Logger endpoint for the shared station bus.
//!
//! The functions below turn bus notices into Logger values. They take the
//! notice's event id as an argument so that the same code serves stations
//! that send one (API 1.2) and stations that do not.
#![forbid(unsafe_code)]

use fathomlogger_core::{
    Band, Callsign, DomainError, Grid, Mode, Qso, RigReading, SourceKey, SpotEvidence, UtcDate,
    UtcTime,
};

pub use fathom_ipc::{
    wsjtx, Bus, QsoNotice, RigHub, RigSnapshot, SpotNotice, StationLink, SuiteEvent, SuitePeer,
};

pub fn station() -> std::io::Result<StationLink> {
    fathom_ipc::open(&fathom_ipc::ConnectOptions {
        peer: SuitePeer::FathomLogger,
        client: "fathomlogger".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        ..Default::default()
    })
}

/// A spot from the bus, heard at `heard_at_ms` (the notice's `utc_ms`, or the
/// time it arrived).
pub fn spot_evidence(
    notice: &SpotNotice,
    event_id: Option<&str>,
    heard_at_ms: i64,
) -> Result<SpotEvidence, DomainError> {
    Ok(SpotEvidence {
        call: Callsign::parse(&notice.call)?,
        freq_hz: notice.freq_hz,
        mode: non_empty(&notice.mode).map(Mode::parse),
        grid: non_empty(&notice.grid).and_then(|g| Grid::parse(g).ok()),
        heard_at_ms,
        reporter: notice.peer.as_str().to_string(),
        event_id: event_id.filter(|id| !id.is_empty()).map(str::to_string),
    })
}

/// The dial from a `rig_state`, received at `read_at_ms`. `stale` is the
/// station's own verdict when it sends one.
pub fn rig_reading(snapshot: &RigSnapshot, read_at_ms: i64, stale: bool) -> RigReading {
    RigReading {
        freq_hz: snapshot.freq_hz,
        mode: non_empty(&snapshot.mode).map(Mode::parse),
        read_at_ms,
        stale: stale || snapshot.freq_hz == 0,
    }
}

/// A contact from a `qso_logged` notice, and the key to store it under. The
/// ADIF record wins when the notice has a usable one, so no field is lost.
pub fn contact(notice: &QsoNotice, event_id: Option<&str>) -> Result<(Qso, SourceKey), String> {
    let qso = match from_adif(&notice.adif) {
        Some(qso) => qso,
        None => from_fields(notice).map_err(|e| e.to_string())?,
    };
    let key = SourceKey::for_contact(event_id, &qso);
    Ok((qso, key))
}

fn from_adif(adif: &str) -> Option<Qso> {
    if adif.trim().is_empty() {
        return None;
    }
    let file = fathomlogger_adif::parse(adif).ok()?;
    let mut qsos = file.qsos().ok()?;
    (qsos.len() == 1).then(|| qsos.remove(0))
}

fn from_fields(n: &QsoNotice) -> Result<Qso, DomainError> {
    let (date, time) = n
        .time_on
        .split_once(' ')
        .ok_or_else(|| DomainError::Time(n.time_on.clone()))?;
    let mut qso = Qso::new(
        Callsign::parse(&n.call)?,
        UtcDate::parse_adif(date)?,
        UtcTime::parse_adif(time)?,
    );
    if n.freq_hz > 0 {
        qso.freq_hz = Some(n.freq_hz);
        qso.band = Band::from_hz(n.freq_hz);
    }
    qso.mode = non_empty(&n.mode).map(Mode::parse);
    qso.grid = non_empty(&n.grid).and_then(|g| Grid::parse(g).ok());
    qso.rst_sent = non_empty(&n.rst_sent).map(str::to_string);
    qso.rst_rcvd = non_empty(&n.rst_rcvd).map(str::to_string);
    Ok(qso)
}

fn non_empty(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(adif: &str) -> QsoNotice {
        QsoNotice {
            call: "K1ABC".into(),
            freq_hz: 14_074_000,
            mode: "FT8".into(),
            grid: "FN31".into(),
            time_on: "20261217 194415".into(),
            rst_sent: "-10".into(),
            rst_rcvd: "-12".into(),
            adif: adif.into(),
        }
    }

    #[test]
    fn a_notice_without_adif_maps_its_fields() {
        let (qso, key) = contact(&notice(""), None).unwrap();
        assert_eq!(qso.call.as_str(), "K1ABC");
        assert_eq!(qso.band, Some(Band::M20));
        assert_eq!(qso.time_on.to_adif(), "194415");
        assert_eq!(qso.rst_rcvd.as_deref(), Some("-12"));
        assert_eq!(key.as_str(), "contact:K1ABC|20261217|1944|20M|FT8");
    }

    #[test]
    fn the_adif_record_wins_and_keeps_unknown_fields() {
        let adif = "<CALL:5>K1ABC<QSO_DATE:8>20261217<TIME_ON:6>194415<BAND:3>20m\
                    <MODE:3>FT8<APP_TEST_X:3>yes<EOR>";
        let (qso, key) = contact(&notice(adif), Some("wsjtx-qso-1")).unwrap();
        assert!(qso.adif_fields.iter().any(|f| f.name == "APP_TEST_X"));
        assert_eq!(key.as_str(), "event:wsjtx-qso-1");
    }

    #[test]
    fn a_bad_adif_record_falls_back_to_the_fields() {
        let (qso, _) = contact(&notice("<CALL:99>K1ABC"), None).unwrap();
        assert_eq!(qso.mode.as_ref().map(Mode::as_adif), Some("FT8"));
    }

    #[test]
    fn a_bad_time_is_refused() {
        let mut n = notice("");
        n.time_on = "194415".into();
        assert!(contact(&n, None).is_err());
    }

    #[test]
    fn a_zero_dial_is_never_fresh() {
        let none = RigSnapshot::default();
        assert!(!rig_reading(&none, 0, false).is_fresh(0));
        let live = RigSnapshot {
            freq_hz: 14_025_000,
            mode: "CW".into(),
            radio: "rigctld".into(),
            ..RigSnapshot::default()
        };
        let reading = rig_reading(&live, 0, false);
        assert!(reading.is_fresh(1_000));
        assert!(!rig_reading(&live, 0, true).is_fresh(1_000));
        assert_eq!(reading.mode, Some(Mode::Cw));
    }

    #[test]
    fn a_bus_spot_keeps_its_event_id_and_reporter() {
        let spot = SpotNotice {
            call: "K1ABC".into(),
            freq_hz: 14_025_000,
            mode: "CW".into(),
            snr: 12,
            grid: String::new(),
            comment: String::new(),
            peer: SuitePeer::FathomCw,
        };
        let e = spot_evidence(&spot, Some("abc"), 5).unwrap();
        assert_eq!(e.reporter, "fathomcw");
        assert_eq!(e.event_id.as_deref(), Some("abc"));
        assert_eq!(e.grid, None);
        assert_eq!(spot_evidence(&spot, Some(""), 5).unwrap().event_id, None);
    }
}
