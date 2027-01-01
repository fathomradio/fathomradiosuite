//! Blocks from a receiver that is running now.
//!
//! [`Live`] reads a [`LiveSource`] on a thread of its own and gives the same
//! [`Block`]s a recording gives. A program that takes them too slowly loses
//! blocks and is told so. The receiver is never kept waiting, because it
//! would then lose samples without saying how many.
//!
//! A source can only receive. There is nothing here to transmit with.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::recording::Datatype;
use crate::samples::Iq;
use crate::stream::{Block, StreamError};

/// Blocks a second.
const BLOCKS: f64 = 50.0;
/// Blocks that wait for a slow program, about two seconds.
const WAITING: usize = 100;
/// Samples thrown away after a start or a retune. The tuner settles in that
/// time and what was on its way from before arrives.
const SETTLE_S: f64 = 0.15;
/// A receiver that gives nothing for this long is gone.
const SILENT: Duration = Duration::from_secs(3);
/// How long a start may take to catch up with what the driver kept.
const KEPT_WITHIN: Duration = Duration::from_secs(2);
/// How far the sample clock may drift from the computer's before the time is
/// set anew.
const DRIFT_NS: i128 = 100_000_000;
/// A component from here up counts as clipped. Drivers scale full scale to
/// a little less than 1.
const FULL: f32 = 0.99;

/// What one read gave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveRead {
    /// This many samples, at the start of the buffer.
    Samples(usize),
    /// None within the time allowed.
    Nothing,
    /// The driver dropped samples since the last read.
    Lost,
}

/// A receiver that has been opened and set up.
pub trait LiveSource: Send {
    /// Complex samples per second.
    fn sample_rate(&self) -> f64;

    /// RF centre, Hz. It may change by itself when a radio is tuned at its
    /// own dial; that starts a new epoch as [`tune`](Self::tune) does.
    fn center_hz(&self) -> f64;

    /// Gain, dB, unless the receiver sets it itself.
    fn gain_db(&self) -> Option<f64>;

    /// Wait at most `timeout` for samples.
    ///
    /// # Errors
    ///
    /// The receiver failed or was removed.
    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String>;

    /// Change the centre.
    ///
    /// # Errors
    ///
    /// The receiver cannot tune there. It stays where it is and goes on.
    fn tune(&mut self, center_hz: f64) -> Result<(), String>;

    /// Change the gain, or let the receiver set it itself.
    ///
    /// # Errors
    ///
    /// The receiver cannot do that. It stays as it is and goes on.
    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String>;

    /// The smallest type that holds every value the receiver can give.
    fn datatype(&self) -> Datatype;

    /// How many samples a driver hands over at once, when that takes a good
    /// part of the time a tuner settles in. So many may still be from before a change.
    fn at_once(&self) -> usize {
        0
    }

    /// Whether the receiver said, since this was last asked, that it was
    /// overloaded. Only for one that says so beside its samples.
    fn overloaded(&mut self) -> bool {
        false
    }
}

/// A change to a running receiver.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Change {
    Tune(f64),
    Gain(Option<f64>),
}

/// A change, and who waits for what came of it.
type Wanted = (Change, Option<Sender<Result<Tuned, String>>>);

/// What a block says about the receiver.
#[derive(Clone, Copy, PartialEq)]
struct Tuned {
    center_hz: f64,
    gain_db: Option<f64>,
}

/// Turns reads into blocks. Has no thread and no clock.
struct Cutter {
    rate: f64,
    /// Samples to throw away after a start or a change.
    unsettled: usize,
    block: usize,
    pending: Vec<Iq>,
    /// Epoch and samples of the blocks that were taken.
    epoch: usize,
    given: u64,
    /// The receiver said that it was overloaded in the next block.
    overloaded: bool,
    any: bool,
    /// Something is missing before the next block.
    gap: bool,
    /// UTC of the sample the count starts from, and samples since.
    anchor_ns: i128,
    since: u64,
    /// Samples still to throw away, and until the time is set the earliest
    /// that the first of them can have been, and their number.
    settle: usize,
    settling: Option<(i128, u64)>,
    /// How late the least late read of this second was, and its samples.
    late_ns: i128,
    counted: u64,
}

impl Cutter {
    fn new(rate: f64, at_once: usize) -> Self {
        let mut cutter = Self {
            rate,
            unsettled: (rate * SETTLE_S) as usize + at_once,
            block: ((rate / BLOCKS) as usize).clamp(256, 1 << 16),
            pending: Vec::new(),
            epoch: 0,
            given: 0,
            overloaded: false,
            any: false,
            gap: true,
            anchor_ns: 0,
            since: 0,
            settle: 0,
            settling: None,
            late_ns: i128::MAX,
            counted: 0,
        };
        cutter.cut(true);
        cutter
    }

    fn span_ns(&self, samples: u64) -> i128 {
        (samples as f64 / self.rate * 1e9).round() as i128
    }

    /// Samples are missing here, or the receiver was changed. `settle` throws
    /// away what comes first.
    fn cut(&mut self, settle: bool) {
        self.pending.clear();
        self.gap = true;
        self.settling = Some((i128::MAX, 0));
        self.settle = if settle { self.unsettled } else { 0 };
    }

    /// Take `samples`, the last of which was read at `now_ns`. `send` says
    /// whether it took the block.
    fn push(
        &mut self,
        mut samples: &[Iq],
        now_ns: i128,
        tuned: Tuned,
        send: &mut dyn FnMut(Block) -> bool,
    ) {
        if samples.is_empty() {
            return;
        }
        if let Some((start, before)) = self.settling {
            let taken = before + samples.len() as u64;
            let start = start.min(now_ns - self.span_ns(taken));
            self.settling = Some((start, taken));
            let skipped = self.settle.min(samples.len());
            self.settle -= skipped;
            samples = &samples[skipped..];
            if samples.is_empty() {
                return;
            }
            self.settling = None;
            self.anchor_ns = start + self.span_ns(taken - samples.len() as u64);
            (self.since, self.counted, self.late_ns) = (0, 0, i128::MAX);
        } else {
            let end = self.since + (self.pending.len() + samples.len()) as u64;
            let late = now_ns - self.anchor_ns - self.span_ns(end);
            self.late_ns = self.late_ns.min(late);
            self.counted += samples.len() as u64;
            if self.counted as f64 >= self.rate {
                let late = std::mem::replace(&mut self.late_ns, i128::MAX);
                self.counted = 0;
                if late.abs() > DRIFT_NS {
                    // The clocks ran apart, or the driver lost samples and
                    // did not say so. The count is no longer the time.
                    // The least late read of the second sets it right.
                    self.since += self.pending.len() as u64;
                    self.pending.clear();
                    self.anchor_ns += late;
                    self.gap = true;
                }
            }
        }
        for sample in samples {
            self.pending.push(*sample);
            if self.pending.len() == self.block {
                self.finish(tuned, send);
            }
        }
    }

    fn finish(&mut self, tuned: Tuned, send: &mut dyn FnMut(Block) -> bool) {
        let samples = std::mem::replace(&mut self.pending, Vec::with_capacity(self.block));
        let len = samples.len() as u64;
        let clipped = samples
            .iter()
            .filter(|s| s[0].abs() >= FULL || s[1].abs() >= FULL)
            .count()
            .max(usize::from(std::mem::take(&mut self.overloaded)));
        let epoch = self.epoch + usize::from(self.gap && self.any);
        let block = Block {
            epoch,
            start_sample: self.given,
            center_hz: Some(tuned.center_hz),
            sample_rate: self.rate,
            utc_ns: Some(self.anchor_ns + self.span_ns(self.since)),
            gain_db: tuned.gain_db,
            discontinuity: self.gap,
            clipped,
            samples,
        };
        self.since += len;
        if send(block) {
            (self.epoch, self.any, self.gap) = (epoch, true, false);
            self.given += len;
        } else {
            self.gap = true;
        }
    }
}

/// A receiver being read, until this is dropped.
///
/// Iterating gives blocks as they arrive. Samples are counted without those
/// that were lost. After a loss, a retune or a change of gain, the next block
/// starts a new epoch, is marked as a discontinuity and has the right time.
pub struct Live {
    blocks: Receiver<Result<Block, StreamError>>,
    changes: Sender<Wanted>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Live {
    /// Start with what is received from now on. What the driver has kept since
    /// it was opened is thrown away: its times are not known.
    #[must_use]
    pub fn start(source: Box<dyn LiveSource>) -> Self {
        Self::with_clock(source, WAITING, true, || {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            now.map_or(0, |d| d.as_nanos() as i128)
        })
    }

    fn with_clock(
        mut source: Box<dyn LiveSource>,
        waiting: usize,
        fresh: bool,
        now_ns: impl Fn() -> i128 + Send + 'static,
    ) -> Self {
        let (to, blocks) = sync_channel(waiting);
        let (changes, wanted) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            let ready = if fresh {
                discard_kept(source.as_mut())
            } else {
                Ok(())
            };
            let ended = ready.and_then(|()| read(source.as_mut(), &to, &wanted, &stopped, &now_ns));
            if let Err(why) = ended {
                // Waits for room, so that the program learns of it.
                let _ = to.send(Err(StreamError::Source(io::Error::other(why))));
            }
        });
        Self {
            blocks,
            changes,
            stop,
            thread: Some(thread),
        }
    }

    /// To change it while something else has the blocks.
    #[must_use]
    pub fn control(&self) -> Control {
        Control(self.changes.clone())
    }

    /// Change the centre from now on. A frequency the receiver cannot tune to
    /// ends the blocks with an error.
    pub fn tune(&self, center_hz: f64) {
        self.control().tune(center_hz);
    }

    /// Change the gain from now on. `None` lets the receiver set it.
    pub fn set_gain(&self, gain_db: Option<f64>) {
        let _ = self.changes.send((Change::Gain(gain_db), None));
    }
}

impl Iterator for Live {
    type Item = Result<Block, StreamError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.blocks.recv().ok()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Closed first, so that the thread does not wait for room in it.
        let (_, nothing) = sync_channel(0);
        self.blocks = nothing;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Changes a running receiver from elsewhere than where its blocks are read.
#[derive(Clone)]
pub struct Control(Sender<Wanted>);

impl Control {
    /// As [`Live::tune`].
    pub fn tune(&self, center_hz: f64) {
        let _ = self.0.send((Change::Tune(center_hz), None));
    }

    /// Change the centre and give the one it has then. Unlike
    /// [`tune`](Self::tune), a refusal leaves the receiver running.
    ///
    /// # Errors
    ///
    /// Why the receiver stays where it is.
    pub fn try_tune(&self, center_hz: f64) -> Result<f64, String> {
        self.ask(Change::Tune(center_hz)).map(|now| now.center_hz)
    }

    /// Change the gain and give the one it has then, as
    /// [`try_tune`](Self::try_tune) does.
    ///
    /// # Errors
    ///
    /// Why the receiver keeps its gain.
    pub fn try_gain(&self, gain_db: Option<f64>) -> Result<Option<f64>, String> {
        self.ask(Change::Gain(gain_db)).map(|now| now.gain_db)
    }

    fn ask(&self, change: Change) -> Result<Tuned, String> {
        let (to, answer) = channel();
        let _ = self.0.send((change, Some(to)));
        // Nobody answers once the receiver has ended.
        answer
            .recv()
            .unwrap_or_else(|_| Err("the receiver has ended".into()))
    }
}

/// Read and forget until the receiver has to be waited for.
fn discard_kept(source: &mut dyn LiveSource) -> Result<(), String> {
    let mut buf = vec![[0.0; 2]; 4096];
    let began = Instant::now();
    while began.elapsed() < KEPT_WITHIN {
        let asked = Instant::now();
        match source.read(&mut buf, Duration::from_millis(100))? {
            // Nobody can receive this much in half its time.
            LiveRead::Samples(n)
                if asked.elapsed().as_secs_f64() < n as f64 / source.sample_rate() / 2.0 => {}
            LiveRead::Lost => {}
            _ => return Ok(()),
        }
    }
    Ok(())
}

fn read(
    source: &mut dyn LiveSource,
    to: &SyncSender<Result<Block, StreamError>>,
    wanted: &Receiver<Wanted>,
    stop: &AtomicBool,
    now_ns: &dyn Fn() -> i128,
) -> Result<(), String> {
    let mut cutter = Cutter::new(source.sample_rate(), source.at_once());
    let mut buf = vec![[0.0; 2]; cutter.block];
    let wait = Duration::from_millis(100);
    let mut silent = Duration::ZERO;
    let mut gone = false;
    let mut last = None;
    while !stop.load(Ordering::SeqCst) && !gone {
        while let Ok((change, asked)) = wanted.try_recv() {
            let done = match change {
                Change::Tune(hz) => source.tune(hz),
                Change::Gain(db) => source.set_gain(db),
            };
            if done.is_ok() {
                cutter.cut(true);
            }
            let Some(asked) = asked else {
                done?;
                continue;
            };
            let _ = asked.send(done.map(|()| Tuned {
                center_hz: source.center_hz(),
                gain_db: source.gain_db(),
            }));
        }
        match source.read(&mut buf, wait)? {
            LiveRead::Samples(n) if n > 0 => {
                silent = Duration::ZERO;
                let tuned = Tuned {
                    center_hz: source.center_hz(),
                    gain_db: source.gain_db(),
                };
                if last.replace(tuned).is_some_and(|was| was != tuned) {
                    cutter.cut(true);
                }
                cutter.overloaded |= source.overloaded();
                cutter.push(
                    &buf[..n],
                    now_ns(),
                    tuned,
                    &mut |block| match to.try_send(Ok(block)) {
                        Ok(()) => true,
                        Err(TrySendError::Full(_)) => false,
                        Err(TrySendError::Disconnected(_)) => {
                            gone = true;
                            false
                        }
                    },
                );
            }
            LiveRead::Samples(_) | LiveRead::Nothing => {
                silent += wait;
                if silent >= SILENT {
                    return Err("the receiver gives no samples".into());
                }
            }
            LiveRead::Lost => cutter.cut(false),
        }
    }
    Ok(())
}

/// Gain of a [`TestSource`] that sets it itself.
const USUAL_GAIN_DB: f64 = 20.0;

/// Noise, a steady tone 10 kHz above the centre and a Morse-like keyed tone
/// 5 kHz below it, made on this computer. To try a program without a receiver.
/// They are louder with more gain, and overload it from 34 dB up.
pub struct TestSource {
    rate: f64,
    center_hz: f64,
    gain_db: Option<f64>,
    made: u64,
    started: std::time::Instant,
    noise: u64,
}

impl TestSource {
    #[must_use]
    pub fn new(center_hz: f64, rate: f64) -> Self {
        Self {
            rate,
            center_hz,
            gain_db: Some(USUAL_GAIN_DB),
            made: 0,
            started: std::time::Instant::now(),
            noise: 0x9e37_79b9_7f4a_7c15,
        }
    }
}

impl LiveSource for TestSource {
    fn sample_rate(&self) -> f64 {
        self.rate
    }

    fn center_hz(&self) -> f64 {
        self.center_hz
    }

    fn gain_db(&self) -> Option<f64> {
        self.gain_db
    }

    fn read(&mut self, buf: &mut [Iq], timeout: Duration) -> Result<LiveRead, String> {
        let end = Duration::from_secs_f64((self.made + buf.len() as u64) as f64 / self.rate);
        let wait = end.saturating_sub(self.started.elapsed());
        thread::sleep(wait.min(timeout));
        if wait > timeout {
            return Ok(LiveRead::Nothing);
        }
        let gain = 10f64.powf((self.gain_db.unwrap_or(USUAL_GAIN_DB) - USUAL_GAIN_DB) / 20.0);
        let level = |x: f64| (x * gain).clamp(-1.0, 1.0) as f32;
        for sample in buf.iter_mut() {
            let t = self.made as f64 / self.rate;
            let turn = |hz: f64| (std::f64::consts::TAU * (hz * t).fract()).sin_cos();
            let (steady, keyed) = (turn(10_000.0), turn(-5_000.0));
            let on = f64::from(u8::from(t.fract() < 0.6));
            let mut noise = || {
                self.noise ^= self.noise << 13;
                self.noise ^= self.noise >> 7;
                self.noise ^= self.noise << 17;
                (self.noise >> 40) as f64 / f64::from(1 << 24) - 0.5
            };
            *sample = [
                level(0.1 * steady.1 + 0.1 * on * keyed.1 + 0.02 * noise()),
                level(0.1 * steady.0 + 0.1 * on * keyed.0 + 0.02 * noise()),
            ];
            self.made += 1;
        }
        Ok(LiveRead::Samples(buf.len()))
    }

    fn tune(&mut self, center_hz: f64) -> Result<(), String> {
        self.center_hz = center_hz;
        Ok(())
    }

    fn set_gain(&mut self, gain_db: Option<f64>) -> Result<(), String> {
        self.gain_db = gain_db;
        Ok(())
    }

    fn datatype(&self) -> Datatype {
        Datatype::Ci16Le
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicI64;

    use super::*;
    use crate::Converter;

    const RATE: f64 = 48_000.0;
    const NOON: i128 = 1_728_043_200_000_000_000;
    const TUNED: Tuned = Tuned {
        center_hz: 7_100_000.0,
        gain_db: Some(20.0),
    };

    /// Samples that carry their own number.
    fn numbered(from: u64, count: u64) -> Vec<Iq> {
        let value = |n: u64| [(n % 1_000) as f32 / 2_000.0, (n / 1_000) as f32 / 2_000.0];
        (from..from + count).map(value).collect()
    }

    fn number(sample: Iq) -> u64 {
        ((sample[0] * 2_000.0).round() + 1_000.0 * (sample[1] * 2_000.0).round()) as u64
    }

    fn ns(samples: u64) -> i128 {
        (samples as f64 / RATE * 1e9).round() as i128
    }

    /// Reads of 480 samples, each up to 30 ms late.
    fn run(cutter: &mut Cutter, from: u64, reads: u64, out: &mut Vec<Block>) {
        for n in 0..reads {
            let first = from + n * 480;
            let late = i128::from(n * 7 % 4) * 10_000_000;
            let now = NOON + ns(first + 480) + late;
            cutter.push(&numbered(first, 480), now, TUNED, &mut |block| {
                out.push(block);
                true
            });
        }
    }

    fn check(block: &Block) {
        let first = number(block.samples[0]);
        let off = block.utc_ns.unwrap() - NOON - ns(first);
        assert!(off.abs() < 1_000, "sample {first} is {off} ns off");
        for (n, sample) in block.samples.iter().enumerate() {
            assert_eq!(number(*sample), first + n as u64);
        }
    }

    #[test]
    fn blocks_have_the_time_of_their_samples_whatever_the_reads_do() {
        let mut cutter = Cutter::new(RATE, 0);
        let mut out = Vec::new();
        run(&mut cutter, 0, 400, &mut out);
        assert_eq!(out[0].samples.len(), 960);
        // The first 150 ms are thrown away.
        assert_eq!(number(out[0].samples[0]), 7_200);
        for (n, block) in out.iter().enumerate() {
            check(block);
            assert_eq!(block.start_sample, n as u64 * 960);
            assert_eq!((block.epoch, block.discontinuity), (0, n == 0));
            assert_eq!(block.center_hz, Some(7_100_000.0));
        }
    }

    #[test]
    fn a_driver_that_hands_over_much_at_once_gives_no_false_loss() {
        // Half a second at once, read in pieces, as rtl_tcp does at low rates.
        const AT_ONCE: u64 = 24_000;
        let mut cutter = Cutter::new(RATE, AT_ONCE as usize);
        let mut out = Vec::new();
        for n in 0..1_000u64 {
            let handed_over = (n * 480 / AT_ONCE + 1) * AT_ONCE;
            let now = NOON + ns(handed_over);
            cutter.push(&numbered(n * 480, 480), now, TUNED, &mut |block| {
                out.push(block);
                true
            });
        }
        // 0.15 s and what was on its way from before.
        assert_eq!(number(out[0].samples[0]), 7_200 + AT_ONCE);
        out.iter().for_each(check);
        assert!(out.iter().all(|b| b.epoch == 0));
    }

    #[test]
    fn a_loss_starts_a_new_epoch_at_the_right_time() {
        let mut cutter = Cutter::new(RATE, 0);
        let mut out = Vec::new();
        run(&mut cutter, 0, 100, &mut out);
        let before = out.len();
        cutter.cut(false);
        run(&mut cutter, 60_000, 100, &mut out);
        out.iter().for_each(check);
        assert_eq!(number(out[before].samples[0]), 60_000);
        assert!(out[before].discontinuity && !out[before + 1].discontinuity);
        assert_eq!((out[before - 1].epoch, out[before].epoch), (0, 1));
        assert_eq!(out[before].start_sample, before as u64 * 960);
    }

    #[test]
    fn a_loss_nobody_told_of_is_found_by_the_clock() {
        let mut cutter = Cutter::new(RATE, 0);
        let mut out = Vec::new();
        run(&mut cutter, 0, 200, &mut out);
        // 0.2 s are missing.
        run(&mut cutter, 96_000 + 9_600, 400, &mut out);
        let last = out.last().unwrap();
        assert_eq!(last.epoch, 1);
        check(last);
        assert_eq!(out.iter().filter(|b| b.discontinuity).count(), 2);
    }

    #[test]
    fn blocks_that_are_not_taken_leave_a_gap() {
        let mut cutter = Cutter::new(RATE, 0);
        let mut out: Vec<Block> = Vec::new();
        for n in 0..200u64 {
            let now = NOON + ns(n * 480 + 480);
            cutter.push(&numbered(n * 480, 480), now, TUNED, &mut |block| {
                let take = !(80..120).contains(&n);
                if take {
                    out.push(block);
                }
                take
            });
        }
        out.iter().for_each(check);
        let gap: Vec<usize> = (0..out.len()).filter(|&n| out[n].discontinuity).collect();
        assert_eq!(gap.len(), 2);
        let (before, after) = (&out[gap[1] - 1], &out[gap[1]]);
        assert_eq!((before.epoch, after.epoch), (0, 1));
        assert_eq!(after.start_sample, before.start_sample + 960);
        assert_eq!(
            number(after.samples[0]),
            number(before.samples[0]) + 960 * 21
        );
    }

    /// Does as it is told, in no time.
    struct Script {
        steps: VecDeque<Result<LiveRead, String>>,
        clock: Arc<AtomicI64>,
        center_hz: f64,
        /// The radio is tuned by hand when so many steps are left.
        turned: usize,
    }

    impl LiveSource for Script {
        fn sample_rate(&self) -> f64 {
            RATE
        }
        fn center_hz(&self) -> f64 {
            self.center_hz
        }
        fn gain_db(&self) -> Option<f64> {
            None
        }
        fn read(&mut self, buf: &mut [Iq], _: Duration) -> Result<LiveRead, String> {
            if self.steps.len() == self.turned {
                self.center_hz += 5_000.0;
            }
            let step = self.steps.pop_front().unwrap_or(Ok(LiveRead::Nothing));
            if let Ok(LiveRead::Samples(n)) = step {
                buf[..n].fill([1.0, 0.0]);
                self.clock.fetch_add(ns(n as u64) as i64, Ordering::SeqCst);
            }
            step
        }
        fn tune(&mut self, center_hz: f64) -> Result<(), String> {
            if center_hz < 0.0 {
                return Err("cannot tune there".into());
            }
            self.center_hz = center_hz;
            Ok(())
        }
        fn set_gain(&mut self, _: Option<f64>) -> Result<(), String> {
            Ok(())
        }
        fn datatype(&self) -> Datatype {
            Datatype::Ci8
        }
    }

    fn script(steps: impl IntoIterator<Item = Result<LiveRead, String>>, waiting: usize) -> Live {
        turned(steps, waiting, usize::MAX)
    }

    fn turned(
        steps: impl IntoIterator<Item = Result<LiveRead, String>>,
        waiting: usize,
        turned: usize,
    ) -> Live {
        let clock = Arc::new(AtomicI64::new(0));
        let time = Arc::clone(&clock);
        let source = Script {
            steps: steps.into_iter().collect(),
            clock,
            center_hz: 7_100_000.0,
            turned,
        };
        Live::with_clock(Box::new(source), waiting, false, move || {
            i128::from(time.load(Ordering::SeqCst))
        })
    }

    #[test]
    fn a_receiver_that_is_removed_or_silent_ends_with_the_reason() {
        let samples = std::iter::repeat_n(Ok(LiveRead::Samples(960)), 20);
        let gone = samples.clone().chain([Err("unplugged".into())]);
        let all: Vec<_> = script(gone, 100).collect();
        assert!(all.len() > 10);
        let (last, blocks) = all.split_last().unwrap();
        assert!(last.as_ref().unwrap_err().to_string().contains("unplugged"));
        assert!(blocks
            .iter()
            .all(|b| b.as_ref().is_ok_and(|b| b.clipped == b.samples.len())));

        let all: Vec<_> = script(samples, 100).collect();
        let last = all.last().unwrap().as_ref().unwrap_err().to_string();
        assert!(last.contains("no samples"), "{last}");
    }

    #[test]
    fn a_dial_turned_at_the_radio_is_a_new_epoch() {
        let samples = std::iter::repeat_n(Ok(LiveRead::Samples(960)), 60);
        let gone = samples.chain([Err("the end".into())]);
        let mut all: Vec<_> = turned(gone, 100, 30).collect();
        assert!(all.pop().unwrap().is_err());
        let all: Vec<Block> = all.into_iter().map(Result::unwrap).collect();
        let next = all.iter().position(|b| b.epoch == 1).unwrap();
        assert!(all[next].discontinuity);
        // 31 reads before it and 29 after, each less 0.15 s, which is 7.5 reads.
        assert_eq!((next, all.len() - next), (23, 21));
        for (n, block) in all.iter().enumerate() {
            let center = 7_100_000.0 + if n < next { 0.0 } else { 5_000.0 };
            assert_eq!(
                (block.center_hz, block.epoch),
                (Some(center), usize::from(n >= next))
            );
        }
    }

    #[test]
    fn a_program_that_does_not_read_never_stops_the_receiver() {
        let samples = std::iter::repeat_n(Ok(LiveRead::Samples(960)), 500);
        let live = script(samples.chain([Err("the end was reached".into())]), 4);
        thread::sleep(Duration::from_millis(200));
        let all: Vec<_> = live.collect();
        // What fitted, and the reason for the end.
        assert_eq!(all.len(), 5);
        assert!(all[4].is_err());
    }

    #[test]
    fn what_was_kept_before_the_start_is_thrown_away() {
        let source = TestSource::new(7_100_000.0, RATE);
        thread::sleep(Duration::from_millis(700));
        let now = || SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let began = now().as_nanos() as i128;
        let mut live = Live::start(Box::new(source));
        let mut samples = 0;
        for _ in 0..10 {
            let block = live.next().unwrap().unwrap();
            let end = block.utc_ns.unwrap() + ns(block.samples.len() as u64);
            assert_eq!(block.epoch, 0);
            assert!(end <= now().as_nanos() as i128 + 5_000_000, "in the future");
            assert!(end > began, "from before the start");
            samples += block.samples.len() as u64;
        }
        let took = now().as_nanos() as i128 - began;
        assert!(ns(samples) <= took, "{} in {took}", ns(samples));
    }

    #[test]
    fn a_retune_is_a_new_epoch_and_a_dropped_receiver_is_closed() {
        let mut live = Live::start(Box::new(TestSource::new(7_100_000.0, RATE)));
        let first = live.next().unwrap().unwrap();
        assert_eq!((first.epoch, first.center_hz), (0, Some(7_100_000.0)));
        live.tune(14_050_000.0);
        let next = live
            .by_ref()
            .map(Result::unwrap)
            .find(|b| b.epoch == 1)
            .unwrap();
        assert!(next.discontinuity);
        assert_eq!(next.center_hz, Some(14_050_000.0));
        assert!(next.utc_ns.unwrap() > first.utc_ns.unwrap() + 150_000_000);

        let begun = std::time::Instant::now();
        drop(live);
        assert!(begun.elapsed() < Duration::from_secs(1));

        // One who asks is told, and the receiver goes on.
        let mut live = Live::start(Box::new(Converter::new(
            Box::new(TestSource::new(7_100_000.0, RATE)),
            0.0,
        )));
        let control = live.control();
        assert_eq!(control.try_tune(14_050_000.0), Ok(14_050_000.0));
        assert_eq!(control.try_gain(Some(12.0)), Ok(Some(12.0)));
        assert_eq!(control.try_gain(None), Ok(None));
        let now = live.find(|b| b.as_ref().is_ok_and(|b| b.gain_db.is_none()));
        assert_eq!(now.unwrap().unwrap().center_hz, Some(14_050_000.0));
        drop(live);
        assert!(control.try_gain(None).is_err());

        let steps = std::iter::repeat_n(Ok(LiveRead::Samples(960)), 50);
        let mut live = script(steps, 100);
        let refused = live.control();
        let told = thread::spawn(move || refused.try_tune(-1.0));
        assert!(live.next().unwrap().is_ok());
        // Asked in time or after its end, it stays where it was.
        assert!(told.join().unwrap().is_err());
        assert!(live
            .take_while(Result::is_ok)
            .all(|b| b.unwrap().center_hz == Some(7_100_000.0)));

        let live = script(std::iter::repeat_n(Ok(LiveRead::Samples(960)), 50), 100);
        live.tune(-1.0);
        let all: Vec<_> = live.collect();
        assert!(all.last().unwrap().is_err());
    }
}
