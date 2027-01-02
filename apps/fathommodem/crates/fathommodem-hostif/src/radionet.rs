// SPDX-License-Identifier: GPL-2.0-or-later

//! One station on a real radio.
//!
//! [`RadioNet`] is the [`Air`] for a station with a sound card and
//! push-to-talk, through a [`RadioIo`]. It runs in real time: the clock
//! is the server's wall clock in milliseconds. Each over the engine
//! sends is modulated and handed to the radio's transmit thread, which
//! keys, plays and unkeys. Each over heard is handed to the engine once
//! it has ended.
//!
//! The channel is shared with other stations, so the engine only sends
//! while nothing is being received, and never while no audio arrives at
//! all. It starts nothing new while another kind of signal is on the
//! frequency, but a session that is under way goes on. While the radio is
//! sending, the engine waits for it to finish.

use fathommodem_link::CodewordDecoder;
use fathommodem_phy::AUDIO_RATE;
use fathommodem_rt::link::ParallelDecoder;
use fathommodem_rt::radio::{AudioLevel, RadioEvent, RadioIo, RadioReport};
use fathommodem_rt::OverrunEvent;

use crate::air::{Air, Waker};
use crate::engine::{Engine, LinkState, OverContent};
use crate::modulator::Modulator;

/// How soon to look again when the engine wants to send but the channel
/// is busy, in milliseconds.
const BUSY_RETRY_MS: u64 = 100;
/// How long something waits for audio before the log says so, in
/// milliseconds.
const DEAF_TOLD_MS: u64 = 1_000;
/// How soon to look again when a timer fired that needed no over, in
/// milliseconds.
const IDLE_RETRY_MS: u64 = 20;

/// A station on a radio.
pub struct RadioNet {
    engine: Engine,
    io: Option<RadioIo>,
    modulator: Modulator,
    decoder: ParallelDecoder,
    now: u64,
    /// When to look again if the engine is due but could not send.
    retry_at: Option<u64>,
    /// Since when something waits because no audio arrives, and whether the
    /// log says so.
    deaf: Option<(u64, bool)>,
    /// Audio sample up to which the receiver has to have looked before the
    /// engine sends.
    clear_from: Option<u64>,
    /// Start something new even while others are on the frequency.
    over_others: bool,
    /// The log says that something waits for others.
    waiting: bool,
    log: Vec<(bool, String)>,
}

impl RadioNet {
    /// `engine` on `io`, decoding with `decode_workers` threads (zero for
    /// the modem thread).
    #[must_use]
    pub fn new(engine: Engine, io: RadioIo, decode_workers: usize) -> Self {
        Self {
            engine,
            io: Some(io),
            modulator: Modulator::default(),
            decoder: ParallelDecoder::new(decode_workers, 20),
            now: 0,
            retry_at: None,
            deaf: None,
            clear_from: None,
            over_others: false,
            waiting: false,
            log: Vec::new(),
        }
    }

    /// Start sending even while another kind of signal is on the
    /// frequency.
    pub fn send_over_others(&mut self, yes: bool) {
        self.over_others = yes;
    }

    /// Whether others on the frequency keep the engine from sending now.
    fn must_wait(&self) -> bool {
        let under_way = matches!(
            self.engine.state(),
            LinkState::Connected | LinkState::Disconnecting
        );
        !self.over_others && !under_way && self.io().is_active()
    }

    fn io(&self) -> &RadioIo {
        self.io.as_ref().expect("radio running")
    }

    /// Stop the radio, unkeyed, and report on it.
    #[must_use]
    pub fn stop(mut self) -> RadioReport {
        self.io.take().expect("radio running").stop()
    }

    fn note(&mut self, important: bool, line: String) {
        self.log.push((important, line));
    }

    fn events(&mut self) {
        for e in self.io().take_events() {
            let line = match e {
                RadioEvent::Overrun(OverrunEvent::Started { item }) => {
                    format!("capture overrun from block {item}: audio held, none lost")
                }
                RadioEvent::Overrun(OverrunEvent::Ended {
                    held,
                    peak,
                    duration,
                }) => format!(
                    "capture overrun over: {held} blocks held (at most {peak}) for {} ms",
                    duration.as_millis()
                ),
                RadioEvent::CaptureLost(e) => format!("audio input: {e}"),
                RadioEvent::CaptureFailed(e) => format!("receiving stopped: {e}"),
                RadioEvent::TxFailed(e) => format!("transmit failed, radio unkeyed: {e}"),
                RadioEvent::Watchdog => {
                    "transmission ran past the PTT limit and was cut off".to_string()
                }
            };
            self.note(true, line);
        }
    }

    fn receive(&mut self) {
        while let Some(heard) = self.io().try_heard() {
            let snr = heard.frames.iter().map(|f| f.snr_db).sum::<f32>()
                / heard.frames.len().max(1) as f32;
            let line = format!(
                "heard {} frame(s), SNR {snr:.1} dB, offset {:.1} Hz",
                heard.frames.len(),
                heard.frames.first().map_or(0.0, |f| f.offset_hz)
            );
            self.note(false, line);
            let decoder: &mut dyn CodewordDecoder = &mut self.decoder;
            self.engine.receive(&heard.frames, self.now, decoder);
        }
    }

    fn transmit(&mut self) {
        let Some(wake) = self.engine.wake_ms() else {
            return;
        };
        if wake > self.now || self.io().is_sending() {
            return;
        }
        let deaf = self.io().is_deaf();
        if deaf {
            let (since, told) = *self.deaf.get_or_insert((self.now, false));
            // The first audio of a run takes a moment.
            if !told && self.now >= since + DEAF_TOLD_MS {
                self.deaf = Some((since, true));
                let line = "not sending: no audio arrives, so the channel may be in use";
                self.note(true, line.into());
            }
        } else if let Some((_, true)) = self.deaf.take() {
            self.note(true, "audio arrives again".into());
        }
        // Something that may be a preamble is waited for, but only what came
        // before the wish to send: noise brings the next one at once.
        let clear = !deaf && !self.io().is_receiving() && {
            let received = self.io().received();
            self.io().looked_at() >= *self.clear_from.get_or_insert(received)
        };
        if !clear {
            if deaf || self.io().is_receiving() {
                self.clear_from = None;
            }
            self.retry_at = Some(self.now + BUSY_RETRY_MS);
            return;
        }
        if self.must_wait() {
            if !std::mem::replace(&mut self.waiting, true) {
                let line = "not sending yet: another signal is on the frequency";
                self.note(true, line.into());
            }
            self.retry_at = Some(self.now + BUSY_RETRY_MS);
            return;
        }
        if std::mem::take(&mut self.waiting) {
            self.note(true, "the frequency is free".into());
        }
        self.clear_from = None;
        let Some(over) = self.engine.poll(self.now) else {
            self.retry_at = Some(self.now + IDLE_RETRY_MS);
            return;
        };
        let audio = self.modulator.over(&over.frames);
        let what = match over.content {
            OverContent::Session(kind) => format!("{kind:?}")
                .split([' ', '{'])
                .next()
                .unwrap_or_default()
                .to_lowercase(),
            OverContent::Broadcast => "broadcast".to_string(),
        };
        let line = format!(
            "sending {} frame(s), {what}, {:.1} s",
            over.frames.len(),
            audio.len() as f64 / f64::from(AUDIO_RATE)
        );
        self.note(false, line);
        if let Err(e) = self.io().transmit(audio) {
            self.note(true, format!("could not send an over: {e}"));
        }
    }
}

impl Air for RadioNet {
    fn len(&self) -> usize {
        1
    }

    fn engine(&self, i: usize) -> &Engine {
        assert_eq!(i, 0, "a radio has one station");
        &self.engine
    }

    fn engine_mut(&mut self, i: usize) -> &mut Engine {
        assert_eq!(i, 0, "a radio has one station");
        &mut self.engine
    }

    fn next_due(&self) -> Option<u64> {
        if self.io().is_sending() {
            // The transmit thread wakes the modem thread when it is done.
            return None;
        }
        let wake = self.engine.wake_ms()?;
        if wake > self.now {
            return Some(wake);
        }
        Some(self.retry_at.unwrap_or(self.now + IDLE_RETRY_MS))
    }

    fn advance(&mut self, until: u64) {
        self.now = self.now.max(until);
        self.retry_at = None;
        self.events();
        self.receive();
        self.transmit();
    }

    fn is_busy(&self, _i: usize) -> bool {
        self.io().is_receiving() || self.io().is_active()
    }

    fn take_level(&mut self, _i: usize) -> Option<AudioLevel> {
        self.io().take_level()
    }

    fn set_waker(&mut self, waker: Waker) {
        self.io().set_waker(waker);
    }

    fn take_log(&mut self) -> Vec<(bool, String)> {
        std::mem::take(&mut self.log)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use fathommodem_audio::fake::{cable, Recorder, Silence};
    use fathommodem_link::Callsign;
    use fathommodem_rig::ptt::{FakePtt, PttSwitch};
    use fathommodem_rt::radio::RadioConfig;

    use super::*;
    use crate::engine::{Addressee, EngineConfig, HostEvent};

    fn call(text: &str) -> Callsign {
        Callsign::new(text).unwrap()
    }

    /// Two stations joined by audio cables both ways, as two radios on
    /// one frequency.
    fn pair() -> ([RadioNet; 2], [FakePtt; 2]) {
        pair_in(0.0)
    }

    /// An input with the noise of a shortwave band, weaker towards the
    /// treble.
    struct Band<C> {
        input: C,
        height: f32,
        state: u64,
        low: [f32; 2],
    }

    impl<C: fathommodem_audio::Capture> fathommodem_audio::Capture for Band<C> {
        fn rate(&self) -> u32 {
            self.input.rate()
        }

        fn read(&mut self, out: &mut [f32]) -> std::io::Result<usize> {
            let n = self.input.read(out)?;
            for x in &mut out[..n] {
                self.state ^= self.state << 13;
                self.state ^= self.state >> 7;
                self.state ^= self.state << 17;
                let draw = (self.state >> 40) as f32 / (1u64 << 24) as f32 - 0.5;
                self.low[0] += 0.08 * (draw - self.low[0]);
                self.low[1] += 0.08 * (self.low[0] - self.low[1]);
                *x += self.height * self.low[1];
            }
            Ok(n)
        }
    }

    /// [`pair`], each hearing band noise of this height.
    fn pair_in(height: f32) -> ([RadioNet; 2], [FakePtt; 2]) {
        let rate = 48_000;
        let latency = Duration::from_millis(60);
        let (a_out, b_in) = cable(rate, latency, 11);
        let (b_out, a_in) = cable(rate, latency, 12);
        let mut nets = Vec::new();
        let mut ptts = Vec::new();
        for (c, (input, output)) in ["N0CALL", "K1AMXT"]
            .into_iter()
            .zip([(a_in, a_out), (b_in, b_out)])
        {
            let ptt = FakePtt::new();
            let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(30)).unwrap();
            let mut radio = RadioConfig::new(
                Box::new(Band {
                    input,
                    height,
                    state: 77 + nets.len() as u64,
                    low: [0.0; 2],
                }),
                Box::new(output),
                switch,
            );
            radio.ptt_lead = Duration::from_millis(40);
            let io = RadioIo::start(radio).unwrap();
            let mut config = EngineConfig::new(call(c));
            config.station.turnaround_ms = 600;
            nets.push(RadioNet::new(Engine::new(config).unwrap(), io, 0));
            ptts.push(ptt);
        }
        let b = nets.pop().unwrap();
        let a = nets.pop().unwrap();
        let pb = ptts.pop().unwrap();
        let pa = ptts.pop().unwrap();
        ([a, b], [pa, pb])
    }

    /// Run both stations on the wall clock until `done` or `limit`.
    fn run(
        nets: &mut [RadioNet; 2],
        limit: Duration,
        mut done: impl FnMut(&[Vec<HostEvent>; 2]) -> bool,
    ) -> [Vec<HostEvent>; 2] {
        let start = Instant::now();
        let mut events = [Vec::new(), Vec::new()];
        while start.elapsed() < limit {
            let now = start.elapsed().as_millis() as u64;
            for (net, e) in nets.iter_mut().zip(events.iter_mut()) {
                net.advance(now);
                e.extend(net.engine_mut(0).take_events());
                for (_, line) in net.take_log() {
                    eprintln!("{}: {line}", net.engine(0).call().as_str());
                }
            }
            if done(&events) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        events
    }

    #[test]
    fn a_datagram_crosses_from_one_radio_to_another() {
        let ([mut a, b], [pa, pb]) = pair();
        a.engine_mut(0)
            .datagram(
                Addressee::Station(call("K1AMXT")),
                0,
                b"e2e4",
                None,
                Some(5),
            )
            .unwrap();
        let mut nets = [a, b];
        let events = run(&mut nets, Duration::from_secs(15), |e| {
            e[1].iter().any(|x| matches!(x, HostEvent::Datagram { .. }))
        });
        assert!(events[0].contains(&HostEvent::Sent { tag: Some(5) }));
        let got: Vec<_> = events[1]
            .iter()
            .filter_map(|e| match e {
                HostEvent::Datagram { from, data, .. } => Some((*from, data.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(got, [(call("N0CALL"), b"e2e4".to_vec())]);
        // Only the sender keyed, and it is unkeyed now.
        assert!(pa.log().iter().any(|e| e.0));
        assert!(!pa.is_keyed());
        assert!(pb.log().iter().all(|e| !e.0));
        let [a, b] = nets;
        let report = a.stop();
        assert_eq!(report.overs_sent, 1);
        let report = b.stop();
        assert_eq!(report.rx.overruns.held, 0);
    }

    /// An input that is quiet until it is opened, like a receive stream.
    struct Quiet(Arc<AtomicBool>, Silence);

    impl fathommodem_audio::Capture for Quiet {
        fn rate(&self) -> u32 {
            self.1.rate()
        }

        fn read(&mut self, out: &mut [f32]) -> std::io::Result<usize> {
            if self.0.load(Ordering::SeqCst) {
                return self.1.read(out);
            }
            std::thread::sleep(Duration::from_millis(20));
            Ok(0)
        }
    }

    #[test]
    fn nothing_is_sent_while_no_audio_arrives() {
        let open = Arc::new(AtomicBool::new(false));
        let ptt = FakePtt::new();
        let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(30)).unwrap();
        let input = Quiet(Arc::clone(&open), Silence::new(8_000, 9));
        let output = Recorder::new(8_000);
        let radio = RadioConfig::new(Box::new(input), Box::new(output), switch);
        let io = RadioIo::start(radio).unwrap();
        let engine = Engine::new(EngineConfig::new(call("N0CALL"))).unwrap();
        let mut net = RadioNet::new(engine, io, 0);
        net.engine_mut(0)
            .datagram(Addressee::All, 0, b"cq", None, None)
            .unwrap();
        let start = Instant::now();
        let mut said = Vec::new();
        let mut until = |net: &mut RadioNet, ms: u64, done: &dyn Fn() -> bool| {
            while (start.elapsed().as_millis() as u64) < ms && !done() {
                net.advance(start.elapsed().as_millis() as u64);
                said.extend(net.take_log().into_iter().map(|(_, line)| line));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        until(&mut net, 3_000, &|| false);
        assert!(ptt.log().iter().all(|e| !e.0), "keyed while deaf");
        open.store(true, Ordering::SeqCst);
        until(&mut net, 10_000, &|| ptt.log().iter().any(|e| e.0));
        assert!(ptt.log().iter().any(|e| e.0), "sent once it hears");
        let told = said.iter().filter(|l| l.starts_with("not sending")).count();
        assert_eq!(told, 1, "{said:?}");
        let _ = net.stop();
        assert!(!ptt.is_keyed());
    }

    /// Noise with somebody else's carrier in it while the flag is up.
    struct Shared(Arc<AtomicBool>, Silence, usize);

    impl fathommodem_audio::Capture for Shared {
        fn rate(&self) -> u32 {
            self.1.rate()
        }

        fn read(&mut self, out: &mut [f32]) -> std::io::Result<usize> {
            let n = self.1.read(out)?;
            for x in &mut out[..n] {
                // Something like noise, and a tone of 1000 Hz at 8000 a second.
                self.2 += 1;
                let spread = (self.2 * self.2 % 8_191 * 7_919 % 8_191) as f32 / 8_191.0;
                *x += 0.02 * (spread - 0.5);
                if self.0.load(Ordering::SeqCst) {
                    *x += 0.1 * (self.2 as f32 * core::f32::consts::FRAC_PI_4).sin();
                }
            }
            Ok(n)
        }
    }

    #[test]
    fn nothing_new_is_sent_over_another_signal() {
        for over_others in [false, true] {
            let others = Arc::new(AtomicBool::new(true));
            let ptt = FakePtt::new();
            let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(30)).unwrap();
            let input = Shared(Arc::clone(&others), Silence::new(8_000, 9), 0);
            let radio = RadioConfig::new(Box::new(input), Box::new(Recorder::new(8_000)), switch);
            let io = RadioIo::start(radio).unwrap();
            let engine = Engine::new(EngineConfig::new(call("N0CALL"))).unwrap();
            let mut net = RadioNet::new(engine, io, 0);
            net.send_over_others(over_others);
            let start = Instant::now();
            let until = |net: &mut RadioNet, ms: u64, done: &dyn Fn(&RadioNet) -> bool| {
                let limit = start.elapsed() + Duration::from_millis(ms);
                while start.elapsed() < limit && !done(net) {
                    net.advance(start.elapsed().as_millis() as u64);
                    std::thread::sleep(Duration::from_millis(10));
                }
            };
            until(&mut net, 10_000, &|net| net.is_busy(0));
            assert!(net.is_busy(0), "the signal is noticed");
            net.engine_mut(0)
                .datagram(Addressee::All, 0, b"cq", None, None)
                .unwrap();
            let keyed = |_: &RadioNet| ptt.log().iter().any(|e| e.0);
            until(&mut net, 6_000, &keyed);
            assert_eq!(keyed(&net), over_others);
            others.store(false, Ordering::SeqCst);
            until(&mut net, 15_000, &keyed);
            assert!(keyed(&net), "sent once the frequency is free");
            let _ = net.stop();
            assert!(!ptt.is_keyed());
        }
    }

    #[test]
    fn datagrams_cross_between_radios_on_the_other_profiles() {
        use fathommodem_phy::ProfileId;
        let ([mut a, b], [pa, _]) = pair();
        for (port, profile) in [(1, ProfileId::Narrow500), (2, ProfileId::Wide2800)] {
            a.engine_mut(0)
                .datagram(Addressee::All, port, b"cq", Some(profile), None)
                .unwrap();
        }
        let mut nets = [a, b];
        let ports = |e: &[HostEvent]| -> Vec<u8> {
            e.iter()
                .filter_map(|x| match x {
                    HostEvent::Datagram { port, .. } => Some(*port),
                    _ => None,
                })
                .collect()
        };
        let events = run(&mut nets, Duration::from_secs(60), |e| {
            ports(&e[1]).len() == 2
        });
        assert_eq!(ports(&events[1]), [1, 2]);
        let [a, b] = nets;
        assert_eq!(a.stop().watchdog_trips + b.stop().watchdog_trips, 0);
        assert!(!pa.is_keyed());
    }

    #[test]
    fn a_session_runs_between_two_radios() {
        session(pair());
    }

    #[test]
    fn a_session_runs_in_band_noise() {
        session(pair_in(1.2));
    }

    fn session(([mut a, b], [pa, pb]): ([RadioNet; 2], [FakePtt; 2])) {
        let data: Vec<u8> = (0..600u32).map(|i| (i * 7 % 256) as u8).collect();
        a.engine_mut(0)
            .send(call("K1AMXT"), data.clone(), Some(1))
            .unwrap();
        let mut nets = [a, b];
        let events = run(&mut nets, Duration::from_secs(90), |e| {
            e[0].iter()
                .any(|x| matches!(x, HostEvent::Delivered { .. } | HostEvent::Failed { .. }))
                && nets_idle(e)
        });
        assert!(
            events[0].contains(&HostEvent::Delivered {
                to: call("K1AMXT"),
                bytes: data.len(),
                tag: Some(1)
            }),
            "{:?}",
            events[0]
        );
        assert!(events[1].contains(&HostEvent::Received {
            from: call("N0CALL"),
            data
        }));
        // Both keyed, neither is keyed now.
        assert!(pa.log().iter().any(|e| e.0) && pb.log().iter().any(|e| e.0));
        let [a, b] = nets;
        let (ra, rb) = (a.stop(), b.stop());
        assert!(!pa.is_keyed() && !pb.is_keyed());
        assert_eq!(ra.watchdog_trips + rb.watchdog_trips, 0);
    }

    fn nets_idle(e: &[Vec<HostEvent>; 2]) -> bool {
        use crate::engine::LinkState;
        e.iter().all(|v| {
            v.iter().rev().find_map(|x| match x {
                HostEvent::State(s) => Some(*s),
                _ => None,
            }) == Some(LinkState::Idle)
        })
    }
}
