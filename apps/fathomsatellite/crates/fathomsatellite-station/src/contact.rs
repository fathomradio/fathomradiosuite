//! Hand a reviewed contact to the logger, through the station.

use std::net::SocketAddr;

use fathom_ipc::{QsoNotice, SuiteEvent, SuitePeer};
use fathomsatellite_core::ContactHandoff;

use crate::{join, stamp, ANSWER};

/// One ADIF record with both frequencies. `FREQ` is the operator's own
/// transmission.
fn adif(handoff: &ContactHandoff) -> String {
    let c = handoff.contact();
    let (date, time) = stamp(c.utc);
    let mhz = |hz: u64| format!("{}.{:06}", hz / 1_000_000, hz % 1_000_000);
    let fields = [
        ("CALL", c.partner.clone()),
        ("QSO_DATE", date),
        ("TIME_ON", time),
        ("MODE", c.mode.clone()),
        ("FREQ", mhz(c.uplink_hz)),
        ("FREQ_RX", mhz(c.downlink_hz)),
        ("PROP_MODE", "SAT".into()),
        ("SAT_NAME", c.satellite.to_ascii_uppercase()),
        ("GRIDSQUARE", c.partner_grid.clone()),
        ("STATION_CALLSIGN", c.station.clone()),
        ("MY_GRIDSQUARE", c.station_grid.clone()),
    ];
    let mut out = String::new();
    for (name, value) in fields {
        out += &format!("<{name}:{}>{value} ", value.len());
    }
    out + "<EOR>"
}

/// Send one contact. Sending the same one again does not log it twice.
///
/// # Errors
///
/// Why it did not reach a logger. The contact can be sent again.
pub fn log_contact(station: SocketAddr, handoff: &ContactHandoff) -> Result<(), String> {
    let mut session = join(station, "fathomsatellite-log")?;
    let gone = |e: std::io::Error| format!("The station did not take the contact: {e}");
    let report = session.report(ANSWER).map_err(gone)?;
    if !report
        .clients
        .iter()
        .any(|c| c.peer == SuitePeer::FathomLogger)
    {
        return Err("FathomLogger is not connected to the station, so nothing was sent.".into());
    }
    let c = handoff.contact();
    let (date, time) = stamp(c.utc);
    let qso = QsoNotice {
        call: c.partner.clone(),
        freq_hz: c.uplink_hz,
        mode: c.mode.clone(),
        grid: c.partner_grid.clone(),
        time_on: format!("{date} {time}"),
        rst_sent: String::new(),
        rst_rcvd: String::new(),
        adif: adif(handoff),
        event_id: format!("satellite-{}", handoff.id()),
        utc_ms: Some(c.utc * 1000),
    };
    session.send(&SuiteEvent::QsoLogged { qso }).map_err(gone)?;
    // It answers in order, so the contact was passed on by then.
    session.report(ANSWER).map(drop).map_err(gone)
}
