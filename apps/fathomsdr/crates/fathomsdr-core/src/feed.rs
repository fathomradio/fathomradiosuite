//! Turn capture blocks and receiver audio into the foundation's receive
//! streams, as `docs/receive-streams.md` in Fathom describes them.
//!
//! Nothing here opens a socket. The caller hands the blocks to a
//! [`fathom_stream::StreamServer`].

use fathom_stream::Payload;

use crate::{Block, ListenError, ListenEvent, Listener};

fn utc(ns: i128) -> Option<i64> {
    i64::try_from(ns).ok()
}

/// A capture block as an I/Q stream block, samples unchanged.
#[must_use]
pub fn iq_block(block: &Block) -> fathom_stream::Block {
    fathom_stream::Block {
        epoch: block.epoch as u64,
        start_sample: block.start_sample,
        center_hz: block.center_hz,
        utc_ns: block.utc_ns.and_then(utc),
        gain_db: block.gain_db.map(|g| g as f32),
        clipped: u32::try_from(block.clipped).unwrap_or(u32::MAX),
        discontinuity: block.discontinuity,
        payload: Payload::Iq,
        values: block.samples.iter().flatten().copied().collect(),
    }
}

/// One receiver's audio as stream blocks.
///
/// Samples are counted at the audio rate from the start of the source, so
/// audio lost to a gap, or left out by a closed squelch, leaves a hole in
/// the count. The block after a hole is flagged as a discontinuity. The
/// epoch is the capture's when the run of audio started, and the centre is
/// the receiver's dial.
#[derive(Debug)]
pub struct AudioFeed {
    listener: Listener,
    audio: Vec<f32>,
    /// Runs of audio already placed.
    spans: usize,
    epoch: u64,
    /// Stream index of the next sample.
    next: u64,
    /// UTC and stream index at the start of this run.
    anchor: Option<(i128, u64)>,
}

impl AudioFeed {
    #[must_use]
    pub fn new(listener: Listener) -> Self {
        Self {
            listener,
            audio: Vec::new(),
            spans: 0,
            epoch: 0,
            next: 0,
            anchor: None,
        }
    }

    #[must_use]
    pub fn listener(&self) -> &Listener {
        &self.listener
    }

    /// Follow one capture block; its audio is appended to `out`.
    pub fn process_block(
        &mut self,
        block: &Block,
        out: &mut Vec<fathom_stream::Block>,
    ) -> Result<Vec<ListenEvent>, ListenError> {
        self.audio.clear();
        let written = self.listener.audio_written();
        let events = self.listener.process_block(block, &mut self.audio)?;
        self.cut(written, block, out);
        Ok(events)
    }

    /// Split the new audio where a run starts and place each part.
    fn cut(&mut self, written: u64, block: &Block, out: &mut Vec<fathom_stream::Block>) {
        let Some(rate) = self.listener.audio_rate() else {
            return;
        };
        let mut clipped = u32::try_from(block.clipped).unwrap_or(u32::MAX);
        let mut from = 0;
        while from < self.audio.len() {
            let spans = self.listener.spans();
            let mut fresh = false;
            if let Some(span) = spans
                .get(self.spans)
                .filter(|s| s.audio_sample == written + from as u64)
            {
                let first = self.spans == 0;
                self.spans += 1;
                fresh = !first;
                self.epoch = block.epoch as u64;
                let at = (span.source_sample as f64 * rate / block.sample_rate).round() as u64;
                self.next = self.next.max(at);
                self.anchor = span.utc_ns.map(|t| (t, self.next));
            }
            let to = spans.get(self.spans).map_or(self.audio.len(), |s| {
                ((s.audio_sample - written) as usize).min(self.audio.len())
            });
            let values = self.audio[from..to].to_vec();
            let samples = values.len() as u64;
            out.push(fathom_stream::Block {
                epoch: self.epoch,
                start_sample: self.next,
                center_hz: Some(self.listener.config().dial_hz),
                utc_ns: self.anchor.and_then(|(t, start)| {
                    utc(t + ((self.next - start) as f64 * 1e9 / rate).round() as i128)
                }),
                gain_db: block.gain_db.map(|g| g as f32),
                clipped: std::mem::take(&mut clipped),
                discontinuity: fresh,
                payload: Payload::Audio,
                values,
            });
            self.next += samples;
            from = to;
        }
    }
}
