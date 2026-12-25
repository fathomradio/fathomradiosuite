//! A scope of the band, from the I/Q of a receive stream on this computer.
//!
//! It only looks: it tells the source nothing and tunes nothing. The
//! decoders and their waterfall do not depend on it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_stream::{Block, Event, Payload, StreamClient, StreamRequest};
use fathomdigital_dsp::{hann, Complex32, Transform, Transforms};
use serde::Serialize;

use crate::receive::named;

/// Places across the stream's width.
pub const BINS: usize = 4096;
/// Lines a second.
const LINES: usize = 10;
/// Looks that make one line. A fast stream is looked at in part, so that a
/// wide receiver costs no more than a narrow one.
const LOOKS: usize = 8;
const RETRY: Duration = Duration::from_secs(2);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);

/// What the scope shows next.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Seen {
    Line {
        /// The middle, in hertz, or none while the source does not say.
        center_hz: Option<f64>,
        /// The width is the same as the rate.
        width_hz: u32,
        /// [`BINS`] bytes in base64, lowest frequency first: decibels below
        /// full scale are half of 255 less the byte.
        levels: String,
        /// Samples were at full scale.
        overloaded: bool,
        /// Something is missing before this line.
        gap: bool,
    },
    /// There is no stream. It is looked for again.
    Waiting { why: String },
}

/// Turns I/Q into lines.
struct Lines {
    rate: u32,
    transform: Transform,
    window: Vec<f32>,
    /// Power of a tone at full scale, for each look.
    full: f32,
    held: Vec<Complex32>,
    /// Samples for one line.
    need: usize,
    work: Vec<Complex32>,
    epoch: Option<u64>,
    center_hz: Option<f64>,
    overloaded: bool,
    gap: bool,
}

impl Lines {
    fn new(rate: u32) -> Self {
        let mut window = vec![0.0; BINS];
        hann(&mut window);
        let sum: f32 = window.iter().sum();
        Self {
            rate,
            transform: Transforms::default().plan(BINS, false),
            window,
            full: sum * sum,
            held: Vec::new(),
            need: (rate as usize / LINES).max(BINS),
            work: vec![Complex32::default(); BINS],
            epoch: None,
            center_hz: None,
            overloaded: false,
            gap: false,
        }
    }

    fn lost(&mut self) {
        self.held.clear();
        self.gap = true;
    }

    fn block(&mut self, block: &Block, show: &mut impl FnMut(Seen)) {
        let moved = self.epoch.is_some_and(|epoch| epoch != block.epoch);
        if block.discontinuity && self.epoch.is_some() || moved || self.center_hz != block.center_hz
        {
            // What is held was heard elsewhere.
            self.held.clear();
            self.gap |= block.discontinuity && !moved && self.epoch.is_some();
        }
        self.epoch = Some(block.epoch);
        self.center_hz = block.center_hz;
        self.overloaded |= block.clipped > 0;
        for pair in block.values.as_chunks::<2>().0 {
            self.held.push(Complex32::new(pair[0], pair[1]));
            if self.held.len() == self.need {
                show(self.line());
            }
        }
    }

    fn line(&mut self) -> Seen {
        let mut power = vec![0.0f32; BINS];
        let looks = (self.need / BINS).clamp(1, LOOKS);
        let step = (self.need - BINS) / (looks - 1).max(1);
        for look in 0..looks {
            let part = &self.held[look * step..][..BINS];
            for ((to, from), w) in self.work.iter_mut().zip(part).zip(&self.window) {
                *to = from * w;
            }
            self.transform.run(&mut self.work);
            for (sum, bin) in power.iter_mut().zip(&self.work) {
                *sum += bin.norm_sqr();
            }
        }
        self.held.clear();
        let unit = self.full * looks as f32;
        // The transform begins at the middle and goes round.
        let levels: Vec<u8> = (0..BINS)
            .map(|n| power[(n + BINS / 2) % BINS] / unit)
            .map(|p| (255.0 + 20.0 * (p + 1e-20).log10()).clamp(0.0, 255.0) as u8)
            .collect();
        Seen::Line {
            center_hz: self.center_hz,
            width_hz: self.rate,
            levels: crate::base64::encode(&levels),
            overloaded: std::mem::take(&mut self.overloaded),
            gap: std::mem::take(&mut self.gap),
        }
    }
}

/// Ends a read that waits.
type Close = Box<dyn Fn() + Send>;

/// Looks at a stream until it is dropped.
pub struct Scope {
    stop: Arc<AtomicBool>,
    close: Arc<Mutex<Option<Close>>>,
    thread: Option<JoinHandle<()>>,
}

impl Scope {
    /// Look at the stream with this name. One that is not there, or that ends, is waited for.
    pub fn start(name: String, show: impl FnMut(Seen) + Send + 'static) -> Self {
        Self::look(move || named(&name), show)
    }

    fn look(
        find: impl Fn() -> Result<std::net::SocketAddr, String> + Send + 'static,
        mut show: impl FnMut(Seen) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let close = Arc::new(Mutex::new(None));
        let (its_stop, its_close) = (Arc::clone(&stop), Arc::clone(&close));
        let thread = thread::spawn(move || {
            let mut told = None;
            while !its_stop.load(Ordering::SeqCst) {
                let mut seen = false;
                let Err(why) = find().and_then(|addr| {
                    read(addr, &its_stop, &its_close, &mut |s| {
                        seen = true;
                        show(s);
                    })
                }) else {
                    return;
                };
                if seen || told.as_ref() != Some(&why) {
                    show(Seen::Waiting { why: why.clone() });
                    told = Some(why);
                }
                let mut left = RETRY;
                while !left.is_zero() && !its_stop.load(Ordering::SeqCst) {
                    thread::sleep(POLL);
                    left = left.saturating_sub(POLL);
                }
            }
        });
        Self {
            stop,
            close,
            thread: Some(thread),
        }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(close) = &*self.close.lock().unwrap_or_else(PoisonError::into_inner) {
            close();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Read until told to stop, or say why it ended.
fn read(
    addr: std::net::SocketAddr,
    stop: &AtomicBool,
    close: &Mutex<Option<Close>>,
    show: &mut impl FnMut(Seen),
) -> Result<(), String> {
    let request = StreamRequest::new("FathomDigital", Payload::Iq);
    let mut client = StreamClient::connect(addr, &request, CONNECT_TIMEOUT)
        .map_err(|e| format!("the stream does not open: {e}"))?;
    let closer = client.closer().map_err(|e| e.to_string())?;
    *close.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(closer));
    let mut lines = Lines::new(client.agreement().sample_rate);
    loop {
        // After the closer is there, so that a stop in between is not missed.
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        match client.next_event() {
            Ok(Some(Event::Block(block))) => lines.block(&block, show),
            Ok(Some(Event::Gap { .. })) => lines.lost(),
            _ if stop.load(Ordering::SeqCst) => return Ok(()),
            Ok(Some(Event::Ended(why))) => return Err(format!("the stream ended: {why}")),
            Ok(None) => return Err("the source closed the stream".into()),
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_stream::{StreamOffer, StreamServer};
    use std::sync::mpsc::channel;
    use std::time::Instant;

    const RATE: u32 = 96_000;

    fn tone(offset_hz: f64, level: f32, from: u64, samples: usize) -> Vec<f32> {
        (0..samples)
            .flat_map(|n| {
                let turn = offset_hz * (from + n as u64) as f64 / f64::from(RATE);
                let (sin, cos) = (std::f64::consts::TAU * turn).sin_cos();
                [level * cos as f32, level * sin as f32]
            })
            .collect()
    }

    fn block(epoch: u64, start_sample: u64, values: Vec<f32>) -> Block {
        Block {
            epoch,
            start_sample,
            center_hz: Some(14_050_000.0),
            utc_ns: None,
            gain_db: None,
            clipped: 0,
            discontinuity: false,
            payload: Payload::Iq,
            values,
        }
    }

    fn top(seen: &Seen) -> (usize, u8) {
        let Seen::Line { levels, .. } = seen else {
            panic!("{seen:?}");
        };
        let levels = crate::base64::decode(levels).unwrap();
        assert_eq!(levels.len(), BINS);
        let best = (0..BINS).max_by_key(|n| levels[*n]).unwrap();
        (best, levels[best])
    }

    #[test]
    fn a_signal_is_at_its_place_and_level_on_either_side() {
        for bin in [-1000i32, -1, 600] {
            let hz = f64::from(bin) * f64::from(RATE) / BINS as f64;
            let mut seen = Vec::new();
            // A tenth of full scale is 20 dB below it.
            let block = block(1, 0, tone(hz, 0.1, 0, RATE as usize / 5));
            Lines::new(RATE).block(&block, &mut |s| seen.push(s));
            assert_eq!(seen.len(), 2);
            let (at, level) = top(&seen[1]);
            assert_eq!(at as i32 - BINS as i32 / 2, bin);
            assert!((214..=216).contains(&level), "{level}");
        }
    }

    #[test]
    fn what_was_heard_elsewhere_is_not_mixed_in() {
        let (mut lines, mut seen) = (Lines::new(RATE), Vec::new());
        let half = RATE as usize / 20;
        lines.block(&block(1, 0, tone(1_000.0, 0.5, 0, half)), &mut |s| {
            seen.push(s)
        });
        lines.block(&block(2, 0, tone(1_000.0, 0.5, 0, half)), &mut |s| {
            seen.push(s)
        });
        assert_eq!(seen, [], "neither half makes a line with the other");
        let mut next = block(2, half as u64, tone(1_000.0, 0.5, 0, half));
        next.clipped = 3;
        lines.block(&next, &mut |s| seen.push(s));
        let gap = |s: &Seen| matches!(s, Seen::Line { gap: true, .. });
        assert!(matches!(
            seen[0],
            Seen::Line {
                overloaded: true,
                ..
            }
        ));
        assert!(!gap(&seen[0]), "a retune is no loss");
        lines.lost();
        lines.block(&block(2, 0, tone(0.0, 0.5, 0, 2 * half)), &mut |s| {
            seen.push(s)
        });
        assert!(gap(&seen[1]));
    }

    #[test]
    fn a_stream_is_looked_at_waited_for_and_left_at_once() {
        let serve = |addr: &str| {
            let offer = StreamOffer::new(Payload::Iq, RATE);
            StreamServer::bind(addr.parse().unwrap(), vec![offer]).unwrap()
        };
        let server = serve("127.0.0.1:0");
        let addr = server.local_addr();
        let (tell, seen) = channel();
        let scope = Scope::look(
            move || Ok(addr),
            move |s| {
                let _ = tell.send(s);
            },
        );
        assert!(server.wait_for_clients(1, Duration::from_secs(5)));
        server
            .publish(block(1, 0, tone(5_000.0, 0.5, 0, RATE as usize / 10)))
            .unwrap();
        let next = || seen.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(matches!(
            next(),
            Seen::Line {
                center_hz: Some(_),
                width_hz: RATE,
                ..
            }
        ));
        drop(server);
        assert!(matches!(next(), Seen::Waiting { .. }));
        let server = serve(&addr.to_string());
        assert!(server.wait_for_clients(1, Duration::from_secs(8)));
        // The stream is quiet, and dropping still ends it at once.
        let asked = Instant::now();
        drop(scope);
        assert!(asked.elapsed() < Duration::from_secs(1));
    }
}
