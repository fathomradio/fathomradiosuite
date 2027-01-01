//! Follow a pass of 2008 with the real station, a stand-in radio and a
//! stand-in rotator. The clock here runs 30 times as fast as the wall's.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fathom_ipc::{open, ConnectOptions, StationLink, SuiteEvent, SuitePeer};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::rotctld::fake::FakeRotctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::{start, Config, RotatorConfig, RotatorLink, Running};
use fathom_stream::{Block, Payload, StreamOffer, StreamServer};
use fathomsatellite_core::{
    heard_hz, import_tle, sent_hz, ContactDraft, Observer, Predictor, SearchOptions,
};
use fathomsatellite_station::{
    log_contact, Converter, Follower, Phase, Plan, Recording, Source, Uplink,
};

const TLE: &str = include_str!("../../../examples/iss-2008.tle");
const DOWN: f64 = 435_850_000.0;
const SPEED: f64 = 30.0;
/// The operator's dial before the pass.
const BEFORE: u64 = 435_800_000;

struct Shack {
    station: Option<Running>,
    radio: FakeRigctld,
    rotator: FakeRotctld,
    follower: Follower,
    /// Seconds that this computer's clock has jumped.
    jump: Arc<AtomicI64>,
    now: fathomsatellite_station::Now,
}

fn predictor() -> Predictor {
    Predictor::new(import_tle(TLE, "fixture", 0).sets.remove(0)).unwrap()
}

fn home() -> Observer {
    Observer::new(41.5, -73.0, 0.0, 0.0).unwrap()
}

/// Rise and set of the evening pass.
fn pass() -> (f64, f64) {
    let from = 1_222_038_000.0;
    let search = predictor()
        .passes(&home(), from, from + 3600.0, &SearchOptions::default())
        .unwrap();
    (search.passes[0].start.utc(), search.passes[0].end.utc())
}

/// Everything answers, and the clock stands `before` seconds before the rise.
fn shack(before: f64) -> Shack {
    shack_that(before, false)
}

fn shack_that(before: f64, may_transmit: bool) -> Shack {
    let radio = FakeRigctld::start();
    radio.state().frequency = BEFORE;
    let rotator = FakeRotctld::start();
    let station = start(Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        panel: Some("127.0.0.1:0".parse().unwrap()),
        passive_rx: !may_transmit,
        rig: RigOptions {
            passive_rx: !may_transmit,
            backend: Backend::Rigctld { addr: radio.addr() },
        },
        rotator: Some(RotatorConfig {
            link: RotatorLink::Rotctld(rotator.addr()),
            limits: fathom_ipc::RotatorLimits::default(),
        }),
        ..Config::default()
    })
    .unwrap();
    let origin = Instant::now();
    let jump = Arc::new(AtomicI64::new(0));
    let (start, jumped) = (pass().0 - before, Arc::clone(&jump));
    let now: fathomsatellite_station::Now = Arc::new(move || {
        let mono = origin.elapsed().as_secs_f64() * SPEED;
        (start + mono + jumped.load(Ordering::SeqCst) as f64, mono)
    });
    let shack = Shack {
        follower: Follower::new(station.addr(), Arc::clone(&now), Duration::from_millis(50)),
        station: Some(station),
        radio,
        rotator,
        jump,
        now,
    };
    until("both answer", || {
        let status = page(&shack, "GET", "/status.json", "");
        status.contains(r#""answering":true"#) && status.contains(r#""rotator":{"#)
    });
    shack
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "it never happened: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn page(shack: &Shack, method: &str, path: &str, body: &str) -> String {
    let addr = shack.station.as_ref().unwrap().panel_addr().unwrap();
    let mut stream = TcpStream::connect(addr).unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

/// The operator's answer to what waits on the panel, or to what is lent.
fn answer(shack: &Shack, what: &str) -> serde_json::Value {
    let mut asked = serde_json::Value::Null;
    until("the panel shows it", || {
        let reply = page(shack, "GET", "/status.json", "");
        let status: serde_json::Value =
            serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
        asked = status["report"]["tracking"].clone();
        !asked.is_null()
    });
    let body = format!(r#"{{"do":"{what}","lease":{}}}"#, asked["lease"]);
    let reply = page(shack, "POST", "/tracking", &body);
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    asked
}

fn plan() -> Plan {
    let (start, end) = pass();
    Plan {
        set: predictor().set().clone(),
        observer: home(),
        start,
        end,
        downlink_hz: Some(DOWN),
        passband: Some((DOWN - 25_000.0, DOWN + 25_000.0)),
        mode: Some("USB".into()),
        listen_offset_hz: 0.0,
        uplink: None,
        converter: Converter::default(),
        rotator: true,
        clock_s: Some(0.2),
        record: None,
        decoder: None,
    }
}

fn phase(shack: &Shack) -> Phase {
    shack.follower.view().phase
}

fn following(before: f64, plan: Plan) -> Shack {
    let shack = shack(before);
    shack.follower.follow(plan).unwrap();
    answer(&shack, "allow");
    until("the pass is followed", || {
        phase(&shack) == Phase::Following && shack.radio.state().frequency != BEFORE
    });
    shack
}

fn over(shack: &Shack) -> String {
    until("it ends", || phase(shack) == Phase::Over);
    shack.follower.view().note
}

/// What should be heard now of `down` at the satellite.
fn heard(shack: &Shack, down: f64) -> f64 {
    let look = predictor().look(&home(), (shack.now)().0).unwrap();
    heard_hz(down, look.range_rate_km_s).unwrap()
}

#[test]
fn a_pass_is_followed_from_rise_to_set() {
    let shack = shack(150.0);
    shack.follower.follow(plan()).unwrap();
    assert!(shack
        .follower
        .follow(plan())
        .unwrap_err()
        .contains("still followed"));
    // Nothing moves until the operator has answered at the station.
    assert_eq!(phase(&shack), Phase::Asking);
    let asked = answer(&shack, "allow");
    assert_eq!(asked["target"], "ISS (ZARYA)");
    assert_eq!(asked["client"], "fathomsatellite");
    let band = &asked["receive"];
    assert!(band["high_hz"].as_u64().unwrap() - band["low_hz"].as_u64().unwrap() < 100_000);
    until("it waits for the rise", || phase(&shack) == Phase::Waiting);
    // The antenna is at the point of rise before the satellite is.
    until("the antenna turns", || {
        !shack.rotator.state().commands.is_empty()
    });
    assert_eq!(phase(&shack), Phase::Waiting);

    until("the rise", || phase(&shack) == Phase::Following);
    let (rise, set) = pass();
    let mut looks = 0;
    let mut worst: f64 = 0.0;
    while phase(&shack) == Phase::Following {
        let dial = shack.radio.state().frequency as f64;
        let utc = (shack.now)().0;
        if utc > rise + 20.0 && utc < set - 20.0 {
            worst = worst.max((dial - heard(&shack, DOWN)).abs());
            looks += 1;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(looks > 50, "{looks} looks");
    // The radio is some of the fast clock's seconds behind.
    assert!(worst < 1_500.0, "{worst} Hz off");
    assert_eq!(over(&shack), "The pass ended.");
    until("the antenna stops", || {
        shack
            .rotator
            .state()
            .commands
            .last()
            .is_some_and(|c| c == "S")
    });
    let points = shack.rotator.state().commands.len();
    assert!(points > 20, "{points}");
    // And nothing starts again.
    let dial = shack.radio.state().frequency;
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(shack.radio.state().frequency, dial);
    assert_eq!(shack.rotator.state().commands.len(), points);
    let keyed = |c: &String| c.starts_with(['T', 't']) || c.contains("ptt");
    assert!(!shack.radio.state().commands.iter().any(keyed));
}

#[test]
fn the_mode_that_reads_a_pass_is_told_from_its_rise_to_its_end() {
    let shack = shack(20.0);
    let addr = shack.station.as_ref().unwrap().addr();
    let mut digital = match open(&ConnectOptions {
        addr,
        peer: SuitePeer::FathomDigital,
        version: "test".into(),
        client: "digital".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("{reason}"),
    };
    let mut hear = |on: bool| {
        let mut got = None;
        until("the mode is told", || {
            let event = digital.recv_timeout(Duration::from_millis(50)).unwrap();
            if let Some(SuiteEvent::DecoderWanted { wanted }) = event {
                assert_eq!(wanted.on, on);
                got = Some(wanted);
            }
            got.is_some()
        });
        got.unwrap()
    };
    let decoder = Some("packet-1200".to_owned());
    shack.follower.follow(Plan { decoder, ..plan() }).unwrap();
    answer(&shack, "allow");
    let began = hear(true);
    assert_eq!(phase(&shack), Phase::Following);
    assert_eq!(
        (began.mode.as_str(), began.target.as_str()),
        ("packet-1200", "ISS (ZARYA)")
    );
    shack.follower.stop();
    assert_eq!(hear(false).event_id, began.event_id);
}

#[test]
fn a_dial_that_the_operator_turns_stays_where_they_put_it() {
    let shack = following(0.0, plan());
    // Up the band, to another conversation.
    let there = shack.radio.state().frequency + 4_000;
    let down = {
        let utc = (shack.now)().0;
        let look = predictor().look(&home(), utc).unwrap();
        sent_hz(there as f64, look.range_rate_km_s).unwrap()
    };
    shack.radio.state().frequency = there;
    until("the app has seen it", || {
        shack
            .follower
            .view()
            .downlink_hz
            .is_some_and(|f| (f - down).abs() < 1_500.0)
    });
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(phase(&shack), Phase::Following);
    let kept = shack.follower.view().downlink_hz.unwrap();
    let off = shack.radio.state().frequency as f64 - heard(&shack, kept);
    assert!(off.abs() < 1_500.0, "{off} Hz off");
}

#[test]
fn every_loss_ends_it_for_good() {
    type Loss = fn(&mut Shack);
    let losses: [(Loss, &str); 6] = [
        (|s| s.follower.stop(), "Stopped here."),
        (
            |s| {
                answer(s, "stop");
            },
            "The operator stopped it.",
        ),
        (|s| s.jump.store(30, Ordering::SeqCst), "The clock jumped."),
        (|s| drop(s.station.take()), ""),
        (|s| s.rotator.state().stall = true, "The rotator"),
        (|s| s.radio.state().stall = true, "The radio"),
    ];
    std::thread::scope(|scope| {
        for (lose, why) in losses {
            scope.spawn(move || {
                let mut shack = following(0.0, plan());
                lose(&mut shack);
                let note = over(&shack);
                assert!(note.starts_with(why), "{note} is not {why}");
                shack.rotator.state().stall = false;
                shack.radio.state().stall = false;
                // The clock is right again and the station answers: nothing.
                shack.jump.store(0, Ordering::SeqCst);
                let told = shack.rotator.state().commands.len();
                std::thread::sleep(Duration::from_millis(1500));
                let after = shack.rotator.state().commands.clone();
                assert!(
                    after[told..].iter().all(|c| c == "S"),
                    "{:?}",
                    &after[told..]
                );
                assert_eq!(phase(&shack), Phase::Over);
            });
        }
    });
}

#[test]
fn what_cannot_be_followed_is_refused_with_a_reason() {
    let shack = shack(1_200.0);
    let no = |plan: Plan| shack.follower.follow(plan).unwrap_err();
    assert!(no(plan()).starts_with("Ask within 15 minutes"));
    let shack = self::shack(60.0);
    let no = |plan: Plan| shack.follower.follow(plan).unwrap_err();
    assert!(no(Plan {
        end: plan().start - 100.0,
        start: plan().start - 200.0,
        ..plan()
    })
    .contains("over"));
    assert!(no(Plan {
        downlink_hz: None,
        rotator: false,
        ..plan()
    })
    .starts_with("Choose"));
    assert!(no(Plan {
        downlink_hz: Some(24e9),
        passband: None,
        ..plan()
    })
    .contains("1 MHz"));
    // The operator at the station says no.
    shack.follower.follow(plan()).unwrap();
    answer(&shack, "refuse");
    assert_eq!(over(&shack), "The operator said no.");
    // With a clock of unknown quality nothing moves.
    shack
        .follower
        .follow(Plan {
            clock_s: None,
            ..plan()
        })
        .unwrap();
    answer(&shack, "allow");
    assert!(over(&shack).contains("clock"));
    assert_eq!(shack.radio.state().frequency, BEFORE);
}

#[test]
fn an_antenna_alone_and_a_receiver_alone() {
    let radio_only = following(
        0.0,
        Plan {
            rotator: false,
            ..plan()
        },
    );
    std::thread::sleep(Duration::from_millis(500));
    assert!(radio_only.rotator.state().commands.is_empty());

    let shack = shack(0.0);
    shack
        .follower
        .follow(Plan {
            downlink_hz: None,
            passband: None,
            ..plan()
        })
        .unwrap();
    answer(&shack, "allow");
    until("the antenna turns", || {
        shack.rotator.state().commands.len() > 2
    });
    assert_eq!(shack.radio.state().frequency, BEFORE);
}

#[test]
fn a_reviewed_contact_reaches_the_logger_once_it_listens() {
    let shack = shack(0.0);
    let station = shack.station.as_ref().unwrap().addr();
    let contact = ContactDraft {
        utc: 1_222_038_300,
        satellite: "Test-1".into(),
        catalog_id: 25544,
        mode: "ssb".into(),
        uplink_hz: 145_950_000,
        downlink_hz: 435_850_000,
        station: "N0CALL".into(),
        station_grid: "FN31".into(),
        partner: "K1ABC".into(),
        partner_grid: "FN31".into(),
    }
    .review()
    .unwrap();
    let wrong = log_contact(&station.into(), &contact).unwrap_err();
    assert!(wrong.contains("not connected"), "{wrong}");

    let mut logger = match open(&ConnectOptions {
        addr: station,
        peer: SuitePeer::FathomLogger,
        timeout: Duration::from_secs(2),
        ..ConnectOptions::default()
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("{reason}"),
    };
    log_contact(&station.into(), &contact).unwrap();
    let mut got = None;
    until("the logger has it", || {
        if let Ok(Some(SuiteEvent::QsoLogged { qso })) =
            logger.recv_timeout(Duration::from_millis(50))
        {
            got = Some(qso);
        }
        got.is_some()
    });
    let qso = got.unwrap();
    assert_eq!(qso.event_id, format!("satellite-{}", contact.id()));
    assert_eq!(qso.time_on, "20080921 230500");
    for field in [
        "<CALL:5>K1ABC",
        "<FREQ:10>145.950000",
        "<FREQ_RX:10>435.850000",
        "<PROP_MODE:3>SAT",
        "<SAT_NAME:6>TEST-1",
        "<MODE:3>SSB",
    ] {
        assert!(qso.adif.contains(field), "{field} is not in {}", qso.adif);
    }
}

const UP: f64 = 145_950_000.0;

/// An inverting transponder, 50 kHz wide.
fn duplex() -> Plan {
    Plan {
        rotator: false,
        uplink: Some(Uplink {
            band: (UP - 25_000.0, UP + 25_000.0),
            inverting: true,
            mode: Some("LSB".into()),
            tone_hz: None,
            once: false,
        }),
        ..plan()
    }
}

/// What to send on now to arrive at `up`.
fn send_on(shack: &Shack, up: f64) -> f64 {
    let look = predictor().look(&home(), (shack.now)().0).unwrap();
    sent_hz(up, look.range_rate_km_s).unwrap()
}

#[test]
fn both_ways_are_followed_and_the_uplink_is_put_back() {
    let shack = shack_that(0.0, true);
    {
        let mut radio = shack.radio.state();
        radio.tx_frequency = 146_520_000;
        radio.tx_mode = "FM".into();
    }
    shack.follower.follow(duplex()).unwrap();
    let asked = answer(&shack, "allow");
    assert!(asked["uplink"]["low_hz"].as_u64().unwrap() > 145_900_000);
    until("the uplink is set", || {
        let radio = shack.radio.state();
        radio.split && radio.tx_mode == "LSB" && radio.frequency != BEFORE
    });
    let mut worst: f64 = 0.0;
    for _ in 0..30 {
        let hz = shack.radio.state().tx_frequency as f64;
        worst = worst.max((hz - send_on(&shack, UP)).abs());
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(worst < 700.0, "{worst} Hz off");
    let view = shack.follower.view();
    assert!(view.uplink_dial_hz.unwrap().abs_diff(UP as u64) < 6_000);
    assert_eq!((view.uplink_offset_hz, view.no_uplink), (0.0, false));

    // 4 kHz up in the downlink is 4 kHz down in this uplink.
    let there = shack.radio.state().frequency + 4_000;
    shack.radio.state().frequency = there;
    until("the uplink goes along", || {
        let hz = shack.radio.state().tx_frequency as f64;
        (hz - send_on(&shack, UP - 4_000.0)).abs() < 1_000.0
    });
    // The operator nets the uplink by ear, and that stays.
    until("they turn it", || {
        shack.radio.state().tx_frequency += 2_000;
        std::thread::sleep(Duration::from_millis(400));
        shack.follower.view().uplink_offset_hz.abs() > 1_000.0
    });
    let kept = shack.follower.view().uplink_offset_hz;
    std::thread::sleep(Duration::from_secs(1));
    let hz = shack.radio.state().tx_frequency as f64;
    let off = hz - send_on(&shack, UP - 4_000.0) - kept;
    assert!(off.abs() < 1_200.0, "{off} Hz off");
    // Back to where it began.
    shack.follower.recenter();
    until("it is recentered", || {
        let view = shack.follower.view();
        view.uplink_offset_hz == 0.0 && (view.downlink_hz.unwrap() - DOWN).abs() < 1.0
    });
    until("the uplink is back too", || {
        let hz = shack.radio.state().tx_frequency as f64;
        (hz - send_on(&shack, UP)).abs() < 1_000.0
    });

    shack.follower.stop();
    assert_eq!(over(&shack), "Stopped here.");
    until("the radio is as it was", || {
        let radio = shack.radio.state();
        !radio.split && radio.tx_frequency == 146_520_000 && radio.tx_mode == "FM"
    });
    let commands = shack.radio.state().commands.clone();
    assert!(commands.iter().all(|c| !c.starts_with('T') || c == "T 0"));
}

#[test]
fn an_uplink_that_cannot_be_set_is_refused_with_a_reason() {
    let shack = shack(60.0);
    let no = |plan: Plan| shack.follower.follow(plan).unwrap_err();
    assert!(no(Plan {
        downlink_hz: None,
        rotator: true,
        ..duplex()
    })
    .contains("Choose both"));
    assert!(no(Plan {
        passband: Some((DOWN - 5_000.0, DOWN + 5_000.0)),
        ..duplex()
    })
    .contains("equally wide"));
    // This station only receives.
    shack.follower.follow(duplex()).unwrap();
    assert!(over(&shack).contains("only receives"));
}

#[test]
fn fm_is_set_in_whole_kilohertz_with_a_tone_and_once_stays() {
    let shack = shack_that(0.0, true);
    let fm = Plan {
        passband: None,
        mode: Some("FM".into()),
        uplink: Some(Uplink {
            band: (UP, UP),
            inverting: false,
            mode: Some("FM".into()),
            tone_hz: Some(67.0),
            once: true,
        }),
        ..duplex()
    };
    shack.follower.follow(fm).unwrap();
    answer(&shack, "allow");
    until("both are set", || {
        let radio = shack.radio.state();
        radio.split && radio.tones[1] == (670, true) && radio.frequency != BEFORE
    });
    let first = shack.radio.state().tx_frequency;
    assert_eq!(first % 1_000, 0);
    let dial = shack.radio.state().frequency;
    until("the receiver goes on", || {
        shack.radio.state().frequency.abs_diff(dial) >= 3_000
    });
    let radio = shack.radio.state();
    assert_eq!((radio.frequency % 1_000, radio.tx_frequency), (0, first));
    assert_eq!(radio.tones[0], (0, false));
    let swaps = radio.commands.iter().filter(|c| c.starts_with('V')).count();
    assert_eq!(swaps, 2, "there and back");
}

#[test]
fn behind_converters_the_radio_gets_its_own_frequencies() {
    const S_BAND: f64 = 2_401_000_000.0;
    const L_BAND: f64 = 1_267_350_000.0;
    let shack = shack_that(0.0, true);
    let through = Plan {
        downlink_hz: Some(S_BAND),
        passband: None,
        mode: Some("FM".into()),
        uplink: Some(Uplink {
            band: (L_BAND, L_BAND),
            inverting: false,
            mode: Some("FM".into()),
            tone_hz: None,
            once: false,
        }),
        // The receiving one was measured, and is 300 Hz off.
        converter: Converter {
            receive_hz: 2_256_000_300.0,
            transmit_hz: 1_239_000_000.0,
        },
        ..duplex()
    };
    let no = |converter: Converter| {
        let plan = Plan {
            converter,
            ..through.clone()
        };
        shack.follower.follow(plan).unwrap_err()
    };
    assert!(no(Converter {
        receive_hz: 2_545_000_000.0,
        transmit_hz: 0.0
    })
    .contains("With this converter"));
    shack.follower.follow(through.clone()).unwrap();
    let asked = answer(&shack, "allow");
    // The station lends what the radio covers, not what is on the air.
    let low = |what: &str| asked[what]["low_hz"].as_u64().unwrap();
    assert!((144_800_000..145_000_000).contains(&low("receive")));
    assert!((28_200_000..28_350_000).contains(&low("uplink")));
    until("both are set", || {
        let radio = shack.radio.state();
        radio.split && radio.frequency != BEFORE
    });
    for _ in 0..20 {
        let radio = shack.radio.state();
        let (rx, tx) = (radio.frequency, radio.tx_frequency);
        drop(radio);
        assert_eq!((rx % 1_000, tx % 1_000), (0, 0));
        let off = rx as f64 - (heard(&shack, S_BAND) - 2_256_000_300.0);
        assert!(off.abs() < 6_000.0, "{off} Hz off");
        let off = tx as f64 - (send_on(&shack, L_BAND) - 1_239_000_000.0);
        assert!(off.abs() < 4_000.0, "{off} Hz off");
        std::thread::sleep(Duration::from_millis(50));
    }
    let view = shack.follower.view();
    assert_eq!(view.downlink_hz, Some(S_BAND));
    // A turned dial is understood as what is on the air there.
    shack.radio.state().frequency += 20_000;
    until("it follows from there", || {
        let there = shack.follower.view().downlink_hz.unwrap();
        (there - S_BAND - 20_000.0).abs() < 6_000.0
    });
}

#[test]
fn a_pass_is_recorded_from_its_rise_and_the_history_is_told() {
    let dir = std::env::temp_dir().join(format!("fsat-pass-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let sound = StreamServer::bind(
        "127.0.0.1:0".parse().unwrap(),
        vec![StreamOffer::new(Payload::Audio, 8_000)],
    )
    .unwrap();
    // Two seconds before the rise, by a clock 30 times as fast.
    let shack = shack(60.0);
    let mut history = match open(&ConnectOptions {
        addr: shack.station.as_ref().unwrap().addr(),
        peer: SuitePeer::FathomLogger,
        client: "history".into(),
        timeout: Duration::from_secs(2),
        ..ConnectOptions::default()
    })
    .unwrap()
    {
        StationLink::Live(session) => session,
        StationLink::Standalone { reason } => panic!("{reason}"),
    };
    let record = Some(Recording {
        folder: dir.clone(),
        source: Source::Stream(sound.local_addr()),
        mute_keyed: true,
        decoder: "voice".into(),
        noise_aside: false,
        library: None,
    });
    shack.follower.follow(Plan { record, ..plan() }).unwrap();
    answer(&shack, "allow");
    until("it waits for the rise", || phase(&shack) == Phase::Waiting);
    assert_eq!(shack.follower.view().recording, None);
    assert!(sound.clients().is_empty());
    assert!(sound.wait_for_clients(1, Duration::from_secs(10)));
    until("the file is open", || {
        shack
            .follower
            .view()
            .recording
            .is_some_and(|r| !r.file.is_empty())
    });
    sound
        .publish(Block {
            epoch: 1,
            start_sample: 0,
            center_hz: None,
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Audio,
            values: vec![0.25; 4_000],
        })
        .unwrap();
    until("it is heard", || {
        shack.follower.view().recording.unwrap().seconds > 0.4
    });
    shack.follower.stop();
    over(&shack);
    let done = shack.follower.view().recording.unwrap();
    assert!(!done.running && done.error.is_empty(), "{done:?}");
    assert_eq!(
        std::fs::metadata(dir.join(&done.file)).unwrap().len(),
        8_044
    );
    let mut told = Vec::new();
    until("the history has both", || {
        if let Ok(Some(SuiteEvent::Activity { activity })) =
            history.recv_timeout(Duration::from_millis(50))
        {
            told.push((activity.state, activity.text));
        }
        told.len() == 2
    });
    assert_eq!(told[0], ("started".into(), "Recording ISS (ZARYA)".into()));
    assert_eq!(told[1].0, "stopped");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_key_pressed_at_the_radio_silences_the_recording() {
    let dir = std::env::temp_dir().join(format!("fsat-hand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let offer = StreamOffer::new(Payload::Audio, 8_000);
    let sound = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
    let shack = shack_that(-1.0, true);
    let record = Some(Recording {
        folder: dir.clone(),
        source: Source::Stream(sound.local_addr()),
        mute_keyed: true,
        decoder: "voice".into(),
        noise_aside: false,
        library: None,
    });
    shack.follower.follow(Plan { record, ..plan() }).unwrap();
    answer(&shack, "allow");
    assert!(sound.wait_for_clients(1, Duration::from_secs(10)));
    let mut sent = 0;
    let mut hear = |what: &str, done: &dyn Fn(f64, f64) -> bool| {
        until(what, || {
            sound
                .publish(Block {
                    epoch: 1,
                    start_sample: sent,
                    center_hz: None,
                    utc_ns: None,
                    gain_db: None,
                    clipped: 0,
                    discontinuity: false,
                    payload: Payload::Audio,
                    values: vec![0.25; 400],
                })
                .unwrap();
            sent += 400;
            std::thread::sleep(Duration::from_millis(40));
            let recording = shack.follower.view().recording.unwrap_or_default();
            done(recording.seconds, recording.muted_s)
        });
        shack.follower.view().recording.unwrap().muted_s
    };
    assert_eq!(hear("it is recorded", &|s, _| s > 2.5), 0.0);
    shack.radio.state().hand_keyed = true;
    hear("the key is seen", &|_, muted| muted > 1.0);
    shack.radio.state().hand_keyed = false;
    // Loud again: a second passes in which no more silence is added.
    let since = std::cell::Cell::new((0.0, -1.0));
    let last = hear("the key is up", &|s, muted| {
        if since.get().1 != muted {
            since.set((s, muted));
        }
        s - since.get().0 > 1.0
    });
    shack.follower.stop();
    over(&shack);
    let done = shack.follower.view().recording.unwrap();
    assert!((done.muted_s - last).abs() < 0.01, "{done:?}");
    // One second is left from before the key and one from after it.
    assert!(done.error.is_empty() && done.seconds > done.muted_s + 1.9);
    assert!(done.muted_s > 1.5, "{done:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
