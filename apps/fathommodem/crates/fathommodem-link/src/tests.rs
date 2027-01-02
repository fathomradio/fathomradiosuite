// SPDX-License-Identifier: GPL-2.0-or-later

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
    // The caller sent data and turns after it last identified. The other
    // station's last over was its accept, which did.
    let last = |side| log.overs.iter().rfind(|o| o.from == side).unwrap();
    assert_eq!(last(Side::A).kind, OverKind::Identify);
    assert!(last(Side::A).identifies);
    assert_eq!(last(Side::B).kind, OverKind::Accept);
    assert!(a.is_idle() && b.is_idle());
}

#[test]
fn an_identification_that_comes_too_late_is_dropped() {
    let mut a = Station::new(StationConfig::new(call("N0CALL"))).unwrap();
    a.identify_for(1_000);
    assert!(!a.is_idle());
    assert!(a.poll(1_000).is_none(), "the turnaround first");
    let over = a.clone().poll(5_000).unwrap();
    assert_eq!((over.kind, over.identifies), (OverKind::Identify, true));
    assert!(a.poll(3_600_000).is_none());
    assert!(a.is_idle());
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

#[test]
fn a_caller_that_starts_over_gets_a_new_session() {
    // The caller drops the session without a word and calls again while the
    // other station still thinks it is up, with the same session number or
    // another one.
    for same_number in [true, false] {
        let (mut a, mut b) = pair();
        a.connect(b.config().call).unwrap();
        a.send(&data(60_000)).unwrap();
        let mut fake = Fake::clean();
        let mut decoder = LocalDecoder::new(20);
        run(
            &mut a,
            &mut b,
            0,
            20_000,
            &mut |side, over| fake.pass(side, over),
            &mut decoder,
        );
        assert!(b.is_connected());
        assert!(!stream(&b.take_events()).is_empty());

        a = pair().0;
        if !same_number {
            a.start_sessions_at(9);
        }
        let contents: Vec<u8> = data(9_000).iter().map(|x| !x).collect();
        let log = session(&mut a, &mut b, &contents, &mut fake, 3_600_000);
        assert!(!log.timed_out);
        let events = b.take_events();
        assert_eq!(stream(&events), contents);
        // The host is told that the first one broke off.
        assert!(matches!(
            events[0],
            Event::Failed {
                reason: FailReason::LinkLost,
                ..
            }
        ));
        assert!(matches!(events.last(), Some(Event::Disconnected { .. })));
    }
}

/// Sessions of on-air version 4, broken and resumed.
mod resuming {
    use fathommodem_phy::{SESSION_VERSION, VERSION};

    use super::{call, data, run_with, stream, Fake};
    use crate::checkpoint::Checkpoint;
    use crate::codec::{LocalDecoder, OverKind, Transmission};
    use crate::crc::crc32;
    use crate::exchange::{Log, Side};
    use crate::record::Records;
    use crate::station::{Event, FailReason, Station, StationConfig, MAX_CHECKPOINTS};
    use crate::{Callsign, LinkError};

    const TOKEN: u64 = 0xFA74_0123_4567_89AB;

    fn station(name: &str, resumable: bool) -> Station {
        Station::new(StationConfig {
            resumable,
            ..StationConfig::new(call(name))
        })
        .unwrap()
    }

    fn pair() -> [Station; 2] {
        [station("N0CALL", true), station("K1AMXT", true)]
    }

    /// Run both stations; `gone` says from which over on nothing is heard.
    fn go(pair: &mut [Station; 2], fake: &mut Fake, gone: usize, limit_ms: u64) -> Run {
        let [a, b] = pair;
        let mut decoder = LocalDecoder::new(20);
        let mut events = [Vec::new(), Vec::new()];
        let mut overs = 0;
        let mut versions = Vec::new();
        let log = run_with(
            a,
            b,
            0,
            limit_ms,
            &mut |side, over: &Transmission| {
                overs += 1;
                versions.extend(over.frames.iter().map(|f| f.header.version));
                if overs > gone {
                    return Vec::new();
                }
                fake.pass(side, over)
            },
            &mut decoder,
            &mut |a, b, _| {
                events[0].extend(a.take_events());
                events[1].extend(b.take_events());
            },
        );
        events[0].extend(a.take_events());
        events[1].extend(b.take_events());
        Run {
            log,
            events,
            versions,
        }
    }

    struct Run {
        log: Log,
        events: [Vec<Event>; 2],
        versions: Vec<u8>,
    }

    impl Run {
        fn failed(&self, side: usize) -> Option<FailReason> {
            self.events[side].iter().find_map(|e| match e {
                Event::Failed { reason, .. } => Some(*reason),
                _ => None,
            })
        }

        fn ended(&self, side: usize) -> bool {
            self.events[side]
                .iter()
                .any(|e| matches!(e, Event::Disconnected { .. }))
        }

        fn resumed(&self, side: usize) -> Option<(u64, u64)> {
            self.events[side].iter().find_map(|e| match e {
                Event::Resumed { sent, received, .. } => Some((*sent, *received)),
                _ => None,
            })
        }

        fn sent(&self, side: Side, kind: OverKind) -> usize {
            let is = |o: &&crate::exchange::Over| o.from == side && o.kind == kind;
            self.log.overs.iter().filter(is).count()
        }
    }

    /// Both programs stop and start again with only what they saved.
    fn restart(old: &[Station; 2]) -> [Station; 2] {
        let mut new = pair();
        for (old, new) in old.iter().zip(&mut new) {
            for kept in old.checkpoints() {
                new.keep(Checkpoint::from_bytes(&kept.to_bytes()).unwrap());
            }
        }
        new
    }

    /// A session with data both ways that breaks part way.
    fn broken(there: &[u8], back: &[u8]) -> ([Station; 2], Run) {
        let mut stations = pair();
        let [a, b] = &mut stations;
        a.connect_resumable(b.config().call, TOKEN).unwrap();
        a.send(there).unwrap();
        // The called station's data goes in once it is up.
        let first = go(&mut stations, &mut Fake::clean(), usize::MAX, 6_000);
        assert!(stations[1].is_connected());
        stations[1].send(back).unwrap();
        let mut run = go(&mut stations, &mut Fake::clean(), 7, 3_600_000);
        for (all, mut early) in run.events.iter_mut().zip(first.events) {
            early.append(all);
            *all = early;
        }
        for (side, station) in stations.iter().enumerate() {
            assert!(run.failed(side).is_some(), "side {side}");
            assert_eq!(station.checkpoints().len(), 1);
        }
        (stations, run)
    }

    fn remote(s: &Station) -> Callsign {
        s.checkpoints()[0].remote
    }

    #[test]
    fn a_broken_session_goes_on_after_both_ends_restart() {
        // Whichever station calls back.
        for caller in 0..2 {
            let (there, back) = (data(60_000), data(9_000));
            let (old, before) = broken(&there, &back);
            let first = stream(&before.events[1]);
            assert!(!first.is_empty() && first.len() < there.len());

            let mut stations = restart(&old);
            let to = remote(&stations[caller]);
            stations[caller].resume(to, TOKEN).unwrap();
            stations[caller].disconnect();
            let after = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);

            // Only what was missing came, and the whole is right.
            let mut whole = first.clone();
            whole.extend(stream(&after.events[1]));
            assert_eq!((whole.len(), crc32(&whole)), (there.len(), crc32(&there)));
            assert_eq!(whole, there);
            let mut whole = stream(&before.events[0]);
            whole.extend(stream(&after.events[0]));
            assert_eq!(whole, back);
            let (sent, received) = after.resumed(0).unwrap();
            assert_eq!(sent as usize, first.len());
            assert_eq!(after.resumed(1), Some((received, sent)));
            for (side, s) in stations.iter().enumerate() {
                assert!(after.ended(side));
                assert!(s.checkpoints().is_empty());
            }
            assert!(after.versions.iter().all(|&v| v == SESSION_VERSION));
        }
    }

    #[test]
    fn it_can_break_again_and_again_on_a_poor_channel() {
        let there = data(40_000);
        let mut stations = pair();
        let to = stations[1].config().call;
        stations[0].connect_resumable(to, TOKEN).unwrap();
        stations[0].send(&there).unwrap();
        stations[0].disconnect();
        let mut fake = Fake::clean();
        fake.loss = [0.15, 0.15];
        fake.snr_db = [14.0, 14.0];
        let mut whole = Vec::new();
        let mut breaks = 0;
        loop {
            let gone = if breaks < 4 { 12 } else { usize::MAX };
            let run = go(&mut stations, &mut fake, gone, 7_200_000);
            whole.extend(stream(&run.events[1]));
            if run.ended(0) && run.ended(1) {
                break;
            }
            breaks += 1;
            assert!(breaks < 10);
            stations = restart(&stations);
            stations[0].resume(to, TOKEN).unwrap();
            stations[0].disconnect();
        }
        assert!(breaks >= 4);
        assert_eq!(whole, there);
    }

    #[test]
    fn a_changed_file_is_refused_at_either_end() {
        // Bytes the called station already has are not those the caller
        // holds now, or the other way round.
        for liar in 0..2 {
            let sizes = [[60_000, 0], [1_000, 60_000]][liar];
            let (old, _) = broken(&data(sizes[0]), &data(sizes[1]));
            let mut stations = restart(&old);
            let peer = 1 - liar;
            let mut changed = stations[liar].checkpoints()[0].clone();
            changed.sent = 0;
            changed.sent_crc = crate::crc::Crc32::new();
            // As long as before, with one byte different at the start.
            let mut contents = data(sizes[liar]);
            contents[0] ^= 1;
            changed.unsent = Vec::new();
            changed.records = Records::default();
            changed.records.push(&contents, 0, &mut changed.unsent);
            let true_received = stations[peer].checkpoints()[0].received;
            assert!(true_received > 0);
            stations[liar].keep(changed);
            let to = remote(&stations[0]);
            stations[0].resume(to, TOKEN).unwrap();
            let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
            assert!(run.events.iter().all(|e| stream(e).is_empty()));
            assert_eq!(run.failed(0), Some(FailReason::CannotResume));
            // Nothing kept is lost by the refusal.
            assert!(stations.iter().all(|s| s.checkpoints().len() == 1));
            if liar == 0 {
                // The caller found out, and told the called station.
                assert_eq!(run.failed(1), Some(FailReason::CannotResume));
            } else {
                // The called station found out before it took the call.
                assert!(run.events[1].is_empty());
            }
        }
    }

    #[test]
    fn a_repeated_resume_request_does_no_harm() {
        let there = data(60_000);
        let (old, before) = broken(&there, &[]);
        let mut stations = restart(&old);
        let to = remote(&stations[0]);
        stations[0].resume(to, TOKEN).unwrap();
        stations[0].disconnect();
        let mut fake = Fake::clean();
        // The called station's first two accepts are lost.
        fake.drop_overs[1] = vec![0, 1];
        let after = go(&mut stations, &mut fake, usize::MAX, 3_600_000);
        assert_eq!(after.sent(Side::A, OverKind::Connect), 3);
        assert_eq!(
            after.events[1]
                .iter()
                .filter(|e| matches!(e, Event::Resumed { .. }))
                .count(),
            1
        );
        let mut whole = stream(&before.events[1]);
        whole.extend(stream(&after.events[1]));
        assert_eq!(whole, there);
    }

    #[test]
    fn a_caller_that_restarts_is_taken_back_while_the_session_is_still_up() {
        let there = data(60_000);
        let mut stations = pair();
        let to = stations[1].config().call;
        stations[0].connect_resumable(to, TOKEN).unwrap();
        stations[0].send(&there).unwrap();
        let first = go(&mut stations, &mut Fake::clean(), usize::MAX, 20_000);
        // Saved while it ran, with a burst under way; the called station has
        // not noticed anything.
        let saved = stations[0].checkpoint().unwrap();
        assert!(stations[1].is_connected());
        stations[0] = station("N0CALL", true);
        stations[0].keep(saved);
        stations[0].resume(to, TOKEN).unwrap();
        stations[0].disconnect();
        let then = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
        let mut whole = stream(&first.events[1]);
        assert!(!whole.is_empty());
        whole.extend(stream(&then.events[1]));
        assert_eq!(whole, there);
        assert!(then.ended(0) && then.ended(1));
    }

    #[test]
    fn a_session_the_other_station_does_not_have_is_refused() {
        let (old, _) = broken(&data(60_000), &[]);
        let mut stations = restart(&old);
        let to = remote(&stations[0]);
        let from = remote(&stations[1]);
        assert!(stations[1].forget(from, TOKEN));
        stations[0].resume(to, TOKEN).unwrap();
        let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
        assert_eq!(run.failed(0), Some(FailReason::CannotResume));
        assert!(run.events[1].is_empty());
        assert_eq!(stations[0].checkpoints().len(), 1);

        // Nor does a third station get anywhere with the token.
        let mut stations = [station("K1ABC", true), restart(&old)[1].clone()];
        let mut stolen = old[0].checkpoints()[0].clone();
        stolen.received = 0;
        stations[0].keep(stolen);
        stations[0].resume(to, TOKEN).unwrap();
        let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
        assert_eq!(run.failed(0), Some(FailReason::CannotResume));
        assert_eq!(stations[1].checkpoints().len(), 1);
    }

    #[test]
    fn data_added_while_calling_back_follows_on_and_survives_no_answer() {
        let there = data(60_000);
        let (old, before) = broken(&there, &[]);
        let mut stations = restart(&old);
        let to = remote(&stations[0]);
        let waiting = stations[0].checkpoints()[0].waiting();
        stations[0].resume(to, TOKEN).unwrap();
        stations[0].send(b"and more").unwrap();
        assert_eq!(stations[0].queued(), waiting + 8);
        let nobody = go(&mut stations, &mut Fake::clean(), 0, 3_600_000);
        assert_eq!(nobody.failed(0), Some(FailReason::NoAnswer));
        assert_eq!(stations[0].checkpoints()[0].waiting(), waiting + 8);
        stations[0].resume(to, TOKEN).unwrap();
        stations[0].disconnect();
        let after = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
        let mut whole = stream(&before.events[1]);
        whole.extend(stream(&after.events[1]));
        assert_eq!(whole, [&there[..], b"and more"].concat());
    }

    #[test]
    fn a_record_that_is_not_allowed_ends_the_session_for_good() {
        let (old, _) = broken(&data(60_000), &[]);
        let mut stations = restart(&old);
        let mut bad = stations[0].checkpoints()[0].clone();
        // From the first record that has not arrived, an empty one.
        let received = stations[1].checkpoints()[0].received;
        let (at, _) = *bad.records.ends().iter().find(|e| e.0 >= received).unwrap();
        bad.unsent.truncate((at - bad.sent) as usize);
        bad.unsent.extend([0, 0]);
        let to = bad.remote;
        stations[0].keep(bad);
        stations[0].resume(to, TOKEN).unwrap();
        let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
        assert_eq!(run.failed(1), Some(FailReason::BadData));
        assert!(stations[1].checkpoints().is_empty());
    }

    #[test]
    fn text_goes_compressed_and_comes_back_whole() {
        let log: Vec<u8> = (0..1_500u32)
            .flat_map(|i| std::format!("K1ABC 20M CW 599 {:04}\n", i * 7).into_bytes())
            .collect();
        let air_ms = |resumable: bool| {
            let mut stations = pair();
            let to = stations[1].config().call;
            if resumable {
                stations[0].connect_resumable(to, TOKEN).unwrap();
            } else {
                stations[0].connect(to).unwrap();
            }
            stations[0].send(&log).unwrap();
            stations[0].disconnect();
            let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
            assert!(stream(&run.events[1]) == log);
            let through = run.events[0].iter().rev().find_map(|e| match e {
                Event::Delivered { bytes, .. } => Some(*bytes),
                _ => None,
            });
            assert_eq!(through, Some(log.len() as u64));
            stations[0].stats().data_air_ms
        };
        assert!(air_ms(true) * 3 < air_ms(false));
    }

    #[test]
    fn version_3_stays_the_default() {
        let mut plain = [station("N0CALL", false), station("K1AMXT", false)];
        let to = plain[1].config().call;
        assert!(!StationConfig::new(to).resumable);
        assert_eq!(
            plain[0].connect_resumable(to, TOKEN),
            Err(LinkError::NoResume)
        );
        assert_eq!(plain[0].resume(to, TOKEN), Err(LinkError::NoResume));

        // A station with version 4 on still calls and answers in version 3.
        for on in [[true, false], [false, true], [true, true]] {
            let mut stations = [station("N0CALL", on[0]), station("K1AMXT", on[1])];
            stations[0].connect(to).unwrap();
            stations[0].send(&data(5_000)).unwrap();
            stations[0].disconnect();
            let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
            assert!(run.ended(0) && run.ended(1));
            assert_eq!(stream(&run.events[1]), data(5_000));
            assert!(run.versions.iter().all(|&v| v == VERSION));
            assert!(stations.iter().all(|s| s.checkpoints().is_empty()));
        }

        // One without it hears nothing in version 4.
        let mut stations = [station("N0CALL", true), station("K1AMXT", false)];
        stations[0].connect_resumable(to, TOKEN).unwrap();
        let run = go(&mut stations, &mut Fake::clean(), usize::MAX, 3_600_000);
        assert_eq!(run.failed(0), Some(FailReason::NoAnswer));
        assert!(run.events[1].is_empty());
    }

    #[test]
    fn only_so_many_broken_sessions_are_kept() {
        let (old, _) = broken(&data(60_000), &[]);
        let mut s = station("N0CALL", true);
        for token in 1..=MAX_CHECKPOINTS as u64 + 2 {
            let mut c = old[0].checkpoints()[0].clone();
            c.token = token;
            s.keep(c.clone());
            s.keep(c);
        }
        let tokens: Vec<u64> = s.checkpoints().iter().map(|c| c.token).collect();
        assert_eq!(tokens, (3..=MAX_CHECKPOINTS as u64 + 2).collect::<Vec<_>>());
        assert_eq!(
            s.connect_resumable(call("K1AMXT"), 0),
            Err(LinkError::BadConfig)
        );
    }
}
