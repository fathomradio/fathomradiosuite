// SPDX-License-Identifier: GPL-2.0-or-later

//! Packets back into one run of samples.
//!
//! The run follows the sender's clock: each sample comes out once, in the
//! sender's order, and a missing packet becomes silence of the same length.
//! So a picture sent by radio keeps its shape and a decoder its timing,
//! whatever the two clocks do. How far they differ is measured and shown.
//!
//! A packet that is next goes out at once. Only when one is missing do the
//! ones behind it wait for it, for a time that follows the jitter of RFC 3550
//! section 6.4.1 and grows when a packet still came after it.
//!
//! Some senders count their packets and give no time. There a missing packet
//! is taken to be as long as the others were.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// Shortest and longest wait for a missing packet.
pub const WAIT: (Duration, Duration) = (Duration::from_millis(20), Duration::from_millis(250));
/// More missing time than this is a new start and no silence.
pub const MOST_SILENCE: Duration = Duration::from_secs(2);
/// A sender this long quiet gives its place to another.
const QUIET: Duration = Duration::from_secs(2);
/// From RFC 3550 appendix A.1: a sequence number further off is a new start.
const MAX_AHEAD: i64 = 3_000;
const MAX_BEHIND: i64 = 100;
/// Most packets that wait at once.
const MAX_WAITING: usize = 512;
/// Most new senders that are tried at once.
const MAX_CANDIDATES: usize = 8;
/// Clocks are compared by the quickest packet of each of these.
const WINDOW: Duration = Duration::from_secs(10);
/// Shorter than this, network delay hides the difference of two clocks.
const DRIFT_AFTER: Duration = Duration::from_secs(60);

/// What comes out, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    /// It does not continue what was before.
    Start,
    Audio(Vec<f32>),
    /// This many samples never came, or the sender left them out as silent.
    Silence(usize),
}

/// Counts since the start, for display.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Counts {
    pub packets: u64,
    /// Never came, or too late.
    pub lost: u64,
    /// Came after the wait was over.
    pub late: u64,
    pub twice: u64,
    /// Of another sender while one was heard.
    pub others: u64,
    /// Samples of silence put in.
    pub silent: u64,
    pub starts: u64,
    pub jitter: Duration,
    pub wait: Duration,
    /// How much faster the sender's sample clock runs than this computer's
    /// clock, in parts per million, once it was heard for a minute.
    pub drift_ppm: Option<f64>,
    /// The sender's samples a second by this computer's clock, once it was
    /// heard for five seconds.
    pub measured_rate: Option<f64>,
}

struct Held {
    timestamp: u32,
    /// Without timestamps: it came after a long pause.
    paused: bool,
    samples: Vec<f32>,
    at: Instant,
}

/// A sender that is not yet believed: two packets in a row are asked for.
struct Candidate {
    ssrc: u32,
    sequence: u16,
    first: Held,
}

struct Source {
    ssrc: u32,
    /// The next sequence number, counted on past 16 bits.
    next: i64,
    next_timestamp: u32,
    waiting: BTreeMap<i64, Held>,
    /// Given up on, with the time the gap was seen.
    given_up: VecDeque<(i64, Instant)>,
    heard: Instant,
    clock: Clock,
    /// Without timestamps: the highest number so far, the time after it and
    /// the usual length of a packet, both in samples.
    newest: i64,
    end: u32,
    usual: f64,
}

/// Arrival times against timestamps.
struct Clock {
    start: Instant,
    last_timestamp: u32,
    /// Samples since `start` by the sender's clock.
    samples: i64,
    /// Seconds since `start` when the last packet came.
    at: f64,
    /// Seconds a packet took, plus a constant nobody knows.
    transit: f64,
    first: Option<(f64, f64)>,
    window: (f64, f64),
    window_ends: f64,
    drift: Option<f64>,
}

impl Clock {
    fn new(timestamp: u32, now: Instant) -> Self {
        Self {
            start: now,
            last_timestamp: timestamp,
            samples: 0,
            at: 0.0,
            transit: 0.0,
            first: None,
            window: (0.0, 0.0),
            window_ends: WINDOW.as_secs_f64(),
            drift: None,
        }
    }

    fn rate(&self) -> Option<f64> {
        (self.at >= 5.0).then_some(self.samples as f64 / self.at)
    }

    /// The change of the transit time since the packet before, in seconds.
    fn observe(&mut self, timestamp: u32, now: Instant, rate: f64) -> f64 {
        self.samples += i64::from(timestamp.wrapping_sub(self.last_timestamp) as i32);
        self.last_timestamp = timestamp;
        let at = now.duration_since(self.start).as_secs_f64();
        self.at = at;
        let transit = at - self.samples as f64 / rate;
        let change = transit - self.transit;
        self.transit = transit;
        if at >= self.window_ends {
            let first = *self.first.get_or_insert(self.window);
            let over = self.window.1 - first.1;
            if over >= DRIFT_AFTER.as_secs_f64() - WINDOW.as_secs_f64() {
                self.drift = Some(-(self.window.0 - first.0) / over * 1e6);
            }
            self.window = (transit, at);
            self.window_ends = at + WINDOW.as_secs_f64();
        } else if transit < self.window.0 {
            self.window = (transit, at);
        }
        change
    }
}

/// Puts the packets of one sender in order.
pub struct Assembler {
    rate: u32,
    /// The packets carry timestamps.
    timed: bool,
    source: Option<Source>,
    /// One for each sender that is new.
    candidates: Vec<Candidate>,
    /// Seconds.
    jitter: f64,
    /// Seconds a late packet would have needed. Fades.
    needed: f64,
    counts: Counts,
}

impl Assembler {
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            timed: true,
            source: None,
            candidates: Vec::new(),
            jitter: 0.0,
            needed: 0.0,
            counts: Counts::default(),
        }
    }

    /// For packets that are counted and have no timestamps.
    #[must_use]
    pub fn counting(rate: u32) -> Self {
        Self {
            timed: false,
            ..Self::new(rate)
        }
    }

    #[must_use]
    pub fn counts(&self) -> Counts {
        Counts {
            jitter: Duration::from_secs_f64(self.jitter),
            wait: self.wait(),
            drift_ppm: self.source.as_ref().and_then(|s| s.clock.drift),
            measured_rate: self.source.as_ref().and_then(|s| s.clock.rate()),
            ..self.counts
        }
    }

    /// How long a missing packet is waited for now.
    #[must_use]
    pub fn wait(&self) -> Duration {
        Duration::from_secs_f64((4.0 * self.jitter).max(self.needed).min(1.0)).clamp(WAIT.0, WAIT.1)
    }

    /// When [`Assembler::poll`] has something to do, if no packet comes.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        let source = self.source.as_ref()?;
        let since = source.waiting.values().map(|held| held.at).min()?;
        Some(since + self.wait())
    }

    /// Take one packet's samples, of one channel. `samples` is never empty.
    /// `timestamp` is not used when the packets are only counted.
    pub fn push(
        &mut self,
        ssrc: u32,
        sequence: u16,
        timestamp: u32,
        samples: Vec<f32>,
        now: Instant,
        out: &mut Vec<Piece>,
    ) {
        self.counts.packets += 1;
        let held = Held {
            timestamp,
            paused: false,
            samples,
            at: now,
        };
        let number = match &self.source {
            Some(source) if source.ssrc == ssrc => {
                let off = i64::from(sequence.wrapping_sub(source.next as u16) as i16);
                (-MAX_BEHIND..=MAX_AHEAD)
                    .contains(&off)
                    .then_some(source.next + off)
            }
            Some(source) if now.duration_since(source.heard) < QUIET => {
                self.counts.others += 1;
                return;
            }
            _ => None,
        };
        match number {
            Some(number) => {
                self.candidates.clear();
                self.take(number, held);
            }
            None => self.consider(ssrc, sequence, held, out),
        }
        self.release(now, out);
    }

    /// Give up on packets that were waited for long enough.
    pub fn poll(&mut self, now: Instant, out: &mut Vec<Piece>) {
        self.release(now, out);
    }

    fn take(&mut self, number: i64, mut held: Held) {
        let Some(source) = &mut self.source else {
            return;
        };
        let quiet = held.at.saturating_duration_since(source.heard);
        source.heard = held.at;
        if number < source.next {
            if let Some(at) = source.given_up.iter().position(|(n, _)| *n == number) {
                let (_, since) = source.given_up.remove(at).expect("it was just found");
                self.counts.late += 1;
                let needed = held.at.duration_since(since).as_secs_f64() * 1.25;
                self.needed = self.needed.max(needed).min(WAIT.1.as_secs_f64());
            } else {
                self.counts.twice += 1;
            }
            return;
        }
        if source.waiting.contains_key(&number) {
            self.counts.twice += 1;
            return;
        }
        let mut in_time = true;
        if !self.timed {
            held.paused = quiet > MOST_SILENCE;
            let long = held.samples.len() as u32;
            source.usual += (f64::from(long) - source.usual) / 8.0;
            let ahead = number - source.newest;
            if ahead > 0 {
                let missing = (ahead - 1) as f64 * source.usual;
                held.timestamp = source.end.wrapping_add(missing.round() as u32);
                source.end = held.timestamp.wrapping_add(long);
                source.newest = number;
            }
            // One that fills a gap has no time to compare.
            in_time = ahead > 0 && !held.paused;
        }
        if in_time {
            let change = source
                .clock
                .observe(held.timestamp, held.at, f64::from(self.rate));
            self.jitter += (change.abs() - self.jitter) / 16.0;
        }
        self.needed -= self.needed / 1024.0;
        source.waiting.insert(number, held);
    }

    /// A new sender, or one that began again.
    fn consider(&mut self, ssrc: u32, sequence: u16, held: Held, out: &mut Vec<Piece>) {
        let before = self
            .candidates
            .iter()
            .position(|c| c.ssrc == ssrc)
            .map(|at| self.candidates.remove(at));
        match before {
            Some(first) if first.ssrc == ssrc && first.sequence.wrapping_add(1) == sequence => {
                self.candidates.clear();
                self.finish(out);
                self.counts.starts += 1;
                self.jitter = 0.0;
                let next = i64::from(first.sequence);
                self.source = Some(Source {
                    ssrc,
                    next,
                    next_timestamp: first.first.timestamp,
                    waiting: BTreeMap::new(),
                    given_up: VecDeque::new(),
                    heard: held.at,
                    clock: Clock::new(first.first.timestamp, first.first.at),
                    newest: next - 1,
                    end: first.first.timestamp,
                    usual: first.first.samples.len() as f64,
                });
                out.push(Piece::Start);
                self.take(next, first.first);
                self.take(next + 1, held);
            }
            _ => {
                if self.candidates.len() >= MAX_CANDIDATES {
                    self.candidates.remove(0);
                }
                self.candidates.push(Candidate {
                    ssrc,
                    sequence,
                    first: held,
                });
            }
        }
    }

    /// What still waits of the sender before goes out before the new one.
    fn finish(&mut self, out: &mut Vec<Piece>) {
        while let Some(at) = self
            .source
            .as_ref()
            .and_then(|s| s.waiting.values().map(|h| h.at).max())
        {
            self.release(at + WAIT.1, out);
        }
    }

    fn release(&mut self, now: Instant, out: &mut Vec<Piece>) {
        let wait = self.wait();
        let most = MOST_SILENCE.as_secs_f64() * f64::from(self.rate);
        let Some(source) = &mut self.source else {
            return;
        };
        while let Some((&number, _)) = source.waiting.first_key_value() {
            let mut missing = 0;
            if number > source.next {
                let since = source
                    .waiting
                    .values()
                    .map(|held| held.at)
                    .min()
                    .unwrap_or(now);
                if now.saturating_duration_since(since) < wait && source.waiting.len() < MAX_WAITING
                {
                    return;
                }
                missing = number - source.next;
                self.counts.lost += missing.unsigned_abs();
                for gone in source.next.max(number - MAX_BEHIND)..number {
                    source.given_up.push_back((gone, since));
                }
                while source.given_up.len() > MAX_BEHIND as usize {
                    source.given_up.pop_front();
                }
                source.next = number;
            }
            let held = source.waiting.remove(&number).expect("it is the first");
            let gap = if self.timed {
                held.timestamp.wrapping_sub(source.next_timestamp) as i32
            } else {
                (missing as f64 * source.usual).round() as i32
            };
            if held.paused || gap < 0 || f64::from(gap) > most {
                self.counts.starts += 1;
                source.clock = Clock::new(held.timestamp, held.at);
                out.push(Piece::Start);
            } else if gap > 0 {
                self.counts.silent += u64::from(gap.unsigned_abs());
                out.push(Piece::Silence(gap as usize));
            }
            source.next = number + 1;
            source.next_timestamp = held.timestamp.wrapping_add(held.samples.len() as u32);
            out.push(Piece::Audio(held.samples));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 8_000;
    const SAMPLES: u32 = 160;
    const TICK: Duration = Duration::from_millis(20);

    /// Packet `n` of a sender whose samples count up, so each can be told.
    struct Wire {
        a: Assembler,
        zero: Instant,
        out: Vec<Piece>,
    }

    /// Close to the end of both counters, so every test passes over it.
    const FIRST: u16 = 65_530;
    const STAMP: u32 = u32::MAX - 500;

    impl Wire {
        fn new() -> Self {
            Self {
                a: Assembler::new(RATE),
                zero: Instant::now(),
                out: Vec::new(),
            }
        }
        fn at(&mut self, n: u32, when: Duration) {
            let samples = (0..SAMPLES).map(|i| (n * SAMPLES + i + 1) as f32).collect();
            self.a.push(
                7,
                FIRST.wrapping_add(n as u16),
                STAMP.wrapping_add(n * SAMPLES),
                samples,
                self.zero + when,
                &mut self.out,
            );
        }
        fn send(&mut self, n: u32) {
            self.at(n, TICK * n);
        }
        /// Everything as one run, silence as zeros, and the number of starts.
        fn run(&self) -> (Vec<f32>, usize) {
            let mut all = Vec::new();
            let mut starts = 0;
            for piece in &self.out {
                match piece {
                    Piece::Start => starts += 1,
                    Piece::Audio(samples) => all.extend(samples),
                    Piece::Silence(n) => all.extend(vec![0.0; *n]),
                }
            }
            (all, starts)
        }
    }

    fn expect(packets: u32, missing: &[u32]) -> Vec<f32> {
        (0..packets * SAMPLES)
            .map(|i| {
                if missing.contains(&(i / SAMPLES)) {
                    0.0
                } else {
                    (i + 1) as f32
                }
            })
            .collect()
    }

    #[test]
    fn packets_in_order_come_out_at_once_and_whole() {
        let mut w = Wire::new();
        w.send(0);
        assert!(w.out.is_empty(), "one packet alone is not believed yet");
        for n in 1..20 {
            w.send(n);
            assert_eq!(w.run(), (expect(n + 1, &[]), 1));
        }
        assert_eq!(w.a.counts().lost, 0);
    }

    #[test]
    fn a_lost_packet_is_silence_of_its_length_after_the_wait() {
        let mut w = Wire::new();
        for n in [0, 1, 2, 4] {
            w.send(n);
        }
        assert_eq!(w.run().0, expect(3, &[]), "the fourth is waited for");
        let due = w.a.due().unwrap();
        assert_eq!(due, w.zero + TICK * 4 + w.a.wait());
        w.a.poll(due - Duration::from_millis(1), &mut w.out);
        assert_eq!(w.run().0.len(), 480);
        w.a.poll(due, &mut w.out);
        assert_eq!(w.run(), (expect(5, &[3]), 1));
        assert!(w.a.due().is_none());
        let c = w.a.counts();
        assert_eq!((c.lost, c.silent, c.starts), (1, 160, 1));
    }

    #[test]
    fn swapped_and_doubled_packets_lose_nothing() {
        let mut w = Wire::new();
        for (n, at) in [(0, 0), (1, 20), (3, 61), (2, 62), (2, 63), (4, 80), (3, 81)] {
            w.at(n, Duration::from_millis(at));
        }
        assert_eq!(w.run(), (expect(5, &[]), 1));
        assert_eq!((w.a.counts().lost, w.a.counts().twice), (0, 2));
    }

    #[test]
    fn the_wait_grows_after_a_late_packet_and_fades() {
        let mut w = Wire::new();
        for n in [0, 1, 2, 4] {
            w.send(n);
        }
        w.a.poll(w.zero + Duration::from_millis(130), &mut w.out);
        w.at(3, Duration::from_millis(160)); // 80 ms after the gap was seen
        assert_eq!((w.a.counts().lost, w.a.counts().late), (1, 1));
        let wait = w.a.wait();
        assert!(wait >= Duration::from_millis(100), "{wait:?}");
        // The same delay again loses nothing.
        w.at(5, Duration::from_millis(161));
        w.at(7, Duration::from_millis(200));
        w.a.poll(w.zero + Duration::from_millis(279), &mut w.out);
        w.at(6, Duration::from_millis(280));
        assert_eq!(w.run(), (expect(8, &[3]), 1));
        for n in 14..8_000 {
            w.send(n);
        }
        assert_eq!(w.a.wait(), WAIT.0);
    }

    #[test]
    fn a_pause_of_the_sender_is_silence_and_a_long_one_a_new_start() {
        let mut w = Wire::new();
        w.send(0);
        w.send(1);
        // The sequence goes on and the timestamp steps over half a second.
        let mut step = |n: u16, stamp: u32| {
            w.a.push(
                7,
                FIRST.wrapping_add(n),
                STAMP.wrapping_add(stamp),
                vec![1.0; 160],
                w.zero + Duration::from_secs(1),
                &mut w.out,
            );
            w.out.split_off(0)
        };
        step(2, 320);
        assert_eq!(
            step(3, 480 + 4_000),
            [Piece::Silence(4_000), Piece::Audio(vec![1.0; 160])]
        );
        assert_eq!(
            step(4, 4_640 + 16_001),
            [Piece::Start, Piece::Audio(vec![1.0; 160])]
        );
        assert_eq!(
            step(5, 100),
            [Piece::Start, Piece::Audio(vec![1.0; 160])],
            "a timestamp that goes back"
        );
        assert_eq!(w.a.counts().lost, 0);
    }

    #[test]
    fn another_sender_waits_for_quiet_and_then_starts_anew() {
        let mut w = Wire::new();
        w.send(0);
        w.send(1);
        let other = |w: &mut Wire, n: u16, ms: u64| {
            w.a.push(
                8,
                n,
                u32::from(n) * 160,
                vec![-1.0; 160],
                w.zero + Duration::from_millis(ms),
                &mut w.out,
            );
        };
        other(&mut w, 1, 40);
        other(&mut w, 2, 60);
        assert_eq!((w.run().1, w.a.counts().others), (1, 2));
        other(&mut w, 200, 2_100);
        other(&mut w, 201, 2_120);
        let (all, starts) = w.run();
        assert_eq!((all.len(), starts), (640, 2));
        // The first sender began again with other numbers.
        w.a.push(
            8,
            9_000,
            5,
            vec![2.0; 160],
            w.zero + Duration::from_millis(2_140),
            &mut w.out,
        );
        w.a.push(
            8,
            9_001,
            165,
            vec![2.0; 160],
            w.zero + Duration::from_millis(2_160),
            &mut w.out,
        );
        assert_eq!((w.run().0.len(), w.run().1), (960, 3));
    }

    #[test]
    fn two_senders_that_start_together_do_not_shut_each_other_out() {
        let mut w = Wire::new();
        for n in 0..4u32 {
            w.send(n);
            w.a.push(
                8,
                n as u16,
                n * 160,
                vec![-1.0; 160],
                w.zero + TICK * n,
                &mut w.out,
            );
        }
        assert_eq!(w.run(), (expect(4, &[]), 1));
        assert_eq!(w.a.counts().others, 3);
    }

    #[test]
    fn unequal_clocks_change_no_sample_and_are_measured() {
        for ppm in [-120.0, 0.0, 80.0] {
            let mut w = Wire::new();
            let packets = 15_000; // five minutes
            let (mut seed, mut count) = (1u32, 0);
            for n in 0..packets {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let delay = f64::from(seed >> 16) / 65_536.0 * 0.006;
                let sent = f64::from(n) * 0.02 / (1.0 + ppm / 1e6);
                w.at(n, Duration::from_secs_f64(sent + delay));
                for piece in w.out.drain(..) {
                    if let Piece::Audio(samples) = piece {
                        assert_eq!(samples[0], (count + 1) as f32);
                        count += samples.len();
                    } else {
                        assert_eq!((piece, count), (Piece::Start, 0));
                    }
                }
            }
            assert_eq!(count, (packets * SAMPLES) as usize);
            let rate = w.a.counts().measured_rate.unwrap();
            assert!((rate - 8_000.0).abs() < 2.0, "{rate}");
            let found = w.a.counts().drift_ppm.unwrap();
            assert!((found - ppm).abs() < 5.0, "{found} for {ppm}");
        }
    }

    #[test]
    fn a_sender_at_another_rate_is_measured() {
        let mut w = Wire::new();
        for n in 0..600 {
            assert!(n > 300 || w.a.counts().measured_rate.is_none());
            w.at(n, TICK * n * 2 / 3);
        }
        assert!((w.a.counts().measured_rate.unwrap() - 12_000.0).abs() < 1.0);
    }

    /// Packets of uneven length that are counted and have no timestamps.
    #[test]
    fn packets_without_a_time_keep_their_order_and_a_lost_one_its_place() {
        let zero = Instant::now();
        let at = |ms| zero + Duration::from_millis(ms);
        let long = |n: u16| if n.is_multiple_of(2) { 256 } else { 185 };
        let run = |sent: &[(u16, u64)]| {
            let mut a = Assembler::counting(RATE);
            let mut out = Vec::new();
            for (n, ms) in sent {
                let samples = vec![f32::from(*n); long(*n)];
                a.push(
                    7,
                    65_534_u16.wrapping_add(*n),
                    0,
                    samples,
                    at(*ms),
                    &mut out,
                );
            }
            a.poll(at(100_000), &mut out);
            (out, a.counts())
        };
        let audio = |n: u16| Piece::Audio(vec![f32::from(n); long(n)]);
        let (out, counts) = run(&[(0, 0), (1, 30), (3, 80), (2, 81), (4, 110)]);
        assert_eq!(
            out,
            [
                Piece::Start,
                audio(0),
                audio(1),
                audio(2),
                audio(3),
                audio(4)
            ]
        );
        assert_eq!((counts.lost, counts.silent), (0, 0));

        let (out, counts) = run(&[(0, 0), (1, 30), (2, 60), (5, 130), (6, 1_000), (7, 4_000)]);
        let Piece::Silence(silence) = out[4] else {
            panic!("{out:?}")
        };
        assert!((370..=512).contains(&silence), "{silence}");
        assert_eq!(out[5..], [audio(5), audio(6), Piece::Start, audio(7)]);
        assert_eq!((counts.lost, counts.starts), (2, 2));
    }

    #[test]
    fn unequal_clocks_are_measured_without_timestamps_too() {
        let mut a = Assembler::counting(RATE);
        let mut out = Vec::new();
        let zero = Instant::now();
        for n in 0..6_000_u32 {
            if n % 500 == 250 {
                continue;
            }
            let when = Duration::from_secs_f64(f64::from(n) * 0.02 / (1.0 + 90e-6));
            a.push(7, n as u16, 0, vec![0.5; 160], zero + when, &mut out);
        }
        assert_eq!((a.counts().lost, a.counts().silent), (12, 12 * 160));
        let found = a.counts().drift_ppm.unwrap();
        assert!((found - 90.0).abs() < 5.0, "{found}");
    }

    #[test]
    fn many_packets_behind_a_gap_do_not_pile_up() {
        let mut w = Wire::new();
        w.send(0);
        w.send(1);
        for n in 3..900 {
            w.at(n, Duration::from_millis(41));
        }
        assert_eq!(w.run().0.len(), 900 * 160);
    }
}
