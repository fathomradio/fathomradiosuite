// SPDX-License-Identifier: GPL-2.0-or-later

//! Recorded messages: which file a request names, and what is in it.

use std::path::{Path, PathBuf};

use fathom_dsp::{Fir, Resampler};

/// Letters, digits, `-` and `_`, so that a name is only ever a file in the
/// folder of messages.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The file for a request's text: `cq`, or `N0CALL/cq` for an operator's own.
///
/// # Errors
///
/// The text is not such a name.
pub fn path_of(folder: &Path, text: &str) -> Result<PathBuf, String> {
    let mut path = folder.to_path_buf();
    let mut parts = text.split('/');
    let (first, second) = (parts.next().unwrap_or(""), parts.next());
    if !plain(first) || second.is_some_and(|s| !plain(s)) || parts.next().is_some() {
        return Err(format!("{text:?} is not the name of a message"));
    }
    path.push(first);
    if let Some(second) = second {
        path.push(second);
    }
    path.set_extension("wav");
    Ok(path)
}

/// Read one channel of 16-bit samples and their rate from a WAV file.
///
/// # Errors
///
/// The file is not there, is longer than `most_s` seconds, or is another
/// kind of sound.
pub fn read(path: &Path, most_s: u32) -> Result<(Vec<f32>, u32), String> {
    let named = path.file_stem().unwrap_or_default().to_string_lossy();
    let size = std::fs::metadata(path)
        .map_err(|_| format!("there is no message {named}"))?
        .len();
    // 48 kHz, 16 bits, and room for the header.
    if size > u64::from(most_s) * 96_000 + 4_096 {
        return Err(format!("the message {named} is too long"));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {named}: {e}"))?;
    let (samples, rate) = parse(&bytes)
        .ok_or_else(|| format!("{named} is not a 16-bit WAV file with one channel"))?;
    if samples.is_empty() {
        return Err(format!("the message {named} is empty"));
    }
    if samples.len() as u64 > u64::from(most_s) * u64::from(rate) {
        return Err(format!("the message {named} is too long"));
    }
    Ok((samples, rate))
}

/// The most messages that one request can join.
const MOST_PARTS: usize = 32;

/// Read every message of a request's text: names as for [`path_of`], joined
/// by `+`. Together they may not last longer than `most_s` seconds.
///
/// # Errors
///
/// As for [`path_of`] and [`read`], for any of them.
pub fn parts(folder: &Path, text: &str, most_s: u32) -> Result<Vec<(Vec<f32>, u32)>, String> {
    let names: Vec<&str> = text.split('+').collect();
    if names.len() > MOST_PARTS {
        return Err(format!("a message has at most {MOST_PARTS} parts"));
    }
    let mut seconds = 0.0;
    let mut all = Vec::new();
    for name in names {
        let (samples, rate) = read(&path_of(folder, name)?, most_s)?;
        seconds += samples.len() as f64 / f64::from(rate);
        if seconds > f64::from(most_s) {
            return Err("the message is too long".into());
        }
        all.push((samples, rate));
    }
    Ok(all)
}

fn parse(bytes: &[u8]) -> Option<(Vec<f32>, u32)> {
    let word = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(..4)? != b"RIFF" || bytes.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut at, mut rate) = (12, None);
    loop {
        let (name, size) = (bytes.get(at..at + 4)?, long(at + 4)? as usize);
        let body = at + 8;
        match name {
            b"fmt " => {
                let fits = word(body)? == 1 && word(body + 2)? == 1 && word(body + 14)? == 16;
                let hz = long(body + 4)?;
                rate = (fits && (8_000..=48_000).contains(&hz)).then_some(hz);
            }
            b"data" => {
                let end = body.checked_add(size)?.min(bytes.len());
                let samples = bytes
                    .get(body..end)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0)
                    .collect();
                return Some((samples, rate?));
            }
            _ => {}
        }
        at = body.checked_add(size)?.checked_add(size % 2)?;
    }
}

/// Sound at one rate to another, with what the slower side cannot carry
/// filtered out.
pub struct Convert {
    fir: Option<Fir>,
    first: bool,
    rate: Resampler,
}

impl Convert {
    /// From `from` to `to` samples a second.
    ///
    /// # Errors
    ///
    /// A rate is zero.
    pub fn new(from: u32, to: u32) -> Result<Self, String> {
        let odd = |_| "the sound card has no usable sample rate".to_string();
        let rate = Resampler::new(from, to).map_err(odd)?;
        let (low, high) = (from.min(to), from.max(to));
        let fir = if low == high {
            None
        } else {
            let cutoff = 0.42 * f64::from(low) / f64::from(high);
            Some(Fir::lowpass(cutoff as f32, 95).map_err(odd)?)
        };
        Ok(Self {
            fir,
            first: from > to,
            rate,
        })
    }

    /// Append `input` at the new rate to `out`.
    pub fn add(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let Some(fir) = &mut self.fir else {
            self.rate.process(input, out);
            return;
        };
        if self.first {
            let low: Vec<f32> = input.iter().map(|s| fir.process_sample(*s)).collect();
            self.rate.process(&low, out);
        } else {
            let from = out.len();
            self.rate.process(input, out);
            for s in &mut out[from..] {
                *s = fir.process_sample(*s);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A WAV file with an extra chunk, as some programs write them.
    pub fn wav(samples: &[i16], rate: u32, channels: u16) -> Vec<u8> {
        let bytes = samples.len() as u32 * 2;
        let mut out = b"RIFF\0\0\0\0WAVELIST\x03\0\0\0abc\0fmt \x10\0\0\0\x01\0".to_vec();
        out.extend(channels.to_le_bytes());
        out.extend(rate.to_le_bytes());
        out.extend((rate * 2).to_le_bytes());
        out.extend([2, 0, 16, 0]);
        out.extend(b"data");
        out.extend(bytes.to_le_bytes());
        out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        out
    }

    #[test]
    fn a_name_stays_in_its_folder() {
        let folder = Path::new("m");
        assert_eq!(path_of(folder, "cq").unwrap(), Path::new("m/cq.wav"));
        assert_eq!(
            path_of(folder, "N0CALL-P/cq").unwrap(),
            Path::new("m/N0CALL-P/cq.wav")
        );
        for bad in [
            "", "/", "cq+", "../cq", "a/../b", "a/b/c", "/etc/x", "a\\b", "c.q", "a/",
        ] {
            assert!(path_of(folder, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_plain_sound_is_read() {
        let (samples, rate) = parse(&wav(&[0, 16_384, -32_768], 16_000, 1)).unwrap();
        assert_eq!((samples, rate), (vec![0.0, 0.5, -1.0], 16_000));
        assert!(parse(&wav(&[1], 16_000, 2)).is_none());
        assert!(parse(&wav(&[1], 96_000, 1)).is_none());
        let whole = wav(&[1, 2, 3], 16_000, 1);
        for cut in 0..whole.len() {
            let _ = parse(&whole[..cut]);
        }
        let mut huge = whole;
        huge[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(&huge).is_none());
    }

    #[test]
    fn a_tone_keeps_its_pitch_and_gains_no_others() {
        for (from, to) in [(16_000u32, 48_000u32), (48_000, 16_000)] {
            let tone: Vec<f32> = (0..from)
                .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / from as f32).sin())
                .collect();
            let mut out = Vec::new();
            Convert::new(from, to).unwrap().add(&tone, &mut out);
            assert!((out.len() as i64 - i64::from(to)).abs() <= 3);
            let part = &out[2_000..];
            let crossings = part
                .windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count();
            let hz = crossings as f32 * to as f32 / part.len() as f32;
            assert!((hz - 1_000.0).abs() < 3.0, "{hz}");
            let rms = (part.iter().map(|s| s * s).sum::<f32>() / part.len() as f32).sqrt();
            assert!((rms - 0.707).abs() < 0.03, "{rms}");
        }
    }
}
