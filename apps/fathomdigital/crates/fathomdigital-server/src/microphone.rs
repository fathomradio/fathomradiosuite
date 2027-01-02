//! Speech of the operator, as the signal of one digital voice transmission.
//!
//! The microphone is open only while the operator transmits.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fathomdigital_audio::{open_input, samples_for, AudioStream, SpscRing};
use fathomdigital_core::SampleRate;
use fathomdigital_modes::freedv::VoiceSender;

use crate::compose::Output;

/// What was said while the radio was being keyed, up to this much, goes out.
/// It also bridges the small differences between two sound devices.
const KEPT: Duration = Duration::from_millis(250);
/// How often the microphone is looked at.
const LOOK: Duration = Duration::from_millis(10);
/// Some sound servers need a second until the first sound comes.
const WAKING: Duration = Duration::from_secs(4);
/// A microphone that gives nothing for this long has stopped.
const STALLED: Duration = Duration::from_secs(1);

/// Where the sound comes from.
enum Input {
    Device {
        ring: Arc<SpscRing<f32>>,
        stream: AudioStream,
    },
    /// Silence in real time, counted in samples since the start.
    Silence { since: Instant, given: usize },
}

/// Gives the signal piece by piece, and its end once the operator is done.
pub(crate) struct Microphone {
    input: Input,
    rate: SampleRate,
    sender: VoiceSender,
    began: Option<Instant>,
    heard: Instant,
    /// The longest time to talk.
    most: Duration,
    /// The operator is done.
    done: Arc<AtomicBool>,
    ended: bool,
}

impl Microphone {
    /// Open `from` for a signal at `to`.
    pub(crate) fn open(
        from: &Output,
        to: SampleRate,
        most: Duration,
        done: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        let name = match from {
            Output::None => None,
            Output::Default => Some(None),
            Output::Device { name } => Some(Some(name.as_str())),
        };
        let (input, rate) = match name {
            None => {
                let since = Instant::now();
                (Input::Silence { since, given: 0 }, SampleRate::HZ_48K)
            }
            Some(name) => {
                let ring = Arc::new(SpscRing::new(samples_for(SampleRate::HZ_48K, 4_000)));
                let stream = open_input(name, Arc::clone(&ring)).map_err(|e| e.to_string())?;
                let hz = stream.format().sample_rate_hz;
                let rate = SampleRate::new(hz).ok_or("the microphone has no rate")?;
                (Input::Device { ring, stream }, rate)
            }
        };
        Ok(Self {
            input,
            rate,
            sender: VoiceSender::new(rate, to),
            began: None,
            heard: Instant::now(),
            most,
            done,
            ended: false,
        })
    }

    /// Wait until the microphone gives sound, so that the radio is not keyed
    /// for one that does not. False when `stop` came first.
    pub(crate) fn wake(&mut self, stop: &AtomicBool) -> Result<bool, String> {
        let Input::Device { ring, stream } = &self.input else {
            return Ok(true);
        };
        let began = Instant::now();
        while ring.is_empty() {
            if stop.load(Ordering::SeqCst) || self.done.load(Ordering::SeqCst) {
                return Ok(false);
            }
            if let Some(fault) = stream.fault() {
                return Err(fault);
            }
            if began.elapsed() > WAKING {
                return Err(format!("{} gives no sound", stream.format().device));
            }
            thread::sleep(LOOK);
        }
        self.heard = Instant::now();
        Ok(true)
    }

    /// The next piece of the signal, which can be empty, or nothing after the
    /// last one. Takes about a hundredth of a second.
    pub(crate) fn next(&mut self) -> Result<Option<Vec<f32>>, String> {
        if self.ended {
            return Ok(None);
        }
        let first = self.began.is_none();
        let began = *self.began.get_or_insert_with(Instant::now);
        if !first {
            thread::sleep(LOOK);
        }
        let mut said = self.hear()?;
        if first {
            let kept = (KEPT.as_secs_f64() * f64::from(self.rate.hz())) as usize;
            said.drain(..said.len().saturating_sub(kept));
        }
        let mut signal = self.sender.push(&said);
        if self.done.load(Ordering::SeqCst) || began.elapsed() >= self.most {
            signal.extend(self.sender.finish());
            self.ended = true;
        }
        Ok(Some(signal))
    }

    fn hear(&mut self) -> Result<Vec<f32>, String> {
        match &mut self.input {
            Input::Silence { since, given } => {
                let now = (since.elapsed().as_secs_f64() * f64::from(self.rate.hz())) as usize;
                let silence = vec![0.0; now - *given];
                *given = now;
                Ok(silence)
            }
            Input::Device { ring, stream } => {
                if let Some(fault) = stream.fault() {
                    return Err(fault);
                }
                let mut said = vec![0.0; ring.len()];
                let count = ring.pop_slice(&mut said);
                said.truncate(count);
                if count > 0 {
                    self.heard = Instant::now();
                } else if self.heard.elapsed() > STALLED {
                    return Err(format!("{} gives no sound", stream.format().device));
                }
                Ok(said)
            }
        }
    }
}
