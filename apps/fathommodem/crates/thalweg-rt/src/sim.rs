// SPDX-License-Identifier: GPL-2.0-or-later

//! The simulator's measurement, run through the threaded pipeline.
//!
//! The source plays the burst through the simulated channel in blocks,
//! as a sound card would deliver it. The stages are the receiver, a
//! framer in the place of the FEC decoder, and a pass-through in the
//! place of the link layer. The decided bits, and so the measurement,
//! are the same as [`thalweg_sim::measure`] gives, threaded or not.

use std::time::Duration;

use thalweg_sim::{
    prepare, score, Channel, ChannelConfig, Measurement, SimError, StreamReceiver, StreamingModem,
    Trial,
};

use crate::pipeline::{run, OverrunEvent, PipelineReport, RuntimeConfig};
use crate::stage::{Paced, Source, Stage};

/// Length of one audio block, in milliseconds.
pub const BLOCK_MS: u32 = 20;

/// Plays a burst through the channel in blocks of [`BLOCK_MS`].
///
/// The output lines up with the input, as [`Channel::run`] gives it: the
/// channel's start-up delay is dropped from the front and made up with
/// silence at the end.
pub struct ChannelSource {
    tx: Vec<f64>,
    position: usize,
    block: usize,
    channel: Channel,
    to_skip: usize,
    tail_done: bool,
}

impl ChannelSource {
    /// Play `tx` through `channel` at `sample_rate`.
    #[must_use]
    pub fn new(tx: Vec<f64>, channel: Channel, sample_rate: u32) -> Self {
        let to_skip = channel.latency();
        Self {
            tx,
            position: 0,
            block: (sample_rate * BLOCK_MS / 1000).max(1) as usize,
            channel,
            to_skip,
            tail_done: false,
        }
    }
}

impl Source for ChannelSource {
    type Item = Vec<f64>;

    fn name(&self) -> &'static str {
        "capture"
    }

    fn next_item(&mut self) -> Option<Vec<f64>> {
        loop {
            let mut out = if self.position < self.tx.len() {
                let end = (self.position + self.block).min(self.tx.len());
                let out = self.channel.process(&self.tx[self.position..end]);
                self.position = end;
                out
            } else if !self.tail_done {
                self.tail_done = true;
                self.channel.process(&vec![0.0; self.channel.latency()])
            } else {
                return None;
            };
            let skip = self.to_skip.min(out.len());
            out.drain(..skip);
            self.to_skip -= skip;
            if !out.is_empty() {
                return Some(out);
            }
        }
    }
}

/// Runs a stream receiver on audio blocks.
pub struct DemodStage<R> {
    receiver: R,
}

impl<R> DemodStage<R> {
    /// Wrap `receiver`.
    pub fn new(receiver: R) -> Self {
        Self { receiver }
    }
}

impl<R: StreamReceiver + Send> Stage for DemodStage<R> {
    type In = Vec<f64>;
    type Out = Vec<bool>;

    fn name(&self) -> &'static str {
        "demod"
    }

    fn process(&mut self, input: Vec<f64>, out: &mut Vec<Vec<bool>>) {
        let mut bits = Vec::new();
        self.receiver.push(&input, &mut bits);
        if !bits.is_empty() {
            out.push(bits);
        }
    }
}

/// Collects bits into frames. It stands where the FEC decoder goes.
pub struct FrameStage {
    frame_bits: usize,
    pending: Vec<bool>,
}

impl FrameStage {
    /// Frames of `frame_bits` bits. Zero is treated as one.
    #[must_use]
    pub fn new(frame_bits: usize) -> Self {
        Self {
            frame_bits: frame_bits.max(1),
            pending: Vec::new(),
        }
    }
}

impl Stage for FrameStage {
    type In = Vec<bool>;
    type Out = Vec<bool>;

    fn name(&self) -> &'static str {
        "decode"
    }

    fn process(&mut self, input: Vec<bool>, out: &mut Vec<Vec<bool>>) {
        self.pending.extend(input);
        while self.pending.len() >= self.frame_bits {
            let rest = self.pending.split_off(self.frame_bits);
            out.push(std::mem::replace(&mut self.pending, rest));
        }
    }

    fn finish(&mut self, out: &mut Vec<Vec<bool>>) {
        if !self.pending.is_empty() {
            out.push(std::mem::take(&mut self.pending));
        }
    }
}

/// Passes frames on unchanged. It stands where the link layer goes.
pub struct LinkStage;

impl Stage for LinkStage {
    type In = Vec<bool>;
    type Out = Vec<bool>;

    fn name(&self) -> &'static str {
        "link"
    }

    fn process(&mut self, input: Vec<bool>, out: &mut Vec<Vec<bool>>) {
        out.push(input);
    }
}

/// Run one trial through the pipeline.
///
/// With `pace`, the channel source is live and delivers blocks at
/// `pace` times real time, so overruns show whether the receive chain
/// keeps up. Without it the source runs as fast as the stages take its
/// blocks.
pub fn measure_pipelined<M: StreamingModem>(
    modem: &mut M,
    config: &ChannelConfig,
    trial: Trial,
    runtime: &RuntimeConfig,
    pace: Option<f64>,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> Result<(Measurement, PipelineReport), SimError> {
    let (burst, channel) = prepare(modem, config, trial)?;
    let source = ChannelSource::new(burst.tx.clone(), channel, config.sample_rate);
    let demod = DemodStage::new(modem.receiver());
    let framer = FrameStage::new(trial.frame_bits);
    let (frames, report) = match pace {
        Some(speed) if speed.is_finite() && speed > 0.0 => {
            let interval = Duration::from_secs_f64(f64::from(BLOCK_MS) / 1000.0 / speed);
            run(
                Paced::new(source, interval),
                demod,
                framer,
                LinkStage,
                runtime,
                on_overrun,
            )
        }
        _ => run(source, demod, framer, LinkStage, runtime, on_overrun),
    };
    let mut decided: Vec<bool> = frames.into_iter().flatten().collect();
    decided.truncate(burst.bits.len());
    let measurement = score(&burst, &decided, config, trial, modem.bit_rate());
    Ok((measurement, report))
}
