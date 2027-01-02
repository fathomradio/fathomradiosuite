//! I/Q from a sound input: a radio, a receiver or another program that gives
//! I on the left channel and Q on the right.
//!
//! The radio is tuned at the radio, and the centre can follow its dial. This program only listens to the sound
//! card and has no way to control what is behind it.

use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_audio::{
    input_devices, input_rates, open_input_with, InputChannels, InputOptions, SpscRing,
};
use fathomsdr_core::{Iq, LiveRead, LiveSource, Native};

use crate::dial::Dial;

/// Audio that waits, in values: over a second at 192 kHz.
const RING: usize = 1 << 19;
const POLL: Duration = Duration::from_millis(2);

/// What a stream tells besides its samples.
struct Tell {
    /// Values that did not fit the ring since it opened.
    dropped: Box<dyn Fn() -> u64 + Send>,
    fault: Box<dyn Fn() -> Option<String> + Send>,
}

/// What the middle of the capture is, Hz.
pub enum Center {
    /// Where the operator says it is.
    At(f64),
    /// This far above the dial of the station's radio.
    Above(Dial, f64),
}

impl Center {
    fn hz(&self) -> f64 {
        match self {
            Self::At(hz) => *hz,
            Self::Above(dial, offset) => dial.hz() + offset,
        }
    }
}

pub struct SoundSource {
    ring: Arc<SpscRing<f32>>,
    tell: Tell,
    lost: u64,
    rate: f64,
    center: Center,
    swapped: bool,
    values: Vec<f32>,
    /// Ends the thread that holds the stream, which some systems do not let
    /// move between threads.
    end: Option<(Sender<()>, JoinHandle<()>)>,
}

impl SoundSource {
    /// Open the input called `device`, or the usual one, at `rate`.
    pub fn open(
        device: Option<&str>,
        center: Center,
        rate: f64,
        swapped: bool,
    ) -> Result<Self, String> {
        let options = InputOptions {
            device: device.map(str::to_owned),
            sample_rate_hz: Some(rate as u32),
            channels: InputChannels::Iq,
            ..InputOptions::default()
        };
        let ring = Arc::new(SpscRing::new(RING));
        let (told, opened) = channel();
        let (end, ended) = channel::<()>();
        let to = Arc::clone(&ring);
        let thread = thread::spawn(move || match open_input_with(&options, to) {
            Ok(stream) => {
                let _ = told.send(Ok((stream.health(), stream.format().sample_rate_hz)));
                let _ = ended.recv();
            }
            Err(why) => {
                let _ = told.send(Err(why.to_string()));
            }
        });
        let (health, got) = opened
            .recv()
            .map_err(|_| "the sound input did not open")??;
        if f64::from(got) != rate {
            return Err(format!("the sound input runs at {got} samples a second"));
        }
        let faults = health.clone();
        let tell = Tell {
            dropped: Box::new(move || health.dropped()),
            fault: Box::new(move || faults.fault()),
        };
        let mut source = Self::new(ring, tell, center, rate, swapped);
        source.end = Some((end, thread));
        Ok(source)
    }

    fn new(ring: Arc<SpscRing<f32>>, tell: Tell, center: Center, rate: f64, swapped: bool) -> Self {
        Self {
            ring,
            tell,
            lost: 0,
            rate,
            center,
            swapped,
            values: Vec::new(),
            end: None,
        }
    }
}

impl Drop for SoundSource {
    fn drop(&mut self) {
        if let Some((end, thread)) = self.end.take() {
            drop(end);
            let _ = thread.join();
        }
    }
}

impl LiveSource for SoundSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_hz(&self) -> f64 {
        self.center.hz()
    }

    fn gain_db(&self) -> Option<f64> {
        None
    }

    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String> {
        let until = Instant::now() + timeout;
        loop {
            // Looked at before the samples, so that what came before a fault is read.
            let fault = (self.tell.fault)();
            let dropped = (self.tell.dropped)();
            if dropped > self.lost {
                self.lost = dropped;
                // What waited is from before the loss and goes with it.
                self.values.resize(RING, 0.0);
                let _ = self.ring.pop_slice(&mut self.values);
                return Ok(LiveRead::Lost);
            }
            self.values.resize(buf.len() * 2, 0.0);
            let got = self.ring.pop_slice(&mut self.values) / 2;
            if got > 0 {
                let pairs = self.values.as_chunks::<2>().0;
                for (to, &[left, right]) in buf.iter_mut().zip(&pairs[..got]) {
                    *to = if self.swapped {
                        [right, left]
                    } else {
                        [left, right]
                    };
                }
                return Ok(LiveRead::Samples(got));
            }
            if let Some(why) = fault {
                return Err(why);
            }
            if Instant::now() >= until {
                return Ok(LiveRead::Nothing);
            }
            thread::sleep(POLL);
        }
    }

    fn tune(&mut self, _: f64) -> Result<(), String> {
        Err("a sound input cannot be tuned. Tune the radio and start again".into())
    }

    fn set_gain(&mut self, _: Option<f64>) -> Result<(), String> {
        Err("a sound input has no gain. Set the level at the radio or the system".into())
    }

    fn native(&self) -> Native {
        Native::F32
    }
}

/// The inputs with two channels and their rates.
fn list_sound() -> Result<(), String> {
    let mut any = false;
    for device in input_devices().map_err(|e| e.to_string())? {
        // One without two channels has no rates for I/Q.
        let rates = input_rates(None, Some(&device.name), InputChannels::Iq).unwrap_or_default();
        if rates.is_empty() {
            continue;
        }
        any = true;
        let rates: Vec<String> = rates.iter().map(u32::to_string).collect();
        println!("live:sound={} | {}", device.name, rates.join(" "));
    }
    if !any {
        println!("no sound input with two channels");
    }
    Ok(())
}

/// `fathomsdr inputs`: sound inputs, and receivers in a build with SoapySDR.
/// A computer without sound can still have a receiver.
pub fn list() -> Result<(), String> {
    let sound = list_sound();
    #[cfg(feature = "soapy")]
    for (name, label) in fathom_receivers::soapy::list()? {
        println!("live:soapy={name} | {label}");
    }
    sound
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use super::*;

    const SOON: Duration = Duration::from_millis(5);

    #[test]
    fn pairs_come_in_order_and_a_loss_and_a_fault_are_told() {
        let ring = Arc::new(SpscRing::new(64));
        let (dropped, gone) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let tell = |dropped: &Arc<AtomicU64>, gone: &Arc<AtomicBool>| {
            let (dropped, gone) = (Arc::clone(dropped), Arc::clone(gone));
            Tell {
                dropped: Box::new(move || dropped.load(Ordering::Relaxed)),
                fault: Box::new(move || gone.load(Ordering::Relaxed).then(|| "unplugged".into())),
            }
        };
        let mut source = SoundSource::new(
            Arc::clone(&ring),
            tell(&dropped, &gone),
            Center::At(7e6),
            48_000.0,
            false,
        );
        let mut buf = [[0.0; 2]; 4];
        assert_eq!(source.read(&mut buf, SOON), Ok(LiveRead::Nothing));
        assert!(ring.push_slice(&[0.1, 0.2, 0.3, 0.4]) > 0);
        assert_eq!(source.read(&mut buf, SOON), Ok(LiveRead::Samples(2)));
        assert_eq!(buf[..2], [[0.1, 0.2], [0.3, 0.4]]);
        source.swapped = true;
        assert!(ring.push_slice(&[0.1, 0.2]) > 0);
        assert_eq!(source.read(&mut buf, SOON), Ok(LiveRead::Samples(1)));
        assert_eq!(buf[0], [0.2, 0.1]);
        // The loss is told once, and nothing from before it follows.
        assert!(ring.push_slice(&[0.5, 0.5]) > 0);
        dropped.store(6, Ordering::Relaxed);
        assert_eq!(source.read(&mut buf, SOON), Ok(LiveRead::Lost));
        assert_eq!(source.read(&mut buf, SOON), Ok(LiveRead::Nothing));
        // The last samples come before the fault.
        assert!(ring.push_slice(&[0.7, 0.8]) > 0);
        gone.store(true, Ordering::Relaxed);
        assert_eq!(source.read(&mut buf, SOON), Ok(LiveRead::Samples(1)));
        assert_eq!(source.read(&mut buf, SOON), Err("unplugged".into()));
        assert!(source.tune(7.1e6).is_err() && source.set_gain(None).is_err());
        assert_eq!(source.center_hz(), 7e6);
    }
}
