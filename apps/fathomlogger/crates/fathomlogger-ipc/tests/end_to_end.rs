//! A CW spot through the real station to one saved contact.
//!
//! `fathom-stationd` runs in process, passive, against a fake rigctld. A
//! FathomCW client publishes a spot with an event id. Logger receives it,
//! picks it by that id as the map's spot layer hands a selection over, asks
//! the station to tune, builds a draft from the spot and the fresh dial, and
//! saves the reviewed draft. The station then restarts, both apps
//! reconnect, CW replays the spot and the operator saves again: the log
//! still holds one contact. No PTT command or `t` query reaches the radio.
//!
//! The browser map itself is not exercised here; its selection is the
//! spot's event id.

use std::net::SocketAddr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::Config;
use fathomlogger_core::{draft_from_spot, FreqSource};
use fathomlogger_core::{LogbookStore, Saved};
use fathomlogger_db::SqliteLogbook;
use fathomlogger_ipc::{
    rig_reading, spot_evidence, station_at, Session, SpotNotice, StationLink, SuiteEvent, SuitePeer,
};

const SPOT_HZ: u64 = 14_025_300;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn start_station(fake: &FakeRigctld, listen: SocketAddr) -> fathom_stationd::Running {
    // A restart may find the port briefly busy.
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        match fathom_stationd::start(Config {
            listen,
            rig: RigOptions {
                passive_rx: true,
                backend: Backend::Rigctld { addr: fake.addr() },
            },
            passive_rx: true,
            ..Config::default()
        }) {
            Ok(running) => return running,
            Err(err) if Instant::now() < end => {
                let _ = err;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(err) => panic!("station did not start: {err}"),
        }
    }
}

fn live(link: std::io::Result<StationLink>) -> Session {
    match link.unwrap() {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("standalone: {reason}"),
    }
}

fn cw_client(addr: SocketAddr) -> Session {
    live(fathom_ipc::open(&fathom_ipc::ConnectOptions {
        addr,
        peer: SuitePeer::FathomCw,
        client: "fathomcw".into(),
        version: "test".into(),
        timeout: Duration::from_secs(2),
    }))
}

fn logger_client(addr: SocketAddr) -> Session {
    live(station_at(addr))
}

/// Wait for the first event `pick` accepts.
fn wait_for<T>(session: &mut Session, mut pick: impl FnMut(&SuiteEvent) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if let Ok(Some(event)) = session.recv_timeout(Duration::from_millis(100)) {
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }
    panic!("timed out waiting for an event");
}

fn spot(event_id: &str, heard_ms: i64) -> SuiteEvent {
    SuiteEvent::Spot {
        spot: SpotNotice {
            call: "K1AMXT".into(),
            freq_hz: SPOT_HZ,
            mode: "CW".into(),
            snr: 18,
            grid: "FN31".into(),
            comment: "CQ".into(),
            peer: SuitePeer::FathomCw,
            event_id: event_id.into(),
            utc_ms: Some(heard_ms),
        },
    }
}

/// Logger's side of one pass: receive the spot, select it, tune, review,
/// save. Returns what the save did. The contact is timed at `now`.
fn operate(
    logger: &mut Session,
    event_id: &str,
    now: i64,
    db: &mut SqliteLogbook,
) -> (Saved, FreqSource) {
    let notice = wait_for(logger, |e| match e {
        SuiteEvent::Spot { spot } if spot.event_id == event_id => Some(spot.clone()),
        _ => None,
    });
    let evidence = spot_evidence(&notice, now).unwrap();
    assert_eq!(evidence.event_id.as_deref(), Some(event_id));
    assert_eq!(
        evidence
            .grid
            .as_ref()
            .map(|g| g.as_str().to_string())
            .as_deref(),
        Some("FN31")
    );
    // Explicit tuning: the operator asks; the station tunes the radio.
    logger
        .send(&SuiteEvent::SetDial {
            freq_hz: notice.freq_hz,
            mode: Some("CW".into()),
            passband_hz: None,
        })
        .unwrap();
    let snapshot = wait_for(logger, |e| match e {
        SuiteEvent::RigState { snapshot } if snapshot.freq_hz == SPOT_HZ => Some(snapshot.clone()),
        _ => None,
    });
    let reading = rig_reading(&snapshot, now, false);
    let draft = draft_from_spot(&evidence, Some(&reading), now).unwrap();
    // Reviewed: the operator accepts the draft as built.
    let saved = db.insert_qso_once(&draft.key, &draft.qso).unwrap();
    (saved, draft.freq_from)
}

#[test]
fn a_cw_spot_becomes_one_contact_through_a_station_restart() {
    let fake = FakeRigctld::start();
    let mut db = SqliteLogbook::open_in_memory().unwrap();
    let event_id = fathom_ipc::new_event_id();
    let heard = now_ms();

    let running = start_station(&fake, "127.0.0.1:0".parse().unwrap());
    let addr = running.addr();
    let mut cw = cw_client(addr);
    let mut logger = logger_client(addr);
    cw.send(&spot(&event_id, heard)).unwrap();
    // Both passes save at the same second, so only the replay is tested.
    let (first, freq_from) = operate(&mut logger, &event_id, heard, &mut db);
    assert!(first.inserted(), "{first:?}");
    assert_eq!(freq_from, FreqSource::Rig, "the draft takes the fresh dial");
    assert!(
        fake.state()
            .commands
            .iter()
            .any(|c| c.starts_with('F') && c.contains("14025300")),
        "the radio was tuned: {:?}",
        fake.state().commands
    );

    // The station goes away and comes back on the same port.
    drop(cw);
    drop(logger);
    drop(running);
    let running = start_station(&fake, addr);
    let mut cw = cw_client(addr);
    let mut logger = logger_client(addr);
    // CW replays what it sent before the drop, with the same event id.
    cw.send(&spot(&event_id, heard)).unwrap();
    let (second, _) = operate(&mut logger, &event_id, heard, &mut db);
    assert_eq!(
        second,
        Saved::AlreadyStored {
            id: first.id(),
            differs: false
        },
        "the replayed spot names the contact already saved"
    );

    let stored = db.search("", 10).unwrap();
    assert_eq!(stored.len(), 1, "{stored:?}");
    let qso = &stored[0];
    assert_eq!(qso.call.as_str(), "K1AMXT");
    assert_eq!(qso.freq_hz, Some(SPOT_HZ));
    assert_eq!(
        qso.grid.as_ref().map(|g| g.as_str().to_string()).as_deref(),
        Some("FN31")
    );

    drop((cw, logger, running));
    let commands = fake.state().commands.clone();
    let keyed: Vec<_> = commands
        .iter()
        .filter(|c| {
            let c = c.trim();
            c == "t"
                || c.starts_with("T ")
                || c.starts_with("\\set_ptt")
                || c.starts_with("\\get_ptt")
        })
        .collect();
    assert!(keyed.is_empty(), "PTT reached the radio: {keyed:?}");
}
