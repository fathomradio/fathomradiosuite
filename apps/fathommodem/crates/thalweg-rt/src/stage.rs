// SPDX-License-Identifier: GPL-2.0-or-later

//! The pieces a pipeline is built from.

use std::thread;
use std::time::{Duration, Instant};

use crate::pipeline::ThreadReport;

/// The start of a pipeline, such as an audio capture device or a file.
pub trait Source: Send {
    /// What the source produces, such as a block of samples.
    type Item: Send;

    /// Short name for reports.
    fn name(&self) -> &'static str;

    /// The next item, or `None` at the end of the stream. A live source
    /// waits here until the next item is ready.
    fn next_item(&mut self) -> Option<Self::Item>;

    /// Whether items arrive in real time and must never be held up.
    ///
    /// A live source does not wait for the pipeline: when the capture
    /// queue is full its items are held on the capture thread and
    /// counted as an overrun. A source that is not live, such as a file
    /// or the simulator, simply waits for room.
    fn is_live(&self) -> bool {
        false
    }

    /// Total time spent in [`Source::next_item`] waiting for the next
    /// item to be due, rather than producing it. Busy time in reports
    /// leaves it out.
    fn idle_time(&self) -> Duration {
        Duration::ZERO
    }
}

/// One step of a pipeline, such as a demodulator or a decoder.
pub trait Stage: Send {
    /// Input item.
    type In: Send;
    /// Output item.
    type Out: Send;

    /// Short name for reports.
    fn name(&self) -> &'static str;

    /// Handle one input and append any outputs to `out`.
    fn process(&mut self, input: Self::In, out: &mut Vec<Self::Out>);

    /// The input has ended. Append anything still held to `out`.
    fn finish(&mut self, _out: &mut Vec<Self::Out>) {}

    /// Reports for threads the stage runs itself, such as a pool of
    /// decoders. Called once, after [`Stage::finish`]; the reports are
    /// added to the pipeline's own.
    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        Vec::new()
    }
}

/// A live source that releases the items of another source at a fixed
/// interval, as a sound card delivers blocks.
///
/// Item `n` is released `n` intervals after the first call to
/// [`Source::next_item`]. If the pipeline holds this source up, later
/// items are released at once until it has caught up.
pub struct Paced<S> {
    inner: S,
    interval: Duration,
    start: Option<Instant>,
    released: u32,
    idle: Duration,
}

impl<S> Paced<S> {
    /// Release the items of `inner` one per `interval`.
    pub fn new(inner: S, interval: Duration) -> Self {
        Self {
            inner,
            interval,
            start: None,
            released: 0,
            idle: Duration::ZERO,
        }
    }
}

impl<S: Source> Source for Paced<S> {
    type Item = S::Item;

    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn next_item(&mut self) -> Option<S::Item> {
        let start = *self.start.get_or_insert_with(Instant::now);
        let due = start + self.interval * self.released;
        let now = Instant::now();
        if due > now {
            thread::sleep(due - now);
            self.idle += now.elapsed();
        }
        self.released = self.released.saturating_add(1);
        self.inner.next_item()
    }

    fn is_live(&self) -> bool {
        true
    }

    fn idle_time(&self) -> Duration {
        self.idle + self.inner.idle_time()
    }
}
