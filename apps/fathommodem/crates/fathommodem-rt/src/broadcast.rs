// SPDX-License-Identifier: GPL-2.0-or-later

//! Broadcast reception, with fountain decoding spread across cores.
//!
//! [`BroadcastStage`] stands in the link layer's place after the FEC
//! decoder. It reads one broadcast packet from the information bytes of
//! each codeword, and drops any codeword that did not decode. Metadata
//! packets go to the transfer table. Each accepted symbol goes
//! to a [`FountainPool`], which runs the block decoders of every
//! transfer on a fixed set of worker threads. All symbols of one block
//! go to the same worker, in order, so several blocks and several
//! transfers decode side by side and the result is the same with any
//! number of workers, including none.
//!
//! [`measure_broadcast`] sends a transfer through a coded modem and the
//! simulated channel, and receives it through the whole pipeline.

use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathommodem_broadcast::fountain::{Absorbed, BlockDecoder};
use fathommodem_broadcast::transfer::{Admission, Completed, TransferTable};
use fathommodem_broadcast::{Packet, PacketError};
use fathommodem_sim::{Channel, ChannelConfig, SimError};

use crate::cpu::thread_cpu_time;
use crate::fec::DecodedFrame;
use crate::pipeline::{OverrunEvent, PipelineReport, RuntimeConfig, StageReport, ThreadReport};
use crate::sim::{run_paced, unpack_bits, ChannelSource, CodedModem, SoftDemodStage};
use crate::stage::Stage;

/// Symbols queued for each worker before submitting waits.
const WORKER_QUEUE: usize = 64;

enum Job {
    Symbol(Symbol),
    /// Drop every decoder of a transfer.
    Forget(u32),
}

/// One encoding symbol for a block decoder.
struct Symbol {
    index: usize,
    file_id: u32,
    block: u8,
    /// Source symbols in the block.
    k: usize,
    esi: u32,
    payload: Vec<u8>,
}

/// What became of one symbol.
#[derive(Debug)]
pub struct SymbolDone {
    index: usize,
    /// Transfer the symbol belongs to.
    pub file_id: u32,
    /// Block the symbol belongs to.
    pub block: u8,
    /// Whether it added information.
    pub absorbed: Absorbed,
    /// The decoded block, `k` symbols end to end, when this symbol
    /// completed it.
    pub block_data: Option<Vec<u8>>,
}

/// Block decoders, keyed by transfer and block.
#[derive(Default)]
struct Decoders {
    blocks: BTreeMap<(u32, u8), Option<BlockDecoder>>,
}

impl Decoders {
    fn run(&mut self, job: Job) -> Option<SymbolDone> {
        match job {
            Job::Forget(id) => {
                let keys: Vec<(u32, u8)> = self
                    .blocks
                    .range((id, 0)..=(id, u8::MAX))
                    .map(|(&key, _)| key)
                    .collect();
                for key in keys {
                    self.blocks.remove(&key);
                }
                None
            }
            Job::Symbol(s) => {
                let slot = self.blocks.entry((s.file_id, s.block)).or_insert_with(|| {
                    Some(BlockDecoder::new(s.file_id, s.block, s.k, s.payload.len()))
                });
                // A finished block keeps an empty slot until its transfer
                // is forgotten, so late symbols are not decoded again.
                let (absorbed, block_data) = match slot {
                    None => (Absorbed::Redundant, None),
                    Some(decoder) => {
                        let absorbed = decoder.push(s.esi, &s.payload);
                        let data = decoder.solve();
                        if data.is_some() {
                            *slot = None;
                        }
                        (absorbed, data)
                    }
                };
                Some(SymbolDone {
                    index: s.index,
                    file_id: s.file_id,
                    block: s.block,
                    absorbed,
                    block_data,
                })
            }
        }
    }
}

struct Workers {
    jobs: Vec<SyncSender<Job>>,
    done: Receiver<SymbolDone>,
    handles: Vec<JoinHandle<ThreadReport>>,
}

/// Runs fountain block decoders on a pool of worker threads.
///
/// Every symbol of a block goes to the same worker, chosen from the
/// transfer and the block, and results come back in the order the
/// symbols went in.
pub struct FountainPool {
    local: Decoders,
    workers: Option<Workers>,
    submitted: usize,
    delivered: usize,
    finished: BTreeMap<usize, SymbolDone>,
    reports: Vec<ThreadReport>,
}

impl FountainPool {
    /// A pool of `workers` threads. With zero workers, symbols decode on
    /// the caller's thread when they are submitted.
    #[must_use]
    pub fn new(workers: usize) -> Self {
        let workers = (workers > 0).then(|| {
            let (done_tx, done) = mpsc::channel();
            let mut jobs = Vec::with_capacity(workers);
            let handles = (0..workers)
                .map(|n| {
                    let (job_tx, job_rx) = mpsc::sync_channel(WORKER_QUEUE);
                    jobs.push(job_tx);
                    let done_tx = done_tx.clone();
                    thread::Builder::new()
                        .name(format!("fathommodem-fountain-{n}"))
                        .spawn(move || worker(&job_rx, &done_tx))
                        .expect("spawn fountain thread")
                })
                .collect();
            Workers {
                jobs,
                done,
                handles,
            }
        });
        Self {
            local: Decoders::default(),
            workers,
            submitted: 0,
            delivered: 0,
            finished: BTreeMap::new(),
            reports: Vec::new(),
        }
    }

    /// Worker threads, zero when decoding on the caller's thread.
    #[must_use]
    pub fn worker_count(&self) -> usize {
        self.workers.as_ref().map_or(0, |w| w.handles.len())
    }

    /// Symbols submitted and not yet handed back.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.submitted - self.delivered
    }

    fn route(&self, file_id: u32, block: u8, workers: usize) -> usize {
        ((u64::from(file_id) * 257 + u64::from(block)) % workers as u64) as usize
    }

    /// Queue encoding symbol `esi` of block `block` of `file_id`,
    /// which has `k` source symbols. Waits while the block's worker has
    /// a full queue.
    ///
    /// # Panics
    ///
    /// If a worker thread has stopped.
    pub fn submit(&mut self, file_id: u32, block: u8, k: usize, esi: u32, payload: &[u8]) {
        let symbol = Symbol {
            index: self.submitted,
            file_id,
            block,
            k,
            esi,
            payload: payload.to_vec(),
        };
        self.submitted += 1;
        match self.workers.as_ref() {
            Some(w) => {
                let n = self.route(file_id, block, w.jobs.len());
                w.jobs[n]
                    .send(Job::Symbol(symbol))
                    .expect("fountain thread stopped");
            }
            None => {
                let done = self.local.run(Job::Symbol(symbol)).expect("symbol result");
                self.finished.insert(done.index, done);
            }
        }
    }

    /// Drop every decoder of `file_id`.
    ///
    /// # Panics
    ///
    /// If a worker thread has stopped.
    pub fn forget(&mut self, file_id: u32) {
        match self.workers.as_ref() {
            Some(w) => {
                for jobs in &w.jobs {
                    jobs.send(Job::Forget(file_id))
                        .expect("fountain thread stopped");
                }
            }
            None => {
                self.local.run(Job::Forget(file_id));
            }
        }
    }

    /// Hand back finished symbols, in order, without waiting.
    pub fn take_ready(&mut self, out: &mut Vec<SymbolDone>) {
        if let Some(w) = self.workers.as_ref() {
            while let Ok(done) = w.done.try_recv() {
                self.finished.insert(done.index, done);
            }
        }
        self.hand_back(out);
    }

    /// Wait for every submitted symbol and hand them back, in order.
    ///
    /// # Panics
    ///
    /// If a worker thread has stopped.
    pub fn wait_all(&mut self, out: &mut Vec<SymbolDone>) {
        if let Some(w) = self.workers.as_ref() {
            while self.delivered + self.finished.len() < self.submitted {
                let done = w.done.recv().expect("fountain thread stopped");
                self.finished.insert(done.index, done);
            }
        }
        self.hand_back(out);
    }

    fn hand_back(&mut self, out: &mut Vec<SymbolDone>) {
        while let Some(done) = self.finished.remove(&self.delivered) {
            out.push(done);
            self.delivered += 1;
        }
    }

    /// Stop the workers and return a report for each. Symbols not yet
    /// handed back are dropped. Later calls return nothing.
    pub fn shutdown(&mut self) -> Vec<ThreadReport> {
        if let Some(w) = self.workers.take() {
            drop(w.jobs);
            for handle in w.handles {
                match handle.join() {
                    Ok(report) => self.reports.push(report),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        }
        std::mem::take(&mut self.reports)
    }
}

impl Drop for FountainPool {
    fn drop(&mut self) {
        if let Some(w) = self.workers.take() {
            drop(w.jobs);
            for handle in w.handles {
                let _ = handle.join();
            }
        }
    }
}

fn worker(jobs: &Receiver<Job>, done: &Sender<SymbolDone>) -> ThreadReport {
    let cpu_start = thread_cpu_time();
    let mut report = StageReport {
        name: "fountain",
        items_in: 0,
        items_out: 0,
        busy: Duration::ZERO,
        blocked: Duration::ZERO,
    };
    let mut decoders = Decoders::default();
    while let Ok(job) = jobs.recv() {
        let t = Instant::now();
        let result = decoders.run(job);
        report.busy += t.elapsed();
        if let Some(result) = result {
            report.items_in += 1;
            if done.send(result).is_err() {
                break;
            }
            report.items_out += 1;
        }
    }
    let cpu = match (cpu_start, thread_cpu_time()) {
        (Some(before), Some(after)) => Some(after.saturating_sub(before)),
        _ => None,
    };
    ThreadReport {
        name: "fountain",
        stages: vec![report],
        cpu,
    }
}

/// Counts from a [`BroadcastStage`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BroadcastStats {
    /// Codewords taken in.
    pub codewords: u64,
    /// Codewords that did not decode.
    pub damaged: u64,
    /// Packets read from decoded codewords, fill not counted.
    pub packets: u64,
    /// Metadata packets among them.
    pub meta: u64,
    /// Packets that failed their checks or disagreed with their file.
    pub rejected: u64,
    /// Symbols that added information to a block.
    pub useful: u64,
    /// Symbols of finished blocks or transfers, or that repeated what a
    /// block already had.
    pub redundant: u64,
    /// Transfers dropped to make room for others.
    pub evicted: u64,
}

/// What a [`BroadcastStage`] passes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BroadcastEvent {
    /// A transfer finished.
    Completed {
        /// The transfer and its file.
        completed: Completed,
        /// Codewords received when the last symbol it needed arrived.
        codewords: u64,
    },
    /// Counts for the whole stream, passed on at its end.
    Stats(BroadcastStats),
}

/// Receives broadcasts from decoded codewords.
pub struct BroadcastStage {
    pool: FountainPool,
    table: TransferTable,
    unit: usize,
    /// Codeword count when each in-flight symbol was submitted.
    submitted_at: VecDeque<u64>,
    codewords: u64,
    done: Vec<SymbolDone>,
    stats: BroadcastStats,
}

impl BroadcastStage {
    /// Receive packets carried in codewords with `info_bytes` bytes of
    /// information each, decoding with `pool`.
    ///
    #[must_use]
    pub fn new(info_bytes: usize, pool: FountainPool) -> Self {
        Self {
            pool,
            table: TransferTable::new(),
            unit: info_bytes,
            submitted_at: VecDeque::new(),
            codewords: 0,
            done: Vec::new(),
            stats: BroadcastStats::default(),
        }
    }

    fn evicted(&mut self, evicted: Option<u32>) {
        if let Some(old) = evicted {
            self.stats.evicted += 1;
            self.pool.forget(old);
        }
    }

    fn handle_unit(&mut self, unit: &[u8], out: &mut Vec<BroadcastEvent>) {
        let packet = match Packet::decode(unit) {
            Ok(packet) => packet,
            Err(PacketError::Fill) => return,
            Err(_) => {
                self.stats.packets += 1;
                self.stats.rejected += 1;
                return;
            }
        };
        self.stats.packets += 1;
        // Starting a file may drop another one. Settle every symbol in
        // flight first, so which one goes does not depend on timing.
        if self.table.would_evict(packet.file_id()) {
            self.drain(true, out);
        }
        let packet = match packet {
            Packet::Meta(segment) => {
                self.stats.meta += 1;
                let (evicted, done) = self.table.admit_meta(&segment);
                self.evicted(evicted);
                if let Some(completed) = done {
                    self.pool.forget(completed.file_id);
                    out.push(BroadcastEvent::Completed {
                        completed,
                        codewords: self.codewords,
                    });
                }
                return;
            }
            Packet::Data(packet) => packet,
        };
        match self.table.admit(&packet) {
            Admission::Decode { evicted } => {
                self.evicted(evicted);
                self.pool.submit(
                    packet.file_id,
                    packet.symbol.block,
                    packet.k.into(),
                    packet.symbol.esi,
                    packet.payload,
                );
                self.submitted_at.push_back(self.codewords);
            }
            Admission::Finished | Admission::BlockDone => self.stats.redundant += 1,
            Admission::Mismatch => self.stats.rejected += 1,
        }
    }

    /// Pass on what the pool has finished, waiting for all of it with
    /// `wait`.
    fn drain(&mut self, wait: bool, out: &mut Vec<BroadcastEvent>) {
        if wait {
            self.pool.wait_all(&mut self.done);
        } else {
            self.pool.take_ready(&mut self.done);
        }
        for done in std::mem::take(&mut self.done) {
            let codewords = self.submitted_at.pop_front().expect("symbol in flight");
            match done.absorbed {
                Absorbed::Useful => self.stats.useful += 1,
                Absorbed::Redundant => self.stats.redundant += 1,
            }
            let Some(data) = done.block_data else {
                continue;
            };
            if let Some(completed) = self.table.block_done(done.file_id, done.block, data) {
                self.pool.forget(completed.file_id);
                out.push(BroadcastEvent::Completed {
                    completed,
                    codewords,
                });
            }
        }
    }
}

impl Stage for BroadcastStage {
    type In = DecodedFrame;
    type Out = BroadcastEvent;

    fn name(&self) -> &'static str {
        "broadcast"
    }

    fn process(&mut self, input: DecodedFrame, out: &mut Vec<BroadcastEvent>) {
        for (unit, result) in input.info.chunks_exact(self.unit).zip(&input.results) {
            self.codewords += 1;
            self.stats.codewords += 1;
            if result.converged {
                self.handle_unit(unit, out);
            } else {
                self.stats.damaged += 1;
            }
        }
        self.drain(false, out);
    }

    fn finish(&mut self, out: &mut Vec<BroadcastEvent>) {
        self.drain(true, out);
        out.push(BroadcastEvent::Stats(self.stats));
    }

    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        self.pool.shutdown()
    }
}

/// A file received in a simulated broadcast.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceivedTransfer {
    /// The transfer and its file.
    pub completed: Completed,
    /// Air time from the start of the burst to the end of the frame
    /// that completed it, in seconds.
    pub time_s: f64,
}

/// What one simulated broadcast measured.
#[derive(Clone, Debug, PartialEq)]
pub struct BroadcastResult {
    /// Transfers received, in the order they finished.
    pub received: Vec<ReceivedTransfer>,
    /// Receiver counts.
    pub stats: BroadcastStats,
    /// Packets sent.
    pub packets_sent: u64,
    /// Codewords sent.
    pub codewords_sent: u64,
    /// Length of the burst on the air, in seconds.
    pub airtime_s: f64,
}

/// Send `stream`, packets of one codeword each of `modem`, through the channel and receive them through the pipeline: soft
/// demodulation, the LDPC decoder pool with `ldpc_workers` threads, and
/// a [`BroadcastStage`] with `fountain_workers` threads. Pacing is as
/// for [`crate::sim::measure_pipelined`].
///
/// # Errors
///
/// If the channel settings are invalid or there is nothing to send.
#[allow(clippy::too_many_arguments)]
pub fn measure_broadcast<M: CodedModem>(
    modem: &mut M,
    stream: &[u8],
    packets_sent: u64,
    config: &ChannelConfig,
    seed: u64,
    runtime: &RuntimeConfig,
    ldpc_workers: usize,
    fountain_workers: usize,
    pace: Option<f64>,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> Result<(BroadcastResult, PipelineReport), SimError> {
    let info_bytes = modem.code().info_bytes();
    if stream.is_empty() || !stream.len().is_multiple_of(info_bytes) {
        return Err(SimError::BadTrial);
    }
    if modem.sample_rate() != config.sample_rate {
        return Err(SimError::SampleRateMismatch);
    }
    let mut bits = Vec::with_capacity(stream.len() * 8);
    unpack_bits(stream, &mut bits);
    let tx = modem.modulate(&bits);
    let signal_power = tx.iter().map(|x| x * x).sum::<f64>() / tx.len().max(1) as f64;
    let channel = Channel::new(config, signal_power, seed)?;

    let air_bits = modem.air_bits(bits.len());
    let codeword_bits = modem.code().codeword_bits();
    let per_frame = (modem.air_bits(1) / codeword_bits) as u64;
    let frames = (air_bits / modem.air_bits(1)) as u64;
    let frame_s = tx.len() as f64 / frames as f64 / f64::from(config.sample_rate);
    let airtime_s = tx.len() as f64 / f64::from(config.sample_rate);

    let source = ChannelSource::new(tx, channel, config.sample_rate);
    let demod = SoftDemodStage::new(modem.soft_receiver(), air_bits);
    let decode = modem.decode_stage(ldpc_workers);
    let stage = BroadcastStage::new(info_bytes, FountainPool::new(fountain_workers));
    let (events, report) = run_paced(source, demod, decode, stage, runtime, pace, on_overrun);

    let mut result = BroadcastResult {
        received: Vec::new(),
        stats: BroadcastStats::default(),
        packets_sent,
        codewords_sent: (stream.len() / info_bytes) as u64,
        airtime_s,
    };
    for event in events {
        match event {
            BroadcastEvent::Completed {
                completed,
                codewords,
            } => result.received.push(ReceivedTransfer {
                completed,
                time_s: codewords.div_ceil(per_frame) as f64 * frame_s,
            }),
            BroadcastEvent::Stats(stats) => result.stats = stats,
        }
    }
    Ok((result, report))
}

/// Lay out packets `0..count` of each sender's send order (see
/// [`fathommodem_broadcast::Sender::unit`]) in turn, as one stream of
/// codewords' information bytes. Senders take turns packet by packet,
/// so their files go out side by side.
pub fn packet_stream(senders: &mut [&mut fathommodem_broadcast::Sender], count: u64) -> Vec<u8> {
    let mut stream = Vec::new();
    for n in 0..count {
        for sender in senders.iter_mut() {
            sender.unit(n, &mut stream);
        }
    }
    stream
}

#[cfg(test)]
mod tests {
    use super::{packet_stream, BroadcastEvent, BroadcastStage, FountainPool};
    use crate::fec::DecodedFrame;
    use crate::stage::Stage;
    use fathommodem_broadcast::{build, BuildOptions, Sender};

    fn ids(senders: &[&Sender]) -> Vec<u32> {
        senders.iter().map(|s| s.file_id()).collect()
    }
    use fathommodem_fec::DecodeResult;

    fn file(len: usize, seed: u32) -> Vec<u8> {
        let mut state = seed | 1;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect()
    }

    fn sender(contents: &[u8]) -> Sender {
        let file = build(contents, "f.bin", "N0CALL", BuildOptions::default()).unwrap();
        Sender::new(&file, 144).unwrap()
    }

    /// Run a stream of codewords through a broadcast stage with
    /// `workers` fountain threads, losing every codeword `lose` says.
    fn receive(
        stream: &[u8],
        unit: usize,
        workers: usize,
        lose: impl Fn(usize) -> bool,
    ) -> Vec<BroadcastEvent> {
        let mut stage = BroadcastStage::new(unit, FountainPool::new(workers));
        let mut out = Vec::new();
        let depth = 4;
        for (f, frame) in stream.chunks(unit * depth).enumerate() {
            let results = (0..frame.len() / unit)
                .map(|i| DecodeResult {
                    converged: !lose(f * depth + i),
                    iterations: 1,
                })
                .collect();
            let input = DecodedFrame {
                info: frame.to_vec(),
                results,
            };
            stage.process(input, &mut out);
        }
        stage.finish(&mut out);
        let reports = stage.worker_reports();
        assert_eq!(reports.len(), workers);
        out
    }

    #[test]
    fn transfers_decode_side_by_side_with_any_number_of_workers() {
        let unit = 144;
        // Three blocks in the first transfer, one in each of the others.
        let big = file(300_000, 1);
        let small = file(9_000, 2);
        let text: Vec<u8> = b"N0CALL bulletin. ".repeat(500);
        let mut a = sender(&big);
        let mut b = sender(&small);
        let file = build(
            &text,
            "t.txt",
            "K1ABC",
            BuildOptions {
                compress: true,
                ..BuildOptions::default()
            },
        )
        .unwrap();
        let mut c = Sender::new(&file, unit).unwrap();
        assert_eq!(a.layout().blocks(), 3);
        let count = a.units_for(a.packets_for(25));
        let [id_a, id_b, id_c] = ids(&[&a, &b, &c])[..] else {
            unreachable!()
        };
        let stream = packet_stream(&mut [&mut a, &mut b, &mut c], count);
        let lose = |i: usize| i % 9 == 4 || i.is_multiple_of(13);
        let single = receive(&stream, unit, 0, lose);
        let files: Vec<(u32, Vec<u8>)> = single
            .iter()
            .filter_map(|e| match e {
                BroadcastEvent::Completed { completed, .. } => Some((
                    completed.file_id,
                    completed.result.as_ref().unwrap().contents.clone(),
                )),
                BroadcastEvent::Stats(_) => None,
            })
            .collect();
        assert_eq!(files, [(id_c, text.clone()), (id_b, small), (id_a, big)]);
        let Some(BroadcastEvent::Stats(stats)) = single.last() else {
            panic!("no stats");
        };
        assert!(stats.damaged > 0);
        assert!(stats.meta > 0);
        assert_eq!(stats.rejected, 0);
        for workers in [1, 2, 3] {
            assert_eq!(receive(&stream, unit, workers, lose), single, "{workers}");
        }
    }

    #[test]
    fn two_files_cross_a_fading_channel_through_the_ofdm_modem() {
        use crate::ofdm::{CodedOfdm, OfdmSettings};
        use crate::{RuntimeConfig, Threading};
        use fathommodem_broadcast::SignatureStatus;
        use fathommodem_fec::{BlockSize, Rate};
        use fathommodem_phy::Modulation;
        use fathommodem_sim::{ChannelConfig, Profile};

        let settings = OfdmSettings::wide(Modulation::Qpsk, BlockSize::Long, 4);
        let mut modem = CodedOfdm::new(settings, Rate::R1_2, 20).unwrap();
        let unit = modem.code().info_bytes();
        let key = fathommodem_broadcast::SigningKey::from_seed(&[9; 32]);
        let text = b"K1AMXT net bulletin, grid FN31.\n".repeat(80);
        let prepared = build(
            &text,
            "net.txt",
            "K1AMXT",
            BuildOptions {
                compress: true,
                signing_key: Some(&key),
                type_hint: "text/plain",
            },
        )
        .unwrap();
        let mut a = Sender::new(&prepared, unit).unwrap();
        let binary = file(3_000, 5);
        let mut b = Sender::new(
            &build(&binary, "f.bin", "N0CALL", BuildOptions::default()).unwrap(),
            unit,
        )
        .unwrap();
        let count = a
            .units_for(a.packets_for(60))
            .max(b.units_for(b.packets_for(60)));
        let (id_a, id_b) = (a.file_id(), b.file_id());
        let stream = packet_stream(&mut [&mut a, &mut b], count);

        let mut config = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
        config.fading = Some(Profile::Moderate.params());
        config.snr_db = Some(12.0);
        config.offset_hz = 3.0;
        let mut results = Vec::new();
        for (threading, ldpc, fountain) in [(Threading::Single, 0, 0), (Threading::Threaded, 2, 2)]
        {
            let runtime = RuntimeConfig {
                threading,
                ..RuntimeConfig::default()
            };
            let (result, _) = super::measure_broadcast(
                &mut modem,
                &stream,
                count * 2,
                &config,
                7,
                &runtime,
                ldpc,
                fountain,
                None,
                &|_| {},
            )
            .unwrap();
            results.push(result);
        }
        assert_eq!(results[0], results[1]);
        let result = &results[0];
        assert_eq!(result.received.len(), 2, "{:?}", result.stats);
        for got in &result.received {
            let file = got.completed.result.as_ref().unwrap();
            assert!(got.time_s <= result.airtime_s);
            let id = got.completed.file_id;
            if id == id_a {
                assert_eq!(file.contents, text);
                assert_eq!(file.type_hint, "text/plain");
                assert_eq!(file.signature, SignatureStatus::Valid(key.public_key()));
            } else {
                assert_eq!(id, id_b);
                assert_eq!(file.contents, binary);
            }
        }
    }

    #[test]
    fn many_transfers_evict_the_same_way_with_threads() {
        let unit = 48;
        let mut senders: Vec<Sender> = (0..12)
            .map(|id| {
                let f = build(
                    &file(600, 2 * id + 1),
                    "f.bin",
                    "N0CALL",
                    BuildOptions::default(),
                );
                Sender::new(&f.unwrap(), unit).unwrap()
            })
            .collect();
        let mut refs: Vec<&mut Sender> = senders.iter_mut().collect();
        let stream = packet_stream(&mut refs, 30);
        let lose = |i: usize| i % 5 == 1;
        let single = receive(&stream, unit, 0, lose);
        assert_eq!(receive(&stream, unit, 3, lose), single);
        let Some(BroadcastEvent::Stats(stats)) = single.last() else {
            panic!("no stats");
        };
        assert!(stats.evicted > 0);
    }
}
