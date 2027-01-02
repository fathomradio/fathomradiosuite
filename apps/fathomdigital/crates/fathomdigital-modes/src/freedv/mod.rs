//! FreeDV digital voice.
//!
//! The second version of the RADE waveform. A network at the sender turns
//! speech into numbers that are put on the carriers as they are. Networks here
//! turn them into the shape of the speech, and that into sound. Noise makes
//! the speech less clear instead of breaking it off.
//!
//! Written from two sources, both under BSD licences, which are in
//! `assets/freedv/NOTICE.txt` with their versions:
//!
//! - the RADE codec (BSD-2-Clause) for the waveform, the receiver and its
//!   constants, the networks and their weights;
//! - the Opus library (BSD-3-Clause) for the network that makes the sound, and
//!   its weights.
//!
//! The sender finds the features of the speech as the Opus library does, as the
//! networks learned from those.
//!
//! `scripts/pack-freedv.py` made the files with the weights from theirs.
//!
//! Each frame also has one bit that is not speech. A callsign can be sent in
//! these bits, but neither source says how, so it is not shown.

mod decode;
mod find;
mod hear;
mod net;
mod rate;
mod send;
mod signal;
mod speech;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use fathomdigital_core::{ModeError, SampleRate};
use fathomdigital_dsp::Complex32;

use decode::Decoder;
use find::{Finder, Heard};
use net::Weights;
pub use rate::Rate;
pub use send::VoiceSender;
use signal::{Band, RATE_HZ};
use speech::Voice;

/// Samples a second of the speech.
pub const SPEECH_HZ: u32 = 16_000;

const WEIGHTS: &[u8] = include_bytes!("../../assets/freedv/receive.bin");

/// A made-up over of 6 s, in vowels that nobody spoke, with its rate.
#[must_use]
pub fn example() -> (Vec<f32>, SampleRate) {
    // After the 44 octets before the samples.
    let wav = &include_bytes!("../../tests/vectors/freedv.wav")[44..];
    let sample = |two: &[u8]| f32::from(i16::from_le_bytes([two[0], two[1]])) / 32_768.0;
    (wav.chunks_exact(2).map(sample).collect(), SampleRate::HZ_8K)
}

/// What describes 10 ms of speech: 18 numbers for the spectrum, the pitch, and
/// how voiced it is.
type Features = [f32; 20];
const PITCH: usize = 18;
const STEP_S: f32 = 0.01;
/// Sets of features in a frame.
const STEPS: usize = 4;
/// Frames that are kept back, as the end of an over shows only after it began.
const HELD_BACK: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum VoiceEvent {
    /// A signal was found.
    Started,
    /// The next samples at [`SPEECH_HZ`], from -1 to 1.
    Speech(Vec<f32>),
    /// The signal is over.
    Ended {
        /// It said so, instead of fading out.
        finished: bool,
    },
}

/// What is known about the signal that is received.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceSignal {
    /// Signal over noise in 3 kHz.
    pub snr_db: f32,
    /// How far it is above the right frequency.
    pub off_hz: f32,
    /// How fast the sender's sound card is against this one.
    pub clock_ppm: f32,
}

pub struct VoiceReceiver {
    from: Option<(SampleRate, Rate)>,
    band: Band,
    waiting: Vec<Complex32>,
    finder: Finder,
    decoder: Decoder,
    voice: Voice,
    ready: VecDeque<Vec<f32>>,
    receiving: bool,
}

impl Default for VoiceReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceReceiver {
    /// # Panics
    ///
    /// The weights in the program are damaged.
    #[must_use]
    pub fn new() -> Self {
        let mut weights = Weights::read(WEIGHTS).expect("the weights are whole");
        Self {
            from: None,
            band: Band::new(),
            waiting: Vec::new(),
            finder: Finder::new(&mut weights),
            decoder: Decoder::new(&mut weights),
            voice: Voice::new(&mut weights),
            ready: VecDeque::new(),
            receiving: false,
        }
    }

    /// What is received now, if anything is.
    #[must_use]
    pub fn signal(&self) -> Option<VoiceSignal> {
        self.receiving.then(|| VoiceSignal {
            snr_db: self.finder.snr_db(),
            off_hz: self.finder.off_hz(),
            clock_ppm: self.finder.clock_ppm(),
        })
    }

    /// There is a signal, but too far off to be received: about 62.5 Hz too
    /// high (1) or too low (-1).
    #[must_use]
    pub fn mistuned(&self) -> Option<i8> {
        Some(self.finder.carrier_off).filter(|off| *off != 0)
    }

    /// Take in audio from the receiver, set to the sideband that is usual.
    ///
    /// # Errors
    ///
    /// The rate is below 8 kHz.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
    ) -> Result<Vec<VoiceEvent>, ModeError> {
        if rate.hz() < RATE_HZ {
            return Err(ModeError::Message(
                "FreeDV needs at least 8000 samples a second".into(),
            ));
        }
        if self.from.as_ref().is_none_or(|(known, _)| *known != rate) {
            self.from = Some((rate, Rate::new(rate.hz(), RATE_HZ)));
        }
        let mut low = match &mut self.from {
            Some((_, from)) => from.run(samples),
            None => return Ok(Vec::new()),
        };
        // One bad sample would stay in the filters for good.
        for x in &mut low {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
        self.waiting.extend(self.band.run(&low));
        let mut events = Vec::new();
        while self.waiting.len() >= self.finder.wanted() {
            let symbol: Vec<Complex32> = self.waiting.drain(..self.finder.wanted()).collect();
            match self.finder.run(&symbol) {
                None => {}
                Some(Heard::Start) => {
                    self.receiving = true;
                    events.push(VoiceEvent::Started);
                }
                Some(Heard::Frame(numbers)) => {
                    let mut speech = Vec::with_capacity(STEPS * speech::STEP);
                    for features in self.decoder.run(&numbers) {
                        speech.extend(self.voice.say(&features));
                    }
                    self.ready.push_back(speech);
                    if self.ready.len() > HELD_BACK {
                        events.extend(self.ready.pop_front().map(VoiceEvent::Speech));
                    }
                }
                Some(Heard::End) => events.extend(self.end(true)),
                Some(Heard::Lost) => events.extend(self.end(false)),
            }
        }
        Ok(events)
    }

    /// No more audio will come. Gives what was still kept back.
    pub fn finish(&mut self) -> Vec<VoiceEvent> {
        if self.receiving {
            self.end(false)
        } else {
            Vec::new()
        }
    }

    fn end(&mut self, finished: bool) -> Vec<VoiceEvent> {
        self.receiving = false;
        let held = std::mem::take(&mut self.ready);
        // What came just before the end was the end itself.
        let speech = held.into_iter().filter(|_| !finished);
        let mut events: Vec<VoiceEvent> = speech.map(VoiceEvent::Speech).collect();
        events.push(VoiceEvent::Ended { finished });
        self.decoder.forget();
        self.voice.forget();
        events
    }
}
