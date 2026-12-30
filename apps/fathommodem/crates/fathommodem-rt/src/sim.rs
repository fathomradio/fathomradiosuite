// SPDX-License-Identifier: GPL-2.0-or-later

//! The simulator's measurement, run through the threaded pipeline.
//!
//! The source plays the burst through the simulated channel in blocks,
//! as a sound card would deliver it. The stages are the receiver, a
//! framer in the place of the FEC decoder, and a pass-through in the
//! place of the link layer. The decided bits, and so the measurement,
//! are the same as [`fathommodem_sim::measure`] gives, threaded or not.
//!
//! [`CodedFsk`] adds the LDPC code and the interleaver to the reference
//! modem, and [`measure_coded_pipelined`] runs any [`CodedModem`], such
//! as it or the OFDM modem in [`crate::ofdm`], with a soft-decision
//! receiver and the decoder pool in place of the framer.

use std::time::Duration;

use fathommodem_fec::{DecodeResult, FecError, Interleaver, LdpcCode};
use fathommodem_sim::{
    prepare, score, Channel, ChannelConfig, FskSoftReceiver, Measurement, Modem, ReferenceFsk,
    SimError, StreamReceiver, StreamingModem, Trial,
};

use crate::fec::{DecodePool, DecodedFrame, FecDecodeStage};
use crate::pipeline::{run, OverrunEvent, PipelineReport, RuntimeConfig, ThreadReport};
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
    let (frames, report) = run_paced(source, demod, framer, LinkStage, runtime, pace, on_overrun);
    let mut decided: Vec<bool> = frames.into_iter().flatten().collect();
    decided.truncate(burst.bits.len());
    let measurement = score(&burst, &decided, config, trial, modem.bit_rate());
    Ok((measurement, report))
}

/// Run a pipeline from `source`, paced at `pace` times real time when
/// given.
pub(crate) fn run_paced<A, B, C>(
    source: ChannelSource,
    a: A,
    b: B,
    c: C,
    runtime: &RuntimeConfig,
    pace: Option<f64>,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> (Vec<C::Out>, PipelineReport)
where
    A: Stage<In = Vec<f64>>,
    B: Stage<In = A::Out>,
    C: Stage<In = B::Out>,
{
    match pace {
        Some(speed) if speed.is_finite() && speed > 0.0 => {
            let interval = Duration::from_secs_f64(f64::from(BLOCK_MS) / 1000.0 / speed);
            run(Paced::new(source, interval), a, b, c, runtime, on_overrun)
        }
        _ => run(source, a, b, c, runtime, on_overrun),
    }
}

/// The reference FSK modem with an LDPC code and an interleaver.
///
/// The transmitter fills out the last interleaver frame with zero bits,
/// encodes each codeword, interleaves each frame, and sends the coded
/// bits with [`ReferenceFsk`]. The receiver makes soft decisions,
/// deinterleaves, and decodes. The bit rate it reports is the
/// information rate, so Eb/N0 is per information bit.
#[derive(Clone, Debug)]
pub struct CodedFsk {
    fsk: ReferenceFsk,
    code: LdpcCode,
    interleaver: Interleaver,
    max_iterations: u32,
}

impl CodedFsk {
    /// `fsk` carrying `code`, interleaved `depth` codewords deep, decoded
    /// with at most `max_iterations`.
    pub fn new(
        fsk: ReferenceFsk,
        code: LdpcCode,
        depth: usize,
        max_iterations: u32,
    ) -> Result<Self, FecError> {
        let interleaver = Interleaver::new(code.codeword_bits(), depth)?;
        Ok(Self {
            fsk,
            code,
            interleaver,
            max_iterations,
        })
    }

    /// The code.
    #[must_use]
    pub fn code(&self) -> &LdpcCode {
        &self.code
    }

    /// The interleaver.
    #[must_use]
    pub fn interleaver(&self) -> &Interleaver {
        &self.interleaver
    }

    /// Iteration limit of the decoder.
    #[must_use]
    pub fn max_iterations(&self) -> u32 {
        self.max_iterations
    }

    /// Information bits in one interleaver frame.
    #[must_use]
    pub fn frame_info_bits(&self) -> usize {
        self.interleaver.depth() * self.code.info_bits()
    }

    /// Coded bits on the air for `bit_count` information bits.
    #[must_use]
    pub fn air_bits(&self, bit_count: usize) -> usize {
        bit_count.div_ceil(self.frame_info_bits()) * self.interleaver.frame_len()
    }

    /// The decode stage for this modem, with `workers` decoder threads.
    #[must_use]
    pub fn decode_stage(&self, workers: usize) -> FecDecodeStage {
        let pool = DecodePool::new(&self.code, workers, self.max_iterations);
        FecDecodeStage::new(pool, self.interleaver.clone())
    }
}

impl Modem for CodedFsk {
    fn sample_rate(&self) -> u32 {
        self.fsk.sample_rate()
    }

    fn bit_rate(&self) -> f64 {
        self.fsk.bit_rate() * self.code.rate().value()
    }

    fn modulate(&mut self, bits: &[bool]) -> Vec<f64> {
        let air = encode_frames(&self.code, &self.interleaver, bits);
        self.fsk.modulate(&air)
    }

    fn demodulate(&mut self, samples: &[f64], bit_count: usize) -> Vec<bool> {
        let mut receiver = self.fsk.soft_receiver();
        let mut llrs = Vec::new();
        SoftReceiver::push(&mut receiver, samples, &mut llrs);
        decode_llrs(self, llrs, bit_count)
    }
}

impl CodedModem for CodedFsk {
    type Receiver = FskSoftReceiver;

    fn code(&self) -> &LdpcCode {
        &self.code
    }

    fn soft_receiver(&self) -> FskSoftReceiver {
        self.fsk.soft_receiver()
    }

    fn air_bits(&self, bit_count: usize) -> usize {
        CodedFsk::air_bits(self, bit_count)
    }

    fn decode_stage(&self, workers: usize) -> FecDecodeStage {
        CodedFsk::decode_stage(self, workers)
    }
}

/// A receiver that turns audio into soft bits as it arrives.
pub trait SoftReceiver: Send {
    /// Take the next block of samples and append log-likelihood ratios,
    /// positive for a 0 bit, to `llrs`.
    fn push(&mut self, samples: &[f64], llrs: &mut Vec<f32>);

    /// Reports for threads the receiver runs itself. Called once, after
    /// the stream has ended.
    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        Vec::new()
    }
}

impl SoftReceiver for FskSoftReceiver {
    fn push(&mut self, samples: &[f64], llrs: &mut Vec<f32>) {
        FskSoftReceiver::push(self, samples, llrs);
    }
}

/// A modem with an LDPC code and an interleaver, whose receiver can run
/// as a soft-decision stream followed by the decoder pool.
pub trait CodedModem: Modem {
    /// Soft-decision stream receiver.
    type Receiver: SoftReceiver;
    /// The LDPC code.
    fn code(&self) -> &LdpcCode;
    /// A soft-decision receiver at the start of a stream.
    fn soft_receiver(&self) -> Self::Receiver;
    /// Coded bits on the air for `bit_count` information bits.
    fn air_bits(&self, bit_count: usize) -> usize;
    /// The decode stage, with `workers` decoder threads.
    fn decode_stage(&self, workers: usize) -> FecDecodeStage;
}

/// Encode `bits` into codewords, filling out the last interleaver frame
/// with zero bits, and interleave each frame. Returns the coded bits in
/// air order.
pub(crate) fn encode_frames(
    code: &LdpcCode,
    interleaver: &Interleaver,
    bits: &[bool],
) -> Vec<bool> {
    let k = code.info_bits();
    let frame_info = interleaver.depth() * k;
    let frames = bits.len().div_ceil(frame_info);
    let mut info = bits.to_vec();
    info.resize(frames * frame_info, false);
    let mut packed = vec![0u8; code.info_bytes()];
    let mut word = vec![0u8; code.codeword_bytes()];
    let mut coded = Vec::with_capacity(frames * interleaver.frame_len());
    for chunk in info.chunks_exact(k) {
        pack_bits(chunk, &mut packed);
        code.encode(&packed, &mut word).expect("lengths");
        unpack_bits(&word, &mut coded);
    }
    let mut air = vec![false; coded.len()];
    for (frame, out) in coded
        .chunks_exact(interleaver.frame_len())
        .zip(air.chunks_exact_mut(interleaver.frame_len()))
    {
        interleaver.interleave(frame, out).expect("lengths");
    }
    air
}

/// Decode soft values from a whole burst into `bit_count` bits, on the
/// caller's thread.
pub(crate) fn decode_llrs<M: CodedModem>(
    modem: &M,
    mut llrs: Vec<f32>,
    bit_count: usize,
) -> Vec<bool> {
    llrs.truncate(modem.air_bits(bit_count));
    let mut stage = modem.decode_stage(0);
    let mut frames = Vec::new();
    stage.process(llrs, &mut frames);
    stage.finish(&mut frames);
    let mut bits = Vec::new();
    for frame in &frames {
        unpack_bits(&frame.info, &mut bits);
    }
    bits.truncate(bit_count);
    bits
}

pub(crate) fn pack_bits(bits: &[bool], bytes: &mut [u8]) {
    for (byte, chunk) in bytes.iter_mut().zip(bits.chunks(8)) {
        *byte = chunk
            .iter()
            .enumerate()
            .fold(0, |acc, (i, &b)| acc | (u8::from(b) << (7 - i)));
    }
}

pub(crate) fn unpack_bits(bytes: &[u8], bits: &mut Vec<bool>) {
    for byte in bytes {
        bits.extend((0..8).map(|i| (byte >> (7 - i)) & 1 == 1));
    }
}

/// Runs a soft-decision receiver on audio blocks.
pub struct SoftDemodStage<R> {
    receiver: R,
    /// LLRs still to pass on; the rest of the stream is padding.
    remaining: usize,
}

impl<R: SoftReceiver> SoftDemodStage<R> {
    /// Pass on the first `count` soft values from `receiver`.
    pub fn new(receiver: R, count: usize) -> Self {
        Self {
            receiver,
            remaining: count,
        }
    }
}

impl<R: SoftReceiver> Stage for SoftDemodStage<R> {
    type In = Vec<f64>;
    type Out = Vec<f32>;

    fn name(&self) -> &'static str {
        "demod"
    }

    fn process(&mut self, input: Vec<f64>, out: &mut Vec<Vec<f32>>) {
        let mut llrs = Vec::new();
        self.receiver.push(&input, &mut llrs);
        llrs.truncate(self.remaining);
        self.remaining -= llrs.len();
        if !llrs.is_empty() {
            out.push(llrs);
        }
    }

    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        self.receiver.worker_reports()
    }
}

/// Turns decoded frames into bits. It stands where the link layer goes.
pub struct UnpackStage;

impl Stage for UnpackStage {
    type In = DecodedFrame;
    type Out = (Vec<bool>, Vec<DecodeResult>);

    fn name(&self) -> &'static str {
        "link"
    }

    fn process(&mut self, input: DecodedFrame, out: &mut Vec<Self::Out>) {
        let mut bits = Vec::new();
        unpack_bits(&input.info, &mut bits);
        out.push((bits, input.results));
    }
}

/// Decoder statistics from one coded trial.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeStats {
    /// Codewords decoded.
    pub codewords: u64,
    /// Codewords whose decisions did not satisfy every check.
    pub failed: u64,
    /// Iterations over all codewords.
    pub iterations: u64,
}

impl DecodeStats {
    /// Add the counts from another trial.
    pub fn merge(&mut self, other: &Self) {
        self.codewords += other.codewords;
        self.failed += other.failed;
        self.iterations += other.iterations;
    }
}

/// Run one coded trial through the pipeline, with `workers` decoder
/// threads (zero decodes on the decode stage's own thread). Pacing is
/// as for [`measure_pipelined`]. The measurement is the same as
/// [`fathommodem_sim::measure`] gives for `modem`, whatever the threading.
pub fn measure_coded_pipelined<M: CodedModem>(
    modem: &mut M,
    config: &ChannelConfig,
    trial: Trial,
    runtime: &RuntimeConfig,
    workers: usize,
    pace: Option<f64>,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> Result<(Measurement, DecodeStats, PipelineReport), SimError> {
    let (burst, channel) = prepare(modem, config, trial)?;
    let source = ChannelSource::new(burst.tx.clone(), channel, config.sample_rate);
    let demod = SoftDemodStage::new(modem.soft_receiver(), modem.air_bits(trial.bit_count));
    let decode = modem.decode_stage(workers);
    let (frames, report) = run_paced(
        source,
        demod,
        decode,
        UnpackStage,
        runtime,
        pace,
        on_overrun,
    );
    let mut stats = DecodeStats::default();
    let mut decided = Vec::new();
    for (bits, results) in frames {
        decided.extend(bits);
        for result in results {
            stats.codewords += 1;
            stats.failed += u64::from(!result.converged);
            stats.iterations += u64::from(result.iterations);
        }
    }
    decided.truncate(burst.bits.len());
    let measurement = score(&burst, &decided, config, trial, modem.bit_rate());
    Ok((measurement, stats, report))
}
