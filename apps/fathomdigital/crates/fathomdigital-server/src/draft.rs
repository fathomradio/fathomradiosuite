//! Open a contact in the logger for review. Nothing is saved until the
//! operator does it there, and nothing is kept for a logger that is not there.

use std::time::{Duration, Instant};

use fathom_ipc::{
    new_event_id, ApiVersion, ConnectOptions, DraftRequest, StationAt, StationLink, SuiteEvent,
    SuitePeer,
};
use serde::Deserialize;

const ANSWER: Duration = Duration::from_secs(2);

/// What is known of the contact.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contact {
    pub call: String,
    pub hz: u64,
    /// ADIF's name for the mode.
    pub mode: String,
    /// When it was, not when it is logged.
    pub utc_ms: i64,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub grid: String,
    /// The contest exchanges, without a report.
    #[serde(default)]
    pub exchange_sent: String,
    #[serde(default)]
    pub exchange_rcvd: String,
}

/// Hand it to the logger through the station at an address, or the
/// one of the chosen radio.
///
/// # Errors
///
/// Something is missing in the contact, or no logger that takes drafts is
/// connected to the station.
pub fn offer(at: impl Into<StationAt>, contact: Contact) -> Result<(), String> {
    let request = DraftRequest {
        request_id: new_event_id(),
        call: contact.call.trim().to_ascii_uppercase(),
        freq_hz: contact.hz,
        mode: contact.mode,
        utc_ms: Some(contact.utc_ms),
        note: contact.note,
        grid: contact.grid,
        exchange_sent: contact.exchange_sent,
        exchange_rcvd: contact.exchange_rcvd,
        ..DraftRequest::default()
    };
    if let Some(problem) = request.problem() {
        return Err(problem.into());
    }
    let link = fathom_ipc::open(&ConnectOptions {
        addr: at.into().now()?,
        peer: SuitePeer::FathomDigital,
        version: env!("CARGO_PKG_VERSION").into(),
        client: fathomdigital_core::instance().title("fathomdigital-draft"),
        timeout: ANSWER,
    })
    .map_err(|e| e.to_string())?;
    let mut session = match link {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => return Err(format!("there is no station: {reason}")),
    };
    let ask = SuiteEvent::DiagnosticsRequest {
        client: fathomdigital_core::instance().title("fathomdigital-draft"),
    };
    session.send(&ask).map_err(|e| e.to_string())?;
    let until = Instant::now() + ANSWER;
    let logger = loop {
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return Err("the station did not say which programs are connected".into());
        };
        if let Some(SuiteEvent::Diagnostics { report }) =
            session.recv_timeout(left).map_err(|e| e.to_string())?
        {
            break report
                .clients
                .iter()
                .any(|c| c.peer == SuitePeer::FathomLogger && c.api.supports(ApiVersion::DRAFTS));
        }
    };
    if !logger {
        return Err("FathomLogger is not connected to the station".into());
    }
    session
        .send(&SuiteEvent::DraftRequest { request })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_ipc::Server;

    fn contact(call: &str) -> Contact {
        Contact {
            call: call.into(),
            hz: 14_230_000,
            mode: "SSTV".into(),
            utc_ms: 1_767_225_600_000,
            note: "Picture in Martin 1".into(),
            grid: String::new(),
            exchange_sent: "1D CT".into(),
            exchange_rcvd: "2A EMA".into(),
        }
    }

    /// A station with one program connected. Gives what it was sent.
    fn station(
        peer: &str,
    ) -> (
        std::net::SocketAddr,
        std::thread::JoinHandle<Vec<SuiteEvent>>,
    ) {
        let server = Server::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = server.local_addr().unwrap();
        let report = serde_json::json!({
            "api": ApiVersion::CURRENT, "version": "test", "uptime_ms": 1, "armed": false,
            "max_key_ms": 1, "watchdog_trips": 0, "radio_reason": "none",
            "cat": {"radio": "none", "answering": false, "last_answer_ms": null, "stale": false},
            "rig": fathom_ipc::RigSnapshot::default(), "lease": null, "audio": [], "audio_fault": null,
            "clients": [{"client": "x", "peer": peer, "version": "test", "api": ApiVersion::CURRENT}],
        });
        let heard = std::thread::spawn(move || {
            let mut session = server.accept().unwrap();
            let mut got = Vec::new();
            while let Ok(Some(event)) = session.recv_timeout(Duration::from_secs(5)) {
                let answer = match event {
                    SuiteEvent::Hello { .. } => SuiteEvent::Welcome {
                        version: "test".into(),
                        api: Some(ApiVersion::CURRENT),
                    },
                    SuiteEvent::DiagnosticsRequest { .. } => SuiteEvent::Diagnostics {
                        report: serde_json::from_value(report.clone()).unwrap(),
                    },
                    SuiteEvent::Bye { .. } => break,
                    other => {
                        got.push(other);
                        continue;
                    }
                };
                session.send(&answer).unwrap();
            }
            got
        });
        (addr, heard)
    }

    #[test]
    fn a_contact_keeps_the_time_of_the_picture() {
        let (addr, heard) = station("fathom_logger");
        offer(addr, contact(" n0call ")).unwrap();
        let got = heard.join().unwrap();
        let [SuiteEvent::DraftRequest { request }] = &got[..] else {
            panic!("{got:?}");
        };
        assert_eq!(request.call, "N0CALL");
        assert_eq!(
            (
                request.exchange_sent.as_str(),
                request.exchange_rcvd.as_str()
            ),
            ("1D CT", "2A EMA")
        );
        assert_eq!(
            (request.freq_hz, request.mode.as_str()),
            (14_230_000, "SSTV")
        );
        assert_eq!(request.utc_ms, Some(1_767_225_600_000));
    }

    #[test]
    fn without_a_logger_or_a_call_nothing_is_sent() {
        let (addr, heard) = station("fathom_cw");
        let error = offer(addr, contact("N0CALL")).unwrap_err();
        assert!(error.contains("FathomLogger"), "{error}");
        assert!(heard.join().unwrap().is_empty());
        assert!(offer(addr, contact("")).is_err());
        assert!(offer(addr, contact("N0CALL")).is_err());
    }
}
