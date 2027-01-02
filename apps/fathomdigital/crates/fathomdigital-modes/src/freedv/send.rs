//! Speech as a signal to send.

use fathomdigital_core::SampleRate;
use fathomdigital_dsp::Complex32;

use super::hear::Ear;
use super::net::{Conv, Gru, Layer, Squeeze, Weights};
use super::signal::{Band, Carriers};
use super::speech::STEP;
use super::{Features, Rate, SPEECH_HZ, STEPS};

pub(super) const WEIGHTS: &[u8] = include_bytes!("../../assets/freedv/send.bin");
/// Leaves every peak of the carriers below 1.
const LEVEL: f32 = 0.9;

/// Turns speech into the signal of one over, as it is spoken.
pub struct VoiceSender {
    hz: usize,
    from: Rate,
    ear: Ear,
    encoder: Encoder,
    carriers: Carriers,
    band: Band,
    to: Rate,
    speech: Vec<f32>,
    features: Vec<Features>,
}

impl VoiceSender {
    /// For speech at `from`, and a signal at `to`.
    ///
    /// # Panics
    ///
    /// The weights in the program are damaged.
    #[must_use]
    pub fn new(from: SampleRate, to: SampleRate) -> Self {
        let mut weights = Weights::read(WEIGHTS).expect("the weights are whole");
        Self {
            hz: from.hz() as usize,
            from: Rate::new(from.hz(), SPEECH_HZ),
            ear: Ear::new(&mut weights),
            encoder: Encoder::new(&mut weights),
            carriers: Carriers::new(),
            band: Band::sent(),
            to: Rate::new(super::signal::RATE_HZ, to.hz()),
            speech: Vec::new(),
            features: Vec::new(),
        }
    }

    /// The signal for what is complete of `speech`, from -1 to 1. It comes in
    /// pieces of 40 ms.
    pub fn push(&mut self, speech: &[f32]) -> Vec<f32> {
        // One bad sample would stay in the filters for good.
        let whole: Vec<f32> = speech
            .iter()
            .map(|x| if x.is_finite() { *x } else { 0.0 })
            .collect();
        self.speech.extend(self.from.run(&whole));
        let mut out = Vec::new();
        let ready = self.speech.len() - self.speech.len() % STEP;
        let speech: Vec<f32> = self.speech.drain(..ready).collect();
        for step in speech.chunks_exact(STEP) {
            self.features.push(self.ear.run(step));
            if self.features.len() == STEPS {
                let numbers = self.encoder.run(&self.features);
                self.features.clear();
                let frame = self.carriers.frame(&numbers);
                out.extend(self.shape(&frame));
            }
        }
        out
    }

    /// The rest of the speech, and the end that receivers know an over by.
    pub fn finish(&mut self) -> Vec<f32> {
        // Silence brings out what is still in the filters.
        let mut out = self.push(&vec![0.0; self.hz / 20]);
        let end = self.carriers.end();
        out.extend(self.shape(&end));
        out.extend(self.shape(&[Complex32::default(); 160]));
        out
    }

    fn shape(&mut self, signal: &[Complex32]) -> Vec<f32> {
        let real: Vec<f32> = signal.iter().map(|x| x.re).collect();
        // The band leaves half of a real signal.
        let level = |x: &Complex32| (2.0 * LEVEL * x.re).clamp(-1.0, 1.0);
        let shaped: Vec<f32> = self.band.run(&real).iter().map(level).collect();
        self.to.run(&shaped)
    }
}

/// The network that turns features into the numbers on the carriers.
pub(super) struct Encoder {
    first: Layer,
    stages: Vec<(Gru, Conv)>,
    last: Layer,
}

impl Encoder {
    pub(super) fn new(weights: &mut Weights) -> Self {
        let first = weights.layer("enc_v2_dense1");
        let mut width = first.outputs();
        let stages = (1..=5)
            .map(|n| {
                let gru = weights.gru(&format!("enc_v2_gru{n}"));
                width += gru.state.len();
                let every = if n == 1 { 1 } else { 2 };
                let conv = weights.conv(&format!("enc_v2_conv{n}"), width, every);
                width += conv.outputs();
                (gru, conv)
            })
            .collect();
        let last = weights.layer("enc_v2_zdense");
        Self {
            first,
            stages,
            last,
        }
    }

    pub(super) fn run(&mut self, features: &[Features]) -> Vec<f32> {
        assert_eq!(features.len(), STEPS);
        let input: Vec<f32> = features
            .iter()
            .flat_map(|f| f.iter().copied().chain([-1.0]))
            .collect();
        let mut all = self.first.run(&input, Squeeze::Tanh);
        for (gru, conv) in &mut self.stages {
            gru.run(&all);
            all.extend_from_slice(&gru.state);
            all.extend(conv.run(&all));
        }
        self.last.run(&all, Squeeze::None)
    }
}
