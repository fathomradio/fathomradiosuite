use std::collections::HashMap;
use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftDirection, FftPlanner};

/// Complex transforms of any length, planned once for each.
///
/// Neither direction is scaled.
#[derive(Default)]
pub struct Transforms {
    plans: HashMap<(usize, bool), Arc<dyn Fft<f32>>>,
}

impl Transforms {
    /// The plan for `len` points, from frequency to time if `inverse`.
    pub fn plan(&mut self, len: usize, inverse: bool) -> Transform {
        let direction = if inverse {
            FftDirection::Inverse
        } else {
            FftDirection::Forward
        };
        let plan = self
            .plans
            .entry((len, inverse))
            .or_insert_with(|| FftPlanner::new().plan_fft(len, direction));
        Transform(Arc::clone(plan))
    }
}

/// One planned transform. Clones share the plan.
#[derive(Clone)]
pub struct Transform(Arc<dyn Fft<f32>>);

impl Transform {
    /// Transform `values` in place. Their number must be the planned length.
    pub fn run(&self, values: &mut [Complex32]) {
        assert_eq!(values.len(), self.0.len(), "length of the transform");
        self.0.process(values);
    }
}
