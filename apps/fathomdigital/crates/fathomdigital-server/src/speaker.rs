//! Decoded speech on a sound output of this computer, for the operator to hear.
//!
//! It never goes to the output that feeds the radio, which would put what was
//! received back on the air.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Duration;

use fathomdigital_audio::{open_output, output_devices, samples_for, SpscRing};
use fathomdigital_core::SampleRate;
use fathomdigital_modes::freedv::{Rate, SPEECH_HZ};
use serde::Deserialize;

/// Played before speech that comes after a pause, so that the next piece is
/// there in time.
const LEAD_MS: u32 = 120;
/// When so much waits, the card is slower than the sender, and a piece is left
/// out.
const MOST_MS: u32 = 600;
/// How often the device is looked at.
const LOOK: Duration = Duration::from_millis(50);

/// The output that feeds the radio.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RadioOutput {
    Default,
    Device { name: String },
}

/// Refuse `name` when it feeds the radio. `default` is the system's default
/// output.
fn may_play(name: &str, radio: Option<&RadioOutput>, default: Option<&str>) -> Result<(), String> {
    let feeds = match radio {
        None => None,
        Some(RadioOutput::Default) => default,
        Some(RadioOutput::Device { name }) => Some(name.as_str()),
    };
    if feeds == Some(name) {
        return Err(format!(
            "{name} feeds the radio, so speech is not played there"
        ));
    }
    Ok(())
}

/// The device is held by a thread of its own, as not every system lets it move
/// from one thread to another.
pub(crate) struct Speaker {
    ring: Arc<SpscRing<f32>>,
    /// Why the device stopped, once it did.
    fault: mpsc::Receiver<String>,
    over: Arc<AtomicBool>,
    rate: SampleRate,
    to: Rate,
}

impl Speaker {
    pub(crate) fn open(name: &str, radio: Option<&RadioOutput>) -> Result<Self, String> {
        let devices = output_devices().map_err(|e| e.to_string())?;
        let default = devices.iter().find(|d| d.is_default);
        may_play(name, radio, default.map(|d| d.label.as_str()))?;
        let ring = Arc::new(SpscRing::new(samples_for(SampleRate::HZ_48K, 1_000)));
        let over = Arc::new(AtomicBool::new(false));
        let (opened, open) = mpsc::channel();
        let (failed, fault) = mpsc::channel();
        let (name, waiting, stop) = (name.to_string(), Arc::clone(&ring), Arc::clone(&over));
        thread::spawn(move || {
            let stream = match open_output(Some(&name), waiting) {
                Ok(stream) => stream,
                Err(e) => return drop(opened.send(Err(e.to_string()))),
            };
            let _ = opened.send(Ok(stream.format().sample_rate_hz));
            while !stop.load(Ordering::SeqCst) {
                if let Some(why) = stream.fault() {
                    return drop(failed.send(why));
                }
                thread::sleep(LOOK);
            }
        });
        let hz = open.recv().map_err(|e| e.to_string())??;
        let rate = SampleRate::new(hz).ok_or("the device has no rate")?;
        Ok(Self {
            ring,
            fault,
            over,
            rate,
            to: Rate::new(SPEECH_HZ, hz),
        })
    }

    /// Play `speech` after what is waiting. Never waits itself.
    pub(crate) fn say(&mut self, speech: &[f32]) -> Result<(), String> {
        if let Ok(fault) = self.fault.try_recv() {
            return Err(fault);
        }
        queue(&self.ring, &self.to.run(speech), self.rate);
        Ok(())
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
    }
}

fn queue(ring: &SpscRing<f32>, speech: &[f32], rate: SampleRate) {
    if ring.is_empty() {
        let _ = ring.push_slice(&vec![0.0; samples_for(rate, LEAD_MS)]);
    }
    if ring.len() + speech.len() <= samples_for(rate, MOST_MS) {
        let _ = ring.push_slice(speech);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_never_goes_to_the_radio() {
        let named = |name: &str| RadioOutput::Device { name: name.into() };
        assert!(may_play("Headphones", None, Some("Headphones")).is_ok());
        assert!(may_play("Headphones", Some(&named("Radio")), Some("Headphones")).is_ok());
        assert!(may_play("Radio", Some(&named("Radio")), None).is_err());
        let default = Some(&RadioOutput::Default);
        assert!(may_play("Card", default, Some("Card")).is_err());
        assert!(may_play("Headphones", default, Some("Card")).is_ok());
    }

    #[test]
    fn a_pause_gets_a_lead_and_a_slow_card_does_not_fall_behind() {
        let ring = SpscRing::new(48_000);
        let rate = SampleRate::HZ_48K;
        let piece = vec![0.5; 1_920];
        queue(&ring, &piece, rate);
        assert_eq!(ring.len(), samples_for(rate, LEAD_MS) + piece.len());
        for _ in 0..100 {
            queue(&ring, &piece, rate);
        }
        let most = samples_for(rate, MOST_MS);
        assert!((most - piece.len()..=most).contains(&ring.len()));
    }
}
