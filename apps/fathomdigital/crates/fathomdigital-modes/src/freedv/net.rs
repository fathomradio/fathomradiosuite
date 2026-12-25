//! The few kinds of layer that the networks are made of.

use std::collections::HashMap;

/// `out = weights · input + bias`. The weights are kept column by column, so
/// the inner loop runs over the outputs and needs no reordering to be fast.
pub(super) struct Layer {
    outputs: usize,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

/// What squeezes the sums of a layer.
#[derive(Clone, Copy)]
pub(super) enum Squeeze {
    None,
    Tanh,
    Sigmoid,
    Relu,
}

impl Squeeze {
    fn apply(self, values: &mut [f32]) {
        for v in values {
            *v = match self {
                Self::None => *v,
                Self::Tanh => tanh(*v),
                Self::Sigmoid => 0.5 + 0.5 * tanh(0.5 * *v),
                Self::Relu => v.max(0.0),
            };
        }
    }
}

/// A quotient of polynomials that is closer than the rounding of the weights.
fn tanh(x: f32) -> f32 {
    let square = x * x;
    let above = (0.608_630_4 * square + 96.392_36) * square + 952.528;
    let below = (11.886_009 * square + 413.368) * square + 952.724;
    (x * above / below).clamp(-1.0, 1.0)
}

impl Layer {
    pub(super) fn inputs(&self) -> usize {
        self.weights.len() / self.outputs
    }

    pub(super) fn outputs(&self) -> usize {
        self.outputs
    }

    /// The weights of one input, for a layer that is a table.
    pub(super) fn column(&self, input: usize) -> &[f32] {
        &self.weights[input * self.outputs..][..self.outputs]
    }

    pub(super) fn run(&self, input: &[f32], squeeze: Squeeze) -> Vec<f32> {
        debug_assert_eq!(input.len(), self.inputs());
        let mut out = self.bias.clone();
        for (x, column) in input.iter().zip(self.weights.chunks_exact(self.outputs)) {
            for (o, w) in out.iter_mut().zip(column) {
                *o += w * x;
            }
        }
        squeeze.apply(&mut out);
        out
    }

    /// Lets each value through as far as the layer says.
    pub(super) fn gate(&self, input: &[f32]) -> Vec<f32> {
        let mut out = self.run(input, Squeeze::Sigmoid);
        for (o, x) in out.iter_mut().zip(input) {
            *o *= x;
        }
        out
    }
}

/// A gated recurrent unit with its state.
pub(super) struct Gru {
    input: Layer,
    recurrent: Layer,
    pub(super) state: Vec<f32>,
}

impl Gru {
    pub(super) fn forget(&mut self) {
        self.state.fill(0.0);
    }

    pub(super) fn run(&mut self, input: &[f32]) {
        let n = self.state.len();
        let mut from_input = self.input.run(input, Squeeze::None);
        let recurrent = self.recurrent.run(&self.state, Squeeze::None);
        let (gates, new) = from_input.split_at_mut(2 * n);
        for (g, r) in gates.iter_mut().zip(&recurrent) {
            *g += r;
        }
        Squeeze::Sigmoid.apply(gates);
        let (keep, reset) = gates.split_at(n);
        for ((h, r), reset) in new.iter_mut().zip(&recurrent[2 * n..]).zip(reset) {
            *h += r * reset;
        }
        Squeeze::Tanh.apply(new);
        for ((state, h), keep) in self.state.iter_mut().zip(new).zip(keep) {
            *state = keep * *state + (1.0 - keep) * *h;
        }
    }
}

/// A layer that also sees earlier inputs: the last one, or the one `every`
/// steps back.
pub(super) struct Conv {
    layer: Layer,
    /// Oldest first.
    past: Vec<Vec<f32>>,
    every: usize,
}

impl Conv {
    pub(super) fn outputs(&self) -> usize {
        self.layer.outputs()
    }

    pub(super) fn forget(&mut self) {
        for past in &mut self.past {
            past.fill(0.0);
        }
    }

    pub(super) fn run(&mut self, input: &[f32]) -> Vec<f32> {
        let mut all: Vec<f32> = Vec::with_capacity(self.layer.inputs());
        for past in self.past.iter().step_by(self.every) {
            all.extend(past);
        }
        all.extend(input);
        self.past.rotate_left(1);
        if let Some(newest) = self.past.last_mut() {
            newest.copy_from_slice(input);
        }
        self.layer.run(&all, Squeeze::Tanh)
    }
}

/// The layers of a packed file, by name.
pub(super) struct Weights(HashMap<String, Layer>);

/// Takes numbers off the front.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (front, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(front)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn short(&mut self) -> Option<usize> {
        let two = self.take(2)?;
        Some(usize::from(u16::from_le_bytes([two[0], two[1]])))
    }

    fn floats(&mut self, n: usize) -> Option<Vec<f32>> {
        let bytes = self.take(4 * n)?.chunks_exact(4);
        Some(
            bytes
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
        )
    }
}

impl Weights {
    /// Read what `scripts/pack-freedv.py` wrote. None when it is damaged.
    pub(super) fn read(file: &[u8]) -> Option<Self> {
        let mut file = Reader(file.strip_prefix(b"FVW1")?);
        let mut layers = HashMap::new();
        for _ in 0..file.short()? {
            let length = file.byte()?;
            let name = std::str::from_utf8(file.take(length.into())?).ok()?;
            let (inputs, outputs) = (file.short()?, file.short()?);
            let (small, has_bias) = (file.byte()? != 0, file.byte()? != 0);
            let bias = if has_bias {
                file.floats(outputs)?
            } else {
                vec![0.0; outputs]
            };
            let weights = if small {
                let scale = file.floats(outputs)?;
                unpack(file.take(inputs * outputs)?, &scale, inputs)
            } else {
                file.floats(inputs * outputs)?
            };
            let layer = Layer {
                outputs,
                weights,
                bias,
            };
            layers.insert(name.to_string(), layer);
        }
        file.0.is_empty().then_some(Self(layers))
    }

    /// # Panics
    ///
    /// There is no such layer. The files are part of the program, and a test
    /// opens every one.
    pub(super) fn layer(&mut self, name: &str) -> Layer {
        self.0
            .remove(name)
            .unwrap_or_else(|| panic!("no layer {name}"))
    }

    pub(super) fn gru(&mut self, name: &str) -> Gru {
        let recurrent = self.layer(&format!("{name}_recurrent"));
        Gru {
            input: self.layer(&format!("{name}_input")),
            state: vec![0.0; recurrent.inputs()],
            recurrent,
        }
    }

    /// `input` values come at a time. The layer reaches back in steps of
    /// `every` calls.
    pub(super) fn conv(&mut self, name: &str, input: usize, every: usize) -> Conv {
        let layer = self.layer(name);
        let reach = (layer.inputs() / input - 1) * every;
        Conv {
            layer,
            past: vec![vec![0.0; input]; reach],
            every,
        }
    }
}

/// Eight-bit weights in blocks of 8 outputs by 4 inputs, as numbers.
fn unpack(small: &[u8], scale: &[f32], inputs: usize) -> Vec<f32> {
    let outputs = scale.len();
    let mut weights = vec![0.0; inputs * outputs];
    for (n, block) in small.chunks_exact(32).enumerate() {
        let (row, column) = (n / (inputs / 4) * 8, n % (inputs / 4) * 4);
        for (k, w) in block.iter().enumerate() {
            let (r, c) = (row + k / 4, column + k % 4);
            weights[c * outputs + r] = f32::from(w.cast_signed()) * scale[r] * 127.0;
        }
    }
    weights
}
