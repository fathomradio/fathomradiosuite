// SPDX-License-Identifier: GPL-2.0-or-later

//! Several stations on one simulated channel.
//!
//! [`SimNet`] stands in for the radio and the air while there is no
//! audio device: each [`Engine`] added to it is a station, and every
//! over one of them sends is modulated by the OFDM PHY, played through
//! a simulated HF channel to each other station, and demodulated by
//! that station's receiver. Each pair of stations has its own channel
//! in each direction, with its own fading and noise.
//!
//! The channel is half-duplex and shared: one station sends at a time,
//! and a station only gets the channel once the last over has ended.
//! When several want it at once, the one that asked first goes first,
//! then the one added first.
//!
//! The clock is the caller's, in milliseconds: [`SimNet::advance`] runs
//! everything due up to a given time. A server ties it to the wall
//! clock; tests step it as fast as they like. The same seed, settings
//! and requests at the same times give the same result every time.

use std::collections::BTreeMap;

use fathommodem_link::CodewordDecoder;
use fathommodem_phy::tx::AUDIO_RMS;
use fathommodem_phy::{Profile, Receiver, RxFrame, AUDIO_RATE};
use fathommodem_rt::link::ParallelDecoder;
use fathommodem_sim::{Channel, ChannelConfig, SimError};

use crate::engine::{Engine, Over};
use crate::modulator::{lane, Modulator};

/// Noise played before and after each over, in audio samples.
const PAD: usize = AUDIO_RATE as usize / 4;

struct Node {
    engine: Engine,
    /// Its receivers, one for each set of carriers heard so far.
    receivers: Vec<(Profile, Receiver)>,
}

/// Frames to hand to a station when an over ends.
struct Delivery {
    at: u64,
    node: usize,
    frames: Vec<RxFrame>,
}

/// One over on the simulated channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverRecord {
    /// Index of the station that sent it.
    pub from: usize,
    /// Start, in milliseconds.
    pub start_ms: u64,
    /// End, in milliseconds.
    pub end_ms: u64,
    /// Frames sent.
    pub frames: usize,
}

/// Stations sharing one simulated channel.
pub struct SimNet {
    nodes: Vec<Node>,
    channel: ChannelConfig,
    seed: u64,
    modulator: Modulator,
    paths: BTreeMap<(usize, usize), Channel>,
    pending: Vec<Delivery>,
    busy_until: u64,
    now: u64,
    decoder: ParallelDecoder,
    log: Vec<OverRecord>,
    audio_samples: u64,
}

/// A seed for stream `n` of `seed`, never zero.
fn stream_seed(seed: u64, n: u64) -> u64 {
    let mut x = seed ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x.max(1)
}

impl SimNet {
    /// An empty network on `channel`, decoding with `decode_workers`
    /// threads (zero for the caller's thread).
    ///
    /// # Errors
    ///
    /// If the channel settings are invalid, or `seed` is zero.
    pub fn new(channel: ChannelConfig, seed: u64, decode_workers: usize) -> Result<Self, SimError> {
        if channel.sample_rate != AUDIO_RATE {
            return Err(SimError::BadSampleRate);
        }
        // Check the settings once, with a throwaway channel.
        Channel::new(&channel, 1.0, seed)?;
        Ok(Self {
            nodes: Vec::new(),
            channel,
            seed,
            modulator: Modulator::default(),
            paths: BTreeMap::new(),
            pending: Vec::new(),
            busy_until: 0,
            now: 0,
            decoder: ParallelDecoder::new(decode_workers, 20),
            log: Vec::new(),
            audio_samples: 0,
        })
    }

    /// Add a station; returns its index.
    pub fn add(&mut self, engine: Engine) -> usize {
        self.nodes.push(Node {
            engine,
            receivers: Vec::new(),
        });
        self.nodes.len() - 1
    }

    /// Stations on the network.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether there are no stations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Station `i`.
    #[must_use]
    pub fn engine(&self, i: usize) -> &Engine {
        &self.nodes[i].engine
    }

    /// Station `i`, to make requests.
    pub fn engine_mut(&mut self, i: usize) -> &mut Engine {
        &mut self.nodes[i].engine
    }

    /// The clock, in milliseconds.
    #[must_use]
    pub fn now(&self) -> u64 {
        self.now
    }

    /// Whether another station than `i` is on the air.
    #[must_use]
    pub fn is_busy(&self, i: usize) -> bool {
        self.now < self.busy_until && self.log.last().is_some_and(|o| o.from != i)
    }

    /// Every over so far.
    #[must_use]
    pub fn log(&self) -> &[OverRecord] {
        &self.log
    }

    /// Audio sent so far, in seconds.
    #[must_use]
    pub fn airtime_s(&self) -> f64 {
        self.audio_samples as f64 / f64::from(AUDIO_RATE)
    }

    /// CPU time of the decoder threads, where the OS reports it.
    #[must_use]
    pub fn decode_worker_time(&self) -> std::time::Duration {
        self.decoder.worker_time().0
    }

    /// The next time anything is due, if anything is.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        let delivery = self.pending.iter().map(|d| d.at).min();
        let wake = self
            .nodes
            .iter()
            .filter_map(|n| n.engine.wake_ms())
            .min()
            .map(|t| t.max(self.busy_until));
        match (delivery, wake) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Run everything due up to `until`, then set the clock to it.
    pub fn advance(&mut self, until: u64) {
        let mut floor = self.now;
        while let Some(next) = self.next_due().map(|t| t.max(floor)) {
            if next > until {
                break;
            }
            self.now = self.now.max(next);
            if self.deliver() {
                continue;
            }
            if self.now < self.busy_until {
                continue;
            }
            if !self.transmit_next() {
                // A timer fired that needed no over.
                floor = self.now + 1;
            }
        }
        self.now = self.now.max(until);
    }

    /// Hand over every delivery that is due. Returns whether there was
    /// one.
    fn deliver(&mut self) -> bool {
        let now = self.now;
        let mut due: Vec<Delivery> = Vec::new();
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].at <= now {
                due.push(self.pending.swap_remove(i));
            } else {
                i += 1;
            }
        }
        due.sort_by_key(|d| (d.at, d.node));
        let any = !due.is_empty();
        for d in due {
            let decoder: &mut dyn CodewordDecoder = &mut self.decoder;
            self.nodes[d.node].engine.receive(&d.frames, d.at, decoder);
        }
        any
    }

    /// Let the station that asked first send. Returns whether one did.
    fn transmit_next(&mut self) -> bool {
        let now = self.now;
        let mut order: Vec<(u64, usize)> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| n.engine.wake_ms().filter(|&t| t <= now).map(|t| (t, i)))
            .collect();
        order.sort_unstable();
        for (_, i) in order {
            if let Some(over) = self.nodes[i].engine.poll(now) {
                self.send(i, &over);
                return true;
            }
        }
        false
    }

    fn send(&mut self, from: usize, over: &Over) {
        let audio = self.modulator.over(&over.frames);
        self.audio_samples += audio.len() as u64;
        let mut profiles: Vec<Profile> = Vec::new();
        for profile in over.frames.iter().map(|f| f.header.profile.profile()) {
            if !profiles.iter().any(|p| p.shares_carriers(&profile)) {
                profiles.push(profile);
            }
        }
        let duration = (audio.len() as u64 * 1000).div_ceil(u64::from(AUDIO_RATE));
        let end = self.now + duration;
        let mut input = vec![0.0f64; PAD];
        input.extend(audio.iter().map(|&x| f64::from(x)));
        input.resize(input.len() + PAD, 0.0);
        let power = f64::from(AUDIO_RMS) * f64::from(AUDIO_RMS);
        let mut rx_audio = Vec::new();
        for to in 0..self.nodes.len() {
            if to == from {
                continue;
            }
            let n = (from * self.nodes.len().max(64) + to) as u64 + 1;
            let seed = stream_seed(self.seed, n);
            let channel = self.paths.entry((from, to)).or_insert_with(|| {
                // A sample clock offset is between two sound cards, so
                // each station hears the other's clock off the other way.
                let mut config = self.channel.clone();
                if from > to {
                    config.clock_ppm = -config.clock_ppm;
                }
                Channel::new(&config, power, seed).expect("checked settings")
            });
            let out = channel.process(&input);
            rx_audio.clear();
            rx_audio.extend(out.iter().map(|&x| x as f32));
            let mut frames = Vec::new();
            // The other receivers would hear nothing they can read.
            let receivers = &mut self.nodes[to].receivers;
            for profile in &profiles {
                let i = lane(receivers, *profile, Receiver::new);
                receivers[i].1.push(&rx_audio, &mut frames);
            }
            if !frames.is_empty() {
                self.pending.push(Delivery {
                    at: end,
                    node: to,
                    frames,
                });
            }
        }
        self.log.push(OverRecord {
            from,
            start_ms: self.now,
            end_ms: end,
            frames: over.frames.len(),
        });
        self.busy_until = end;
    }
}

#[cfg(test)]
mod tests {
    use super::SimNet;
    use crate::engine::{
        Addressee, Engine, EngineConfig, EngineError, FileOptions, HostEvent, LinkState,
        OverContent,
    };
    use crate::transfer::{Direction, Peer, Transfer, TransferKind, TransferState};
    use fathommodem_link::{Callsign, FailReason, OverKind};
    use fathommodem_sim::ChannelConfig;

    const PLAIN: FileOptions = FileOptions {
        compress: false,
        sign: None,
        profile: None,
    };

    fn call(text: &str) -> Callsign {
        Callsign::new(text).unwrap()
    }

    fn net(snr_db: f64, calls: &[&str]) -> SimNet {
        let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
        channel.snr_db = Some(snr_db);
        let mut net = SimNet::new(channel, 3, 0).unwrap();
        for c in calls {
            net.add(Engine::new(EngineConfig::new(call(c))).unwrap());
        }
        net
    }

    /// Run until every station is idle, collecting events per station.
    fn run(net: &mut SimNet, limit_ms: u64) -> Vec<Vec<HostEvent>> {
        let mut events = vec![Vec::new(); net.len()];
        while let Some(t) = net.next_due() {
            assert!(t <= limit_ms, "still busy at {t} ms");
            net.advance(t);
            for (i, e) in events.iter_mut().enumerate() {
                e.extend(net.engine_mut(i).take_events());
            }
        }
        events
    }

    #[test]
    fn a_session_delivers_data_and_both_sides_see_it() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        let data: Vec<u8> = (0..3000u32).map(|i| (i * 7 % 256) as u8).collect();
        net.engine_mut(0)
            .send(call("K1AMXT"), data.clone(), Some(9))
            .unwrap();
        let events = run(&mut net, 600_000);
        assert!(events[0].contains(&HostEvent::State(LinkState::Connecting)));
        assert!(events[0].contains(&HostEvent::Delivered {
            to: call("K1AMXT"),
            bytes: data.len(),
            tag: Some(9)
        }));
        assert!(events[1].contains(&HostEvent::Received {
            from: call("N0CALL"),
            data
        }));
        assert_eq!(net.engine(0).state(), LinkState::Idle);
        assert_eq!(net.engine(1).state(), LinkState::Idle);
    }

    #[test]
    fn a_long_broadcast_keeps_to_the_over_limit() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        let file: Vec<u8> = (0..9000u32).map(|i| (i * i % 251) as u8).collect();
        net.engine_mut(0)
            .broadcast_file("a.bin", &file, PLAIN, None)
            .unwrap();
        let events = run(&mut net, 600_000);
        assert!(events[1]
            .iter()
            .any(|e| matches!(e, HostEvent::File(f) if f.contents == file)));
        let longest = net.log().iter().map(|o| o.end_ms - o.start_ms).max();
        assert!((38_000..=42_000).contains(&longest.unwrap()), "{longest:?}");

        let mut config = EngineConfig::new(call("N0CALL"));
        config.max_over_ms = 1_000;
        let mut engine = Engine::new(config).unwrap();
        assert_eq!(
            engine.broadcast_file("a.bin", &file, PLAIN, None),
            Err(EngineError::OverLimit)
        );
        assert!(engine.is_idle() && engine.take_transfers().is_empty());
    }

    #[test]
    fn files_and_datagrams_cross_on_every_profile_and_sessions_still_work() {
        use fathommodem_phy::ProfileId;
        let mut net = net(12.0, &["N0CALL", "K1AMXT"]);
        let file: Vec<u8> = (0..700u32).map(|i| (i * i % 251) as u8).collect();
        let profiles = [
            ProfileId::Narrow500,
            ProfileId::Wide2800,
            ProfileId::Wide2300,
        ];
        for (i, profile) in profiles.into_iter().enumerate() {
            let options = FileOptions {
                profile: Some(profile),
                ..PLAIN
            };
            let e = net.engine_mut(0);
            e.broadcast_file(&format!("{i}.bin"), &file, options, None)
                .unwrap();
            e.datagram(Addressee::All, i as u8, b"qsy", Some(profile), None)
                .unwrap();
        }
        net.engine_mut(0)
            .send(call("K1AMXT"), b"and a session".to_vec(), None)
            .unwrap();
        let events = run(&mut net, 900_000);
        let files: Vec<&str> = events[1]
            .iter()
            .filter_map(|e| match e {
                HostEvent::File(f) if f.contents == file => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(files, ["0.bin", "1.bin", "2.bin"]);
        let ports: Vec<u8> = events[1]
            .iter()
            .filter_map(|e| match e {
                HostEvent::Datagram { port, .. } => Some(*port),
                _ => None,
            })
            .collect();
        // Each once, though two copies of each went out.
        assert_eq!(ports, [0, 1, 2]);
        assert_eq!(received(&events[1]), b"and a session");
        let longest = net.log().iter().map(|o| o.end_ms - o.start_ms).max();
        assert!(longest.unwrap() <= 42_000, "{longest:?}");
    }

    #[test]
    fn a_station_uses_its_own_profile_unless_asked() {
        use fathommodem_phy::ProfileId;
        let mut config = EngineConfig::new(call("N0CALL"));
        config.broadcast_profile = ProfileId::Narrow500;
        let mut e = Engine::new(config).unwrap();
        e.datagram(Addressee::All, 0, b"a", None, None).unwrap();
        e.broadcast_file("a", b"a", PLAIN, None).unwrap();
        let wide = Some(ProfileId::Wide2800);
        e.datagram(Addressee::All, 0, b"a", wide, None).unwrap();
        let sent: Vec<ProfileId> = (0..3)
            .map(|t| e.poll(t).unwrap().frames[0].header.profile)
            .collect();
        assert_eq!(
            sent,
            [
                ProfileId::Narrow500,
                ProfileId::Narrow500,
                ProfileId::Wide2800
            ]
        );
    }

    fn received(events: &[HostEvent]) -> Vec<u8> {
        events
            .iter()
            .filter_map(|e| match e {
                HostEvent::Received { data, .. } => Some(data.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect()
    }

    #[test]
    fn an_open_session_carries_data_both_ways_until_disconnect() {
        let mut net = net(15.0, &["N0CALL", "K1AMXT"]);
        let ask: Vec<u8> = (0..2000u32).map(|i| (i % 253) as u8).collect();
        let answer: Vec<u8> = (0..3500u32).map(|i| (i * 3 % 256) as u8).collect();
        net.engine_mut(0)
            .connect(call("K1AMXT"), ask.clone(), Some(1))
            .unwrap();
        let mut events: Vec<Vec<HostEvent>> = vec![Vec::new(), Vec::new()];
        let mut answered = false;
        let mut asked_more = false;
        let mut closed = false;
        while let Some(t) = net.next_due() {
            assert!(t <= 1_200_000, "still busy at {t} ms");
            net.advance(t);
            for (i, e) in events.iter_mut().enumerate() {
                e.extend(net.engine_mut(i).take_events());
            }
            // K1AMXT's host answers once the question is in.
            if !answered && received(&events[1]) == ask {
                answered = true;
                net.engine_mut(1).write(&answer, Some(2)).unwrap();
            }
            // N0CALL's host asks again in the same session, through a
            // request that joins it, then hangs up once all is through.
            if answered && !asked_more && received(&events[0]) == answer {
                asked_more = true;
                net.engine_mut(0)
                    .send(call("K1AMXT"), b"and again".to_vec(), Some(3))
                    .unwrap();
                assert_eq!(net.engine(0).queued(), 0);
            }
            let delivered = |tag| {
                events[0]
                    .iter()
                    .any(|e| matches!(e, HostEvent::Delivered { tag: t, .. } if *t == Some(tag)))
            };
            if asked_more && !closed && delivered(3) {
                closed = true;
                net.engine_mut(0).disconnect();
            }
        }
        assert!(closed);
        let mut both = ask.clone();
        both.extend_from_slice(b"and again");
        assert_eq!(received(&events[1]), both);
        assert_eq!(received(&events[0]), answer);
        assert!(events[1].contains(&HostEvent::Delivered {
            to: call("N0CALL"),
            bytes: answer.len(),
            tag: Some(2)
        }));
        assert!(events[0].contains(&HostEvent::Delivered {
            to: call("K1AMXT"),
            bytes: ask.len(),
            tag: Some(1)
        }));
        assert!(events[1].contains(&HostEvent::Turn { sending: true }));
        // One session from start to end.
        let connects = events[0]
            .iter()
            .filter(|e| matches!(e, HostEvent::Connected { .. }))
            .count();
        assert_eq!(connects, 1);
        assert!(events[0].contains(&HostEvent::State(LinkState::Disconnecting)));
        assert_eq!(net.engine(0).state(), LinkState::Idle);
        assert_eq!(net.engine(1).state(), LinkState::Idle);
    }

    #[test]
    fn writing_needs_a_session() {
        let mut net = net(15.0, &["N0CALL", "K1AMXT"]);
        assert_eq!(
            net.engine_mut(0).write(b"x", None),
            Err(crate::engine::EngineError::NotConnected)
        );
    }

    #[test]
    fn datagrams_reach_the_station_they_are_for() {
        let mut net = net(15.0, &["N0CALL", "K1AMXT", "DL1AMXT"]);
        net.engine_mut(0)
            .datagram(
                Addressee::Station(call("K1AMXT")),
                3,
                b"e2e4",
                None,
                Some(1),
            )
            .unwrap();
        net.engine_mut(1)
            .datagram(Addressee::All, 0, b"hello all", None, None)
            .unwrap();
        let events = run(&mut net, 120_000);
        assert!(events[0].contains(&HostEvent::Sent { tag: Some(1) }));
        let got = |i: usize| -> Vec<(Callsign, u8, Vec<u8>)> {
            events[i]
                .iter()
                .filter_map(|e| match e {
                    HostEvent::Datagram {
                        from, port, data, ..
                    } => Some((*from, *port, data.clone())),
                    _ => None,
                })
                .collect()
        };
        // Each arrives once, though each was sent twice.
        assert_eq!(got(1), [(call("N0CALL"), 3, b"e2e4".to_vec())]);
        assert_eq!(got(0), [(call("K1AMXT"), 0, b"hello all".to_vec())]);
        assert_eq!(got(2), [(call("K1AMXT"), 0, b"hello all".to_vec())]);
        assert_eq!(net.engine(2).datagrams_for_others, 1);
        // Only two overs were needed, one per datagram.
        assert_eq!(net.log().len(), 2);
    }

    #[test]
    fn a_station_that_does_not_listen_is_not_reached() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        net.engine_mut(1).set_listen(false);
        net.engine_mut(0)
            .send(call("K1AMXT"), b"anyone?".to_vec(), Some(4))
            .unwrap();
        let events = run(&mut net, 600_000);
        assert!(events[0].contains(&HostEvent::Failed {
            remote: call("K1AMXT"),
            reason: FailReason::NoAnswer,
            tag: Some(4)
        }));
        assert!(events[1].is_empty());
    }

    #[test]
    fn requests_wait_for_the_session_and_go_in_order() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        let e = net.engine_mut(0);
        e.send(call("K1AMXT"), vec![1; 500], Some(1)).unwrap();
        e.broadcast_file("list.txt", b"one two three", PLAIN, Some(2))
            .unwrap();
        assert!(e.broadcast_file("a/x", b"", PLAIN, None).is_err());
        let events = run(&mut net, 600_000);
        let delivered = events[0]
            .iter()
            .position(|e| matches!(e, HostEvent::Delivered { .. }))
            .unwrap();
        let sent = events[0]
            .iter()
            .position(|e| *e == HostEvent::Sent { tag: Some(2) })
            .unwrap();
        assert!(delivered < sent);
        assert!(events[1].iter().any(
            |e| matches!(e, HostEvent::File(f) if f.name == "list.txt" && f.contents == b"one two three")
        ));
    }

    fn bulletin(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
            .collect()
    }

    /// Start a broadcast at station 0 and stop it once station 1 has
    /// heard some of it but not all. Returns station 1's checkpoint.
    fn interrupted_broadcast(net: &mut SimNet, name: &str, contents: &[u8]) -> Vec<u8> {
        net.engine_mut(0)
            .broadcast_file(name, contents, PLAIN, None)
            .unwrap();
        while net.engine(1).broadcast_stats().packets == 0 {
            let t = net.next_due().expect("broadcast under way");
            net.advance(t);
        }
        net.engine_mut(0).abort();
        // Let the over already on the air arrive before stopping.
        let events = run(net, 3_600_000);
        assert!(files(&events[1]).is_empty(), "not finished yet");
        net.engine(1).broadcast_checkpoint()
    }

    /// Station 1 stops and starts again from `checkpoint`.
    fn restart(net: &mut SimNet, checkpoint: &[u8]) {
        let config = *net.engine(1).config();
        *net.engine_mut(1) = Engine::new(config).unwrap();
        net.engine_mut(1).resume_broadcasts(checkpoint).unwrap();
        // Resuming twice, as a confused client might, changes nothing.
        net.engine_mut(1).resume_broadcasts(checkpoint).unwrap();
        assert_eq!(net.engine(1).broadcast_checkpoint(), checkpoint);
    }

    fn files(events: &[HostEvent]) -> Vec<(String, Vec<u8>)> {
        events
            .iter()
            .filter_map(|e| match e {
                HostEvent::File(f) => Some((f.name.clone(), f.contents.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_restarted_receiver_finishes_an_interrupted_broadcast() {
        let mut net = net(15.0, &["N0CALL", "K1AMXT"]);
        let contents = bulletin(20_000, 1);
        let saved = interrupted_broadcast(&mut net, "bulletin.txt", &contents);
        assert!(saved.len() > 13, "the checkpoint holds packets");
        restart(&mut net, &saved);

        net.engine_mut(0)
            .broadcast_file("bulletin.txt", &contents, PLAIN, None)
            .unwrap();
        let events = run(&mut net, 3_600_000);
        assert_eq!(
            files(&events[1]),
            vec![("bulletin.txt".to_owned(), contents)],
            "one file, whole and verified"
        );
        assert_eq!(
            net.engine(1).broadcast_checkpoint(),
            Engine::new(EngineConfig::new(call("K1AMXT")))
                .unwrap()
                .broadcast_checkpoint(),
            "nothing left to resume"
        );
    }

    #[test]
    fn a_changed_file_after_a_restart_is_received_as_sent() {
        let mut net = net(15.0, &["N0CALL", "K1AMXT"]);
        let original = bulletin(20_000, 2);
        let saved = interrupted_broadcast(&mut net, "bulletin.txt", &original);
        restart(&mut net, &saved);

        let mut changed = original.clone();
        changed[10_000] ^= 0x20;
        net.engine_mut(0)
            .broadcast_file("bulletin.txt", &changed, PLAIN, None)
            .unwrap();
        let events = run(&mut net, 3_600_000);
        assert_eq!(
            files(&events[1]),
            vec![("bulletin.txt".to_owned(), changed)],
            "old packets never mix into the changed file"
        );
        assert_eq!(
            net.engine(1).broadcast_checkpoint(),
            saved,
            "the original is still incomplete and still saved"
        );
        let damaged = &saved[..saved.len() - 1];
        assert!(net.engine_mut(1).resume_broadcasts(damaged).is_err());
    }

    fn states(transfers: &[Transfer]) -> Vec<TransferState> {
        transfers.iter().map(|t| t.state).collect()
    }

    /// Reports carry no data: none of the payload's bytes appear as text.
    fn assert_no_content(transfers: &[Transfer]) {
        for t in transfers {
            let json = crate::native::transfer_event(t);
            assert!(
                !json.contains("\"text\"") && !json.contains("\"base64\""),
                "{json}"
            );
            assert!(!json.contains("bulletin"), "no file name: {json}");
        }
    }

    #[test]
    fn a_session_reports_progress_then_delivery() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        net.engine_mut(0)
            .send(call("K1AMXT"), vec![5; 3000], None)
            .unwrap();
        run(&mut net, 600_000);
        let sent = net.engine_mut(0).take_transfers();
        let heard = net.engine_mut(1).take_transfers();
        assert_no_content(&sent);
        assert_no_content(&heard);

        assert!(sent.len() >= 2, "{sent:?}");
        assert!(sent.iter().all(|t| t.id == "s1-tx"
            && t.kind == TransferKind::Session
            && t.direction == Direction::Send
            && t.peer == Peer::Station(Addressee::Station(call("K1AMXT")))
            && t.total == Some(3000)));
        // Queued as soon as it is asked for, before any over goes out.
        assert_eq!(sent[0].state, TransferState::Queued);
        assert_eq!((sent[0].bytes, sent[0].at_ms), (0, 0));
        let last = sent.last().unwrap();
        assert_eq!(last.state, TransferState::Delivered);
        assert_eq!(last.bytes, 3000);
        assert!(sent[1..sent.len() - 1]
            .iter()
            .all(|t| t.state == TransferState::Transmitting));
        assert!(sent.windows(2).all(|w| w[0].bytes <= w[1].bytes));
        assert!(sent.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
        assert!(last.snr_tenth_db.is_some(), "acknowledgements were heard");

        let last = heard.last().unwrap();
        assert!(heard.iter().all(|t| t.id == "s1-rx" && t.total.is_none()));
        assert_eq!(last.state, TransferState::Received);
        assert_eq!(last.bytes, 3000);
        assert_eq!(last.peer, Peer::Station(Addressee::Station(call("N0CALL"))));
        let snr = f64::from(last.snr_tenth_db.unwrap()) / 10.0;
        assert!((10.0..40.0).contains(&snr), "{snr} dB on a 20 dB channel");

        // The next session gets a new ID.
        net.engine_mut(0)
            .send(call("K1AMXT"), vec![6; 10], None)
            .unwrap();
        run(&mut net, 1_200_000);
        let next = net.engine_mut(0).take_transfers();
        assert!(next.iter().all(|t| t.id == "s2-tx"), "{next:?}");
    }

    #[test]
    fn an_unanswered_call_is_interrupted() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        net.engine_mut(1).set_listen(false);
        net.engine_mut(0)
            .send(call("K1AMXT"), b"anyone?".to_vec(), None)
            .unwrap();
        run(&mut net, 600_000);
        let sent = net.engine_mut(0).take_transfers();
        assert_eq!(
            states(&sent),
            vec![TransferState::Queued, TransferState::Interrupted]
        );
        assert!(sent.iter().all(|t| t.id == "s1-tx"));
        assert_eq!((sent[1].bytes, sent[1].total), (0, Some(7)));
        assert!(net.engine_mut(1).take_transfers().is_empty());
    }

    #[test]
    fn a_session_waiting_behind_a_broadcast_keeps_its_queued_id() {
        // The session is asked for while a broadcast is on the air. It is
        // reported queued at once, and keeps that ID through delivery; an
        // incoming session afterwards gets the next number.
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        net.engine_mut(0)
            .broadcast_file("bulletin.txt", &bulletin(2_000, 5), PLAIN, None)
            .unwrap();
        net.engine_mut(0)
            .send(call("K1AMXT"), vec![7; 200], None)
            .unwrap();
        let queued: Vec<Transfer> = net
            .engine_mut(0)
            .take_transfers()
            .into_iter()
            .filter(|t| t.kind == TransferKind::Session)
            .collect();
        assert_eq!(states(&queued), vec![TransferState::Queued]);
        assert_eq!(queued[0].id, "s1-tx");
        assert_eq!(queued[0].total, Some(200));

        run(&mut net, 3_600_000);
        let session: Vec<Transfer> = net
            .engine_mut(0)
            .take_transfers()
            .into_iter()
            .filter(|t| t.kind == TransferKind::Session)
            .collect();
        assert!(session.iter().all(|t| t.id == "s1-tx"), "{session:?}");
        assert_eq!(session.last().unwrap().state, TransferState::Delivered);
        assert!(!session.iter().any(|t| t.state == TransferState::Queued));

        net.engine_mut(1)
            .send(call("N0CALL"), vec![8; 20], None)
            .unwrap();
        run(&mut net, 7_200_000);
        let incoming = net.engine_mut(0).take_transfers();
        assert!(!incoming.is_empty());
        assert!(incoming.iter().all(|t| t.id == "s2-rx"), "{incoming:?}");
    }

    #[test]
    fn a_broadcast_is_sent_by_one_and_verified_by_another_under_one_id() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        let contents = bulletin(5_000, 3);
        net.engine_mut(0)
            .broadcast_file("bulletin.txt", &contents, PLAIN, None)
            .unwrap();
        run(&mut net, 3_600_000);
        let sent = net.engine_mut(0).take_transfers();
        let heard = net.engine_mut(1).take_transfers();
        assert_no_content(&sent);
        assert_no_content(&heard);

        let id = sent[0].id.clone();
        assert!(id.starts_with('b'), "{id}");
        assert_eq!(sent[0].state, TransferState::Queued);
        assert_eq!(sent.last().unwrap().state, TransferState::Sent);
        assert_eq!(sent.last().unwrap().bytes, 5_000);
        assert!(sent.iter().all(|t| t.id == id
            && t.peer == Peer::Station(Addressee::All)
            && t.total == Some(5_000)
            && t.direction == Direction::Send));
        assert!(sent.windows(2).all(|w| w[0].bytes <= w[1].bytes));

        assert_eq!(states(&heard), vec![TransferState::Verified]);
        let got = &heard[0];
        assert_eq!(got.id, id, "the same ID at both ends");
        assert_eq!(got.peer, Peer::Named("N0CALL".into()));
        assert_eq!((got.bytes, got.total), (5_000, Some(5_000)));
        assert!(got.snr_tenth_db.is_some());
    }

    #[test]
    fn an_interrupted_broadcast_keeps_its_id_across_a_restart() {
        let mut net = net(15.0, &["N0CALL", "K1AMXT"]);
        let contents = bulletin(20_000, 4);
        let saved = interrupted_broadcast(&mut net, "bulletin.txt", &contents);
        let sent = net.engine_mut(0).take_transfers();
        let stopped = sent.last().unwrap();
        assert_eq!(stopped.state, TransferState::Interrupted);
        assert!(stopped.bytes > 0 && stopped.bytes < 20_000, "{stopped:?}");
        assert!(
            net.engine_mut(1).take_transfers().is_empty(),
            "nothing verified yet"
        );

        restart(&mut net, &saved);
        net.engine_mut(0)
            .broadcast_file("bulletin.txt", &contents, PLAIN, None)
            .unwrap();
        run(&mut net, 3_600_000);
        let heard = net.engine_mut(1).take_transfers();
        assert_eq!(states(&heard), vec![TransferState::Verified]);
        assert_eq!(heard[0].id, stopped.id);
    }

    #[test]
    fn a_dropped_session_or_broadcast_ends_with_the_callsign() {
        for broadcast in [false, true] {
            let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
            let data = bulletin(30_000, 3);
            if broadcast {
                net.engine_mut(0)
                    .broadcast_file("a.txt", &data, PLAIN, None)
                    .unwrap();
            } else {
                net.engine_mut(0).send(call("K1AMXT"), data, None).unwrap();
            }
            net.advance(60_000);
            net.engine_mut(0).abort();
            assert!(!net.engine(0).is_idle(), "broadcast {broadcast}");
            let now = net.now() + 60_000;
            let over = net.engine_mut(0).poll(now).expect("one more over");
            assert_eq!(over.content, OverContent::Session(OverKind::Identify));
            assert!(over.identifies);
            assert!(net.engine(0).is_idle());
        }
    }

    #[test]
    fn data_sent_right_after_an_abort_arrives() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        let first = vec![1; 30_000];
        net.engine_mut(0).send(call("K1AMXT"), first, None).unwrap();
        net.advance(25_000);
        let heard = net.engine_mut(1).take_events();
        assert!(heard
            .iter()
            .any(|e| matches!(e, HostEvent::Received { .. })));
        // The other station still thinks the first session is up.
        net.engine_mut(0).abort();
        let second = bulletin(4_000, 9);
        net.engine_mut(0)
            .send(call("K1AMXT"), second.clone(), None)
            .unwrap();
        let events = run(&mut net, 3_600_000);
        let mut got: Vec<u8> = Vec::new();
        for event in &events[1] {
            match event {
                HostEvent::Connected { .. } => got.clear(),
                HostEvent::Received { data, .. } => got.extend(data),
                _ => {}
            }
        }
        assert!(got == second, "{} bytes arrived", got.len());
    }

    #[test]
    fn reports_wait_for_the_host_up_to_a_limit() {
        let mut net = net(20.0, &["N0CALL", "K1AMXT"]);
        let e = net.engine_mut(0);
        for i in 0..crate::engine::MAX_PENDING_TRANSFERS + 5 {
            e.broadcast_file("x.bin", &[i as u8; 4], PLAIN, None)
                .unwrap();
        }
        let queued = e.take_transfers();
        assert_eq!(queued.len(), crate::engine::MAX_PENDING_TRANSFERS);
        assert!(e.take_transfers().is_empty());
    }

    #[test]
    fn the_same_run_twice_gives_the_same_log() {
        let once = || {
            let mut net = net(12.0, &["N0CALL", "K1AMXT"]);
            net.engine_mut(0)
                .send(call("K1AMXT"), vec![7; 2000], None)
                .unwrap();
            run(&mut net, 600_000);
            net.log().to_vec()
        };
        assert_eq!(once(), once());
    }
}
