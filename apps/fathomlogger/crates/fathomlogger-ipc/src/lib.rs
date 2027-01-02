//! Logger endpoint for the shared station bus.
//!
//! The functions below turn bus notices into Logger values. They take the
//! notice's event id as an argument so that the same code serves stations
//! that send one (API 1.2) and stations that do not.
#![forbid(unsafe_code)]

use std::net::SocketAddr;

use fathomlogger_core::{
    Band, Callsign, DomainError, Grid, Happened, Mode, Qso, QsoId, RigReading, Saved, SourceKey,
    SpotEvidence, StoreError, UtcDate, UtcTime,
};

pub use fathom_ipc::diag::{ClockReport, ClockSource};
pub use fathom_ipc::{
    derived_event_id, identity_of, new_event_id, wsjtx, ActivityNotice, ApiVersion, AudioDirection,
    AudioMeta, BandMarker, BandMarkers, Bus, CatHealth, ChosenRadio, ClientReport, ContestState,
    DecodeNotice, DecoderSetup, DecoderState, DraftRequest, EventKind, HealthItem, LogAdded,
    LogAnswer, LogAsk, LogEntry, LogLine, LogRequest, LookupAnswer, LookupRequest, MapNotice,
    MessageChange, MessageKind, MessagePhase, MessageRequest, MessageState, MessageStop,
    PointRequest, QsoNotice, RadioChoices, RadioReport, RadioState, RigHub, RigSnapshot, Selection,
    Server, Session, SignalAt, SignalsHeard, SpotNotice, StationEvent, StationIdentity,
    StationLink, StationReport, SuiteEvent, SuitePeer, VoiceState, VoxArm, VoxState, VERSION,
};

pub fn station() -> std::io::Result<StationLink> {
    station_at(station_addr())
}

/// The radio that the operator chose, kept in `file`. The station the logger
/// always used while none is.
pub fn chosen_radio(file: std::path::PathBuf) -> ChosenRadio {
    ChosenRadio::open(Some(file), SuitePeer::FathomLogger)
}

/// Where the station listens by default, on loopback.
pub fn station_addr() -> SocketAddr {
    fathom_ipc::ConnectOptions::default().addr
}

/// Connect to the station at `addr`, which must be loopback.
pub fn station_at(addr: SocketAddr) -> std::io::Result<StationLink> {
    station_as(addr, "fathomlogger")
}

/// The same for one of several loggers on this computer, under its own name.
pub fn station_as(addr: SocketAddr, client: &str) -> std::io::Result<StationLink> {
    fathom_ipc::open(&fathom_ipc::ConnectOptions {
        addr,
        peer: SuitePeer::FathomLogger,
        client: client.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        ..Default::default()
    })
}

/// Something an app says has happened. None when the notice is not usable. A
/// time ahead of this computer's is taken as now.
pub fn happened(notice: &ActivityNotice, now_ms: i64) -> Option<Happened> {
    if notice.problem().is_some() {
        return None;
    }
    let at = notice.utc_ms.min(now_ms);
    Some(Happened {
        event_id: notice.event_id.clone(),
        reporter: notice.source.clone(),
        kind: notice.kind.clone(),
        state: notice.state.clone(),
        call: Callsign::parse(&notice.call).ok(),
        freq_hz: notice.freq_hz.filter(|hz| *hz > 0),
        mode: None,
        comment: notice.text.trim().into(),
        first_ms: at,
        last_ms: at,
    })
}

/// What [`ingest`] did with one bus event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ingested {
    /// A new contact went into the log.
    Stored { id: QsoId, call: String },
    /// The contact was already in the log. Nothing changed.
    Replay { id: QsoId, call: String },
    /// The contact was already in the log, and this copy added fields it
    /// lacked, such as the ADIF record WSJT-X sends after the contact.
    Filled { id: QsoId, call: String },
    /// The contact was already in the log with different content. The stored
    /// one was kept, and the offer is held for review.
    HeldForReview { id: QsoId, call: String },
    /// The notice could not be read as a contact.
    Rejected { reason: String },
}

/// Store a `qso_logged` event once, through `save` (normally
/// `LogbookStore::insert_qso_once` or `LogbookHandle::insert_qso_once`).
/// Every other event is ignored and returns `None`. Nothing is sent back to
/// the station.
pub fn ingest(
    event: &SuiteEvent,
    save: impl FnOnce(&SourceKey, &Qso) -> Result<Saved, StoreError>,
) -> Option<Ingested> {
    let SuiteEvent::QsoLogged { qso: notice } = event else {
        return None;
    };
    let (qso, key) = match contact(notice) {
        Ok(found) => found,
        Err(reason) => return Some(Ingested::Rejected { reason }),
    };
    let call = qso.call.as_str().to_string();
    Some(match save(&key, &qso) {
        Ok(Saved::Inserted(id)) => Ingested::Stored { id, call },
        Ok(Saved::Filled(id)) => Ingested::Filled { id, call },
        Ok(Saved::AlreadyStored { id, differs: false }) => Ingested::Replay { id, call },
        Ok(Saved::AlreadyStored { id, differs: true }) => Ingested::HeldForReview { id, call },
        Err(err) => Ingested::Rejected {
            reason: err.to_string(),
        },
    })
}

/// A spot from the bus that arrived at `received_at_ms`. It was heard at the
/// notice's `utc_ms` when the sender gave one (station API 1.2), otherwise
/// when it arrived.
pub fn spot_evidence(
    notice: &SpotNotice,
    received_at_ms: i64,
) -> Result<SpotEvidence, DomainError> {
    Ok(SpotEvidence {
        call: Callsign::parse(&notice.call)?,
        freq_hz: notice.freq_hz,
        mode: non_empty(&notice.mode).map(Mode::parse),
        grid: non_empty(&notice.grid).and_then(|g| Grid::parse(g).ok()),
        heard_at_ms: notice.utc_ms.unwrap_or(received_at_ms),
        reporter: notice.peer.as_str().to_string(),
        event_id: non_empty(&notice.event_id).map(str::to_string),
    })
}

/// A contact another app's operator asked to open here (station API 1.9), as
/// the evidence for a draft. An error means the request cannot be used.
pub fn draft_evidence(request: &DraftRequest, received_at_ms: i64) -> Result<SpotEvidence, String> {
    if let Some(problem) = request.problem() {
        return Err(problem.to_string());
    }
    Ok(SpotEvidence {
        call: Callsign::parse(&request.call).map_err(|e| e.to_string())?,
        freq_hz: request.freq_hz,
        mode: non_empty(&request.mode).map(Mode::parse),
        grid: non_empty(&request.grid).and_then(|g| Grid::parse(g).ok()),
        heard_at_ms: request.utc_ms.unwrap_or(received_at_ms),
        reporter: request.client.clone(),
        event_id: Some(request.request_id.clone()),
    })
}

/// The dial from a `rig_state`, received at `read_at_ms`. Pass the `stale`
/// flag of the latest `cat_health` (station API 1.1), or `false` before one
/// arrives; the age check still applies.
pub fn rig_reading(snapshot: &RigSnapshot, read_at_ms: i64, stale: bool) -> RigReading {
    RigReading {
        freq_hz: snapshot.freq_hz,
        mode: non_empty(&snapshot.mode).map(Mode::parse),
        read_at_ms,
        stale: stale || snapshot.freq_hz == 0,
    }
}

/// A contact from a `qso_logged` notice, and the key to store it under: the
/// notice's `event_id` when it has one, else a fingerprint. The ADIF record
/// wins when the notice has a usable one, so no field is lost.
pub fn contact(notice: &QsoNotice) -> Result<(Qso, SourceKey), String> {
    let qso = match from_adif(&notice.adif) {
        Some(qso) => qso,
        None => from_fields(notice).map_err(|e| e.to_string())?,
    };
    let key = SourceKey::for_contact(non_empty(&notice.event_id), &qso);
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
    // A report too long to be one never costs the contact.
    for (to, report) in [
        (&mut qso.rst_sent, &n.rst_sent),
        (&mut qso.rst_rcvd, &n.rst_rcvd),
    ] {
        *to = non_empty(report)
            .filter(|r| fathomlogger_core::check_report(r).is_ok())
            .map(str::to_string);
    }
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
            event_id: String::new(),
            utc_ms: None,
        }
    }

    #[test]
    fn ingest_ignores_other_events_and_reports_each_outcome() {
        use fathomlogger_core::{LogbookStore, MemoryLogbook};
        let mut log = MemoryLogbook::new();
        let hello = SuiteEvent::Fault { text: "x".into() };
        assert_eq!(ingest(&hello, |_, _| unreachable!()), None);
        let event = SuiteEvent::QsoLogged { qso: notice("") };
        let mut save = |k: &SourceKey, q: &Qso| log.insert_qso_once(k, q);
        let first = ingest(&event, &mut save).unwrap();
        let Ingested::Stored { id, ref call } = first else {
            panic!("{first:?}");
        };
        assert_eq!(call, "K1ABC");
        assert_eq!(
            ingest(&event, &mut save),
            Some(Ingested::Replay {
                id,
                call: "K1ABC".into()
            })
        );
        let mut changed = notice("");
        changed.rst_rcvd = "-01".into();
        let changed = SuiteEvent::QsoLogged { qso: changed };
        assert_eq!(
            ingest(&changed, &mut save),
            Some(Ingested::HeldForReview {
                id,
                call: "K1ABC".into()
            })
        );
        let mut bad = notice("");
        bad.call = "?".into();
        assert!(matches!(
            ingest(&SuiteEvent::QsoLogged { qso: bad }, &mut save),
            Some(Ingested::Rejected { .. })
        ));
    }

    #[test]
    fn a_notice_without_adif_maps_its_fields() {
        let (qso, key) = contact(&notice("")).unwrap();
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
        let mut n = notice(adif);
        n.event_id = "wsjtx-qso-1".into();
        let (qso, key) = contact(&n).unwrap();
        assert!(qso.adif_fields.iter().any(|f| f.name == "APP_TEST_X"));
        assert_eq!(key.as_str(), "event:wsjtx-qso-1");
    }

    #[test]
    fn a_bad_adif_record_falls_back_to_the_fields() {
        let (qso, _) = contact(&notice("<CALL:99>K1ABC")).unwrap();
        assert_eq!(qso.mode.as_ref().map(Mode::as_adif), Some("FT8"));
    }

    #[test]
    fn a_bad_time_is_refused() {
        let mut n = notice("");
        n.time_on = "194415".into();
        assert!(contact(&n).is_err());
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
            event_id: "abc".into(),
            utc_ms: Some(3),
        };
        let e = spot_evidence(&spot, 5).unwrap();
        assert_eq!(e.reporter, "fathomcw");
        assert_eq!(e.event_id.as_deref(), Some("abc"));
        assert_eq!(e.heard_at_ms, 3);
        assert_eq!(e.grid, None);
        // A 1.1 sender: no id, and the arrival time stands in.
        let old = SpotNotice {
            event_id: String::new(),
            utc_ms: None,
            ..spot
        };
        let e = spot_evidence(&old, 5).unwrap();
        assert_eq!((e.event_id, e.heard_at_ms), (None, 5));
    }
}
