//! The keyed tone on a sound card.

use std::io;
use std::sync::Arc;

use fathom_audio::{AudioStream, SpscRing};

use crate::keyer::ToneOut;

struct Card {
    ring: Arc<SpscRing<f32>>,
    stream: AudioStream,
}

/// Sound card outputs the tone can go to, by the names [`open_card`] takes.
///
/// # Errors
///
/// When the system cannot list them.
pub fn outputs() -> Result<Vec<String>, String> {
    let devices = fathom_audio::output_devices().map_err(|err| err.to_string())?;
    Ok(devices.into_iter().map(|device| device.label).collect())
}

/// Open the named output, or the default one.
///
/// # Errors
///
/// When there is no such device or it cannot be opened.
pub fn open_card(name: Option<&str>) -> Result<Box<dyn ToneOut>, String> {
    let ring = Arc::new(SpscRing::new(1 << 14));
    let stream =
        fathom_audio::open_output(name, Arc::clone(&ring)).map_err(|err| err.to_string())?;
    Ok(Box::new(Card { ring, stream }))
}

impl ToneOut for Card {
    fn rate(&self) -> u32 {
        self.stream.format().sample_rate_hz
    }

    fn queued(&mut self) -> io::Result<usize> {
        match self.stream.fault() {
            Some(fault) => Err(io::Error::other(fault)),
            None => Ok(self.ring.len()),
        }
    }

    fn write(&mut self, samples: &[f32]) -> io::Result<()> {
        if self.ring.push_slice(samples) < samples.len() {
            return Err(io::Error::other("the sound card fell behind"));
        }
        Ok(())
    }
}
