//! The last minutes of a listener's input, kept in memory so its page can
//! copy them again. The page decodes them, so reception here is not slowed.
//! Nothing is written to disk, and what a replay copies is never spotted.

use std::collections::VecDeque;

use fathom_core::DialReference;
use parking_lot::Mutex;
use serde_json::{json, Value};

use crate::live::Heard;

/// Minutes kept by default when the page is served.
pub const DEFAULT_MINUTES: u32 = 2;
/// Most minutes that can be asked for.
pub const MAX_MINUTES: u32 = 10;
/// Most memory all of a listener's inputs may use, so a wide I/Q input keeps
/// less time.
pub const LIMIT_BYTES: usize = 64 * 1024 * 1024;
const WIDTH: usize = 3;

struct Chunk {
    heard: Heard,
    end_ms: u64,
    /// The source lost a second or more just before this.
    after_hole: bool,
    /// 24-bit little-endian, I and Q interleaved.
    packed: Vec<u8>,
}

#[derive(Default)]
struct Inner {
    chunks: VecDeque<Chunk>,
    bytes: usize,
    hole: bool,
}

/// Audio heard with one tuning.
pub struct Clip {
    pub heard: Heard,
    pub start_ms: u64,
    pub seconds: f64,
    pub iq: bool,
    pub rate: u32,
    pub wav: Vec<u8>,
}

impl Clip {
    /// What the page needs to know to copy it, in the page's own words.
    #[must_use]
    pub fn value(&self) -> Value {
        json!({
            "startMs": self.start_ms,
            "seconds": self.seconds,
            "iq": self.iq,
            "sampleRate": self.rate,
            "bytes": self.wav.len(),
            "tune": {
                "dialKhz": self.heard.dial_khz,
                "pitchHz": self.heard.tune.pitch_hz,
                "sideband": self.heard.tune.sideband.label().to_ascii_lowercase(),
                "dialReference": match self.heard.tune.dial {
                    DialReference::Carrier => "carrier",
                    DialReference::SuppressedCarrier => "suppressed",
                },
            },
        })
    }
}

pub struct Recent {
    rate: u32,
    iq: bool,
    limit: usize,
    inner: Mutex<Inner>,
}

impl Recent {
    /// Keeps `seconds` of audio in at most `limit_bytes`.
    #[must_use]
    pub fn new(rate: u32, iq: bool, seconds: u32, limit_bytes: usize) -> Self {
        let frame = WIDTH * if iq { 2 } else { 1 };
        Self {
            rate,
            iq,
            limit: (seconds as usize * rate as usize * frame).min(limit_bytes),
            inner: Mutex::new(Inner::default()),
        }
    }

    fn frame_bytes(&self) -> usize {
        WIDTH * if self.iq { 2 } else { 1 }
    }

    fn seconds_in(&self, bytes: usize) -> f64 {
        (bytes / self.frame_bytes()) as f64 / f64::from(self.rate.max(1))
    }

    /// Seconds held now.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.seconds_in(self.inner.lock().bytes)
    }

    pub fn push(&self, heard: Heard, i: &[f32], q: Option<&[f32]>, end_ms: u64) {
        if self.limit == 0 || i.is_empty() || q.is_some() != self.iq {
            return;
        }
        let mut packed = Vec::with_capacity(i.len() * self.frame_bytes());
        let mut put = |x: f32| {
            let level = (x.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
            packed.extend_from_slice(&level.to_le_bytes()[..WIDTH]);
        };
        match q {
            Some(q) => i.iter().zip(q).for_each(|(&i, &q)| {
                put(i);
                put(q);
            }),
            None => i.iter().for_each(|&x| put(x)),
        }
        let mut inner = self.inner.lock();
        inner.bytes += packed.len();
        let after_hole = std::mem::take(&mut inner.hole);
        inner.chunks.push_back(Chunk {
            heard,
            end_ms,
            after_hole,
            packed,
        });
        while inner.bytes > self.limit {
            let Some(old) = inner.chunks.pop_front() else {
                break;
            };
            inner.bytes -= old.packed.len();
        }
    }

    /// The source lost audio before the next push.
    pub fn note_lost(&self, samples: u64) {
        if samples >= u64::from(self.rate) {
            self.inner.lock().hole = true;
        }
    }

    /// The last `seconds`, oldest first, split where the radio was retuned or
    /// the source lost a second or more.
    #[must_use]
    pub fn clips(&self, seconds: u32) -> Vec<Clip> {
        let inner = self.inner.lock();
        let wanted = seconds as usize * self.rate as usize * self.frame_bytes();
        let mut from = inner.chunks.len();
        let mut have = 0;
        while from > 0 && have < wanted {
            from -= 1;
            have += inner.chunks[from].packed.len();
        }
        let mut runs: Vec<Vec<&Chunk>> = Vec::new();
        for chunk in inner.chunks.range(from..) {
            match runs.last_mut() {
                Some(run) if !chunk.after_hole && run[0].heard.same(&chunk.heard) => {
                    run.push(chunk);
                }
                _ => runs.push(vec![chunk]),
            }
        }
        runs.into_iter().map(|run| self.clip(&run)).collect()
    }

    fn clip(&self, run: &[&Chunk]) -> Clip {
        let bytes = run.iter().map(|chunk| chunk.packed.len()).sum();
        let seconds = self.seconds_in(bytes);
        let mut wav = self.wav_header(bytes);
        wav.reserve_exact(bytes);
        for chunk in run {
            wav.extend_from_slice(&chunk.packed);
        }
        Clip {
            heard: run[0].heard,
            start_ms: run[run.len() - 1]
                .end_ms
                .saturating_sub((seconds * 1000.0) as u64),
            seconds,
            iq: self.iq,
            rate: self.rate,
            wav,
        }
    }

    fn wav_header(&self, bytes: usize) -> Vec<u8> {
        let frame = self.frame_bytes() as u32;
        let bytes = bytes as u32;
        let mut out = Vec::with_capacity(44);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + bytes).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16_u32.to_le_bytes());
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&(if self.iq { 2_u16 } else { 1 }).to_le_bytes());
        out.extend_from_slice(&self.rate.to_le_bytes());
        out.extend_from_slice(&(self.rate * frame).to_le_bytes());
        out.extend_from_slice(&(frame as u16).to_le_bytes());
        out.extend_from_slice(&(WIDTH as u16 * 8).to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&bytes.to_le_bytes());
        out
    }
}

/// One line of JSON that describes the clips, then their WAV files in the
/// same order.
#[must_use]
pub fn pack(clips: &[Clip], iq_balance: bool) -> Vec<u8> {
    let about: Vec<Value> = clips.iter().map(Clip::value).collect();
    let mut out = json!({ "clips": about, "iqBalance": iq_balance })
        .to_string()
        .into_bytes();
    out.push(b'\n');
    out.reserve_exact(clips.iter().map(|clip| clip.wav.len()).sum());
    for clip in clips {
        out.extend_from_slice(&clip.wav);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_core::Tune;

    fn on(dial_khz: f64) -> Heard {
        Heard {
            dial_khz,
            tune: Tune::cw_audio(),
        }
    }

    #[test]
    fn keeps_the_newest_audio_within_its_time_and_memory() {
        let recent = Recent::new(1000, false, 2, usize::MAX);
        for n in 1..=5 {
            recent.push(on(7000.0), &[0.1; 1000], None, n * 1000);
        }
        assert_eq!(recent.seconds(), 2.0);
        let clips = recent.clips(60);
        assert_eq!((clips.len(), clips[0].start_ms), (1, 3000));
        assert_eq!(recent.clips(1)[0].start_ms, 4000);

        let small = Recent::new(1000, false, 60, 3000);
        small.push(on(7000.0), &[0.1; 1000], None, 1000);
        small.push(on(7000.0), &[0.1; 1000], None, 2000);
        assert_eq!(small.seconds(), 1.0);
        let off = Recent::new(1000, false, 0, usize::MAX);
        off.push(on(7000.0), &[0.1; 1000], None, 1000);
        assert_eq!(off.seconds(), 0.0);
        assert!(off.clips(60).is_empty());
    }

    #[test]
    fn a_retune_or_a_long_hole_starts_a_new_clip() {
        let recent = Recent::new(1000, false, 60, usize::MAX);
        recent.push(on(7000.0), &[0.1; 1000], None, 1000);
        recent.push(on(7010.0), &[0.1; 1000], None, 2000);
        recent.note_lost(20);
        recent.push(on(7010.0), &[0.1; 1000], None, 3000);
        recent.note_lost(5000);
        recent.push(on(7010.0), &[0.1; 1000], None, 9000);
        let clips = recent.clips(60);
        let got: Vec<_> = clips
            .iter()
            .map(|c| (c.heard.dial_khz, c.start_ms, c.seconds))
            .collect();
        assert_eq!(
            got,
            [(7000.0, 0, 1.0), (7010.0, 1000, 2.0), (7010.0, 8000, 1.0)]
        );
    }

    #[test]
    fn clips_are_24_bit_wav_files_behind_one_line_of_json() {
        let recent = Recent::new(48_000, true, 60, usize::MAX);
        recent.push(on(7030.0), &[0.5, 1.5], Some(&[-0.5, 0.0]), 1000);
        // Audio of the other kind is not mixed in.
        recent.push(on(7030.0), &[0.5], None, 1000);
        let all = pack(&recent.clips(60), true);
        let line = all.iter().position(|&b| b == b'\n').unwrap();
        let about: Value = serde_json::from_slice(&all[..line]).unwrap();
        assert_eq!(about["iqBalance"], true);
        let clip = &about["clips"][0];
        assert_eq!(clip["bytes"], 56);
        assert_eq!(clip["iq"], true);
        assert_eq!(clip["tune"]["dialKhz"], 7030.0);
        assert_eq!(clip["tune"]["sideband"], "cw");
        assert_eq!(clip["tune"]["dialReference"], "carrier");
        let wav = &all[line + 1..];
        assert_eq!(wav.len(), 56);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize,
            wav.len() - 8
        );
        assert_eq!(wav[22], 2);
        // Half scale, minus half scale, then a clipped peak and silence.
        assert_eq!(&wav[44..], [0, 0, 64, 0, 0, 192, 255, 255, 127, 0, 0, 0]);
    }
}
