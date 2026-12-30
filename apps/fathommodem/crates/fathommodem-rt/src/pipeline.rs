// SPDX-License-Identifier: GPL-2.0-or-later

//! Running a source and three stages, threaded or on one thread.

use std::collections::VecDeque;
use std::panic;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use crate::cpu::thread_cpu_time;
use crate::stage::{Source, Stage};

/// How a pipeline uses threads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Threading {
    /// The source and each stage run on their own thread.
    Threaded,
    /// Everything runs in order on the caller's thread.
    Single,
}

/// Settings for one pipeline run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeConfig {
    /// Threaded or single-thread.
    pub threading: Threading,
    /// Items the queue after the source holds before a live source
    /// overruns.
    pub capture_queue: usize,
    /// Items each queue between stages holds before the stage feeding
    /// it waits.
    pub stage_queue: usize,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            threading: Threading::Threaded,
            capture_queue: 64,
            stage_queue: 16,
        }
    }
}

/// A change in the capture overrun state, passed to the overrun callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverrunEvent {
    /// The capture queue was full, so the capture thread started holding
    /// blocks. `item` is the index of the first held block.
    Started {
        /// Index of the first block held.
        item: u64,
    },
    /// Every held block has been passed on.
    Ended {
        /// Blocks held during this overrun.
        held: u64,
        /// Most blocks held at once.
        peak: usize,
        /// Time from the first held block to the last one passed on.
        duration: Duration,
    },
}

/// Capture overruns over a whole run. No block is ever dropped; these
/// count the blocks the capture thread had to hold.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverrunStats {
    /// Separate overruns.
    pub episodes: u64,
    /// Blocks held, in all overruns.
    pub held: u64,
    /// Most blocks held at once.
    pub peak: usize,
    /// Longest time one block was held.
    pub max_delay: Duration,
}

impl OverrunStats {
    /// Add the counts from another run.
    pub fn merge(&mut self, other: &Self) {
        self.episodes += other.episodes;
        self.held += other.held;
        self.peak = self.peak.max(other.peak);
        self.max_delay = self.max_delay.max(other.max_delay);
    }
}

/// Counts and timings for one stage, or for the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageReport {
    /// Name of the source or stage.
    pub name: &'static str,
    /// Items taken in. For the source, items produced.
    pub items_in: u64,
    /// Items passed on.
    pub items_out: u64,
    /// Wall time spent producing or processing items.
    pub busy: Duration,
    /// Wall time spent waiting for room in the next queue.
    pub blocked: Duration,
}

impl StageReport {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            items_in: 0,
            items_out: 0,
            busy: Duration::ZERO,
            blocked: Duration::ZERO,
        }
    }

    fn merge(&mut self, other: &Self) {
        self.items_in += other.items_in;
        self.items_out += other.items_out;
        self.busy += other.busy;
        self.blocked += other.blocked;
    }
}

/// One thread of a run and the stages it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadReport {
    /// Thread name.
    pub name: &'static str,
    /// The source or stages run on this thread, in pipeline order.
    pub stages: Vec<StageReport>,
    /// CPU time the thread used, where the OS reports it.
    pub cpu: Option<Duration>,
}

impl ThreadReport {
    /// Busy time of all stages on this thread.
    #[must_use]
    pub fn busy(&self) -> Duration {
        self.stages.iter().map(|stage| stage.busy).sum()
    }

    /// CPU time, or busy time where the OS does not report CPU time.
    #[must_use]
    pub fn cpu_or_busy(&self) -> Duration {
        self.cpu.unwrap_or_else(|| self.busy())
    }
}

/// What a run measured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineReport {
    /// How the run used threads.
    pub threading: Threading,
    /// One entry per thread: the source and the stages in pipeline
    /// order, then any worker threads the stages ran themselves.
    pub threads: Vec<ThreadReport>,
    /// Capture overruns.
    pub overruns: OverrunStats,
    /// Wall time of the run.
    pub wall: Duration,
}

impl PipelineReport {
    /// Add the counts and times of another run with the same layout.
    /// Runs with a different layout are ignored.
    pub fn merge(&mut self, other: &Self) {
        let same_layout = self.threading == other.threading
            && self.threads.len() == other.threads.len()
            && self
                .threads
                .iter()
                .zip(&other.threads)
                .all(|(a, b)| a.name == b.name && a.stages.len() == b.stages.len());
        if !same_layout {
            return;
        }
        for (mine, theirs) in self.threads.iter_mut().zip(&other.threads) {
            mine.cpu = match (mine.cpu, theirs.cpu) {
                (Some(a), Some(b)) => Some(a + b),
                _ => None,
            };
            for (a, b) in mine.stages.iter_mut().zip(&theirs.stages) {
                a.merge(b);
            }
        }
        self.overruns.merge(&other.overruns);
        self.wall += other.wall;
    }
}

/// Run `source` through stages `a`, `b`, and `c`, and return the outputs
/// of `c` in order with a report.
///
/// `on_overrun` is called on the capture thread when a live source's
/// queue fills and again when it has drained. It should only log.
///
/// A panic in any stage stops the run and is passed on to the caller.
pub fn run<S, A, B, C>(
    source: S,
    a: A,
    b: B,
    c: C,
    config: &RuntimeConfig,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> (Vec<C::Out>, PipelineReport)
where
    S: Source,
    A: Stage<In = S::Item>,
    B: Stage<In = A::Out>,
    C: Stage<In = B::Out>,
{
    let start = Instant::now();
    let (output, threads, overruns) = match config.threading {
        Threading::Threaded => run_threaded(source, a, b, c, config, on_overrun),
        Threading::Single => run_single(source, a, b, c),
    };
    let report = PipelineReport {
        threading: config.threading,
        threads,
        overruns,
        wall: start.elapsed(),
    };
    (output, report)
}

type Parts<T> = (Vec<T>, Vec<ThreadReport>, OverrunStats);

fn run_single<S, A, B, C>(mut source: S, mut a: A, mut b: B, mut c: C) -> Parts<C::Out>
where
    S: Source,
    A: Stage<In = S::Item>,
    B: Stage<In = A::Out>,
    C: Stage<In = B::Out>,
{
    let cpu_start = thread_cpu_time();
    let mut reports = [
        StageReport::new(source.name()),
        StageReport::new(a.name()),
        StageReport::new(b.name()),
        StageReport::new(c.name()),
    ];
    let (mut from_a, mut from_b, mut output) = (Vec::new(), Vec::new(), Vec::new());

    // Pass whatever `a` and `b` produced down the chain, in order.
    let flush = |reports: &mut [StageReport; 4],
                 b: &mut B,
                 c: &mut C,
                 from_a: &mut Vec<A::Out>,
                 from_b: &mut Vec<B::Out>,
                 output: &mut Vec<C::Out>| {
        reports[1].items_out += from_a.len() as u64;
        for item in from_a.drain(..) {
            reports[2].items_in += 1;
            let t = Instant::now();
            b.process(item, from_b);
            reports[2].busy += t.elapsed();
            reports[2].items_out += from_b.len() as u64;
            for item in from_b.drain(..) {
                reports[3].items_in += 1;
                let before = output.len();
                let t = Instant::now();
                c.process(item, output);
                reports[3].busy += t.elapsed();
                reports[3].items_out += (output.len() - before) as u64;
            }
        }
    };

    loop {
        let idle_before = source.idle_time();
        let t = Instant::now();
        let item = source.next_item();
        reports[0].busy += t.elapsed().saturating_sub(source.idle_time() - idle_before);
        let Some(item) = item else { break };
        reports[0].items_in += 1;
        reports[0].items_out += 1;
        reports[1].items_in += 1;
        let t = Instant::now();
        a.process(item, &mut from_a);
        reports[1].busy += t.elapsed();
        flush(
            &mut reports,
            &mut b,
            &mut c,
            &mut from_a,
            &mut from_b,
            &mut output,
        );
    }
    a.finish(&mut from_a);
    flush(
        &mut reports,
        &mut b,
        &mut c,
        &mut from_a,
        &mut from_b,
        &mut output,
    );
    b.finish(&mut from_b);
    reports[2].items_out += from_b.len() as u64;
    for item in from_b.drain(..) {
        reports[3].items_in += 1;
        c.process(item, &mut output);
    }
    c.finish(&mut output);
    reports[3].items_out = output.len() as u64;
    let mut workers = a.worker_reports();
    workers.extend(b.worker_reports());
    workers.extend(c.worker_reports());

    let cpu = match (cpu_start, thread_cpu_time()) {
        (Some(before), Some(after)) => Some(after.saturating_sub(before)),
        _ => None,
    };
    let thread = ThreadReport {
        name: "pipeline",
        stages: reports.to_vec(),
        cpu,
    };
    let mut threads = vec![thread];
    threads.append(&mut workers);
    (output, threads, OverrunStats::default())
}

fn run_threaded<S, A, B, C>(
    source: S,
    a: A,
    b: B,
    c: C,
    config: &RuntimeConfig,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> Parts<C::Out>
where
    S: Source,
    A: Stage<In = S::Item>,
    B: Stage<In = A::Out>,
    C: Stage<In = B::Out>,
{
    let (to_a, a_in) = mpsc::sync_channel(config.capture_queue);
    let (to_b, b_in) = mpsc::sync_channel(config.stage_queue);
    let (to_c, c_in) = mpsc::sync_channel(config.stage_queue);
    let names = [source.name(), a.name(), b.name(), c.name()];

    thread::scope(|scope| {
        let spawn = |name: &'static str| thread::Builder::new().name(format!("fathommodem-{name}"));
        let handles = (
            spawn(names[0])
                .spawn_scoped(scope, move || source_thread(source, &to_a, on_overrun))
                .expect("spawn source thread"),
            spawn(names[1])
                .spawn_scoped(scope, move || stage_thread(a, &a_in, Some(&to_b)))
                .expect("spawn stage thread"),
            spawn(names[2])
                .spawn_scoped(scope, move || stage_thread(b, &b_in, Some(&to_c)))
                .expect("spawn stage thread"),
            spawn(names[3])
                .spawn_scoped(scope, move || stage_thread(c, &c_in, None))
                .expect("spawn stage thread"),
        );
        let joined = (
            handles.0.join(),
            handles.1.join(),
            handles.2.join(),
            handles.3.join(),
        );
        // Pass on the first panic, in pipeline order.
        let (source_report, overruns) = joined.0.unwrap_or_else(|e| panic::resume_unwind(e));
        let (_, a_report, mut a_workers) = joined.1.unwrap_or_else(|e| panic::resume_unwind(e));
        let (_, b_report, mut b_workers) = joined.2.unwrap_or_else(|e| panic::resume_unwind(e));
        let (output, c_report, mut c_workers) =
            joined.3.unwrap_or_else(|e| panic::resume_unwind(e));
        let mut threads = vec![source_report, a_report, b_report, c_report];
        threads.append(&mut a_workers);
        threads.append(&mut b_workers);
        threads.append(&mut c_workers);
        (output, threads, overruns)
    })
}

fn cpu_since(start: Option<Duration>) -> Option<Duration> {
    match (start, thread_cpu_time()) {
        (Some(before), Some(after)) => Some(after.saturating_sub(before)),
        _ => None,
    }
}

/// Send `item`, counting the time spent waiting for room. Returns false
/// when the next stage has gone.
fn send_blocking<T>(sender: &SyncSender<T>, item: T, report: &mut StageReport) -> bool {
    let t = Instant::now();
    let sent = sender.send(item).is_ok();
    report.blocked += t.elapsed();
    if sent {
        report.items_out += 1;
    }
    sent
}

fn source_thread<S: Source>(
    mut source: S,
    sender: &SyncSender<S::Item>,
    on_overrun: &(dyn Fn(OverrunEvent) + Sync),
) -> (ThreadReport, OverrunStats) {
    let cpu_start = thread_cpu_time();
    let live = source.is_live();
    let mut report = StageReport::new(source.name());
    let mut stats = OverrunStats::default();
    // Blocks held while the queue is full, with the time each arrived.
    let mut held: VecDeque<(Instant, S::Item)> = VecDeque::new();
    let mut episode: Option<(Instant, u64, usize)> = None;
    let mut downstream_gone = false;

    'outer: loop {
        // Pass on held blocks first, oldest first, without waiting.
        while let Some((arrived, item)) = held.pop_front() {
            match sender.try_send(item) {
                Ok(()) => {
                    report.items_out += 1;
                    stats.max_delay = stats.max_delay.max(arrived.elapsed());
                }
                Err(TrySendError::Full(item)) => {
                    held.push_front((arrived, item));
                    break;
                }
                Err(TrySendError::Disconnected(_)) => {
                    downstream_gone = true;
                    break 'outer;
                }
            }
        }
        if held.is_empty() {
            if let Some((started, count, peak)) = episode.take() {
                on_overrun(OverrunEvent::Ended {
                    held: count,
                    peak,
                    duration: started.elapsed(),
                });
            }
        }

        let idle_before = source.idle_time();
        let t = Instant::now();
        let item = source.next_item();
        report.busy += t.elapsed().saturating_sub(source.idle_time() - idle_before);
        let Some(item) = item else { break };
        let index = report.items_in;
        report.items_in += 1;

        if !live {
            if !send_blocking(sender, item, &mut report) {
                downstream_gone = true;
                break;
            }
            continue;
        }
        let item = if held.is_empty() {
            match sender.try_send(item) {
                Ok(()) => {
                    report.items_out += 1;
                    continue;
                }
                Err(TrySendError::Full(item)) => item,
                Err(TrySendError::Disconnected(_)) => {
                    downstream_gone = true;
                    break;
                }
            }
        } else {
            item
        };
        let now = Instant::now();
        held.push_back((now, item));
        stats.held += 1;
        stats.peak = stats.peak.max(held.len());
        match episode.as_mut() {
            Some((_, count, peak)) => {
                *count += 1;
                *peak = (*peak).max(held.len());
            }
            None => {
                stats.episodes += 1;
                episode = Some((now, 1, 1));
                on_overrun(OverrunEvent::Started { item: index });
            }
        }
    }

    // The source has ended. Hand on what is held, waiting for room now.
    if !downstream_gone {
        for (arrived, item) in held.drain(..) {
            if !send_blocking(sender, item, &mut report) {
                break;
            }
            stats.max_delay = stats.max_delay.max(arrived.elapsed());
        }
        if let Some((started, count, peak)) = episode.take() {
            on_overrun(OverrunEvent::Ended {
                held: count,
                peak,
                duration: started.elapsed(),
            });
        }
    }

    let thread = ThreadReport {
        name: report.name,
        stages: vec![report],
        cpu: cpu_since(cpu_start),
    };
    (thread, stats)
}

/// Run one stage until its input ends. With no `sender`, the outputs
/// are collected and returned. The last item holds the reports of any
/// threads the stage ran itself.
fn stage_thread<T: Stage>(
    mut stage: T,
    receiver: &Receiver<T::In>,
    sender: Option<&SyncSender<T::Out>>,
) -> (Vec<T::Out>, ThreadReport, Vec<ThreadReport>) {
    let cpu_start = thread_cpu_time();
    let mut report = StageReport::new(stage.name());
    let mut out = Vec::new();
    let mut collected = Vec::new();

    // Returns false when the next stage has gone.
    let mut pass_on = |out: &mut Vec<T::Out>, report: &mut StageReport| -> bool {
        match sender {
            Some(sender) => out
                .drain(..)
                .all(|item| send_blocking(sender, item, report)),
            None => {
                report.items_out += out.len() as u64;
                collected.append(out);
                true
            }
        }
    };

    let mut downstream_gone = false;
    for item in receiver {
        report.items_in += 1;
        let t = Instant::now();
        stage.process(item, &mut out);
        report.busy += t.elapsed();
        if !pass_on(&mut out, &mut report) {
            downstream_gone = true;
            break;
        }
    }
    if !downstream_gone {
        let t = Instant::now();
        stage.finish(&mut out);
        report.busy += t.elapsed();
        pass_on(&mut out, &mut report);
    }

    let workers = stage.worker_reports();
    let thread = ThreadReport {
        name: report.name,
        stages: vec![report],
        cpu: cpu_since(cpu_start),
    };
    (collected, thread, workers)
}
