//! Write receiver audio as a WAV file.
//!
//! The format is RIFF WAVE with one or two channels of 16-bit signed PCM, the most
//! widely readable audio file. Audio in `[-1, 1]` maps to full scale and
//! anything beyond is clipped. The header is written first with zero sizes
//! and patched by [`WavWriter::finish`], so an interrupted file still opens
//! in most players with its length taken from the file size.

use std::io::{self, Seek, SeekFrom, Write};

/// Bytes before the first sample.
const HEADER: u64 = 44;
/// Largest data chunk a RIFF size field can describe.
const MAX_DATA: u64 = u32::MAX as u64 - HEADER;

/// 16-bit PCM writer.
pub struct WavWriter<W> {
    out: W,
    rate: u32,
    channels: u16,
    samples: u64,
    buf: Vec<u8>,
}

impl<W: Write + Seek> WavWriter<W> {
    /// Start a mono file of `rate` samples per second, which must be positive.
    pub fn new(out: W, rate: u32) -> io::Result<Self> {
        Self::with_channels(out, rate, 1)
    }

    /// Start a stereo file. [`WavWriter::write`] then takes left and right
    /// in turn.
    pub fn stereo(out: W, rate: u32) -> io::Result<Self> {
        Self::with_channels(out, rate, 2)
    }

    fn with_channels(mut out: W, rate: u32, channels: u16) -> io::Result<Self> {
        if rate == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "audio rate must be positive",
            ));
        }
        out.write_all(&header(rate, channels, 0))?;
        Ok(Self {
            out,
            rate,
            channels,
            samples: 0,
            buf: Vec::new(),
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Samples written so far, of all channels together.
    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// Append audio. Refuses, writing nothing, once the file would pass
    /// the 4 GiB RIFF limit.
    pub fn write(&mut self, audio: &[f32]) -> io::Result<()> {
        if (self.samples + audio.len() as u64) * 2 > MAX_DATA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "audio would exceed the 4 GiB WAV limit",
            ));
        }
        self.buf.clear();
        for &x in audio {
            let x = if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
            let v = (x * f32::from(i16::MAX)).round() as i16;
            self.buf.extend_from_slice(&v.to_le_bytes());
        }
        self.out.write_all(&self.buf)?;
        self.samples += audio.len() as u64;
        Ok(())
    }

    /// Patch the sizes, flush and return the output.
    pub fn finish(mut self) -> io::Result<W> {
        self.out.seek(SeekFrom::Start(0))?;
        self.out
            .write_all(&header(self.rate, self.channels, self.samples * 2))?;
        self.out.seek(SeekFrom::End(0))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

fn header(rate: u32, channels: u16, data_bytes: u64) -> [u8; HEADER as usize] {
    let data = data_bytes as u32;
    let mut h = [0u8; HEADER as usize];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes()); // bytes per second
    h[32..34].copy_from_slice(&(channels * 2).to_le_bytes()); // block align
    h[34..36].copy_from_slice(&16u16.to_le_bytes()); // bits per sample
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn header_and_samples() {
        let mut wav = WavWriter::new(Cursor::new(Vec::new()), 8000).unwrap();
        wav.write(&[0.0, 1.0, -1.0, 2.0, -2.0, 0.5, f32::NAN])
            .unwrap();
        assert_eq!(wav.samples(), 7);
        let bytes = wav.finish().unwrap().into_inner();
        assert_eq!(bytes.len(), 44 + 14);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 36 + 14);
        assert_eq!(&bytes[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), 8000);
        assert_eq!(u32::from_le_bytes(bytes[28..32].try_into().unwrap()), 16000);
        assert_eq!(&bytes[36..40], b"data");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 14);
        let pcm: Vec<i16> = bytes[44..]
            .chunks(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(pcm, vec![0, 32767, -32767, 32767, -32767, 16384, 0]);
    }

    #[test]
    fn stereo_has_two_channels() {
        let mut wav = WavWriter::stereo(Cursor::new(Vec::new()), 48_000).unwrap();
        wav.write(&[0.5, -0.5]).unwrap();
        let bytes = wav.finish().unwrap().into_inner();
        assert_eq!(bytes[22..24], [2, 0]);
        assert_eq!(bytes[28..32], 192_000u32.to_le_bytes());
        assert_eq!((bytes[32], bytes[40], bytes.len()), (4, 4, 48));
    }

    #[test]
    fn empty_file_is_valid() {
        let bytes = WavWriter::new(Cursor::new(Vec::new()), 48000)
            .unwrap()
            .finish()
            .unwrap()
            .into_inner();
        assert_eq!(bytes.len(), 44);
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 0);
    }

    #[test]
    fn zero_rate_refused() {
        assert!(WavWriter::new(Cursor::new(Vec::new()), 0).is_err());
    }
}
