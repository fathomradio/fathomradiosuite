// SPDX-License-Identifier: MIT

//! Two stations over a stand-in channel that turns sent bits straight
//! into soft values, with noise and lost frames, without the PHY.

use fathommodem_phy::RxFrame;

use crate::codec::{LocalDecoder, OverKind, Transmission};
use crate::exchange::{run, run_with, Log, Side};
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
                Some(s) if frame.header.block_size == fathommodem_fec::BlockSize::Short => s,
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
                clock_ppm: 0.0,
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
    a.connect(b.config().call).unwrap();
    a.send(contents).unwrap();
    a.disconnect();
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

/// Everything the events say arrived, in order.
fn stream(events: &[Event]) -> Vec<u8> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Received { data, .. } => Some(data.as_slice()),
            _ => None,
        })
        .flatten()
        .copied()
        .collect()
}

/// Whether the events add up to exactly `contents`.
fn received(events: &[Event], contents: &[u8]) -> bool {
    stream(events) == contents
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
        bytes: contents.len() as u64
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
    let contents = data(2000);
    let mut fake = Fake::clean();
    // Noisy enough that most codewords fail on their own even in the
    // most robust mode.
    fake.sigma = [1.9, 0.3];
    fake.control_sigma = Some(0.3);
    fake.snr_db = [-6.0, 30.0];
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
    a.connect(call("DL1AMXT")).unwrap();
    a.send(&data(10)).unwrap();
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
fn a_session_with_nothing_to_send_connects_and_ends() {
    let (mut a, mut b) = pair();
    let mut fake = Fake::clean();
    let log = session(&mut a, &mut b, &[], &mut fake, 3_600_000);
    assert!(!log.timed_out);
    let eb = b.take_events();
    assert!(eb.contains(&Event::Connected {
        remote: call("N0CALL"),
        caller: false
    }));
    assert!(eb.contains(&Event::Disconnected {
        remote: call("N0CALL")
    }));
    assert!(stream(&eb).is_empty());
    let kinds: Vec<OverKind> = log.overs.iter().map(|o| o.kind).collect();
    assert_eq!(
        kinds,
        [
            OverKind::Connect,
            OverKind::Accept,
            OverKind::Disconnect,
            OverKind::DisconnectAccept
        ]
    );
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
    a.connect(call("K1AMXT")).unwrap();
    assert_eq!(a.connect(call("K1AMXT")), Err(crate::LinkError::Busy));
    let (_, mut b) = pair();
    assert_eq!(b.send(b"x"), Err(crate::LinkError::NotConnected));
}

/// A host for each station in [`run_with`].
#[derive(Default)]
struct Host {
    events: Vec<Event>,
    /// Data to queue once connected, and whether it has been.
    reply: Option<Vec<u8>>,
    /// Data to queue once this many bytes have been delivered.
    later: Option<(u64, Vec<u8>)>,
    /// Ask to disconnect once this many bytes have arrived.
    close_after: Option<usize>,
    /// Ask to disconnect once this many bytes have been delivered.
    close_after_delivered: Option<u64>,
}

impl Host {
    fn step(&mut self, station: &mut Station) {
        self.events.extend(station.take_events());
        if station.is_connected() {
            if let Some(data) = self.reply.take() {
                station.send(&data).unwrap();
            }
        }
        let delivered = self
            .events
            .iter()
            .filter_map(|e| match e {
                Event::Delivered { bytes, .. } => Some(*bytes),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        if self.later.as_ref().is_some_and(|(at, _)| delivered >= *at) {
            let (_, data) = self.later.take().unwrap();
            station.send(&data).unwrap();
        }
        let arrived = stream(&self.events).len();
        if self.close_after.is_some_and(|n| arrived >= n) {
            self.close_after = None;
            station.disconnect();
        }
        if self.close_after_delivered.is_some_and(|n| delivered >= n) {
            self.close_after_delivered = None;
            station.disconnect();
        }
    }
}

/// Run a session that `a` opens, with a host at each end.
fn hosted(
    a: &mut Station,
    b: &mut Station,
    hosts: &mut [Host; 2],
    fake: &mut Fake,
    limit_ms: u64,
) -> Log {
    a.connect(b.config().call).unwrap();
    let mut decoder = LocalDecoder::new(20);
    let [ha, hb] = hosts;
    run_with(
        a,
        b,
        0,
        limit_ms,
        &mut |side, over| fake.pass(side, over),
        &mut decoder,
        &mut |a, b, _| {
            ha.step(a);
            hb.step(b);
        },
    )
}

fn turns(log: &Log, from: Side) -> usize {
    log.overs
        .iter()
        .filter(|o| o.from == from && o.kind == OverKind::Turn)
        .count()
}

#[test]
fn data_goes_both_ways_in_one_session() {
    let (mut a, mut b) = pair();
    let to_b = data(9000);
    let to_a: Vec<u8> = data(7000).into_iter().rev().collect();
    a.send(&to_b).unwrap_err();
    let mut hosts = [
        Host {
            reply: Some(to_b.clone()),
            close_after: Some(to_a.len()),
            ..Host::default()
        },
        Host {
            reply: Some(to_a.clone()),
            ..Host::default()
        },
    ];
    let mut fake = Fake::clean();
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    let [ha, hb] = &hosts;
    assert!(received(&hb.events, &to_b));
    assert!(received(&ha.events, &to_a));
    assert!(ha.events.contains(&Event::Delivered {
        remote: call("K1AMXT"),
        bytes: to_b.len() as u64
    }));
    assert!(hb.events.contains(&Event::Delivered {
        remote: call("N0CALL"),
        bytes: to_a.len() as u64
    }));
    // A hands over once B has asked, B hands back so A can end it.
    assert_eq!(turns(&log, Side::A), 1);
    assert_eq!(turns(&log, Side::B), 1);
    assert!(hb.events.contains(&Event::Turn { sending: true }));
    let n = log.overs.len();
    assert_eq!(log.overs[n - 2].kind, OverKind::Disconnect);
    assert_eq!(log.overs[n - 2].from, Side::A);
    assert!(a.is_idle() && b.is_idle());
    // B's data went in bursts from B.
    assert!(log
        .overs
        .iter()
        .any(|o| o.from == Side::B && matches!(o.kind, OverKind::Data { .. })));
    assert_eq!(a.stats().ack_timeouts + b.stats().ack_timeouts, 0);
}

#[test]
fn a_listening_station_asks_for_an_idle_channel() {
    let (mut a, mut b) = pair();
    let to_a = data(3000);
    // A opens the session with nothing to send; B's host has data
    // ready, and A's host ends the session once it has it.
    let mut hosts = [
        Host {
            close_after: Some(to_a.len()),
            ..Host::default()
        },
        Host {
            reply: Some(to_a.clone()),
            ..Host::default()
        },
    ];
    let mut fake = Fake::clean();
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&hosts[0].events, &to_a));
    let kinds: Vec<(Side, OverKind)> = log.overs.iter().map(|o| (o.from, o.kind)).collect();
    assert_eq!(kinds[2], (Side::B, OverKind::Break));
    assert_eq!(kinds[3], (Side::A, OverKind::Turn));
    // A's host asked to end the session as the data arrived, so A's
    // acknowledgement asks for the channel back, and B hands it over.
    assert_eq!(kinds.iter().filter(|k| k.1 == OverKind::Break).count(), 1);
    assert_eq!(kinds[kinds.len() - 3], (Side::B, OverKind::Turn));
    assert_eq!(kinds[kinds.len() - 2], (Side::A, OverKind::Disconnect));
    assert!(a.is_idle() && b.is_idle());
}

#[test]
fn more_data_later_in_the_session_follows_on() {
    let (mut a, mut b) = pair();
    let first = data(2500);
    let second: Vec<u8> = (0..4000u32).map(|i| (i * 13 % 251) as u8).collect();
    let mut hosts = [
        Host {
            reply: Some(first.clone()),
            later: Some((first.len() as u64, second.clone())),
            close_after_delivered: Some((first.len() + second.len()) as u64),
            ..Host::default()
        },
        Host::default(),
    ];
    let mut fake = Fake::clean();
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    let all: Vec<u8> = first.iter().chain(&second).copied().collect();
    assert!(received(&hosts[1].events, &all));
    let pieces = hosts[1]
        .events
        .iter()
        .filter(|e| matches!(e, Event::Received { .. }))
        .count();
    assert!(pieces >= 2);
    assert!(a.is_idle() && b.is_idle());
}

#[test]
fn a_station_that_wants_the_channel_gets_it_within_the_hold_time() {
    let mut config_a = StationConfig::new(call("N0CALL"));
    config_a.max_hold_ms = 20_000;
    config_a.top_mode = 4;
    let mut config_b = StationConfig::new(call("K1AMXT"));
    config_b.max_hold_ms = 20_000;
    config_b.top_mode = 4;
    let mut a = Station::new(config_a).unwrap();
    let mut b = Station::new(config_b).unwrap();
    let to_b = data(30_000);
    let to_a: Vec<u8> = data(30_000).into_iter().map(|x| x ^ 0x5A).collect();
    let mut hosts = [
        Host {
            reply: Some(to_b.clone()),
            close_after: Some(to_a.len()),
            ..Host::default()
        },
        Host {
            reply: Some(to_a.clone()),
            ..Host::default()
        },
    ];
    let mut fake = Fake::clean();
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&hosts[1].events, &to_b));
    assert!(received(&hosts[0].events, &to_a));
    // Both had far more than one hold time of data, so the channel
    // changed hands several times.
    assert!(turns(&log, Side::A) >= 2, "{:?}", turns(&log, Side::A));
    assert!(turns(&log, Side::B) >= 2);
    // No station kept the channel much past the hold time while the
    // other wanted it.
    let mut holder = Side::A;
    // The caller holds the channel from the end of the handshake.
    let mut since = log
        .overs
        .iter()
        .find(|o| o.kind == OverKind::Accept)
        .map_or(0, |o| o.end_ms);
    for o in &log.overs {
        if o.kind == OverKind::Turn {
            if o.from == holder {
                assert!(o.start_ms - since <= 20_000 + 12_000, "{o:?}");
            }
            holder = if o.from == Side::A { Side::B } else { Side::A };
            since = o.end_ms;
        }
    }
}

#[test]
fn a_lost_turn_is_sent_again() {
    let (mut a, mut b) = pair();
    let to_b = data(1500);
    let to_a = data(1200);
    let mut hosts = [
        Host {
            reply: Some(to_b.clone()),
            close_after: Some(to_a.len()),
            ..Host::default()
        },
        Host {
            reply: Some(to_a.clone()),
            ..Host::default()
        },
    ];
    let mut fake = Fake::clean();
    // A's overs: connect, one data burst, then the turn, which is lost.
    fake.drop_overs[0] = vec![2];
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert_eq!(log.overs[4].kind, OverKind::Turn);
    assert_eq!(log.overs[4].frames_heard, 0);
    assert_eq!(turns(&log, Side::A), 2);
    assert!(received(&hosts[0].events, &to_a));
    assert!(received(&hosts[1].events, &to_b));
}

#[test]
fn a_lost_first_burst_after_a_turn_is_sent_again() {
    let (mut a, mut b) = pair();
    let to_b = data(1500);
    let to_a = data(1200);
    let mut hosts = [
        Host {
            reply: Some(to_b.clone()),
            close_after: Some(to_a.len()),
            ..Host::default()
        },
        Host {
            reply: Some(to_a.clone()),
            ..Host::default()
        },
    ];
    let mut fake = Fake::clean();
    // B's overs: accept, ack, then its first burst, which is lost.
    fake.drop_overs[1] = vec![2];
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    assert!(received(&hosts[0].events, &to_a));
    assert!(received(&hosts[1].events, &to_b));
    // B heard no acknowledgement and sent the burst again before A
    // gave up on the turn.
    assert_eq!(turns(&log, Side::A), 1);
    assert_eq!(b.stats().burst_repeats, 1);
    assert_eq!(b.stats().ack_timeouts, 1);
}

#[test]
fn a_quiet_session_ends_after_the_idle_timeout() {
    let mut config_a = StationConfig::new(call("N0CALL"));
    config_a.idle_timeout_ms = 30_000;
    let mut a = Station::new(config_a).unwrap();
    let mut b = Station::new(StationConfig::new(call("K1AMXT"))).unwrap();
    let mut hosts = [
        Host {
            reply: Some(data(800)),
            ..Host::default()
        },
        Host::default(),
    ];
    let mut fake = Fake::clean();
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    let n = log.overs.len();
    assert_eq!(log.overs[n - 2].kind, OverKind::Disconnect);
    assert!(log.overs[n - 2].start_ms >= log.overs[n - 3].end_ms + 30_000);
    assert!(hosts[1].events.contains(&Event::Disconnected {
        remote: call("N0CALL")
    }));
}

#[test]
fn a_station_that_only_wants_to_end_the_session_waits_for_the_data() {
    let mut config_b = StationConfig::new(call("K1AMXT"));
    config_b.max_hold_ms = 10_000;
    config_b.top_mode = 3;
    let mut a = Station::new(StationConfig::new(call("N0CALL"))).unwrap();
    let mut b = Station::new(config_b).unwrap();
    let to_a = data(12_000);
    let mut hosts = [
        Host {
            reply: Some(data(500)),
            close_after_delivered: Some(500),
            ..Host::default()
        },
        Host {
            reply: Some(to_a.clone()),
            ..Host::default()
        },
    ];
    let mut fake = Fake::clean();
    let log = hosted(&mut a, &mut b, &mut hosts, &mut fake, 3_600_000);
    assert!(!log.timed_out);
    // A asked to end the session long before B was through, and B held
    // the channel past its hold time, since A had no data of its own.
    assert!(received(&hosts[0].events, &to_a));
    assert_eq!(turns(&log, Side::B), 1);
    assert!(a.is_idle() && b.is_idle());
}

/// Sender, kind and profile of each over, in order, for a session at
/// the reported SNR `snr_db`, with the called station's overs numbered
/// in `drop_b` lost.
fn control_profiles(
    snr_db: f32,
    drop_b: &[usize],
) -> Vec<(Side, OverKind, fathommodem_phy::ProfileId)> {
    let (mut a, mut b) = pair();
    let mut fake = Fake::clean();
    fake.snr_db = [snr_db, snr_db];
    fake.drop_overs[1] = drop_b.to_vec();
    a.connect(b.config().call).unwrap();
    a.send(&data(3000)).unwrap();
    a.disconnect();
    let mut decoder = LocalDecoder::new(20);
    let mut seen = Vec::new();
    let log = run(
        &mut a,
        &mut b,
        0,
        3_600_000,
        &mut |side, over| {
            seen.push((side, over.kind, over.frames[0].header.profile));
            fake.pass(side, over)
        },
        &mut decoder,
    );
    assert!(!log.timed_out);
    seen
}

#[test]
fn control_frames_use_the_robust_profile_unless_the_link_is_good() {
    use fathommodem_phy::ProfileId;
    let control = |k: OverKind| !matches!(k, OverKind::Data { .. });
    // On a good link only the connect request, sent before anything is
    // heard, needs the robust profile.
    let good = control_profiles(30.0, &[]);
    assert!(good.iter().any(|&(_, k, _)| k == OverKind::Ack));
    assert!(good
        .iter()
        .any(|&(_, k, _)| k == OverKind::DisconnectAccept));
    for &(_, kind, profile) in good.iter().filter(|o| control(o.1)) {
        let expect = if kind == OverKind::Connect {
            ProfileId::Robust2300
        } else {
            ProfileId::Wide2300
        };
        assert_eq!(profile, expect, "{kind:?}");
    }
    // On a poor one every control frame does.
    let poor = control_profiles(1.0, &[]);
    for &(_, kind, profile) in poor.iter().filter(|o| control(o.1)) {
        assert_eq!(profile, ProfileId::Robust2300, "{kind:?}");
    }
    // Below the usual SNR, acknowledgements switch to the short format
    // once two bursts in a row have decoded in full.
    let clean = control_profiles(4.0, &[]);
    let acks: Vec<_> = clean
        .iter()
        .filter(|o| o.1 == OverKind::Ack)
        .map(|o| o.2)
        .collect();
    assert!(acks.len() > 3, "{acks:?}");
    assert_eq!(acks[0], ProfileId::Robust2300);
    assert!(
        acks[2..].iter().all(|&p| p == ProfileId::Wide2300),
        "{acks:?}"
    );
    // Once an acknowledgement is lost, the rest of the session's control
    // frames from that station are robust.
    let lost = control_profiles(30.0, &[1]);
    let after: Vec<_> = lost
        .iter()
        .filter(|o| o.0 == Side::B && control(o.1))
        .skip(2)
        .collect();
    assert!(!after.is_empty());
    for &&(_, kind, profile) in &after {
        assert_eq!(profile, ProfileId::Robust2300, "{kind:?}");
    }
}
