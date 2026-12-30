// SPDX-License-Identifier: GPL-2.0-or-later

//! Devices for tests, which need no sound card.
//!
//! [`cable`] joins a playback to a capture like an audio cable, against
//! the wall clock: the capture delivers samples at the real rate, and
//! what is played arrives in it after the playback's buffer delay.
//! [`Silence`] is an input that hears only faint noise. [`Recorder`]
//! keeps everything played to it.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::{Capture, Playback};

/// Level of the noise a fake input hears when nothing is played: about
/// 60 dB below the modem's own level.
pub const NOISE_LEVEL: f32 = 2.5e-4;

/// Faint white noise from a fixed seed.
#[derive(Clone, Debug)]
struct Noise {
    state: u64,
    level: f32,
}

impl Noise {
    fn new(seed: u64, level: f32) -> Self {
        Self {
            state: seed | 1,
            level,
        }
    }

    fn next(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        // Uniform in -1..1 has variance 1/3.
        let u = (self.state >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
        u * self.level * 1.732
    }
}

struct Tape {
    /// Samples from index `base` on.
    samples: VecDeque<f32>,
    base: u64,
    /// Index after the last sample played.
    written: u64,
    /// Index of the next sample the capture side reads.
    read: u64,
}

struct Line {
    rate: u32,
    start: Instant,
    latency: u64,
    tape: Mutex<Tape>,
    played: Condvar,
}

impl Line {
    /// Sample index the wall clock is at.
    fn now(&self) -> u64 {
        (self.start.elapsed().as_secs_f64() * f64::from(self.rate)) as u64
    }

    fn wait_until(&self, index: u64) {
        let now = self.now();
        if index > now {
            thread::sleep(Duration::from_secs_f64(
                (index - now) as f64 / f64::from(self.rate),
            ));
        }
    }
}

/// One end of a [`cable`] that plays.
pub struct CableOut {
    line: Arc<Line>,
}

/// One end of a [`cable`] that records.
pub struct CableIn {
    line: Arc<Line>,
    noise: Noise,
}

/// An audio cable at `rate`, whose playback end buffers `latency` of
/// audio before it is heard at the capture end.
#[must_use]
pub fn cable(rate: u32, latency: Duration, seed: u64) -> (CableOut, CableIn) {
    let line = Arc::new(Line {
        rate,
        start: Instant::now(),
        latency: (latency.as_secs_f64() * f64::from(rate)) as u64,
        tape: Mutex::new(Tape {
            samples: VecDeque::new(),
            base: 0,
            written: 0,
            read: 0,
        }),
        played: Condvar::new(),
    });
    (
        CableOut {
            line: Arc::clone(&line),
        },
        CableIn {
            line,
            noise: Noise::new(seed, NOISE_LEVEL),
        },
    )
}

impl Playback for CableOut {
    fn rate(&self) -> u32 {
        self.line.rate
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        let end = {
            let mut tape = self.line.tape.lock().expect("cable lock");
            // A device that ran dry starts again one buffer after now;
            // one that has audio left plays on without a gap.
            let now = self.line.now();
            let start = if tape.written > now {
                tape.written
            } else {
                now + self.line.latency
            }
            .max(tape.read);
            let from = tape.base + tape.samples.len() as u64;
            if start > from {
                tape.samples.extend((from..start).map(|_| 0.0));
            }
            tape.samples.extend(samples.iter().copied());
            tape.written = start + samples.len() as u64;
            tape.written
        };
        self.line.played.notify_all();
        // Like a device, take more only once the buffer has room.
        self.line.wait_until(end.saturating_sub(self.line.latency));
        Ok(())
    }

    fn drain(&mut self) -> io::Result<()> {
        let end = self.line.tape.lock().expect("cable lock").written;
        self.line.wait_until(end);
        Ok(())
    }
}

impl Capture for CableIn {
    fn rate(&self) -> u32 {
        self.line.rate
    }

    fn read(&mut self, out: &mut [f32]) -> io::Result<usize> {
        let from = self.line.tape.lock().expect("cable lock").read;
        let to = from + out.len() as u64;
        self.line.wait_until(to);
        let mut tape = self.line.tape.lock().expect("cable lock");
        for x in out.iter_mut() {
            *x = self.noise.next();
        }
        for (i, x) in out.iter_mut().enumerate() {
            let at = from + i as u64;
            if at >= tape.base {
                if let Some(&s) = tape.samples.get((at - tape.base) as usize) {
                    *x += s;
                }
            }
        }
        tape.read = to;
        let drop = (to.saturating_sub(tape.base) as usize).min(tape.samples.len());
        tape.samples.drain(..drop);
        tape.base += drop as u64;
        Ok(out.len())
    }
}

/// An input that hears only faint noise, at the real rate.
pub struct Silence {
    rate: u32,
    start: Option<Instant>,
    read: u64,
    noise: Noise,
}

impl Silence {
    /// Faint noise at `rate`.
    #[must_use]
    pub fn new(rate: u32, seed: u64) -> Self {
        Self {
            rate,
            start: None,
            read: 0,
            noise: Noise::new(seed, NOISE_LEVEL),
        }
    }
}

impl Capture for Silence {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn read(&mut self, out: &mut [f32]) -> io::Result<usize> {
        let start = *self.start.get_or_insert_with(Instant::now);
        self.read += out.len() as u64;
        let due = start + Duration::from_secs_f64(self.read as f64 / f64::from(self.rate));
        let now = Instant::now();
        if due > now {
            thread::sleep(due - now);
        }
        for x in out.iter_mut() {
            *x = self.noise.next();
        }
        Ok(out.len())
    }
}

/// A playback that keeps every sample, without waiting.
#[derive(Clone)]
pub struct Recorder {
    rate: u32,
    samples: Arc<Mutex<Vec<f32>>>,
}

impl Recorder {
    /// A recorder at `rate`.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            samples: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Everything played so far.
    #[must_use]
    pub fn samples(&self) -> Vec<f32> {
        self.samples.lock().expect("recorder lock").clone()
    }
}

impl Playback for Recorder {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        self.samples
            .lock()
            .expect("recorder lock")
            .extend_from_slice(samples);
        Ok(())
    }

    fn drain(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cable_carries_audio_after_its_delay_in_real_time() {
        let rate = 8000;
        let (mut out, mut input) = cable(rate, Duration::from_millis(50), 1);
        let start = Instant::now();
        out.write(&[0.5; 800]).unwrap();
        let mut heard = vec![0.0; 2400];
        let mut got = 0;
        while got < heard.len() {
            got += input.read(&mut heard[got..(got + 160).min(2400)]).unwrap();
        }
        // 2400 samples at 8000 Hz take 300 ms to arrive.
        assert!(start.elapsed() >= Duration::from_millis(290));
        let loud: Vec<usize> = (0..heard.len()).filter(|&i| heard[i] > 0.4).collect();
        assert_eq!(loud.len(), 800);
        // It starts about one buffer (400 samples) in.
        assert!((390..=480).contains(&loud[0]), "starts at {}", loud[0]);
        assert!(heard[..loud[0]].iter().all(|x| x.abs() < 0.01));
    }

    #[test]
    fn noise_is_faint() {
        let mut silence = Silence::new(8000, 3);
        let mut buf = vec![0.0; 80];
        silence.read(&mut buf).unwrap();
        let rms = (buf.iter().map(|x| x * x).sum::<f32>() / 80.0).sqrt();
        assert!(rms > 0.0 && rms < 1e-3);
    }

    #[test]
    fn the_recorder_keeps_everything() {
        let mut rec = Recorder::new(8000);
        rec.write(&[1.0, 2.0]).unwrap();
        rec.write(&[3.0]).unwrap();
        assert_eq!(rec.samples(), [1.0, 2.0, 3.0]);
    }
}
