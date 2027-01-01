// SPDX-License-Identifier: GPL-2.0-or-later

//! Automatic mode detection: every profile's receiver on the same audio.
//!
//! [`ModeDetector`] runs one [`fathommodem_phy::Receiver`] per set of
//! carriers (see [`ProfileId::carrier_sets`]): the 2300 Hz receiver,
//! which also hears the robust profile, the 500 Hz receiver and the
//! 2800 Hz receiver. Each block of audio goes to all of them. In
//! threaded mode the first receiver runs on the caller's thread and each
//! of the others on a thread of its own, so the three front ends,
//! detectors and demodulators share out across cores with one hand-off
//! per block and helper thread; in single-thread mode they run one after
//! another on the caller's thread.
//!
//! The frames that a block completes come back in the order they
//! started on the air, whichever receiver read them. Each receiver is
//! deterministic and the merge does not depend on timing, so the output
//! is the same in both modes and however the audio is split into blocks.

use std::sync::mpsc::{self, Receiver as ChannelReceiver, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathommodem_phy::{Profile, ProfileId, Receiver, RxFrame};

use crate::cpu::thread_cpu_time;
use crate::pipeline::{StageReport, ThreadReport};

/// What a receiver is at after a block.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    reading: bool,
    checking_from: Option<u64>,
}

impl State {
    fn of(receiver: &Receiver) -> Self {
        Self {
            reading: receiver.is_reading(),
            checking_from: receiver.checking_from(),
        }
    }
}

/// What a receiver made of one block.
struct Heard {
    frames: Vec<RxFrame>,
    state: State,
    clock_ppm: Option<f32>,
}

/// One receiver and what it last reported.
struct Lane {
    name: &'static str,
    /// The receiver itself, in single-thread mode.
    local: Option<Receiver>,
    /// Its thread, in threaded mode.
    worker: Option<Worker>,
    state: State,
    clock_ppm: Option<f32>,
    busy: Duration,
    blocks: u64,
}

struct Worker {
    blocks: Option<SyncSender<Arc<[f32]>>>,
    heard: ChannelReceiver<Heard>,
    handle: JoinHandle<ThreadReport>,
}

/// Every profile's receiver on the same audio.
pub struct ModeDetector {
    lanes: Vec<Lane>,
    clock_ppm: Option<f32>,
    reports: Vec<ThreadReport>,
}

impl ModeDetector {
    /// A detector for every profile, with the notch filters on or off,
    /// on threads of its own when `threaded` is set.
    #[must_use]
    pub fn all(notch: bool, threaded: bool) -> Self {
        Self::new(&ProfileId::carrier_sets(), notch, threaded)
    }

    /// A detector with one receiver for each profile in `profiles` (and
    /// the profiles that share its carriers).
    ///
    /// # Panics
    ///
    /// If a thread cannot be started.
    #[must_use]
    pub fn new(profiles: &[Profile], notch: bool, threaded: bool) -> Self {
        let lanes = profiles
            .iter()
            .enumerate()
            .map(|(i, profile)| {
                let mut receiver = Receiver::new(*profile);
                receiver.set_notch(notch);
                let name = lane_name(profile.id);
                let (local, worker) = if threaded && i > 0 {
                    (None, Some(spawn(name, receiver)))
                } else {
                    (Some(receiver), None)
                };
                Lane {
                    name,
                    local,
                    worker,
                    state: State::default(),
                    clock_ppm: None,
                    busy: Duration::ZERO,
                    blocks: 0,
                }
            })
            .collect();
        Self {
            lanes,
            clock_ppm: None,
            reports: Vec::new(),
        }
    }

    /// Receivers, one per set of carriers.
    #[must_use]
    pub fn receivers(&self) -> usize {
        self.lanes.len()
    }

    /// Whether receivers other than the first run on threads of their
    /// own.
    #[must_use]
    pub fn is_threaded(&self) -> bool {
        self.lanes.iter().any(|l| l.worker.is_some())
    }

    /// Take the next block of audio and append any frames completed by
    /// it to `frames`, in the order they started.
    ///
    /// # Panics
    ///
    /// If a receiver thread has stopped.
    pub fn push(&mut self, audio: &[f32], frames: &mut Vec<RxFrame>) {
        let first = frames.len();
        let block: Option<Arc<[f32]>> = self.is_threaded().then(|| Arc::from(audio));
        if let Some(block) = &block {
            for worker in self.lanes.iter().filter_map(|l| l.worker.as_ref()) {
                worker
                    .blocks
                    .as_ref()
                    .expect("running")
                    .send(Arc::clone(block))
                    .expect("receiver thread running");
            }
        }
        for lane in &mut self.lanes {
            if let Some(receiver) = lane.local.as_mut() {
                let t = Instant::now();
                receiver.push(audio, frames);
                lane.busy += t.elapsed();
                lane.blocks += 1;
                lane.state = State::of(receiver);
                lane.clock_ppm = receiver.clock_ppm();
            } else if let Some(worker) = lane.worker.as_ref() {
                let heard = worker.heard.recv().expect("receiver thread running");
                lane.state = heard.state;
                lane.clock_ppm = heard.clock_ppm;
                frames.extend(heard.frames);
            }
        }
        // Receivers for different carriers can finish frames in the same
        // block; hand them on in the order they started. The sort is
        // stable, so frames that start at the same sample keep the order
        // of the receivers.
        frames[first..].sort_by_key(|f| f.position);
        if let Some(last) = frames[first..].last() {
            if let Some(lane) = self.lane_for(last.header.profile) {
                self.clock_ppm = self.lanes[lane].clock_ppm;
            }
        }
    }

    fn lane_for(&self, profile: ProfileId) -> Option<usize> {
        let p = profile.profile();
        ProfileId::carrier_sets()
            .iter()
            .position(|s| s.shares_carriers(&p))
            .filter(|&i| i < self.lanes.len())
    }

    /// Whether every receiver is only looking for a preamble, rather
    /// than checking one it found or reading a frame.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        !self.is_reading() && self.checking_from().is_none()
    }

    /// Whether a receiver is reading a frame. See
    /// [`Receiver::is_reading`].
    #[must_use]
    pub fn is_reading(&self) -> bool {
        self.lanes.iter().any(|l| l.state.reading)
    }

    /// Where the first possible preamble still being checked starts. See
    /// [`Receiver::checking_from`].
    #[must_use]
    pub fn checking_from(&self) -> Option<u64> {
        self.lanes
            .iter()
            .filter_map(|l| l.state.checking_from)
            .min()
    }

    /// The sample clock offset learned by the receiver that read the
    /// last frame, in parts per million, or `None` before the first
    /// frame.
    #[must_use]
    pub fn clock_ppm(&self) -> Option<f32> {
        self.clock_ppm
    }

    /// Wall time each receiver on the caller's thread has spent on the
    /// audio so far, by report name. That time is part of the caller's
    /// own CPU time.
    #[must_use]
    pub fn local_busy(&self) -> Vec<(&'static str, Duration)> {
        self.lanes
            .iter()
            .filter(|l| l.local.is_some())
            .map(|l| (l.name, l.busy))
            .collect()
    }

    /// Stop the receiver threads and return one report for each, with
    /// its CPU time. Receivers on the caller's thread are not in it (see
    /// [`ModeDetector::local_busy`]). Later calls return nothing.
    pub fn shutdown(&mut self) -> Vec<ThreadReport> {
        for lane in &mut self.lanes {
            if let Some(mut worker) = lane.worker.take() {
                worker.blocks = None;
                if let Ok(report) = worker.handle.join() {
                    self.reports.push(report);
                }
            }
        }
        std::mem::take(&mut self.reports)
    }
}

impl Drop for ModeDetector {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Report name of the receiver for `profile`'s carriers.
fn lane_name(profile: ProfileId) -> &'static str {
    match profile {
        ProfileId::Wide2300 | ProfileId::Robust2300 => "rx-2300",
        ProfileId::Narrow500 => "rx-500",
        ProfileId::Wide2800 => "rx-2800",
    }
}

fn spawn(name: &'static str, mut receiver: Receiver) -> Worker {
    // One block queued per receiver: the caller waits for every
    // receiver's answer before it sends the next block.
    let (blocks, block_rx) = mpsc::sync_channel::<Arc<[f32]>>(1);
    let (heard_tx, heard) = mpsc::sync_channel::<Heard>(1);
    let handle = thread::Builder::new()
        .name(format!("fathommodem-{name}"))
        .spawn(move || {
            let cpu_start = thread_cpu_time();
            let mut report = StageReport {
                name,
                items_in: 0,
                items_out: 0,
                busy: Duration::ZERO,
                blocked: Duration::ZERO,
            };
            while let Ok(block) = block_rx.recv() {
                report.items_in += 1;
                let t = Instant::now();
                let mut frames = Vec::new();
                receiver.push(&block, &mut frames);
                report.busy += t.elapsed();
                let heard = Heard {
                    frames,
                    state: State::of(&receiver),
                    clock_ppm: receiver.clock_ppm(),
                };
                if heard_tx.send(heard).is_err() {
                    break;
                }
                report.items_out += 1;
            }
            let cpu = match (cpu_start, thread_cpu_time()) {
                (Some(before), Some(after)) => Some(after.saturating_sub(before)),
                _ => None,
            };
            ThreadReport {
                name,
                stages: vec![report],
                cpu,
            }
        })
        .expect("spawn receiver thread");
    Worker {
        blocks: Some(blocks),
        heard,
        handle,
    }
}

#[cfg(test)]
mod tests {
    use super::ModeDetector;
    use fathommodem_fec::{BlockSize, Rate};
    use fathommodem_phy::{
        FrameHeader, FrameType, Modulation, PaprControl, ProfileId, Transmitter,
    };

    fn frames_of_every_profile() -> (Vec<f32>, Vec<FrameHeader>) {
        let mut audio = vec![0.0; 1000];
        let mut sent = Vec::new();
        let mut state = 12_345u32;
        for (seq, id) in ProfileId::ALL.into_iter().enumerate() {
            let mut tx = Transmitter::new(id.profile(), PaprControl::default());
            let header = FrameHeader {
                version: fathommodem_phy::VERSION,
                frame_type: FrameType::ArqData,
                profile: id,
                modulation: Modulation::Qpsk,
                rate: Some(Rate::R1_2),
                block_size: BlockSize::Short,
                blocks: 1,
                sequence: seq as u8,
                redundancy: 0,
            };
            let bits: Vec<bool> = (0..header.payload_bits())
                .map(|_| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    state & 1 == 1
                })
                .collect();
            tx.modulate(&header, &bits, &mut audio).unwrap();
            audio.extend(std::iter::repeat_n(0.0, 700));
            sent.push(header);
        }
        audio.extend(std::iter::repeat_n(0.0, 4000));
        (audio, sent)
    }

    #[test]
    fn hears_every_profile_in_order_threaded_or_not() {
        let (audio, sent) = frames_of_every_profile();
        let mut outputs = Vec::new();
        for (threaded, block) in [(false, 800), (true, 800), (true, 3001)] {
            let mut detector = ModeDetector::all(true, threaded);
            assert_eq!(detector.receivers(), 3);
            let mut frames = Vec::new();
            for chunk in audio.chunks(block) {
                detector.push(chunk, &mut frames);
            }
            assert!(detector.is_searching());
            let headers: Vec<FrameHeader> = frames.iter().map(|f| f.header).collect();
            assert_eq!(headers, sent, "threaded {threaded}, block {block}");
            assert_eq!(detector.local_busy().len(), if threaded { 1 } else { 3 });
            let reports = detector.shutdown();
            assert_eq!(reports.len(), if threaded { 2 } else { 0 });
            assert!(reports.iter().all(|r| r.stages[0].items_in > 0));
            outputs.push(frames);
        }
        assert_eq!(outputs[0], outputs[1]);
        assert_eq!(outputs[0], outputs[2]);
    }
}
