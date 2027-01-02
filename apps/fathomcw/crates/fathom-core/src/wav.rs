//! Minimal WAV reader and writer: 16-bit PCM and 32-bit float, mono or stereo.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug)]
pub enum WavError {
    Io(std::io::Error),
    Format(&'static str),
}

impl std::fmt::Display for WavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Format(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for WavError {}

impl From<std::io::Error> for WavError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Debug)]
pub struct WavData {
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

pub fn read_wav(path: impl AsRef<Path>) -> Result<WavData, WavError> {
    let mut file = File::open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    parse_wav(&bytes)
}

pub fn write_wav(
    path: impl AsRef<Path>,
    sample_rate: u32,
    samples: &[f32],
) -> Result<(), WavError> {
    let mut file = File::create(path)?;
    file.write_all(&encode_wav(sample_rate, samples))?;
    Ok(())
}

#[must_use]
pub fn encode_wav(sample_rate: u32, samples: &[f32]) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * 2;
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub fn parse_wav(bytes: &[u8]) -> Result<WavData, WavError> {
    let (sample_rate, _, samples) = decode_wav(bytes, false)?;
    Ok(WavData {
        sample_rate,
        samples,
    })
}

/// A two-channel WAV as interleaved I/Q (left I, right Q), as SDR programs and
/// Fathom's own recorder write it. Returns the sample rate and `[i0, q0, i1, ...]`.
pub fn parse_wav_iq(bytes: &[u8]) -> Result<(u32, Vec<f32>), WavError> {
    let (sample_rate, channels, samples) = decode_wav(bytes, true)?;
    if channels != 2 {
        return Err(WavError::Format("I/Q needs a two-channel (stereo) WAV"));
    }
    Ok((sample_rate, samples))
}

/// `interleaved` keeps every channel; otherwise the channels are mixed to mono.
fn decode_wav(bytes: &[u8], interleaved: bool) -> Result<(u32, u16, Vec<f32>), WavError> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(WavError::Format("not a RIFF WAVE file"));
    }
    let mut pos = 12usize;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits = 0u16;
    let mut data: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let start = pos + 8;
        let end = start.saturating_add(size).min(bytes.len());
        let chunk = &bytes[start..end];
        if id == b"fmt " && chunk.len() >= 16 {
            audio_format = u16::from_le_bytes(chunk[0..2].try_into().unwrap());
            channels = u16::from_le_bytes(chunk[2..4].try_into().unwrap());
            sample_rate = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
            bits = u16::from_le_bytes(chunk[14..16].try_into().unwrap());
        } else if id == b"data" {
            data = Some(chunk);
        }
        pos = start + size + (size & 1);
    }
    let data = data.ok_or(WavError::Format("missing data chunk"))?;
    if sample_rate == 0 || channels == 0 {
        return Err(WavError::Format("incomplete fmt chunk"));
    }
    // Decoding as one channel leaves the frames interleaved.
    let lanes = if interleaved { 1 } else { channels };
    let samples = match (audio_format, bits) {
        (1, 8) | (0xFFFE, 8) => decode_u8(data, lanes)?,
        (1, 16) | (0xFFFE, 16) => decode_i16(data, lanes)?,
        (1, 24) | (0xFFFE, 24) => decode_i24(data, lanes)?,
        (3, 32) => decode_f32(data, lanes)?,
        (1, 32) => decode_i32(data, lanes)?,
        _ => {
            return Err(WavError::Format(
                "need 8, 16, or 24-bit PCM, or 32-bit float WAV",
            ))
        }
    };
    Ok((sample_rate, channels, samples))
}

fn decode_u8(data: &[u8], channels: u16) -> Result<Vec<f32>, WavError> {
    mix(data, channels as usize, 1, |frame| {
        frame
            .iter()
            .map(|b| (f32::from(*b) - 128.0) / 128.0)
            .sum::<f32>()
    })
}

fn decode_i24(data: &[u8], channels: u16) -> Result<Vec<f32>, WavError> {
    mix(data, channels as usize, 3, |frame| {
        frame
            .as_chunks::<3>()
            .0
            .iter()
            .map(|b| {
                let mut value = i32::from_le_bytes([b[0], b[1], b[2], 0]);
                value = (value << 8) >> 8;
                value as f32 / 8_388_608.0
            })
            .sum()
    })
}

fn mix(
    data: &[u8],
    channels: usize,
    width: usize,
    frame_sum: impl Fn(&[u8]) -> f32,
) -> Result<Vec<f32>, WavError> {
    if channels == 0 || width == 0 {
        return Err(WavError::Format("empty wav"));
    }
    let frame = channels * width;
    let frames = data.len() / frame;
    let mut out = Vec::with_capacity(frames);
    for i in 0..frames {
        let start = i * frame;
        out.push(frame_sum(&data[start..start + frame]) / channels as f32);
    }
    Ok(out)
}

fn decode_i16(data: &[u8], channels: u16) -> Result<Vec<f32>, WavError> {
    let ch = channels as usize;
    let frame = ch * 2;
    if frame == 0 || data.len() < frame {
        return Err(WavError::Format("empty wav"));
    }
    let frames = data.len() / frame;
    let mut out = Vec::with_capacity(frames);
    for i in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..ch {
            let o = i * frame + c * 2;
            let v = i16::from_le_bytes([data[o], data[o + 1]]);
            acc += v as f32 / 32768.0;
        }
        out.push(acc / ch as f32);
    }
    Ok(out)
}

fn decode_i32(data: &[u8], channels: u16) -> Result<Vec<f32>, WavError> {
    let ch = channels as usize;
    let frame = ch * 4;
    let frames = data.len() / frame.max(1);
    let mut out = Vec::with_capacity(frames);
    for i in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..ch {
            let o = i * frame + c * 4;
            if o + 4 > data.len() {
                break;
            }
            let v = i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
            acc += v as f32 / i32::MAX as f32;
        }
        out.push(acc / ch as f32);
    }
    Ok(out)
}

fn decode_f32(data: &[u8], channels: u16) -> Result<Vec<f32>, WavError> {
    let ch = channels as usize;
    let frame = ch * 4;
    let frames = data.len() / frame.max(1);
    let mut out = Vec::with_capacity(frames);
    for i in 0..frames {
        let mut acc = 0.0f32;
        for c in 0..ch {
            let o = i * frame + c * 4;
            if o + 4 > data.len() {
                break;
            }
            acc += f32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        }
        out.push(acc / ch as f32);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {

    /// Fathom's web recorder: 24-bit stereo I/Q with a LIST/INFO chunk of
    /// station tags between fmt and data.
    #[test]
    fn reads_a_tagged_24_bit_iq_recording() {
        let frames: [(i32, i32); 3] = [(0x40_0000, -0x40_0000), (0x7f_ffff, 0), (0, 0x20_0000)];
        let mut info = b"INFO".to_vec();
        for (id, value) in [(b"CALL", &b"N0CALL\0"[..]), (b"CHAN", &b"I/Q\0"[..])] {
            info.extend_from_slice(id);
            info.extend_from_slice(&(value.len() as u32).to_le_bytes());
            info.extend_from_slice(value);
            if value.len() % 2 == 1 {
                info.push(0);
            }
        }
        let data_len = frames.len() * 6;
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&((4 + 24 + 8 + info.len() + 8 + data_len) as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&96_000u32.to_le_bytes());
        out.extend_from_slice(&(96_000u32 * 6).to_le_bytes());
        out.extend_from_slice(&6u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&(info.len() as u32).to_le_bytes());
        out.extend_from_slice(&info);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        for (i, q) in frames {
            out.extend_from_slice(&i.to_le_bytes()[..3]);
            out.extend_from_slice(&q.to_le_bytes()[..3]);
        }
        let (rate, iq) = parse_wav_iq(&out).unwrap();
        assert_eq!(rate, 96_000);
        assert_eq!(iq.len(), 6);
        let want = [0.5f32, -0.5, 1.0, 0.0, 0.0, 0.25];
        for (got, want) in iq.iter().zip(want) {
            assert!((got - want).abs() < 1e-3, "{iq:?}");
        }
    }

    use super::*;

    #[test]
    fn roundtrip_pcm16() {
        let samples = [0.0, 0.5, -0.5, 0.25];
        let bytes = encode_wav(8_000, &samples);
        let wav = parse_wav(&bytes).unwrap();
        assert_eq!(wav.sample_rate, 8_000);
        assert_eq!(wav.samples.len(), 4);
        assert!((wav.samples[1] - 0.5).abs() < 0.001);
    }
}
