//! One operator-started transmission.
//!
//! The samples exist and the sound device is open before the transmitter is
//! asked for, so nothing that can fail early leaves the radio keyed. The
//! [`RigLink`] is armed, keyed, and released when the audio has played. It is
//! also released when the operator stops, when the sound device fails, by the
//! watchdog, and when it is dropped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fathomdigital_audio::{open_output, samples_for, AudioStream, SpscRing};
use fathomdigital_core::SampleRate;
use fathomdigital_rig::{Cat, RigLink};

/// Audio handed over at once. A stop is seen this often.
const CHUNK: Duration = Duration::from_millis(20);
/// Audio kept waiting for the sound device.
const AHEAD: Duration = Duration::from_millis(250);
/// A device that takes nothing for this long has stopped.
const STALLED: Duration = Duration::from_secs(1);

/// Where transmit audio is played.
pub trait Playback {
    /// Rate [`write`](Self::write) takes.
    fn rate(&self) -> SampleRate;

    /// Queue `samples`, waiting while enough are queued already.
    fn write(&mut self, samples: &[f32]) -> Result<(), String>;

    /// Wait until the queue has been played.
    fn drain(&mut self) -> Result<(), String>;
}

/// A sound device.
pub struct Card {
    ring: Arc<SpscRing<f32>>,
    stream: AudioStream,
    rate: SampleRate,
}

impl Card {
    /// Open the default output, or the named one.
    pub fn open(name: Option<&str>) -> Result<Self, String> {
        let ring = Arc::new(SpscRing::new(samples_for(SampleRate::HZ_48K, 1_000)));
        let stream = open_output(name, Arc::clone(&ring)).map_err(|e| e.to_string())?;
        let rate =
            SampleRate::new(stream.format().sample_rate_hz).ok_or("the device has no rate")?;
        Ok(Self { ring, stream, rate })
    }

    /// Name of the device.
    #[must_use]
    pub fn device(&self) -> &str {
        &self.stream.format().device
    }

    /// Wait until at most `level` samples are queued.
    fn wait_for(&self, level: usize) -> Result<(), String> {
        let (mut least, mut moved) = (self.ring.len(), Instant::now());
        loop {
            if let Some(fault) = self.stream.fault() {
                return Err(fault);
            }
            let queued = self.ring.len();
            if queued <= level {
                return Ok(());
            }
            if queued < least {
                (least, moved) = (queued, Instant::now());
            } else if moved.elapsed() > STALLED {
                return Err(format!("{} stopped taking audio", self.device()));
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Playback for Card {
    fn rate(&self) -> SampleRate {
        self.rate
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        self.wait_for(count(self.rate, AHEAD))?;
        if self.ring.push_slice(samples) < samples.len() {
            return Err(format!("{} is behind", self.device()));
        }
        Ok(())
    }

    fn drain(&mut self) -> Result<(), String> {
        self.wait_for(0)
    }
}

/// Plays nothing, in real time. For checking a station without a sound device.
pub struct Silent {
    until: Instant,
}

impl Default for Silent {
    fn default() -> Self {
        Self {
            until: Instant::now(),
        }
    }
}

impl Playback for Silent {
    fn rate(&self) -> SampleRate {
        SampleRate::HZ_12K
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        let now = Instant::now();
        thread::sleep(self.until.saturating_duration_since(now + AHEAD));
        self.until = self.until.max(now) + length(samples.len(), self.rate());
        Ok(())
    }

    fn drain(&mut self) -> Result<(), String> {
        thread::sleep(self.until.saturating_duration_since(Instant::now()));
        Ok(())
    }
}

/// Waits around the audio while keyed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// From keying to the first sample.
    pub lead: Duration,
    /// From the last queued sample to unkeying. Covers the device's own buffer.
    pub tail: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            lead: Duration::from_millis(100),
            tail: Duration::from_millis(200),
        }
    }
}

impl Timing {
    /// How long the radio is keyed for `samples` at `rate`.
    #[must_use]
    pub fn keyed(&self, samples: usize, rate: SampleRate) -> Duration {
        self.lead + length(samples, rate) + self.tail
    }
}

/// How a transmission ended. The radio is unkeyed after each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// All of it was played.
    Sent,
    /// The operator stopped it, or the process was told to end.
    Stopped,
    /// The watchdog ended it.
    Watchdog,
    /// The station ended it.
    Station,
}

/// Key `rig`, play `samples`, and unkey.
///
/// `rig` has to be armed. Setting `stop` ends the transmission within a few
/// hundredths of a second.
///
/// # Errors
///
/// The radio could not be keyed or unkeyed, or the sound device failed. The
/// radio has been told to unkey in every case.
pub fn transmit(
    rig: &mut RigLink,
    playback: &mut dyn Playback,
    samples: &[f32],
    timing: Timing,
    stop: &AtomicBool,
) -> Result<Outcome, String> {
    let mut chunks = samples.chunks(count(playback.rate(), CHUNK).max(1));
    let mut next = || Ok(chunks.next().map(<[f32]>::to_vec));
    transmit_from(rig, playback, &mut next, timing, stop)
}

/// The next samples, which can be none for now, or nothing when it is over.
pub(crate) type Next<'a> = dyn FnMut() -> Result<Option<Vec<f32>>, String> + 'a;

/// Like [`transmit`], for audio that is made while it is sent. `next` must not
/// take longer than a few hundredths of a second.
pub(crate) fn transmit_from(
    rig: &mut RigLink,
    playback: &mut dyn Playback,
    next: &mut Next<'_>,
    timing: Timing,
    stop: &AtomicBool,
) -> Result<Outcome, String> {
    if stop.load(Ordering::SeqCst) {
        return Ok(Outcome::Stopped);
    }
    let (trips, ended) = (rig.watchdog_trips(), rig.ended_by_others());
    let played = rig
        .set_ptt(true)
        .map_err(|e| e.to_string())
        .and_then(|()| play(rig, playback, next, timing, stop));
    let watchdog = rig.watchdog_trips() > trips;
    let station = rig.ended_by_others() > ended;
    // Unkeying comes first, whatever else went wrong.
    let released = rig.set_ptt(false).map_err(|e| e.to_string());
    let whole = played?;
    released?;
    Ok(if watchdog {
        Outcome::Watchdog
    } else if station {
        Outcome::Station
    } else if whole {
        Outcome::Sent
    } else {
        Outcome::Stopped
    })
}

/// Whether everything was played with the radio keyed throughout.
fn play(
    rig: &mut RigLink,
    playback: &mut dyn Playback,
    next: &mut Next<'_>,
    timing: Timing,
    stop: &AtomicBool,
) -> Result<bool, String> {
    let mut going = || Ok(!stop.load(Ordering::SeqCst) && rig.ptt().map_err(|e| e.to_string())?);
    let wait = |time: Duration, going: &mut dyn FnMut() -> Result<bool, String>| {
        let until = Instant::now() + time;
        while going()? {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok::<bool, String>(true);
            }
            thread::sleep(left.min(CHUNK));
        }
        Ok(false)
    };
    if !wait(timing.lead, &mut going)? {
        return Ok(false);
    }
    while let Some(samples) = next()? {
        for chunk in samples.chunks(count(playback.rate(), CHUNK).max(1)) {
            if !going()? {
                return Ok(false);
            }
            playback.write(chunk)?;
        }
        if samples.is_empty() && !going()? {
            return Ok(false);
        }
    }
    playback.drain()?;
    wait(timing.tail, &mut going)
}

fn count(rate: SampleRate, time: Duration) -> usize {
    (f64::from(rate.hz()) * time.as_secs_f64()) as usize
}

fn length(samples: usize, rate: SampleRate) -> Duration {
    Duration::from_secs_f64(samples as f64 / f64::from(rate.hz()))
}

#[cfg(test)]
mod tests {
    use fathom_rig::ptt::FakePtt;
    use fathom_rig::{Link, PttSwitch};

    use super::*;

    /// Records what was played, and how the radio was keyed at the time.
    struct Tape {
        heard: Vec<f32>,
        keyed: Vec<bool>,
        ptt: FakePtt,
        fail_after: usize,
    }

    impl Playback for Tape {
        fn rate(&self) -> SampleRate {
            SampleRate::HZ_12K
        }

        fn write(&mut self, samples: &[f32]) -> Result<(), String> {
            if self.heard.len() >= self.fail_after {
                return Err("the cable came out".into());
            }
            self.heard.extend_from_slice(samples);
            self.keyed.push(self.ptt.is_keyed());
            thread::sleep(Duration::from_millis(2));
            Ok(())
        }

        fn drain(&mut self) -> Result<(), String> {
            Ok(())
        }
    }

    const TIMING: Timing = Timing {
        lead: Duration::from_millis(20),
        tail: Duration::from_millis(20),
    };

    fn armed(max_key: Duration) -> (RigLink, FakePtt, Tape) {
        let ptt = FakePtt::new();
        let mut rig = RigLink::new(Link::Standalone {
            reason: "test".into(),
        });
        rig.arm(PttSwitch::new(Box::new(ptt.clone()), max_key).unwrap());
        let tape = Tape {
            heard: Vec::new(),
            keyed: Vec::new(),
            ptt: ptt.clone(),
            fail_after: usize::MAX,
        };
        (rig, ptt, tape)
    }

    fn keys(ptt: &FakePtt) -> usize {
        ptt.log().iter().filter(|(on, _)| *on).count()
    }

    #[test]
    fn every_sample_goes_out_keyed_and_the_radio_is_released() {
        let (mut rig, ptt, mut tape) = armed(Duration::from_secs(5));
        let samples: Vec<f32> = (0..5000).map(|n| n as f32).collect();
        let stop = AtomicBool::new(false);
        let outcome = transmit(&mut rig, &mut tape, &samples, TIMING, &stop);
        assert_eq!(outcome, Ok(Outcome::Sent));
        assert_eq!(tape.heard, samples);
        assert!(tape.keyed.iter().all(|keyed| *keyed));
        assert!(!ptt.is_keyed());
        assert_eq!(keys(&ptt), 1);
    }

    #[test]
    fn a_stop_the_watchdog_and_a_failed_device_all_release() {
        let long = vec![0.0; 12_000 * 60];
        let running = AtomicBool::new(false);

        let (mut rig, ptt, mut tape) = armed(Duration::from_secs(5));
        let stop = AtomicBool::new(false);
        let outcome = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(100));
                stop.store(true, Ordering::SeqCst);
            });
            transmit(&mut rig, &mut tape, &long, TIMING, &stop)
        });
        assert_eq!(outcome, Ok(Outcome::Stopped));
        assert!(!ptt.is_keyed());
        assert!(tape.heard.len() < long.len());

        let (mut rig, ptt, mut tape) = armed(Duration::from_millis(150));
        let outcome = transmit(&mut rig, &mut tape, &long, TIMING, &running);
        assert_eq!(outcome, Ok(Outcome::Watchdog));
        assert!(!ptt.is_keyed());
        assert!(tape.heard.len() < long.len());

        let (mut rig, ptt, mut tape) = armed(Duration::from_secs(5));
        tape.fail_after = 2400;
        let outcome = transmit(&mut rig, &mut tape, &long, TIMING, &running);
        assert_eq!(outcome, Err("the cable came out".into()));
        assert!(!ptt.is_keyed());
    }

    #[test]
    fn nothing_is_keyed_when_stopped_first_unarmed_or_refused() {
        let (mut rig, ptt, mut tape) = armed(Duration::from_secs(5));
        let stopped = AtomicBool::new(true);
        let outcome = transmit(&mut rig, &mut tape, &[0.0], TIMING, &stopped);
        assert_eq!(outcome, Ok(Outcome::Stopped));
        assert_eq!(keys(&ptt), 0);

        let running = AtomicBool::new(false);
        rig.disarm().unwrap();
        assert!(transmit(&mut rig, &mut tape, &[0.0], TIMING, &running).is_err());
        assert_eq!(keys(&ptt), 0);

        let (mut rig, ptt, mut tape) = armed(Duration::from_secs(5));
        ptt.fail_keying(true);
        assert!(transmit(&mut rig, &mut tape, &[0.0], TIMING, &running).is_err());
        assert!(!ptt.is_keyed());
        assert!(tape.heard.is_empty());
    }

    #[test]
    fn the_silent_output_keeps_real_time() {
        let mut silent = Silent::default();
        let started = Instant::now();
        for _ in 0..30 {
            silent.write(&[0.0; 240]).unwrap();
        }
        silent.drain().unwrap();
        let took = started.elapsed();
        assert!(took >= Duration::from_millis(590), "{took:?}");
        assert_eq!(
            Timing::default().keyed(12_000, silent.rate()),
            Duration::from_millis(1_300)
        );
    }
}
