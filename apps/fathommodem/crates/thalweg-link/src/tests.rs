// SPDX-License-Identifier: GPL-2.0-or-later

//! Two stations over a stand-in channel that turns sent bits straight
//! into soft values, with noise and lost frames, without the PHY.

use thalweg_phy::RxFrame;

use crate::codec::{LocalDecoder, OverKind, Transmission};
use crate::exchange::{run, Log, Side};
use crate::mode::TOP_MODE;
use crate::station::{Event, FailReason, Station, StationConfig};
use crate::Callsign;

/// Deterministic noise source.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn uniform(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn gaussian(&mut self) -> f32 {
        let u = self.uniform().max(1e-7);
        let v = self.uniform();
        (-2.0 * u.ln()).sqrt() * (core::f32::consts::TAU * v).cos()
    }
}

/// A channel for both directions.
struct Fake {
    rng: Rng,
    /// Noise standard deviation on a unit signal, per direction.
    sigma: [f32; 2],
    /// Noise on control frames, if different.
    control_sigma: Option<f32>,
    /// Chance of losing a whole frame, per direction.
    loss: [f32; 2],
    /// SNR the PHY reports, per direction.
    snr_db: [f32; 2],
    /// Overs to lose completely, per direction, counted from the start.
    drop_overs: [Vec<usize>; 2],
    count: [usize; 2],
}

impl Fake {
    fn clean() -> Self {
        Self {
            rng: Rng(88_172_645_463_325_252),
            sigma: [0.3, 0.3],
            control_sigma: None,
            loss: [0.0, 0.0],
            snr_db: [30.0, 30.0],
            drop_overs: [Vec::new(), Vec::new()],
            count: [0, 0],
        }
    }

    fn pass(&mut self, side: Side, over: &Transmission) -> Vec<RxFrame> {
        let d = match side {
            Side::A => 0,
            Side::B => 1,
        };
        let n = self.count[d];
        self.count[d] += 1;
        if self.drop_overs[d].contains(&n) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for frame in &over.frames {
            let sigma = match self.control_sigma {
                Some(s) if frame.header.block_size == thalweg_fec::BlockSize::Short => s,
                _ => self.sigma[d],
            };
            if self.rng.uniform() < self.loss[d] {
                continue;
            }
            let llrs = frame
                .bits
                .iter()
                .map(|&b| {
                    let x = if b { -1.0 } else { 1.0 };
                    let y = x + sigma * self.rng.gaussian();
                    2.0 * y / (sigma * sigma)
                })
                .collect();
            out.push(RxFrame {
                header: frame.header,
                llrs,
                position: 0,
                offset_hz: 0.0,
                end_offset_hz: 0.0,
                snr_db: self.snr_db[d],
            });
        }
        out
    }
}

fn call(text: &str) -> Callsign {
    Callsign::new(text).unwrap()
}

fn pair() -> (Station, Station) {
    (
        Station::new(StationConfig::new(call("N0CALL"))).unwrap(),
        Station::new(StationConfig::new(call("K1AMXT"))).unwrap(),
    )
}

fn data(len: usize) -> Vec<u8> {
    let mut rng = Rng(7_777_777);
    (0..len).map(|_| rng.next() as u8).collect()
}

fn session(
    a: &mut Station,
    b: &mut Station,
    contents: &[u8],
    fake: &mut Fake,
    limit_ms: u64,
) -> Log {
    a.connect(b.config().call, contents.to_vec()).unwrap();
    let mut decoder = LocalDecoder::new(20);
    run(
        a,
        b,
        0,
        limit_ms,
        &mut |side, over| fake.pass(side, over),
        &mut decoder,
    )
}

/// Whether the events include a complete transfer of `contents`.
fn received(events: &[Event], contents: &[u8]) -> bool {
    events.iter().any(|e| match e {
        Event::Received { data, .. } => data == contents,
        _ => false,
    })
}

#[test]
fn a_clean_session_delivers_and_climbs_to_the_top_mode() {
    let (mut a, mut b) = pair();
    let contents = data(60_000);
    let mut fake = Fake::clean();
    let log = session(&mut a, &mut b, &contents, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    let ea = a.take_events();
    let eb = b.take_events();
    assert!(received(&eb, &contents));
    assert!(ea.contains(&Event::Connected {
        remote: call("K1AMXT"),
        caller: true
    }));
    assert!(ea.contains(&Event::Delivered {
        remote: call("K1AMXT"),
        bytes: contents.len()
    }));
    assert!(ea.contains(&Event::Disconnected {
        remote: call("K1AMXT")
    }));
    assert!(eb.contains(&Event::Disconnected {
        remote: call("N0CALL")
    }));
    assert!(ea.contains(&Event::ModeChanged { mode: TOP_MODE }));
    assert!(a.is_idle() && b.is_idle());
    // Handshake first, disconnect last.
    assert_eq!(log.overs[0].kind, OverKind::Connect);
    assert_eq!(log.overs[1].kind, OverKind::Accept);
    let n = log.overs.len();
    assert_eq!(log.overs[n - 2].kind, OverKind::Disconnect);
    assert_eq!(log.overs[n - 1].kind, OverKind::DisconnectAccept);
    assert_eq!(a.stats().ack_timeouts, 0);
    assert_eq!(b.stats().failed, 0);
}

#[test]
fn lost_frames_and_noise_still_deliver_exactly() {
    let (mut a, mut b) = pair();
    let contents = data(20_000);
    let mut fake = Fake::clean();
    fake.loss = [0.25, 0.2];
    fake.sigma = [0.8, 0.6];
    fake.snr_db = [12.0, 12.0];
    let log = session(&mut a, &mut b, &contents, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&b.take_events(), &contents));
    assert!(a.stats().ack_timeouts > 0);
    assert!(a.is_idle() && b.is_idle());
}

#[test]
fn soft_combining_recovers_codewords_that_fail_alone() {
    let (mut a, mut b) = pair();
    let contents = data(8000);
    let mut fake = Fake::clean();
    // Noisy enough that most codewords fail on their own; the PHY's SNR
    // report keeps the mode where it is.
    fake.sigma = [1.05, 0.3];
    fake.control_sigma = Some(0.3);
    fake.snr_db = [4.0, 30.0];
    let log = session(&mut a, &mut b, &contents, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&b.take_events(), &contents));
    assert!(b.stats().failed > 0);
    assert!(b.stats().combined_recoveries > 0, "{:?}", b.stats());
    assert!(a.stats().combined_resends > 0);
}

#[test]
fn lost_acknowledgements_bring_a_repeat_and_then_a_lower_mode() {
    let (mut a, mut b) = pair();
    let contents = data(30_000);
    let mut fake = Fake::clean();
    // B's overs: 0 accept, then acks. Lose the third and fourth acks.
    fake.drop_overs[1] = vec![3, 4];
    let log = session(&mut a, &mut b, &contents, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&b.take_events(), &contents));
    assert_eq!(a.stats().ack_timeouts, 2);
    assert_eq!(a.stats().burst_repeats, 1);
    let repeats = log
        .overs
        .iter()
        .filter(|o| matches!(o.kind, OverKind::Data { repeat: true, .. }))
        .count();
    assert_eq!(repeats, 1);
}

#[test]
fn a_lost_handshake_is_retried() {
    let (mut a, mut b) = pair();
    let contents = data(500);
    let mut fake = Fake::clean();
    fake.drop_overs[0] = vec![0];
    fake.drop_overs[1] = vec![0];
    let log = session(&mut a, &mut b, &contents, &mut fake, 3_600_000);
    assert!(received(&b.take_events(), &contents));
    let connects = log
        .overs
        .iter()
        .filter(|o| o.kind == OverKind::Connect)
        .count();
    assert_eq!(connects, 3);
    // The second accept answers a repeated request; only one session.
    let connected = a
        .take_events()
        .iter()
        .filter(|e| matches!(e, Event::Connected { .. }))
        .count();
    assert_eq!(connected, 1);
}

#[test]
fn nobody_answering_ends_the_call() {
    let (mut a, mut b) = pair();
    let mut fake = Fake::clean();
    fake.loss = [1.0, 1.0];
    let log = session(&mut a, &mut b, &data(100), &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert_eq!(log.overs.len(), a.config().tries as usize);
    assert!(a.take_events().contains(&Event::Failed {
        remote: call("K1AMXT"),
        reason: FailReason::NoAnswer
    }));
    assert!(b.take_events().is_empty());
}

#[test]
fn a_call_for_another_station_is_ignored() {
    let mut a = Station::new(StationConfig::new(call("N0CALL"))).unwrap();
    let mut b = Station::new(StationConfig::new(call("K1AMXT"))).unwrap();
    a.connect(call("DL1AMXT"), data(10)).unwrap();
    let mut fake = Fake::clean();
    let mut decoder = LocalDecoder::new(20);
    run(
        &mut a,
        &mut b,
        0,
        3_600_000,
        &mut |side, over| fake.pass(side, over),
        &mut decoder,
    );
    assert!(b.take_events().is_empty());
    assert!(b.is_idle());
}

#[test]
fn the_link_dropping_out_ends_the_session_on_both_sides() {
    let (mut a, mut b) = pair();
    let mut fake = Fake::clean();
    // Everything after the handshake is lost.
    fake.drop_overs[0] = (1..100).collect();
    let log = session(&mut a, &mut b, &data(5000), &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(a.take_events().contains(&Event::Failed {
        remote: call("K1AMXT"),
        reason: FailReason::LinkLost
    }));
    assert!(b.take_events().contains(&Event::Failed {
        remote: call("N0CALL"),
        reason: FailReason::Idle
    }));
}

#[test]
fn both_stations_identify_within_the_interval() {
    let mut config_a = StationConfig::new(call("N0CALL"));
    let mut config_b = StationConfig::new(call("K1AMXT"));
    config_a.id_interval_ms = 30_000;
    config_b.id_interval_ms = 30_000;
    let mut a = Station::new(config_a).unwrap();
    let mut b = Station::new(config_b).unwrap();
    let mut fake = Fake::clean();
    fake.snr_db = [4.0, 4.0];
    let log = session(&mut a, &mut b, &data(15_000), &mut fake, 3_600_000);
    assert!(log.end_ms > 90_000, "long enough to need identification");
    for side in [Side::A, Side::B] {
        let overs: Vec<_> = log.overs.iter().filter(|o| o.from == side).collect();
        assert!(overs.first().unwrap().identifies);
        assert!(overs.last().unwrap().identifies);
        let mut last_id = 0;
        for o in &overs {
            // Every over ends within the interval of the last
            // identification, allowing for the over that carries it.
            assert!(
                o.identifies || o.end_ms <= last_id + 30_000,
                "{side:?} {o:?}"
            );
            if o.identifies {
                last_id = o.start_ms;
            }
        }
    }
    let heard =
        |events: Vec<Event>, who: &str| events.contains(&Event::Identified { call: call(who) });
    assert!(heard(b.take_events(), "N0CALL"));
    assert!(heard(a.take_events(), "K1AMXT"));
}

#[test]
fn an_empty_transfer_completes() {
    let (mut a, mut b) = pair();
    let mut fake = Fake::clean();
    let log = session(&mut a, &mut b, &[], &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&b.take_events(), &[]));
}

#[test]
fn the_same_input_gives_the_same_session() {
    let run_once = || {
        let (mut a, mut b) = pair();
        let mut fake = Fake::clean();
        fake.loss = [0.2, 0.2];
        fake.sigma = [0.9, 0.5];
        fake.snr_db = [9.0, 9.0];
        let log = session(&mut a, &mut b, &data(10_000), &mut fake, 3_600_000);
        (log, a.stats().clone(), b.stats().clone())
    };
    assert_eq!(run_once(), run_once());
}

#[test]
fn a_station_refuses_a_second_call_while_busy() {
    let (mut a, _) = pair();
    a.connect(call("K1AMXT"), data(10)).unwrap();
    assert_eq!(
        a.connect(call("K1AMXT"), data(10)),
        Err(crate::LinkError::Busy)
    );
}
