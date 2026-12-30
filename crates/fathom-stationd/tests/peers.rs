// SPDX-License-Identifier: GPL-2.0-or-later

//! Satellite and SDR peer names (API 1.4) never reach a reader that would
//! fail on them: spots naming them are held back from older clients, and a
//! diagnostics report for an older client leaves those clients out.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use fathom_ipc::{
    encode_frame, open, ApiVersion, ConnectOptions, Decoder, Session, SpotNotice, StationLink,
    SuiteEvent, SuitePeer,
};
use fathom_stationd::{start_with, Config};

fn connect(addr: std::net::SocketAddr, peer: SuitePeer, client: &str) -> Session {
    match open(&ConnectOptions {
        addr,
        peer,
        version: "0.1.0".into(),
        client: client.into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("station did not answer: {reason}"),
    }
}

/// A client speaking 1.2, driven by hand.
struct Old {
    stream: TcpStream,
    decoder: Decoder,
}

impl Old {
    fn connect(addr: std::net::SocketAddr) -> Self {
        let mut stream = TcpStream::connect(addr).unwrap();
        let hello = SuiteEvent::Hello {
            peer: SuitePeer::FathomLogger,
            version: "0.0.1".into(),
            client: "old-logger".into(),
            api: Some(ApiVersion::new(1, 2)),
        };
        stream.write_all(&encode_frame(&hello).unwrap()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        Self {
            stream,
            decoder: Decoder::new(),
        }
    }

    fn send(&mut self, event: &SuiteEvent) {
        self.stream
            .write_all(&encode_frame(event).unwrap())
            .unwrap();
    }

    fn events(&mut self, for_ms: u64) -> Vec<SuiteEvent> {
        let mut out = Vec::new();
        let deadline = Instant::now() + Duration::from_millis(for_ms);
        let mut buf = [0u8; 8192];
        while Instant::now() < deadline {
            if let Ok(n) = self.stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                out.extend(self.decoder.push(&buf[..n]).unwrap());
            }
        }
        out
    }
}

fn spot(call: &str, peer: SuitePeer) -> SuiteEvent {
    SuiteEvent::Spot {
        spot: SpotNotice {
            call: call.into(),
            freq_hz: 145_800_000,
            mode: "FM".into(),
            snr: 0,
            grid: "FN31".into(),
            comment: String::new(),
            peer,
            event_id: format!("spot-{call}"),
            utc_ms: None,
        },
    }
}

fn spots(events: &[SuiteEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            SuiteEvent::Spot { spot } => Some(spot.call.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn new_peer_names_stay_away_from_older_readers() {
    let station = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..Config::default()
        },
        None,
    )
    .unwrap();
    let mut old = Old::connect(station.addr());
    assert!(old
        .events(300)
        .iter()
        .any(|e| matches!(e, SuiteEvent::Welcome { .. })));
    let mut new = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let mut satellite = connect(station.addr(), SuitePeer::FathomSatellite, "satellite");

    satellite
        .send(&spot("K1ABC", SuitePeer::FathomSatellite))
        .unwrap();
    satellite
        .send(&spot("W1AMXY", SuitePeer::FathomCw))
        .unwrap();

    let mut heard = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(2);
    while heard.len() < 2 && Instant::now() < deadline {
        if let Some(SuiteEvent::Spot { spot }) =
            new.recv_timeout(Duration::from_millis(50)).unwrap()
        {
            heard.push(spot.call);
        }
    }
    assert_eq!(heard, ["K1ABC", "W1AMXY"]);
    assert_eq!(spots(&old.events(300)), ["W1AMXY"]);

    // Diagnostics for the 1.2 client leave the satellite client out.
    old.send(&SuiteEvent::DiagnosticsRequest {
        client: "old-logger".into(),
    });
    let report = old
        .events(500)
        .into_iter()
        .find_map(|e| match e {
            SuiteEvent::Diagnostics { report } => Some(report),
            _ => None,
        })
        .expect("a report");
    let peers: Vec<_> = report.clients.iter().map(|c| c.peer).collect();
    assert!(!peers.contains(&SuitePeer::FathomSatellite), "{peers:?}");
    assert!(peers.contains(&SuitePeer::FathomLogger));

    // A 1.4 client sees everyone.
    let report = new.report(Duration::from_secs(2)).unwrap();
    assert!(report
        .clients
        .iter()
        .any(|c| c.peer == SuitePeer::FathomSatellite));
}

#[test]
fn a_picked_station_is_told_to_the_other_apps_only() {
    use fathom_ipc::Selection;
    let station = start_with(
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            open_audio: false,
            ..Config::default()
        },
        None,
    )
    .unwrap();
    let mut old = Old::connect(station.addr());
    let mut cw = connect(station.addr(), SuitePeer::FathomCw, "cw");
    let mut logger = connect(station.addr(), SuitePeer::FathomLogger, "logger");
    let pick = |call: &str| SuiteEvent::StationSelected {
        selection: Selection {
            call: call.into(),
            freq_hz: Some(7_020_000),
            client: "somebody else".into(),
            ..Selection::default()
        },
    };
    let hears = |app: &mut Session| {
        let end = Instant::now() + Duration::from_millis(600);
        while Instant::now() < end {
            match app.recv_timeout(Duration::from_millis(50)).unwrap() {
                Some(SuiteEvent::StationSelected { selection }) => return Some(selection),
                Some(SuiteEvent::Fault { text }) => panic!("{text}"),
                _ => {}
            }
        }
        None
    };
    cw.send(&pick("K1ABC")).unwrap();
    let got = hears(&mut logger).unwrap();
    assert_eq!((&*got.call, &*got.client), ("K1ABC", "cw"));
    assert_eq!(hears(&mut cw), None);
    old.send(&pick("K1ABC"));
    let told = |e: &SuiteEvent| matches!(e, SuiteEvent::StationSelected { .. });
    assert!(!old.events(300).iter().any(told));
}
