//! The other direction, for test recordings only. The program cannot send.
//!
//! Its weights are not in this repository. `scripts/pack-freedv.py` makes the
//! file from `rade_enc_v2_data.c`.

use super::net::{Conv, Gru, Layer, Squeeze, Weights};
use super::{Features, STEPS};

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
