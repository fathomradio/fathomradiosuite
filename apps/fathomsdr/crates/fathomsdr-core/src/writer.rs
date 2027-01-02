//! Write I/Q as a SigMF recording.
//!
//! The writer produces what [`BlockReader`](crate::BlockReader) reads: one
//! data stream of interleaved I then Q, and metadata with one capture segment
//! per tuning epoch. Start a segment before the first samples and again on
//! every retune, gain change or loss of samples. The writer never talks to a
//! device; it only records what the caller hands it.

use std::io::{self, Write};

use crate::recording::{Datatype, MetaError, Recording, Segment};
use crate::samples::{encode, Iq};

/// Receiver state for a new segment. Leave a field `None` when it is not
/// known; the reader then treats continuity as unproven.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tuning {
    /// RF centre, Hz.
    pub frequency_hz: Option<f64>,
    /// UTC of the segment's first sample, nanoseconds since 1970.
    pub utc_ns: Option<i128>,
    /// Receiver gain, dB.
    pub gain_db: Option<f64>,
}

/// Records samples to `W` and keeps the matching metadata.
pub struct RecordingWriter<W> {
    datatype: Datatype,
    sample_rate: f64,
    data: W,
    segments: Vec<Segment>,
    written: u64,
    buf: Vec<u8>,
}

impl<W: Write> RecordingWriter<W> {
    /// `sample_rate` is complex samples per second and must be positive.
    pub fn new(datatype: Datatype, sample_rate: f64, data: W) -> Result<Self, MetaError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(MetaError::new("sample rate must be a positive number"));
        }
        Ok(Self {
            datatype,
            sample_rate,
            data,
            segments: Vec::new(),
            written: 0,
            buf: Vec::new(),
        })
    }

    /// Start a segment at the next sample. Set `discontinuity` when samples
    /// were lost since the previous segment, for example after an overrun.
    ///
    /// A segment that has no samples yet is replaced rather than recorded
    /// empty. Its discontinuity is kept, so a loss is not forgotten when the
    /// receiver retunes straight afterwards.
    pub fn begin_segment(&mut self, tuning: Tuning, discontinuity: bool) -> Result<(), MetaError> {
        if tuning
            .frequency_hz
            .is_some_and(|f| !(f.is_finite() && f >= 0.0))
        {
            return Err(MetaError::new("frequency must be a non-negative number"));
        }
        if tuning.gain_db.is_some_and(|g| !g.is_finite()) {
            return Err(MetaError::new("gain must be a number"));
        }
        if tuning
            .utc_ns
            .is_some_and(|t| crate::recording::format_utc(t).is_none())
        {
            return Err(MetaError::new("time must fall in years 0000-9999"));
        }
        let mut marked = discontinuity;
        if self
            .segments
            .last()
            .is_some_and(|s| s.sample_start == self.written)
        {
            marked |= self.segments.pop().is_some_and(|s| s.marked_discontinuity);
        }
        self.segments.push(Segment {
            sample_start: self.written,
            frequency_hz: tuning.frequency_hz,
            utc_ns: tuning.utc_ns,
            gain_db: tuning.gain_db,
            marked_discontinuity: marked,
        });
        Ok(())
    }

    /// Encode and write samples in the recording's datatype. See
    /// [`encode`] for rounding and clipping.
    pub fn write_iq(&mut self, samples: &[Iq]) -> io::Result<()> {
        self.need_segment()?;
        let mut buf = std::mem::take(&mut self.buf);
        buf.clear();
        encode(self.datatype, samples, &mut buf);
        let result = self.write_encoded(&buf);
        self.buf = buf;
        result
    }

    /// Write samples already in the recording's datatype, such as `cu8`
    /// bytes straight from an RTL-SDR. `bytes` must hold whole samples.
    pub fn write_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.need_segment()?;
        if !bytes.len().is_multiple_of(self.datatype.sample_bytes()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "raw data must hold whole samples",
            ));
        }
        self.write_encoded(bytes)
    }

    fn need_segment(&self) -> io::Result<()> {
        if self.segments.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "begin a segment before writing samples",
            ));
        }
        Ok(())
    }

    /// After an error the data may end inside a sample. Whole samples
    /// written before it are counted, and the reader reports the rest as
    /// truncation.
    fn write_encoded(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.data.write_all(bytes)?;
        self.written += (bytes.len() / self.datatype.sample_bytes()) as u64;
        Ok(())
    }

    /// Complex samples written so far.
    pub fn samples_written(&self) -> u64 {
        self.written
    }

    /// Metadata for the samples written so far. A trailing segment with no
    /// samples is left out, because nothing in the data belongs to it. A
    /// recording with no segment at all gets one empty untimed segment.
    pub fn recording(&self) -> Recording {
        let mut segments = self.segments.clone();
        if segments.len() > 1
            && segments
                .last()
                .is_some_and(|s| s.sample_start == self.written)
        {
            segments.pop();
        }
        if segments.is_empty() {
            segments.push(Segment {
                sample_start: 0,
                frequency_hz: None,
                utc_ns: None,
                gain_db: None,
                marked_discontinuity: false,
            });
        }
        Recording {
            datatype: self.datatype,
            sample_rate: self.sample_rate,
            segments,
        }
    }

    /// Flush the data and return it with the final metadata. Write the
    /// metadata with [`Recording::to_sigmf_meta`].
    pub fn finish(mut self) -> io::Result<(W, Recording)> {
        self.data.flush()?;
        let recording = self.recording();
        Ok((self.data, recording))
    }
}
