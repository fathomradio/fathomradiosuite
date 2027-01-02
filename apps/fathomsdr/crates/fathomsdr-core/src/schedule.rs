//! Scheduled I/Q recordings from a capture that is already running.
//!
//! A [`Schedule`] holds one-off and recurring entries, each with a UTC
//! start, a duration and optionally the centre frequency the recording
//! needs. [`ScheduledRecorder`] follows timed capture blocks and copies the
//! samples that fall in each occurrence into its own SigMF recording.
//!
//! The scheduler never starts, stops or retunes a source. Time comes from
//! the blocks themselves, so the same source always gives the same
//! recordings, and tests need no clock. An occurrence that the source did
//! not fully cover is still written, with [`Issue`]s saying why it is
//! incomplete; one that got no samples at all is reported as missed.

use std::fmt;
use std::io::{self, Write};

use crate::recording::{format_utc, parse_utc, MetaError, Recording};
use crate::writer::{RecordingWriter, Tuning};
use crate::{Block, Datatype};

const NS: f64 = 1e9;

/// One line of a schedule.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Used in output file names: letters, digits, `-` and `_`.
    pub name: String,
    /// UTC of the first occurrence, ns since 1970.
    pub start_ns: i128,
    pub duration_ns: i128,
    /// Time between occurrence starts, for a recurring entry.
    pub every_ns: Option<i128>,
    /// How many occurrences a recurring entry has; unbounded without.
    pub count: Option<u32>,
    /// The source must be centred here, Hz. Samples from any other
    /// tuning are left out and reported.
    pub center_hz: Option<f64>,
}

/// One recording a schedule asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Occurrence {
    /// Index of the entry in the schedule.
    pub entry: usize,
    /// 0 for the first occurrence of the entry.
    pub index: u32,
    pub start_ns: i128,
    pub end_ns: i128,
}

/// Two occurrences that overlap but need different centre frequencies,
/// so one source cannot serve both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conflict {
    pub first: Occurrence,
    pub second: Occurrence,
}

/// Why a schedule is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleError(String);

impl ScheduleError {
    fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScheduleError {}

/// A validated set of entries.
#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    entries: Vec<Entry>,
}

impl Schedule {
    /// Check names, durations and repeats. A recurring entry may not
    /// overlap itself.
    pub fn new(entries: Vec<Entry>) -> Result<Self, ScheduleError> {
        for (i, e) in entries.iter().enumerate() {
            let ok_name = !e.name.is_empty()
                && e.name.len() <= 64
                && e.name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_');
            if !ok_name {
                return Err(ScheduleError::new(format!(
                    "entry {}: name must be 1 to 64 letters, digits, - or _",
                    i + 1
                )));
            }
            if entries[..i].iter().any(|o| o.name == e.name) {
                return Err(ScheduleError::new(format!(
                    "{}: names must be unique",
                    e.name
                )));
            }
            if e.duration_ns <= 0 {
                return Err(ScheduleError::new(format!(
                    "{}: duration must be positive",
                    e.name
                )));
            }
            if format_utc(e.start_ns).is_none() {
                return Err(ScheduleError::new(format!(
                    "{}: start must fall in years 0000-9999",
                    e.name
                )));
            }
            match (e.every_ns, e.count) {
                (None, Some(_)) => {
                    return Err(ScheduleError::new(format!("{}: count needs every", e.name)))
                }
                (Some(every), _) if every < e.duration_ns => {
                    return Err(ScheduleError::new(format!(
                        "{}: every must be at least the duration",
                        e.name
                    )))
                }
                (_, Some(0)) => {
                    return Err(ScheduleError::new(format!(
                        "{}: count must be at least 1",
                        e.name
                    )))
                }
                _ => {}
            }
            if e.center_hz.is_some_and(|c| !(c.is_finite() && c > 0.0)) {
                return Err(ScheduleError::new(format!(
                    "{}: center must be a positive frequency",
                    e.name
                )));
            }
        }
        Ok(Self { entries })
    }

    /// Parse the text format: one entry per line,
    /// `NAME START SECONDS [every=SECONDS] [count=N] [center=HZ]`, where
    /// START is a UTC time such as `2026-01-01T00:00:00Z`. Blank lines and
    /// lines starting with `#` are ignored.
    pub fn parse(text: &str) -> Result<Self, ScheduleError> {
        let mut entries = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = |what: &str| ScheduleError::new(format!("line {}: {what}", n + 1));
            let mut words = line.split_whitespace();
            let (Some(name), Some(start), Some(seconds)) =
                (words.next(), words.next(), words.next())
            else {
                return Err(bad("expected NAME START SECONDS"));
            };
            let start_ns = parse_utc(start).ok_or_else(|| bad("START must be a UTC time"))?;
            let duration_ns = seconds_ns(seconds).ok_or_else(|| bad("invalid SECONDS"))?;
            let mut entry = Entry {
                name: name.to_owned(),
                start_ns,
                duration_ns,
                every_ns: None,
                count: None,
                center_hz: None,
            };
            for word in words {
                let (key, value) = word
                    .split_once('=')
                    .ok_or_else(|| bad(&format!("unexpected {word}")))?;
                let seen = match key {
                    "every" => entry
                        .every_ns
                        .replace(seconds_ns(value).ok_or_else(|| bad("invalid every"))?)
                        .is_some(),
                    "count" => entry
                        .count
                        .replace(value.parse().map_err(|_| bad("invalid count"))?)
                        .is_some(),
                    "center" => entry
                        .center_hz
                        .replace(value.parse().map_err(|_| bad("invalid center"))?)
                        .is_some(),
                    _ => return Err(bad(&format!("unknown setting {key}"))),
                };
                if seen {
                    return Err(bad(&format!("{key} given twice")));
                }
            }
            entries.push(entry);
        }
        Self::new(entries).map_err(|e| ScheduleError::new(format!("{e}")))
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Occurrences that overlap `[from_ns, to_ns)`, by start time and then
    /// by entry.
    pub fn occurrences(&self, from_ns: i128, to_ns: i128) -> Vec<Occurrence> {
        let mut out = Vec::new();
        for (entry, e) in self.entries.iter().enumerate() {
            let at = |index: u32| {
                let start = e.start_ns + i128::from(index) * e.every_ns.unwrap_or(0);
                Occurrence {
                    entry,
                    index,
                    start_ns: start,
                    end_ns: start + e.duration_ns,
                }
            };
            let Some(every) = e.every_ns else {
                let o = at(0);
                if o.end_ns > from_ns && o.start_ns < to_ns {
                    out.push(o);
                }
                continue;
            };
            // First occurrence that could still be running at `from_ns`.
            let first = if from_ns > e.start_ns + e.duration_ns {
                ((from_ns - e.start_ns - e.duration_ns) / every) as u64
            } else {
                0
            };
            let limit = e.count.map_or(u64::MAX, u64::from);
            let mut index = first;
            while index < limit {
                let o = at(index as u32);
                if o.start_ns >= to_ns {
                    break;
                }
                if o.end_ns > from_ns {
                    out.push(o);
                }
                index += 1;
            }
        }
        out.sort_by(|a, b| a.start_ns.cmp(&b.start_ns).then(a.entry.cmp(&b.entry)));
        out
    }

    /// Overlapping occurrences in `[from_ns, to_ns)` whose entries need
    /// different centre frequencies.
    pub fn conflicts(&self, from_ns: i128, to_ns: i128) -> Vec<Conflict> {
        let occ = self.occurrences(from_ns, to_ns);
        let mut out = Vec::new();
        for (i, a) in occ.iter().enumerate() {
            for b in &occ[i + 1..] {
                if b.start_ns >= a.end_ns {
                    break;
                }
                let (ca, cb) = (
                    self.entries[a.entry].center_hz,
                    self.entries[b.entry].center_hz,
                );
                if matches!((ca, cb), (Some(x), Some(y)) if x != y) {
                    out.push(Conflict {
                        first: *a,
                        second: *b,
                    });
                }
            }
        }
        out
    }
}

/// Seconds as a decimal, to whole nanoseconds.
fn seconds_ns(text: &str) -> Option<i128> {
    let s: f64 = text.parse().ok()?;
    (s.is_finite() && s > 0.0 && s < 1e9).then(|| (s * NS).round() as i128)
}

/// Why a scheduled recording is not a complete copy of its window.
#[derive(Debug, Clone, PartialEq)]
pub enum Issue {
    /// The source gave nothing in the window.
    Missed,
    /// The first sample came this long after the start.
    StartedLate { seconds: f64 },
    /// The last sample came this long before the end.
    EndedEarly { seconds: f64 },
    /// Samples were lost inside the window.
    SamplesLost,
    /// Part of the window was tuned elsewhere and left out.
    OtherFrequency { center_hz: Option<f64> },
    /// Part of the window came at another sample rate and was left out.
    OtherRate { sample_rate: f64 },
    /// Blocks without a UTC time could not be placed and were skipped.
    Untimed,
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missed => f.write_str("missed: no samples in the window"),
            Self::StartedLate { seconds } => write!(f, "started {seconds:.3} s late"),
            Self::EndedEarly { seconds } => write!(f, "ended {seconds:.3} s early"),
            Self::SamplesLost => f.write_str("samples lost"),
            Self::OtherFrequency {
                center_hz: Some(hz),
            } => write!(f, "source tuned to {hz} Hz for part of the window"),
            Self::OtherFrequency { center_hz: None } => {
                f.write_str("source frequency unknown for part of the window")
            }
            Self::OtherRate { sample_rate } => {
                write!(
                    f,
                    "source at {sample_rate} samples/s for part of the window"
                )
            }
            Self::Untimed => f.write_str("untimed samples skipped"),
        }
    }
}

/// A finished occurrence.
#[derive(Debug)]
pub struct Outcome<W> {
    pub occurrence: Occurrence,
    /// The output and its metadata, unless the occurrence was missed.
    pub recording: Option<(W, Recording)>,
    pub samples: u64,
    /// Empty for a complete recording.
    pub issues: Vec<Issue>,
}

struct Active<W> {
    occurrence: Occurrence,
    writer: Option<RecordingWriter<W>>,
    /// Time just after the last sample written.
    written_until_ns: Option<i128>,
    first_ns: Option<i128>,
    rate: Option<f64>,
    last_epoch: Option<usize>,
    /// The next sample written starts a segment, and whether it follows a
    /// loss.
    need_segment: bool,
    after_loss: bool,
    issues: Vec<Issue>,
}

impl<W> Active<W> {
    fn note(&mut self, issue: Issue) {
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }
}

/// Copies scheduled windows of a capture into separate recordings.
pub struct ScheduledRecorder<W, F> {
    schedule: Schedule,
    datatype: Datatype,
    pending: Vec<Occurrence>,
    active: Vec<Active<W>>,
    open: F,
    untimed: bool,
}

impl<W, F> ScheduledRecorder<W, F>
where
    W: Write,
    F: FnMut(&Occurrence) -> io::Result<W>,
{
    /// Record the occurrences in `[from_ns, to_ns)`, typically the span of
    /// the source, in `datatype` (normally the source's own, so samples
    /// keep their values). `open` creates the data output for an
    /// occurrence when its first sample arrives.
    pub fn new(
        schedule: Schedule,
        datatype: Datatype,
        from_ns: i128,
        to_ns: i128,
        open: F,
    ) -> Self {
        let mut pending = schedule.occurrences(from_ns, to_ns);
        pending.reverse();
        Self {
            schedule,
            datatype,
            pending,
            active: Vec::new(),
            open,
            untimed: false,
        }
    }

    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// Follow one block. Returns the occurrences that ended before it.
    pub fn process_block(&mut self, block: &Block) -> io::Result<Vec<Outcome<W>>> {
        let Some(utc) = block.utc_ns else {
            self.untimed = true;
            for a in &mut self.active {
                a.need_segment = true;
                a.after_loss = true;
            }
            return Ok(Vec::new());
        };
        let len = block.samples.len();
        let rate = block.sample_rate;
        let end_ns = utc + (len as f64 * NS / rate).round() as i128;
        // Start occurrences that begin before this block ends.
        while self.pending.last().is_some_and(|o| o.start_ns < end_ns) {
            let occurrence = self.pending.pop().expect("checked");
            self.active.push(Active {
                occurrence,
                writer: None,
                written_until_ns: None,
                first_ns: None,
                rate: None,
                last_epoch: None,
                need_segment: true,
                after_loss: false,
                issues: Vec::new(),
            });
        }
        let mut finished = Vec::new();
        let mut i = 0;
        while i < self.active.len() {
            if self.active[i].occurrence.end_ns <= utc {
                let a = self.active.remove(i);
                finished.push(self.finish_one(a)?);
                continue;
            }
            let a = &mut self.active[i];
            i += 1;
            // First sample at or after `t`. Block times are rounded to the
            // nanosecond, so allow that much before rounding up.
            let index_at = |t: i128| -> usize {
                let x = ((t - utc) as f64 * rate / NS - rate / NS).ceil();
                x.clamp(0.0, len as f64) as usize
            };
            let (i0, i1) = (
                index_at(a.occurrence.start_ns),
                index_at(a.occurrence.end_ns),
            );
            if i0 >= i1 {
                continue;
            }
            let entry = &self.schedule.entries[a.occurrence.entry];
            if block.discontinuity || a.last_epoch.is_some_and(|e| e != block.epoch) {
                a.need_segment = true;
                if block.discontinuity && a.first_ns.is_some() {
                    a.after_loss = true;
                    a.note(Issue::SamplesLost);
                }
            }
            a.last_epoch = Some(block.epoch);
            if let Some(want) = entry.center_hz {
                if block.center_hz != Some(want) {
                    a.note(Issue::OtherFrequency {
                        center_hz: block.center_hz,
                    });
                    a.need_segment = true;
                    a.after_loss = true;
                    continue;
                }
            }
            let t0 = utc + (i0 as f64 * NS / rate).round() as i128;
            if a.rate.is_some_and(|r| r != rate) {
                // One SigMF recording has one sample rate.
                a.note(Issue::OtherRate { sample_rate: rate });
                a.need_segment = true;
                a.after_loss = true;
                continue;
            }
            if a.writer.is_none() {
                let out = (self.open)(&a.occurrence)?;
                a.writer = Some(RecordingWriter::new(self.datatype, rate, out).map_err(meta_io)?);
                a.first_ns = Some(t0);
                a.rate = Some(rate);
            }
            let writer = a.writer.as_mut().expect("opened");
            if a.need_segment {
                writer
                    .begin_segment(
                        Tuning {
                            frequency_hz: block.center_hz,
                            utc_ns: Some(t0),
                            gain_db: block.gain_db,
                        },
                        a.after_loss,
                    )
                    .map_err(meta_io)?;
                a.need_segment = false;
                a.after_loss = false;
            }
            writer.write_iq(&block.samples[i0..i1])?;
            a.written_until_ns = Some(utc + (i1 as f64 * NS / rate).round() as i128);
        }
        Ok(finished)
    }

    /// The source ended: finish every occurrence, including ones it never
    /// reached.
    pub fn finish(mut self) -> io::Result<Vec<Outcome<W>>> {
        let mut out = Vec::new();
        for a in std::mem::take(&mut self.active) {
            out.push(self.finish_one(a)?);
        }
        while let Some(occurrence) = self.pending.pop() {
            out.push(Outcome {
                occurrence,
                recording: None,
                samples: 0,
                issues: vec![Issue::Missed],
            });
        }
        out.sort_by(|a, b| {
            a.occurrence
                .start_ns
                .cmp(&b.occurrence.start_ns)
                .then(a.occurrence.entry.cmp(&b.occurrence.entry))
        });
        Ok(out)
    }

    fn finish_one(&mut self, mut a: Active<W>) -> io::Result<Outcome<W>> {
        let Some(writer) = a.writer.take() else {
            let mut issues = vec![Issue::Missed];
            issues.extend(a.issues);
            return Ok(Outcome {
                occurrence: a.occurrence,
                recording: None,
                samples: 0,
                issues,
            });
        };
        let samples = writer.samples_written();
        let rate = a.rate.expect("set with the writer");
        let tolerance = (NS / rate).ceil() as i128;
        let mut issues = Vec::new();
        if let Some(first) = a.first_ns {
            let late = first - a.occurrence.start_ns;
            if late > tolerance {
                issues.push(Issue::StartedLate {
                    seconds: late as f64 / NS,
                });
            }
        }
        if let Some(until) = a.written_until_ns {
            let early = a.occurrence.end_ns - until;
            if early > tolerance {
                issues.push(Issue::EndedEarly {
                    seconds: early as f64 / NS,
                });
            }
        }
        issues.extend(a.issues);
        if self.untimed {
            issues.push(Issue::Untimed);
        }
        let recording = writer.finish()?;
        Ok(Outcome {
            occurrence: a.occurrence,
            recording: Some(recording),
            samples,
            issues,
        })
    }
}

fn meta_io(e: MetaError) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockReader, Iq};

    const T0: i128 = 1_767_225_600_000_000_000; // 2026-01-01T00:00:00Z
    const RATE: f64 = 1000.0;

    fn entry(name: &str, start_s: f64, dur_s: f64) -> Entry {
        Entry {
            name: name.into(),
            start_ns: T0 + (start_s * NS) as i128,
            duration_ns: (dur_s * NS) as i128,
            every_ns: None,
            count: None,
            center_hz: None,
        }
    }

    fn block(epoch: usize, start: u64, len: usize, center: f64, disc: bool) -> Block {
        Block {
            epoch,
            start_sample: start,
            center_hz: Some(center),
            sample_rate: RATE,
            utc_ns: Some(T0 + (start as f64 * NS / RATE) as i128),
            gain_db: Some(10.0),
            discontinuity: disc,
            clipped: 0,
            samples: (start..start + len as u64)
                .map(|n| [n as f32 / 1e4, -(n as f32) / 1e4])
                .collect(),
        }
    }

    fn record(schedule: Schedule, blocks: &[Block], to_s: f64) -> Vec<Outcome<Vec<u8>>> {
        let mut rec = ScheduledRecorder::new(
            schedule,
            Datatype::Cf32Le,
            T0,
            T0 + (to_s * NS) as i128,
            |_| Ok(Vec::new()),
        );
        let mut out = Vec::new();
        for b in blocks {
            out.extend(rec.process_block(b).unwrap());
        }
        out.extend(rec.finish().unwrap());
        out.sort_by_key(|o| (o.occurrence.start_ns, o.occurrence.entry));
        out
    }

    fn read_back(o: &Outcome<Vec<u8>>) -> (Recording, Vec<Iq>) {
        let (data, rec) = o.recording.as_ref().unwrap();
        let reader = BlockReader::new(rec.clone(), &data[..], 4096);
        let mut s = Vec::new();
        for b in reader {
            s.extend(b.unwrap().samples);
        }
        (rec.clone(), s)
    }

    #[test]
    fn parse_text_format() {
        let s = Schedule::parse(
            "# comment\n\nnet 2026-01-01T00:00:00.4Z 1\n\
             beacon 2026-01-01T00:00:00Z 0.5 every=1 count=3 center=7100000\n",
        )
        .unwrap();
        assert_eq!(s.entries().len(), 2);
        assert_eq!(s.entries()[0].start_ns, T0 + 400_000_000);
        assert_eq!(s.entries()[0].duration_ns, 1_000_000_000);
        assert_eq!(s.entries()[1].every_ns, Some(1_000_000_000));
        assert_eq!(s.entries()[1].count, Some(3));
        assert_eq!(s.entries()[1].center_hz, Some(7_100_000.0));
        for bad in [
            "net 2026-01-01T00:00:00 1",
            "net 2026-01-01T00:00:00Z",
            "net 2026-01-01T00:00:00Z 0",
            "net 2026-01-01T00:00:00Z 1 every=0.5",
            "net 2026-01-01T00:00:00Z 1 count=2",
            "net 2026-01-01T00:00:00Z 1 every=2 count=0",
            "net 2026-01-01T00:00:00Z 1 center=-5",
            "net 2026-01-01T00:00:00Z 1 colour=red",
            "net 2026-01-01T00:00:00Z 1 every=2 every=3",
            "ne/t 2026-01-01T00:00:00Z 1",
            "a 2026-01-01T00:00:00Z 1\na 2026-01-01T00:00:05Z 1",
        ] {
            assert!(Schedule::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn recurring_occurrences_in_a_window() {
        let mut e = entry("r", 0.0, 1.0);
        e.every_ns = Some(10_000_000_000);
        let s = Schedule::new(vec![e.clone()]).unwrap();
        let occ = s.occurrences(T0 + 25_000_000_000, T0 + 61_000_000_000);
        let idx: Vec<u32> = occ.iter().map(|o| o.index).collect();
        assert_eq!(idx, vec![3, 4, 5, 6]);
        // One still running at the window start is included.
        let occ = s.occurrences(T0 + 30_500_000_000, T0 + 31_000_000_000);
        assert_eq!(occ.iter().map(|o| o.index).collect::<Vec<_>>(), vec![3]);
        e.count = Some(2);
        let s = Schedule::new(vec![e]).unwrap();
        assert_eq!(s.occurrences(T0, T0 + 100_000_000_000).len(), 2);
    }

    #[test]
    fn conflicts_need_different_centres() {
        let mut a = entry("a", 0.0, 2.0);
        a.center_hz = Some(7_100_000.0);
        let mut b = entry("b", 1.0, 2.0);
        b.center_hz = Some(14_074_000.0);
        let c = entry("c", 1.0, 2.0);
        let mut d = entry("d", 2.0, 1.0);
        d.center_hz = Some(14_074_000.0);
        let s = Schedule::new(vec![a, b, c, d]).unwrap();
        let conflicts = s.conflicts(T0, T0 + 10_000_000_000);
        let pairs: Vec<(usize, usize)> = conflicts
            .iter()
            .map(|c| (c.first.entry, c.second.entry))
            .collect();
        // a/b overlap with different centres; c has no centre; a ends as d
        // starts; b and d share a centre.
        assert_eq!(pairs, vec![(0, 1)]);
    }

    #[test]
    fn copies_exact_windows() {
        let s = Schedule::new(vec![entry("one", 0.25, 0.5)]).unwrap();
        let blocks: Vec<Block> = (0..10)
            .map(|i| block(0, i * 100, 100, 7e6, false))
            .collect();
        let out = record(s, &blocks, 1.0);
        assert_eq!(out.len(), 1);
        assert!(out[0].issues.is_empty(), "{:?}", out[0].issues);
        assert_eq!(out[0].samples, 500);
        let (rec, samples) = read_back(&out[0]);
        assert_eq!(rec.segments.len(), 1);
        assert_eq!(rec.segments[0].utc_ns, Some(T0 + 250_000_000));
        assert_eq!(rec.segments[0].frequency_hz, Some(7e6));
        assert_eq!(rec.segments[0].gain_db, Some(10.0));
        assert_eq!(samples.first(), Some(&[0.025, -0.025]));
        assert_eq!(samples.len(), 500);
        assert_eq!(samples.last(), Some(&[0.0749, -0.0749]));
    }

    #[test]
    fn late_early_missed_and_lost() {
        let mut every = entry("rep", 0.0, 0.3);
        every.every_ns = Some(1_000_000_000);
        every.count = Some(3);
        let s = Schedule::new(vec![entry("late", -0.5, 1.0), every]).unwrap();
        // Source runs 0.0..1.5 s with a loss at 0.1 s.
        let blocks: Vec<Block> = (0..15)
            .map(|i| block(0, i * 100, 100, 7e6, i == 1))
            .collect();
        let out = record(s, &blocks, 3.0);
        let summary: Vec<(String, u32, Vec<Issue>)> = out
            .iter()
            .map(|o| {
                (
                    ["late", "rep"][o.occurrence.entry].to_owned(),
                    o.occurrence.index,
                    o.issues.clone(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "late".into(),
                    0,
                    vec![Issue::StartedLate { seconds: 0.5 }, Issue::SamplesLost]
                ),
                ("rep".into(), 0, vec![Issue::SamplesLost]),
                ("rep".into(), 1, vec![]),
                ("rep".into(), 2, vec![Issue::Missed]),
            ]
        );
        let (rec, _) = read_back(&out[1]);
        assert_eq!(rec.segments.len(), 2);
        assert!(rec.starts_discontinuity(1));
    }

    #[test]
    fn other_frequency_is_left_out_and_retune_starts_a_segment() {
        let mut want = entry("want", 0.0, 1.0);
        want.center_hz = Some(7e6);
        let any = entry("any", 0.0, 1.0);
        let s = Schedule::new(vec![want, any]).unwrap();
        let blocks: Vec<Block> = (0..10)
            .map(|i| {
                let (epoch, hz) = if (3..6).contains(&i) {
                    (1, 14e6)
                } else if i >= 6 {
                    (2, 7e6)
                } else {
                    (0, 7e6)
                };
                block(epoch, i * 100, 100, hz, false)
            })
            .collect();
        let out = record(s, &blocks, 1.0);
        let want = &out[0];
        assert_eq!(
            want.issues,
            vec![Issue::OtherFrequency {
                center_hz: Some(14e6)
            }]
        );
        assert_eq!(want.samples, 700);
        let (rec, _) = read_back(want);
        assert_eq!(rec.segments.len(), 2);
        assert!(rec.segments[1].marked_discontinuity);
        let any = &out[1];
        assert!(any.issues.is_empty(), "{:?}", any.issues);
        assert_eq!(any.samples, 1000);
        let (rec, _) = read_back(any);
        let hz: Vec<_> = rec.segments.iter().map(|s| s.frequency_hz).collect();
        assert_eq!(hz, vec![Some(7e6), Some(14e6), Some(7e6)]);
        assert!(!rec.segments[1].marked_discontinuity);
    }

    #[test]
    fn finished_occurrences_are_returned_as_the_source_passes_them() {
        let s = Schedule::new(vec![entry("a", 0.0, 0.2), entry("b", 0.5, 0.2)]).unwrap();
        let mut rec =
            ScheduledRecorder::new(s, Datatype::Cf32Le, T0, T0 + NS as i128, |_| Ok(Vec::new()));
        let mut done_at = Vec::new();
        for i in 0..10 {
            for o in rec
                .process_block(&block(0, i * 100, 100, 7e6, false))
                .unwrap()
            {
                done_at.push((o.occurrence.entry, i));
            }
        }
        assert_eq!(done_at, vec![(0, 2), (1, 7)]);
        assert!(rec.finish().unwrap().is_empty());
    }
}
