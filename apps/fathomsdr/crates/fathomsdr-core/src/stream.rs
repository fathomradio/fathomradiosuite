//! Timestamped I/Q blocks from a recording.
//!
//! Blocks never span a capture segment. Each segment is a new tuning epoch,
//! so filters downstream can flush state on a retune instead of smearing two
//! centre frequencies together.

use std::fmt;
use std::io::{self, Read};

use crate::recording::Recording;
use crate::samples::{decode, Iq};

/// A run of samples from one tuning epoch.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Index of the capture segment; changes on every retune or restart.
    pub epoch: usize,
    /// Index of the first sample, counted from the start of the recording.
    pub start_sample: u64,
    /// RF centre, Hz, when recorded.
    pub center_hz: Option<f64>,
    /// Complex samples per second.
    pub sample_rate: f64,
    /// UTC of the first sample, ns since 1970, when the segment has a time.
    pub utc_ns: Option<i128>,
    /// Receiver gain, dB, when recorded.
    pub gain_db: Option<f64>,
    /// True on the first block of a segment that does not continue the
    /// previous one (see [`Recording::starts_discontinuity`]).
    pub discontinuity: bool,
    /// Samples with a component at full scale.
    pub clipped: usize,
    pub samples: Vec<Iq>,
}

/// Why reading stopped early.
#[derive(Debug)]
pub enum StreamError {
    /// The data ended inside a sample.
    Truncated { trailing_bytes: usize },
    /// The data ended before a segment the metadata declares.
    MissingSegment { epoch: usize, sample_start: u64 },
    /// The source failed or went away, for example a removed device.
    Source(io::Error),
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { trailing_bytes } => {
                write!(f, "data ends {trailing_bytes} bytes into a sample")
            }
            Self::MissingSegment {
                epoch,
                sample_start,
            } => write!(
                f,
                "data ends before capture {epoch}, which starts at sample {sample_start}"
            ),
            Self::Source(err) => write!(f, "source failed: {err}"),
        }
    }
}

impl std::error::Error for StreamError {}

/// Reads a SigMF data stream as [`Block`]s of at most `block_samples`.
pub struct BlockReader<R> {
    recording: Recording,
    data: R,
    block_samples: usize,
    position: u64,
    finished: bool,
}

impl<R: Read> BlockReader<R> {
    /// `block_samples` is clamped to at least 1.
    pub fn new(recording: Recording, data: R, block_samples: usize) -> Self {
        Self {
            recording,
            data,
            block_samples: block_samples.max(1),
            position: 0,
            finished: false,
        }
    }

    /// Start at capture sample `sample`, which is where `data` begins. For
    /// a program that reads part of a recording at a time.
    #[must_use]
    pub fn starting_at(mut self, sample: u64) -> Self {
        self.position = sample;
        self
    }

    pub fn recording(&self) -> &Recording {
        &self.recording
    }

    fn epoch_at(&self, sample: u64) -> usize {
        self.recording
            .segments
            .partition_point(|s| s.sample_start <= sample)
            - 1
    }

    fn fill(&mut self, buf: &mut [u8]) -> Result<usize, StreamError> {
        let mut filled = 0;
        while filled < buf.len() {
            match self.data.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(StreamError::Source(err)),
            }
        }
        Ok(filled)
    }

    fn next_block(&mut self) -> Result<Option<Block>, StreamError> {
        let epoch = self.epoch_at(self.position);
        let segment = self.recording.segments[epoch].clone();
        let segment_end = self
            .recording
            .segments
            .get(epoch + 1)
            .map(|s| s.sample_start);
        let mut want = self.block_samples as u64;
        if let Some(end) = segment_end {
            want = want.min(end - self.position);
        }
        let size = self.recording.datatype.sample_bytes();
        let mut buf = vec![0u8; want as usize * size];
        let got = self.fill(&mut buf)?;
        if got % size != 0 {
            return Err(StreamError::Truncated {
                trailing_bytes: got % size,
            });
        }
        if got == 0 {
            // Clean end, unless the metadata promised another segment.
            if let Some(end) = segment_end {
                return Err(StreamError::MissingSegment {
                    epoch: epoch + 1,
                    sample_start: end,
                });
            }
            // A declared segment with no samples at all is missing too.
            if epoch > 0 && self.position == segment.sample_start {
                return Err(StreamError::MissingSegment {
                    epoch,
                    sample_start: segment.sample_start,
                });
            }
            return Ok(None);
        }
        buf.truncate(got);
        let (samples, clipped) = decode(self.recording.datatype, &buf);
        let offset = self.position - segment.sample_start;
        let utc_ns = segment
            .utc_ns
            .map(|t| t + (offset as f64 / self.recording.sample_rate * 1e9).round() as i128);
        let block = Block {
            epoch,
            start_sample: self.position,
            center_hz: segment.frequency_hz,
            sample_rate: self.recording.sample_rate,
            utc_ns,
            gain_db: segment.gain_db,
            discontinuity: offset == 0 && self.recording.starts_discontinuity(epoch),
            clipped,
            samples,
        };
        self.position += (got / size) as u64;
        Ok(Some(block))
    }
}

impl<R: Read> Iterator for BlockReader<R> {
    type Item = Result<Block, StreamError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        let result = self.next_block();
        match result {
            Ok(Some(block)) => Some(Ok(block)),
            Ok(None) => {
                self.finished = true;
                None
            }
            Err(err) => {
                self.finished = true;
                Some(Err(err))
            }
        }
    }
}
