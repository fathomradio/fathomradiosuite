// SPDX-License-Identifier: GPL-2.0-or-later

//! Reading and writing mono WAV files.

use std::io;
use std::path::Path;

fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

/// Write `samples`, nominally within -1 to 1, as 16-bit PCM.
pub fn write(path: &Path, rate: u32, samples: &[f32]) -> io::Result<()> {
    let data_len = u32::try_from(samples.len() * 2).map_err(|_| bad("too long for WAV"))?;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &x in samples {
        let v = (x * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out)
}

/// Read a WAV file: its sample rate and its first channel. 16-bit and 24-bit PCM
/// and 32-bit float are supported.
pub fn read(path: &Path) -> io::Result<(u32, Vec<f32>)> {
    let bytes = std::fs::read(path)?;
    parse(&bytes)
}

fn parse(bytes: &[u8]) -> io::Result<(u32, Vec<f32>)> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(bad("not a WAV file"));
    }
    let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let mut pos = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let len = u32_at(bytes, pos + 4) as usize;
        let body = &bytes[pos + 8..bytes.len().min(pos + 8 + len)];
        if id == b"fmt " {
            if body.len() < 16 {
                return Err(bad("short format chunk"));
            }
            fmt = Some((
                u16_at(body, 0),
                u16_at(body, 2),
                u32_at(body, 4),
                u16_at(body, 14),
            ));
        } else if id == b"data" {
            let (format, channels, rate, bits) = fmt.ok_or_else(|| bad("data before format"))?;
            let channels = usize::from(channels.max(1));
            // 0xFFFE is the extensible format; its sub-format is not
            // checked, and the sample size decides.
            let samples = match (format, bits) {
                (1 | 0xFFFE, 16) => body
                    .chunks_exact(2 * channels)
                    .map(|c| f32::from(i16::from_le_bytes([c[0], c[1]])) / 32768.0)
                    .collect(),
                (1 | 0xFFFE, 24) => body
                    .chunks_exact(3 * channels)
                    .map(|c| i32::from_le_bytes([0, c[0], c[1], c[2]]) as f32 / 2_147_483_648.0)
                    .collect(),
                (3 | 0xFFFE, 32) => body
                    .chunks_exact(4 * channels)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect(),
                _ => {
                    return Err(bad(
                        "only 16-bit, 24-bit and 32-bit float samples are supported",
                    ))
                }
            };
            return Ok((rate, samples));
        }
        pos += 8 + len + (len & 1);
    }
    Err(bad("no audio data"))
}

#[cfg(test)]
mod tests {
    use super::{parse, write};

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("fathommodem-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.wav");
        let samples: Vec<f32> = (0..1000).map(|i| ((i as f32) * 0.01).sin() * 0.5).collect();
        write(&path, 8000, &samples).unwrap();
        let (rate, back) = super::read(&path).unwrap();
        assert_eq!(rate, 8000);
        assert_eq!(back.len(), samples.len());
        for (a, b) in samples.iter().zip(&back) {
            assert!((a - b).abs() < 1e-4);
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(parse(b"RIFF....WAVEjunk").is_err());
    }
}
