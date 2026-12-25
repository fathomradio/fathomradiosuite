//! The features of the speech from the numbers on the carriers.

use super::net::{Conv, Gru, Layer, Squeeze, Weights};
use super::signal::NUMBERS;
use super::{Features, PITCH, STEPS};

/// The network was not trained for a higher pitch period.
const LOWEST_PITCH: f32 = -1.4;

/// Every stage sees what all stages before it gave.
pub(super) struct Decoder {
    first: Layer,
    stages: Vec<(Gru, Layer, Conv)>,
    last: Layer,
}

impl Decoder {
    pub(super) fn new(weights: &mut Weights) -> Self {
        let first = weights.layer("dec_v2_dense1");
        debug_assert_eq!(first.inputs(), NUMBERS);
        let mut width = first.outputs();
        let stages = (1..=5)
            .map(|n| {
                let gru = weights.gru(&format!("dec_v2_gru{n}"));
                let gate = weights.layer(&format!("dec_v2_glu{n}"));
                width += gate.outputs();
                let conv = weights.conv(&format!("dec_v2_conv{n}"), width, 1);
                width += conv.outputs();
                (gru, gate, conv)
            })
            .collect();
        let last = weights.layer("dec_v2_output");
        Self {
            first,
            stages,
            last,
        }
    }

    pub(super) fn forget(&mut self) {
        for (gru, _, conv) in &mut self.stages {
            gru.forget();
            conv.forget();
        }
    }

    pub(super) fn run(&mut self, numbers: &[f32]) -> [Features; STEPS] {
        let mut all = self.first.run(numbers, Squeeze::Tanh);
        for (gru, gate, conv) in &mut self.stages {
            gru.run(&all);
            all.extend(gate.gate(&gru.state));
            all.extend(conv.run(&all));
        }
        let out = self.last.run(&all, Squeeze::None);
        // Beside the features, each has the one bit that is not speech.
        let mut features = [[0.0; 20]; STEPS];
        for (to, from) in features.iter_mut().zip(out.chunks_exact(21)) {
            to.copy_from_slice(&from[..20]);
            to[PITCH] = to[PITCH].max(LOWEST_PITCH);
        }
        features
    }
}
