// SPDX-License-Identifier: GPL-2.0-or-later

//! LDPC decoding across cores.
//!
//! Codewords decode independently, so a [`DecodePool`] hands the
//! codewords of each batch to a fixed set of worker threads, each with
//! its own [`Decoder`], and puts the results back in order. Each decoder
//! is deterministic, so the output is the same with any number of
//! workers, including none, where the pool decodes on the caller's
//! thread. [`FecDecodeStage`] puts the pool in a pipeline, between the
//! demodulator and the link layer.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathommodem_fec::{DecodeResult, Decoder, Interleaver, LdpcCode};

use crate::cpu::thread_cpu_time;
use crate::pipeline::{StageReport, ThreadReport};
use crate::stage::Stage;

/// One codeword to decode, and where its result goes in the batch.
struct Job {
    index: usize,
    llrs: Vec<f32>,
}

/// A decoded codeword.
struct Done {
    index: usize,
    info: Vec<u8>,
    result: DecodeResult,
}

struct Workers {
    jobs: Option<SyncSender<Job>>,
    done: Receiver<Done>,
    handles: Vec<JoinHandle<ThreadReport>>,
}

/// Decodes codewords on a pool of worker threads.
///
/// Codewords are submitted in order and come back in the same order,
/// as soon as each one and every one before it is done, so a stream of
/// codewords keeps every worker busy.
pub struct DecodePool {
    code: LdpcCode,
    /// Decoder for the caller's thread, used when there are no workers.
    local: Decoder,
    workers: Option<Workers>,
    /// Codewords submitted so far.
    submitted: usize,
    /// Codewords handed back so far.
    delivered: usize,
    /// Finished codewords waiting for the ones before them.
    finished: BTreeMap<usize, Done>,
    reports: Vec<ThreadReport>,
}

impl DecodePool {
    /// A pool of `workers` threads decoding `code` with at most
    /// `max_iterations` each. With zero workers, codewords decode on the
    /// caller's thread when they are submitted.
    #[must_use]
    pub fn new(code: &LdpcCode, workers: usize, max_iterations: u32) -> Self {
        let decoder = Decoder::new(code).with_max_iterations(max_iterations);
        let workers = (workers > 0).then(|| {
            // At most two queued codewords per worker: submitting waits
            // beyond that. Results never wait.
            let (jobs, job_rx) = mpsc::sync_channel::<Job>(workers * 2);
            let (done_tx, done) = mpsc::channel();
            let job_rx = Arc::new(Mutex::new(job_rx));
            let handles = (0..workers)
                .map(|n| {
                    let job_rx = Arc::clone(&job_rx);
                    let done_tx = done_tx.clone();
                    let decoder = decoder.clone();
                    thread::Builder::new()
                        .name(format!("fathommodem-ldpc-{n}"))
                        .spawn(move || worker(decoder, &job_rx, &done_tx))
                        .expect("spawn decoder thread")
                })
                .collect();
            Workers {
                jobs: Some(jobs),
                done,
                handles,
            }
        });
        Self {
            code: code.clone(),
            local: decoder,
            workers,
            submitted: 0,
            delivered: 0,
            finished: BTreeMap::new(),
            reports: Vec::new(),
        }
    }

    /// The code being decoded.
    #[must_use]
    pub fn code(&self) -> &LdpcCode {
        &self.code
    }

    /// Worker threads, zero when decoding on the caller's thread.
    #[must_use]
    pub fn worker_count(&self) -> usize {
        self.workers.as_ref().map_or(0, |w| w.handles.len())
    }

    /// Codewords submitted and not yet handed back.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.submitted - self.delivered
    }

    /// Queue `llrs`, whole codewords one after another, for decoding.
    /// Waits while every worker has two codewords queued.
    ///
    /// # Panics
    ///
    /// If `llrs` is not a whole number of codewords, or a worker thread
    /// has stopped.
    pub fn submit(&mut self, llrs: &[f32]) {
        let n = self.code.codeword_bits();
        assert!(
            llrs.len().is_multiple_of(n),
            "partial codeword passed to the decoder pool"
        );
        for word in llrs.chunks_exact(n) {
            let index = self.submitted;
            self.submitted += 1;
            match self.workers.as_ref() {
                Some(workers) => {
                    workers
                        .jobs
                        .as_ref()
                        .expect("pool is running")
                        .send(Job {
                            index,
                            llrs: word.to_vec(),
                        })
                        .expect("decoder thread stopped");
                }
                None => {
                    let mut info = vec![0; self.code.info_bytes()];
                    let result = self.local.decode(word, &mut info).expect("codeword length");
                    self.finished.insert(
                        index,
                        Done {
                            index,
                            info,
                            result,
                        },
                    );
                }
            }
        }
    }

    /// Hand back finished codewords, in order, without waiting: append
    /// the packed information bits of each to `info` and its result to
    /// `results`. Returns how many were handed back.
    pub fn take_ready(&mut self, info: &mut Vec<u8>, results: &mut Vec<DecodeResult>) -> usize {
        if let Some(workers) = self.workers.as_ref() {
            while let Ok(done) = workers.done.try_recv() {
                self.finished.insert(done.index, done);
            }
        }
        self.hand_back(info, results)
    }

    /// Wait for every submitted codeword and hand them back, in order.
    /// Returns how many were handed back.
    ///
    /// # Panics
    ///
    /// If a worker thread has stopped.
    pub fn wait_all(&mut self, info: &mut Vec<u8>, results: &mut Vec<DecodeResult>) -> usize {
        if let Some(workers) = self.workers.as_ref() {
            while self.delivered + self.finished.len() < self.submitted {
                let done = workers.done.recv().expect("decoder thread stopped");
                self.finished.insert(done.index, done);
            }
        }
        self.hand_back(info, results)
    }

    /// Decode `llrs`, whole codewords, and wait for the results.
    pub fn decode(&mut self, llrs: &[f32], info: &mut Vec<u8>, results: &mut Vec<DecodeResult>) {
        self.submit(llrs);
        self.wait_all(info, results);
    }

    fn hand_back(&mut self, info: &mut Vec<u8>, results: &mut Vec<DecodeResult>) -> usize {
        let before = self.delivered;
        while let Some(done) = self.finished.remove(&self.delivered) {
            info.extend_from_slice(&done.info);
            results.push(done.result);
            self.delivered += 1;
        }
        self.delivered - before
    }

    /// Stop the workers and return a report for each. Codewords not yet
    /// handed back are dropped. Later calls return nothing.
    pub fn shutdown(&mut self) -> Vec<ThreadReport> {
        if let Some(mut workers) = self.workers.take() {
            workers.jobs = None;
            for handle in workers.handles {
                match handle.join() {
                    Ok(report) => self.reports.push(report),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
        }
        std::mem::take(&mut self.reports)
    }
}

impl Drop for DecodePool {
    fn drop(&mut self) {
        if let Some(mut workers) = self.workers.take() {
            workers.jobs = None;
            for handle in workers.handles {
                let _ = handle.join();
            }
        }
    }
}

fn worker(mut decoder: Decoder, jobs: &Mutex<Receiver<Job>>, done: &Sender<Done>) -> ThreadReport {
    let cpu_start = thread_cpu_time();
    let mut report = StageReport {
        name: "ldpc",
        items_in: 0,
        items_out: 0,
        busy: Duration::ZERO,
        blocked: Duration::ZERO,
    };
    let info_bytes = decoder.code().info_bytes();
    loop {
        // Hold the lock only to take a job.
        let job = {
            let Ok(queue) = jobs.lock() else { break };
            queue.recv()
        };
        let Ok(job) = job else { break };
        report.items_in += 1;
        let t = Instant::now();
        let mut info = vec![0; info_bytes];
        let result = decoder
            .decode(&job.llrs, &mut info)
            .expect("codeword length");
        report.busy += t.elapsed();
        if done
            .send(Done {
                index: job.index,
                info,
                result,
            })
            .is_err()
        {
            break;
        }
        report.items_out += 1;
    }
    let cpu = match (cpu_start, thread_cpu_time()) {
        (Some(before), Some(after)) => Some(after.saturating_sub(before)),
        _ => None,
    };
    ThreadReport {
        name: "ldpc",
        stages: vec![report],
        cpu,
    }
}

/// One interleaver frame of decoded codewords.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedFrame {
    /// Packed information bits of every codeword in the frame, in order.
    pub info: Vec<u8>,
    /// Result of each codeword.
    pub results: Vec<DecodeResult>,
}

/// Pipeline stage that deinterleaves soft values and decodes them.
///
/// It gathers LLRs, in air order, into interleaver frames, deinterleaves
/// each frame and queues its codewords on a [`DecodePool`]. A frame is
/// passed on once all its codewords are back, so later frames decode
/// while earlier ones finish. At the end of the input a partial frame is
/// filled out with erasures and decoded.
pub struct FecDecodeStage {
    pool: DecodePool,
    interleaver: Interleaver,
    pending: Vec<f32>,
    frame: Vec<f32>,
    /// Codewords handed back and not yet passed on in a frame.
    ready: DecodedFrame,
}

impl FecDecodeStage {
    /// Decode with `pool`, after `interleaver`.
    ///
    /// # Panics
    ///
    /// If the interleaver's codeword length is not the code's.
    #[must_use]
    pub fn new(pool: DecodePool, interleaver: Interleaver) -> Self {
        assert_eq!(
            interleaver.codeword_len(),
            pool.code().codeword_bits(),
            "interleaver and code disagree on the codeword length"
        );
        let frame = vec![0.0; interleaver.frame_len()];
        Self {
            pool,
            interleaver,
            pending: Vec::new(),
            frame,
            ready: DecodedFrame {
                info: Vec::new(),
                results: Vec::new(),
            },
        }
    }

    fn submit_frame(&mut self, air: &[f32]) {
        self.interleaver
            .deinterleave(air, &mut self.frame)
            .expect("frame length");
        self.pool.submit(&self.frame);
    }

    /// Pass on every whole frame of codewords handed back so far.
    fn pass_on(&mut self, out: &mut Vec<DecodedFrame>) {
        let depth = self.interleaver.depth();
        let bytes = depth * self.pool.code().info_bytes();
        while self.ready.results.len() >= depth {
            out.push(DecodedFrame {
                info: self.ready.info.drain(..bytes).collect(),
                results: self.ready.results.drain(..depth).collect(),
            });
        }
    }
}

impl Stage for FecDecodeStage {
    type In = Vec<f32>;
    type Out = DecodedFrame;

    fn name(&self) -> &'static str {
        "decode"
    }

    fn process(&mut self, input: Vec<f32>, out: &mut Vec<DecodedFrame>) {
        self.pending.extend(input);
        let len = self.interleaver.frame_len();
        let whole = self.pending.len() / len * len;
        if whole > 0 {
            let pending = std::mem::take(&mut self.pending);
            for air in pending[..whole].chunks_exact(len) {
                self.submit_frame(air);
            }
            self.pending = pending;
            self.pending.drain(..whole);
        }
        self.pool
            .take_ready(&mut self.ready.info, &mut self.ready.results);
        self.pass_on(out);
    }

    fn finish(&mut self, out: &mut Vec<DecodedFrame>) {
        if !self.pending.is_empty() {
            let mut air = std::mem::take(&mut self.pending);
            air.resize(self.interleaver.frame_len(), 0.0);
            self.submit_frame(&air);
        }
        self.pool
            .wait_all(&mut self.ready.info, &mut self.ready.results);
        self.pass_on(out);
    }

    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        self.pool.shutdown()
    }
}

#[cfg(test)]
mod tests {
    use super::DecodePool;
    use fathommodem_fec::{BlockSize, LdpcCode, Rate};

    /// Noisy LLRs for `count` encoded words, some of them past saving.
    fn words(code: &LdpcCode, count: usize) -> (Vec<u8>, Vec<f32>) {
        let mut state = 12_345u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut info = vec![0u8; count * code.info_bytes()];
        let mut llrs = Vec::new();
        let mut word = vec![0u8; code.codeword_bytes()];
        for (i, chunk) in info.chunks_exact_mut(code.info_bytes()).enumerate() {
            for byte in chunk.iter_mut() {
                *byte = next() as u8;
            }
            code.encode(chunk, &mut word).expect("encode");
            // Flip one bit in `flips` with a weak value; every fifth word
            // gets too many to correct.
            let flips = if i % 5 == 4 { 3 } else { 25 };
            for bit in 0..code.codeword_bits() {
                let one = (word[bit / 8] >> (7 - bit % 8)) & 1 == 1;
                let mut llr = if one { -2.0 } else { 2.0 };
                if next() % flips == 0 {
                    llr = -llr * 0.5;
                }
                llrs.push(llr);
            }
        }
        (info, llrs)
    }

    #[test]
    fn workers_give_the_same_output_as_one_thread() {
        let code = LdpcCode::new(Rate::R2_3, BlockSize::Short);
        let (sent, llrs) = words(&code, 23);
        let mut serial = DecodePool::new(&code, 0, 20);
        let (mut info_a, mut res_a) = (Vec::new(), Vec::new());
        serial.decode(&llrs, &mut info_a, &mut res_a);
        assert!(serial.shutdown().is_empty());
        assert!(res_a.iter().any(|r| r.converged));
        assert!(res_a.iter().any(|r| !r.converged));
        for (r, (got, want)) in res_a.iter().zip(
            info_a
                .chunks_exact(code.info_bytes())
                .zip(sent.chunks_exact(code.info_bytes())),
        ) {
            if r.converged {
                assert_eq!(got, want);
            }
        }
        for workers in [1, 3, 4] {
            let mut pool = DecodePool::new(&code, workers, 20);
            assert_eq!(pool.worker_count(), workers);
            let (mut info_b, mut res_b) = (vec![7u8], Vec::new());
            // Two batches, appended after existing data.
            let half = 11 * code.codeword_bits();
            pool.decode(&llrs[..half], &mut info_b, &mut res_b);
            pool.decode(&llrs[half..], &mut info_b, &mut res_b);
            assert_eq!(info_b[0], 7);
            assert_eq!(&info_b[1..], &info_a[..]);
            assert_eq!(res_b, res_a);
            let reports = pool.shutdown();
            assert_eq!(reports.len(), workers);
            let decoded: u64 = reports.iter().map(|r| r.stages[0].items_out).sum();
            assert_eq!(decoded, 23);
            assert!(pool.shutdown().is_empty());
        }
    }

    #[test]
    fn dropping_a_running_pool_stops_its_threads() {
        let code = LdpcCode::new(Rate::R1_2, BlockSize::Short);
        let pool = DecodePool::new(&code, 2, 5);
        drop(pool);
    }
}
