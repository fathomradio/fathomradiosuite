// SPDX-License-Identifier: GPL-2.0-or-later

//! Receive audio and a waterfall for devices the operator lets listen.
//!
//! The gateway is an ordinary client of one receive stream on this computer
//! (see `docs/receive-streams.md`), and only while a device asks. A receive
//! stream has no message that tunes or keys, and nothing a device sends comes
//! near one: a device can only name the last sample or line it has.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_dsp::{Complex32, Fft, Fir, Resampler, Window};
use fathom_pairing::http::lock;
use fathom_stream::{Block, Event, Payload, StreamClient, StreamError, StreamRequest};

/// What a device hears: speech and CW, small enough for a phone's network.
pub(crate) const AUDIO_HZ: u32 = 8_000;
const EDGE_HZ: f32 = 3_400.0;
/// Seconds of audio kept for a device that asks late.
const KEPT_S: usize = 4;
/// The most audio in one answer.
const MOST_S: usize = 2;
const FFT: usize = 1024;
const LINES_KEPT: usize = 64;
/// Lines a second from I/Q. From audio it follows from the FFT.
const LINES_A_SECOND: u32 = 6;
/// The most transforms averaged into one line.
const MOST_AVERAGED: u32 = 16;
/// Lowest level of a line, in dB below full scale. Each step is half a dB.
const FLOOR_DB: f32 = -127.5;
/// The stream is closed when nobody asked for this long.
const QUIET: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(2);

/// One line of the waterfall.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    /// The left edge: a radio frequency, or a pitch when it is from audio.
    pub low_hz: f64,
    pub span_hz: f64,
    pub audio: bool,
    pub levels: Vec<u8>,
}

impl Line {
    fn same_place(&self, other: &Self) -> bool {
        self.audio == other.audio
            && self.levels.len() == other.levels.len()
            && (self.low_hz - other.low_hz).abs() < 0.5
            && (self.span_hz - other.span_hz).abs() < 0.5
    }
}

/// The newest of something, numbered from the start.
struct Newest<T> {
    kept: VecDeque<T>,
    /// The number of the item after the last.
    next: u64,
    most: usize,
}

impl<T: Clone> Newest<T> {
    fn new(most: usize) -> Self {
        Self {
            kept: VecDeque::with_capacity(most),
            next: 0,
            most,
        }
    }

    fn push(&mut self, item: T) {
        if self.kept.len() == self.most {
            self.kept.pop_front();
        }
        self.kept.push_back(item);
        self.next += 1;
    }

    /// The number of the first item from `from` on that is still here, and
    /// the items. A number from the future, such as one from before a restart,
    /// gets the last `fresh`.
    fn since(&self, from: Option<u64>, fresh: usize, most: usize) -> (u64, Vec<T>) {
        let oldest = self.next - self.kept.len() as u64;
        let start = match from {
            Some(at) if at <= self.next => at.max(oldest),
            _ => self.next.saturating_sub(fresh as u64).max(oldest),
        };
        let skip = usize::try_from(start - oldest).unwrap_or(self.kept.len());
        let items = self.kept.iter().skip(skip).take(most).cloned().collect();
        (start, items)
    }
}

type Close = Box<dyn Fn() + Send>;

struct Now {
    audio: Newest<i16>,
    lines: Newest<Line>,
    audio_asked: Option<Instant>,
    lines_asked: Option<Instant>,
    /// The source has I/Q, so lines come from it and not from audio.
    iq: bool,
    /// Ends a blocked read of audio and of I/Q.
    close: [Option<Close>; 2],
}

impl Now {
    fn wants(&self, payload: Payload, now: Instant) -> bool {
        let lately = |at: Option<Instant>| at.is_some_and(|at| now - at < QUIET);
        match payload {
            Payload::Audio => lately(self.audio_asked) || (lately(self.lines_asked) && !self.iq),
            Payload::Iq => lately(self.lines_asked),
        }
    }
}

fn slot(payload: Payload) -> usize {
    match payload {
        Payload::Audio => 0,
        Payload::Iq => 1,
    }
}

/// The gateway's side of the receive stream.
pub(crate) struct Receive {
    now: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
    joins: Vec<JoinHandle<()>>,
}

impl Receive {
    /// Follow the stream at `addr`, on this computer, once a device asks.
    pub(crate) fn start(addr: SocketAddr) -> std::io::Result<Self> {
        let now = Arc::new(Mutex::new(Now {
            audio: Newest::new(KEPT_S * AUDIO_HZ as usize),
            lines: Newest::new(LINES_KEPT),
            audio_asked: None,
            lines_asked: None,
            iq: false,
            close: [None, None],
        }));
        let mut receive = Self {
            now,
            stop: Arc::new(AtomicBool::new(false)),
            joins: Vec::new(),
        };
        for (name, payload) in [
            ("gateway-audio", Payload::Audio),
            ("gateway-iq", Payload::Iq),
        ] {
            let (now, stop) = (Arc::clone(&receive.now), Arc::clone(&receive.stop));
            receive.joins.push(
                thread::Builder::new()
                    .name(name.into())
                    .spawn(move || follow(addr, payload, &now, &stop))?,
            );
        }
        Ok(receive)
    }

    /// Close what nobody listens to any more.
    pub(crate) fn tidy(&self) {
        let now = lock(&self.now);
        for payload in [Payload::Audio, Payload::Iq] {
            if let Some(close) = &now.close[slot(payload)] {
                if !now.wants(payload, Instant::now()) {
                    close();
                }
            }
        }
    }

    /// The source is there and sends something.
    pub(crate) fn live(&self) -> bool {
        lock(&self.now).close.iter().any(Option::is_some)
    }

    /// Audio from sample `from` on: the first one's number as `u64`, then
    /// `i16` samples, little-endian.
    pub(crate) fn audio(&self, from: Option<u64>) -> Vec<u8> {
        let mut now = lock(&self.now);
        now.audio_asked = Some(Instant::now());
        let rate = AUDIO_HZ as usize;
        let (first, samples) = now.audio.since(from, rate / 2, MOST_S * rate);
        drop(now);
        let mut body = Vec::with_capacity(8 + samples.len() * 2);
        body.extend_from_slice(&first.to_le_bytes());
        for sample in samples {
            body.extend_from_slice(&sample.to_le_bytes());
        }
        body
    }

    /// Lines from `from` on that show the same part of the band: the first
    /// one's number as `u64`, the left edge and the width in Hz as `f64`, 1 as
    /// `u32` when they come from audio, the levels in a line as `u32`, and one
    /// byte for each level.
    pub(crate) fn lines(&self, from: Option<u64>) -> Vec<u8> {
        let mut now = lock(&self.now);
        now.lines_asked = Some(Instant::now());
        let (first, lines) = now.lines.since(from, 1, LINES_KEPT);
        drop(now);
        let mut body = first.to_le_bytes().to_vec();
        let Some(head) = lines.first() else {
            return body;
        };
        body.extend_from_slice(&head.low_hz.to_le_bytes());
        body.extend_from_slice(&head.span_hz.to_le_bytes());
        body.extend_from_slice(&u32::from(head.audio).to_le_bytes());
        body.extend_from_slice(&(head.levels.len() as u32).to_le_bytes());
        for line in lines.iter().take_while(|line| line.same_place(head)) {
            body.extend_from_slice(&line.levels);
        }
        body
    }
}

impl Drop for Receive {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for close in lock(&self.now).close.iter().flatten() {
            close();
        }
        for join in self.joins.drain(..) {
            let _ = join.join();
        }
    }
}

fn follow(addr: SocketAddr, payload: Payload, now: &Mutex<Now>, stop: &AtomicBool) {
    let mut again = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if Instant::now() < again || !lock(now).wants(payload, Instant::now()) {
            thread::sleep(Duration::from_millis(50));
            continue;
        }
        again = Instant::now() + RETRY;
        let request = StreamRequest::new("gateway", payload);
        let opened = StreamClient::connect(addr, &request, PATIENCE);
        if payload == Payload::Iq {
            // Until the source says no, wait for its I/Q and not for audio.
            lock(now).iq = !matches!(opened, Err(StreamError::Refused(_)));
        }
        let Ok(mut stream) = opened else { continue };
        let Ok(close) = stream.closer() else { continue };
        lock(now).close[slot(payload)] = Some(Box::new(close));
        // Checked after the closer is in place, so a stop is never missed.
        if !stop.load(Ordering::SeqCst) {
            read(&mut stream, payload, now);
        }
        lock(now).close[slot(payload)] = None;
    }
}

fn read(stream: &mut StreamClient, payload: Payload, now: &Mutex<Now>) {
    let rate = stream.agreement().sample_rate;
    let Some(mut work) = Work::new(payload, rate) else {
        return;
    };
    while let Ok(Some(event)) = stream.next_event() {
        let block = match event {
            Event::Block(block) => block,
            Event::Gap { .. } => {
                work.restart();
                continue;
            }
            Event::Ended(_) => return,
        };
        work.take(&block);
        let mut now = lock(now);
        for sample in work.audio.drain(..) {
            now.audio.push(sample);
        }
        let lines = work.lines.drain(..);
        if payload == Payload::Iq || !now.iq {
            lines.for_each(|line| now.lines.push(line));
        }
    }
}

/// Turns blocks into audio for devices and lines of the waterfall.
struct Work {
    rate: u32,
    payload: Payload,
    low: Fir,
    resample: Resampler,
    /// Audio before and after the filter and the new rate.
    narrow: Vec<f32>,
    fft: Fft,
    window: Vec<f32>,
    /// Full scale as power, so a full tone is 0 dB.
    full: f32,
    frame: Vec<Complex32>,
    sum: Vec<f32>,
    summed: u32,
    /// I/Q samples since the last line.
    since: u32,
    place: Option<(u64, f64)>,
    audio: Vec<i16>,
    lines: Vec<Line>,
}

impl Work {
    fn new(payload: Payload, rate: u32) -> Option<Self> {
        if !(AUDIO_HZ..=20_000_000).contains(&rate) {
            return None;
        }
        // Longer for a higher rate, so the edge stays as steep.
        let taps = (rate as usize / 250).clamp(33, 511) | 1;
        let mut window = vec![0.0; FFT];
        Window::Hann.periodic(&mut window);
        let gain: f32 = window.iter().sum();
        // A real tone has half its amplitude on each side.
        let gain = match payload {
            Payload::Audio => gain / 2.0,
            Payload::Iq => gain,
        };
        Some(Self {
            rate,
            payload,
            low: Fir::lowpass(EDGE_HZ / rate as f32, taps).ok()?,
            resample: Resampler::new(rate, AUDIO_HZ).ok()?,
            narrow: Vec::new(),
            fft: Fft::new(FFT).ok()?,
            window,
            full: gain * gain,
            frame: Vec::with_capacity(FFT),
            sum: vec![0.0; FFT],
            summed: 0,
            since: 0,
            place: None,
            audio: Vec::new(),
            lines: Vec::new(),
        })
    }

    fn restart(&mut self) {
        self.frame.clear();
        self.sum.fill(0.0);
        self.summed = 0;
        self.since = 0;
    }

    fn take(&mut self, block: &Block) {
        let center = block.center_hz.filter(|hz| hz.is_finite()).unwrap_or(0.0);
        let place = (block.epoch, center);
        if block.discontinuity || self.place != Some(place) {
            self.restart();
            self.place = Some(place);
        }
        match self.payload {
            Payload::Audio => self.take_audio(&block.values),
            Payload::Iq => self.take_iq(&block.values, center),
        }
    }

    fn take_audio(&mut self, values: &[f32]) {
        self.narrow.clear();
        for &value in values {
            let value = if value.is_finite() { value } else { 0.0 };
            let low = self.low.process_sample(value);
            self.resample.process(&[low], &mut self.narrow);
        }
        for &sample in &self.narrow {
            let scaled = sample.clamp(-1.0, 1.0) * f32::from(i16::MAX);
            self.audio.push(scaled as i16);
            self.frame.push(Complex32::new(sample, 0.0));
            if self.frame.len() == FFT {
                transform(&self.fft, &self.window, &mut self.frame, &mut self.sum);
                let levels = levels(&self.sum[..FFT / 2], 1.0 / self.full);
                self.sum.fill(0.0);
                self.lines.push(Line {
                    low_hz: 0.0,
                    span_hz: f64::from(AUDIO_HZ) / 2.0,
                    audio: true,
                    levels,
                });
            }
        }
    }

    fn take_iq(&mut self, values: &[f32], center: f64) {
        let every = self.rate / LINES_A_SECOND;
        for pair in values.as_chunks::<2>().0.iter() {
            self.since += 1;
            if self.summed < MOST_AVERAGED {
                self.frame.push(Complex32::new(pair[0], pair[1]));
                if self.frame.len() == FFT {
                    transform(&self.fft, &self.window, &mut self.frame, &mut self.sum);
                    self.summed += 1;
                }
            }
            if self.since >= every && self.summed > 0 {
                // The lowest frequency is in the middle of the transform.
                self.sum.rotate_left(FFT / 2);
                let scale = 1.0 / (self.full * self.summed as f32);
                let levels = levels(&self.sum, scale);
                let span = f64::from(self.rate);
                self.lines.push(Line {
                    low_hz: center - span / 2.0,
                    span_hz: span,
                    audio: false,
                    levels,
                });
                self.restart();
            }
        }
    }
}

/// Add the power of a full `frame` to `sum` and empty it.
fn transform(fft: &Fft, window: &[f32], frame: &mut Vec<Complex32>, sum: &mut [f32]) {
    for (sample, w) in frame.iter_mut().zip(window) {
        *sample = Complex32::new(sample.re * w, sample.im * w);
    }
    fft.forward(frame);
    for (sum, bin) in sum.iter_mut().zip(&*frame) {
        *sum += bin.norm_sqr();
    }
    frame.clear();
}

fn levels(power: &[f32], scale: f32) -> Vec<u8> {
    power
        .iter()
        .map(|p| {
            let db = 10.0 * (p * scale).max(1e-20).log10();
            ((db - FLOOR_DB) * 2.0).clamp(0.0, 255.0) as u8
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_stream::{StreamOffer, StreamServer};
    use std::f32::consts::TAU;

    fn block(payload: Payload, start: u64, values: Vec<f32>) -> Block {
        Block {
            epoch: 1,
            start_sample: start,
            center_hz: Some(14_050_000.0),
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload,
            values,
        }
    }

    fn tone(rate: u32, hz: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|k| 0.5 * (TAU * (hz * k as f32 / rate as f32).fract()).sin())
            .collect()
    }

    fn peak(line: &Line) -> (f64, u8) {
        let (at, level) = line
            .levels
            .iter()
            .enumerate()
            .max_by_key(|(_, level)| **level)
            .unwrap();
        let hz = line.low_hz + line.span_hz * at as f64 / line.levels.len() as f64;
        (hz, *level)
    }

    #[test]
    fn audio_keeps_its_pitch_and_nothing_above_the_edge_folds_back() {
        for (hz, heard) in [
            (700.0, true),
            (2_500.0, true),
            (5_000.0, false),
            (9_000.0, false),
        ] {
            let mut work = Work::new(Payload::Audio, 48_000).unwrap();
            work.take(&block(Payload::Audio, 0, tone(48_000, hz, 48_000)));
            assert!((7_995..=8_005).contains(&work.audio.len()));
            let loudest = work.audio[1_000..].iter().map(|s| s.abs()).max().unwrap();
            assert_eq!(loudest > 14_000, heard, "{hz}: {loudest}");
            assert!(heard || loudest < 60, "{hz}: {loudest}");
            let line = work.lines.last().unwrap();
            assert!(line.audio);
            if heard {
                let (at, level) = peak(line);
                assert!((at - f64::from(hz)).abs() < 8.0, "{at}");
                // Half of full scale is 6 dB down.
                assert!((236..=244).contains(&level), "{level}");
            }
        }
    }

    #[test]
    fn a_line_of_iq_is_placed_on_the_band() {
        let rate = 96_000;
        let mut work = Work::new(Payload::Iq, rate).unwrap();
        for offset in [-30_000.0_f32, 12_000.0] {
            let values = (0..rate)
                .flat_map(|k| {
                    let turn = TAU * (offset * k as f32 / rate as f32).fract();
                    [0.5 * turn.cos(), 0.5 * turn.sin()]
                })
                .collect();
            work.take(&block(Payload::Iq, 0, values));
            assert_eq!(work.lines.len(), LINES_A_SECOND as usize);
            for line in work.lines.drain(..).skip(1) {
                let (at, level) = peak(&line);
                assert!(
                    (at - 14_050_000.0 - f64::from(offset)).abs() < 100.0,
                    "{at}"
                );
                assert!((236..=244).contains(&level), "{level}");
            }
        }
        assert!(work.audio.is_empty());
    }

    #[test]
    fn a_retune_does_not_mix_two_places() {
        let mut work = Work::new(Payload::Iq, 48_000).unwrap();
        let half = |center| Block {
            center_hz: Some(center),
            ..block(Payload::Iq, 0, vec![0.1; 9_000])
        };
        work.take(&half(7_000_000.0));
        work.take(&half(14_000_000.0));
        assert!(work.lines.is_empty(), "half a line of each");
        work.take(&half(14_000_000.0));
        assert_eq!(work.lines.len(), 1);
        assert_eq!(work.lines[0].low_hz, 13_976_000.0);
    }

    #[test]
    fn bad_numbers_from_a_source_do_no_harm() {
        for payload in [Payload::Audio, Payload::Iq] {
            let mut work = Work::new(payload, 48_000).unwrap();
            let values = [f32::NAN, f32::INFINITY, -1e30, 1e30].repeat(20_000);
            let mut bad = block(payload, 0, values);
            bad.center_hz = Some(f64::NAN);
            work.take(&bad);
            assert!(!work.lines.is_empty());
        }
        assert!(Work::new(Payload::Audio, 0).is_none());
        assert!(Work::new(Payload::Iq, u32::MAX).is_none());
    }

    #[test]
    fn a_device_gets_what_it_has_not_had() {
        let mut kept = Newest::new(4);
        for k in 0..10 {
            kept.push(k);
        }
        assert_eq!(kept.since(Some(8), 1, 9), (8, vec![8, 9]));
        assert_eq!(kept.since(Some(10), 1, 9), (10, vec![]));
        assert_eq!(kept.since(Some(2), 1, 9), (6, vec![6, 7, 8, 9]), "too late");
        assert_eq!(kept.since(Some(7), 1, 2), (7, vec![7, 8]));
        assert_eq!(kept.since(None, 1, 9), (9, vec![9]));
        assert_eq!(kept.since(Some(99), 1, 9), (9, vec![9]), "a restart");
        assert_eq!(Newest::<u8>::new(4).since(None, 3, 9), (0, vec![]));
    }

    #[test]
    fn the_source_is_followed_only_while_someone_asks() {
        let any = "127.0.0.1:0".parse().unwrap();
        let offers = vec![StreamOffer::new(Payload::Audio, 48_000)];
        let source = StreamServer::bind(any, offers).unwrap();
        let receive = Receive::start(source.local_addr()).unwrap();
        thread::sleep(Duration::from_millis(200));
        receive.tidy();
        assert!(source.clients().is_empty() && !receive.live());

        // There is no I/Q, so the lines come from audio.
        let end = Instant::now() + Duration::from_secs(10);
        let mut start = 0;
        let (mut audio, mut lines) = (receive.audio(None), receive.lines(None));
        while audio.len() <= 8 || lines.len() <= 32 {
            assert!(Instant::now() < end, "nothing came");
            if source.wanted(Payload::Audio) {
                let values = tone(48_000, 1_000.0, 4_800);
                source
                    .publish(block(Payload::Audio, start, values))
                    .unwrap();
                start += 4_800;
            }
            thread::sleep(Duration::from_millis(20));
            (audio, lines) = (receive.audio(None), receive.lines(None));
        }
        assert!(receive.live());
        assert_eq!(lines[24..28], 1_u32.to_le_bytes(), "from audio");
        assert_eq!((lines.len() - 32) % (FFT / 2), 0);

        // Nobody has asked for a while.
        let long_ago = Instant::now().checked_sub(QUIET * 2);
        {
            let mut now = lock(&receive.now);
            (now.audio_asked, now.lines_asked) = (long_ago, long_ago);
        }
        receive.tidy();
        while receive.live() {
            assert!(Instant::now() < end, "still open");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
