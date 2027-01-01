// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Threaded runtime for the receive and transmit chains.
//!
//! The DSP, FEC, PHY, link, and broadcast crates are single-threaded and
//! deterministic. This crate runs their pieces as a pipeline: a
//! [`Source`] such as audio capture, then three [`Stage`]s such as
//! demodulation, FEC decoding, and the link layer. In threaded mode
//! each one runs on its own thread, joined by bounded channels. In
//! single-thread mode the same stages run in order on the caller's
//! thread, for small boards. Items keep their order in both modes, so
//! the output is the same either way.
//!
//! A live source, such as a sound card, is never made to wait and never
//! loses a block. When the first stage falls behind and the capture
//! queue is full, the capture thread holds the extra blocks itself and
//! hands them on in order once there is room. Each such overrun is
//! counted, timed, and reported through a callback so it can be logged.
//!
//! LDPC decoding spreads across cores through [`fec::DecodePool`], which
//! a decode stage owns; its worker threads show up in the run's report
//! next to the pipeline's own.
//!
//! Broadcast reception decodes fountain blocks across cores through
//! [`broadcast::FountainPool`], several blocks and transfers side by
//! side, in [`broadcast::BroadcastStage`].
//!
//! Automatic mode detection runs every profile's receiver on the same
//! audio, one thread per set of carriers, in [`detect::ModeDetector`].
//!
//! Connected sessions between two stations run over the simulated
//! channel in [`link::run_session`], which decodes each over's codewords
//! across cores through [`link::ParallelDecoder`].
//!
//! Every run returns per-thread CPU time (where the OS reports it) and
//! per-stage busy time, so benchmarks show how the load spreads across
//! cores.

pub mod activity;
pub mod broadcast;
pub mod cpu;
pub mod detect;
pub mod fec;
pub mod link;
pub mod ofdm;
mod pipeline;
pub mod radio;
pub mod sim;
mod stage;

pub use pipeline::{
    run, OverrunEvent, OverrunStats, PipelineReport, RuntimeConfig, StageReport, ThreadReport,
    Threading,
};
pub use stage::{Paced, Source, Stage};
