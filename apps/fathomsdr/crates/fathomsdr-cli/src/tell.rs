//! A line for the list of what happened, on the panel of the station.

use std::net::SocketAddr;
use std::time::Duration;

use fathom_ipc::{
    new_event_id, utc_now_ms, ActivityNotice, ApiVersion, ConnectOptions, StationLink, SuiteEvent,
    SuitePeer,
};

use crate::Flag;

const ANSWER: Duration = Duration::from_secs(2);

/// Take `--station ADDR` out of the options.
pub fn station_option(flags: &mut Vec<Flag<'_>>) -> Result<Option<SocketAddr>, String> {
    let mut found = None;
    for (_, value) in flags.extract_if(.., |(flag, _)| *flag == "--station") {
        let addr: SocketAddr = value
            .and_then(|v| v.parse().ok())
            .ok_or("--station needs an address, such as 127.0.0.1:7311")?;
        if !addr.ip().is_loopback() {
            return Err(format!("--station: {addr} is not loopback"));
        }
        found = Some(addr);
    }
    Ok(found)
}

/// Say how a recording ended. The recording is done either way, so a station
/// that does not hear it is only told of.
pub fn recording(station: Option<SocketAddr>, ok: bool, text: &str, freq_hz: Option<u64>) {
    let Some(addr) = station else {
        return;
    };
    let activity = ActivityNotice {
        event_id: new_event_id(),
        kind: "recording".into(),
        state: if ok { "stopped" } else { "failed" }.into(),
        text: text
            .chars()
            .filter(|c| !c.is_control())
            .take(ActivityNotice::MAX_TEXT)
            .collect(),
        utc_ms: utc_now_ms(),
        freq_hz,
        source: "fathomsdr".into(),
        ..ActivityNotice::default()
    };
    if let Err(why) = send(addr, activity) {
        eprintln!("the station was not told: {why}");
    }
}

fn send(addr: SocketAddr, activity: ActivityNotice) -> Result<(), String> {
    if let Some(problem) = activity.problem() {
        return Err(problem.into());
    }
    let options = ConnectOptions {
        addr,
        peer: SuitePeer::FathomSdr,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "fathomsdr".into(),
        timeout: ANSWER,
    };
    let mut session = match fathom_ipc::open(&options).map_err(|e| e.to_string())? {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => return Err(reason),
    };
    if !session.peer_api().supports(ApiVersion::ACTIVITY) {
        return Err("it is too old".into());
    }
    session
        .send(&SuiteEvent::Activity { activity })
        .map_err(|e| e.to_string())
}
