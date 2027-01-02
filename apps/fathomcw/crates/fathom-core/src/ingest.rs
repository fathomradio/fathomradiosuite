//! Offline recordings: containers the browser already understands, plus the
//! raw and IQ files common on the air.

use crate::wav::{parse_wav, parse_wav_iq, WavData, WavError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleLayout {
    /// One real sample per frame (a sound card, a WAV, an MP3).
    Real,
    /// Interleaved complex samples, I then Q (an SDR recording).
    Iq,
}

#[derive(Clone, Debug)]
pub struct Recording {
    pub sample_rate: u32,
    pub layout: SampleLayout,
    pub samples: Vec<f32>,
    pub format: String,
}

impl Recording {
    #[must_use]
    pub fn channels(&self) -> (Vec<f32>, Option<Vec<f32>>) {
        match self.layout {
            SampleLayout::Real => (self.samples.clone(), None),
            SampleLayout::Iq => {
                let mut i = Vec::with_capacity(self.samples.len() / 2);
                let mut q = Vec::with_capacity(self.samples.len() / 2);
                for frame in self.samples.as_chunks::<2>().0 {
                    i.push(frame[0]);
                    q.push(frame[1]);
                }
                (i, Some(q))
            }
        }
    }
}

/// Load a file for offline copying.
///
/// `hint` is `auto`, `wav`, `wav-iq` (stereo WAV, left I and right Q), `s16`, `f32`, `u8`, `cf32`, `cs16`, or `cu8`.
/// Raw and IQ files have no header, so `sample_rate` is required for those.
/// `auto` accepts WAV and, when the crate is built with codecs, MP3, FLAC,
/// and Ogg Vorbis.
pub fn load_offline(bytes: &[u8], hint: &str, sample_rate: u32) -> Result<Recording, String> {
    let hint = hint.trim().to_ascii_lowercase();
    let hint = hint.strip_prefix('.').unwrap_or(&hint);
    match hint {
        "s16" | "s16le" | "pcm" => Ok(raw_s16(bytes, sample_rate)?),
        "f32" | "f32le" => Ok(raw_f32(bytes, sample_rate)?),
        "u8" => Ok(raw_u8(bytes, sample_rate)?),
        "cf32" | "iq" | "cfloat" => Ok(iq_f32(bytes, sample_rate)?),
        "cs16" => Ok(iq_s16(bytes, sample_rate)?),
        "cu8" => Ok(iq_u8(bytes, sample_rate)?),
        "wav" | "wave" => wav_recording(bytes),
        "wav-iq" | "iq-wav" => {
            let (sample_rate, samples) = parse_wav_iq(bytes).map_err(|err| err.to_string())?;
            Ok(Recording {
                sample_rate,
                layout: SampleLayout::Iq,
                samples,
                format: "wav-iq".into(),
            })
        }
        "mp3" | "flac" | "ogg" | "oga" | "vorbis" => decode_container(bytes),
        "auto" | "" => load_auto(bytes, sample_rate),
        other => Err(format!(
            "unknown format '{other}'. Use auto, wav, mp3, flac, ogg, s16, f32, u8, cf32, cs16, or cu8."
        )),
    }
}

fn decode_container(bytes: &[u8]) -> Result<Recording, String> {
    #[cfg(feature = "codecs")]
    {
        decode_symphonia(bytes)
    }
    #[cfg(not(feature = "codecs"))]
    {
        let _ = bytes;
        Err("this build has no MP3, FLAC, or Ogg decoder. Use a WAV, or build Fathom with codec support.".into())
    }
}

fn load_auto(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return wav_recording(bytes);
    }
    #[cfg(feature = "codecs")]
    {
        let _ = sample_rate;
        decode_symphonia(bytes)
    }
    #[cfg(not(feature = "codecs"))]
    {
        let _ = sample_rate;
        Err("this file is not a WAV. Name a raw format (s16, f32, cf32, cs16, cu8) or build with codec support for MP3, FLAC, and Ogg.".into())
    }
}

fn wav_recording(bytes: &[u8]) -> Result<Recording, String> {
    let wav = parse_wav(bytes).map_err(|err: WavError| err.to_string())?;
    Ok(from_real(wav, "wav"))
}

fn from_real(wav: WavData, format: &str) -> Recording {
    Recording {
        sample_rate: wav.sample_rate,
        layout: SampleLayout::Real,
        samples: wav.samples,
        format: format.to_string(),
    }
}

fn require_rate(sample_rate: u32) -> Result<u32, String> {
    if sample_rate == 0 {
        Err("raw and IQ files need a sample rate".into())
    } else {
        Ok(sample_rate)
    }
}

fn raw_s16(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    let rate = require_rate(sample_rate)?;
    let samples = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Real,
        samples,
        format: "s16le".into(),
    })
}

fn raw_f32(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    let rate = require_rate(sample_rate)?;
    let samples = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| f32::from_le_bytes(b))
        .collect();
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Real,
        samples,
        format: "f32le".into(),
    })
}

fn raw_u8(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    let rate = require_rate(sample_rate)?;
    let samples = bytes
        .iter()
        .map(|b| (f32::from(*b) - 128.0) / 128.0)
        .collect();
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Real,
        samples,
        format: "u8".into(),
    })
}

fn iq_f32(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    let rate = require_rate(sample_rate)?;
    let samples = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&b| f32::from_le_bytes(b))
        .collect();
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Iq,
        samples,
        format: "cf32".into(),
    })
}

fn iq_s16(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    let rate = require_rate(sample_rate)?;
    let samples = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
        .collect();
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Iq,
        samples,
        format: "cs16".into(),
    })
}

fn iq_u8(bytes: &[u8], sample_rate: u32) -> Result<Recording, String> {
    let rate = require_rate(sample_rate)?;
    let samples = bytes
        .iter()
        .map(|b| (f32::from(*b) - 127.5) / 128.0)
        .collect();
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Iq,
        samples,
        format: "cu8".into(),
    })
}

#[cfg(feature = "codecs")]
fn decode_symphonia(bytes: &[u8]) -> Result<Recording, String> {
    use std::io::Cursor;
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::formats::{FormatOptions, TrackType};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let cursor = Cursor::new(bytes.to_vec());
    let source = MediaSourceStream::new(Box::new(cursor), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|err| format!("could not read this audio file ({err})"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("audio file has no playable track")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("audio file has no playable track")?;
    let rate = params.sample_rate.unwrap_or(48_000);
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|err| format!("no decoder for this file ({err})"))?;
    let mut samples = Vec::new();
    let mut interleaved: Vec<f32> = Vec::new();
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(_) => continue,
        };
        let channels = decoded.spec().channels().count().max(1);
        interleaved.resize(decoded.samples_interleaved(), 0.0);
        decoded.copy_to_slice_interleaved(&mut interleaved);
        for frame in interleaved.chunks(channels) {
            let sum: f32 = frame.iter().copied().sum();
            samples.push(sum / channels as f32);
        }
    }
    if samples.is_empty() {
        return Err("the file decoded to silence".into());
    }
    Ok(Recording {
        sample_rate: rate,
        layout: SampleLayout::Real,
        samples,
        format: "container".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s16_and_cf32_roundtrip_shape() {
        let pcm = [0_i16, 16384, -16384];
        let mut bytes = Vec::new();
        for sample in pcm {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        let rec = load_offline(&bytes, "s16", 8_000).unwrap();
        assert_eq!(rec.layout, SampleLayout::Real);
        assert_eq!(rec.samples.len(), 3);
        assert!((rec.samples[1] - 0.5).abs() < 0.01);

        let mut iq = Vec::new();
        for sample in [0.25_f32, -0.5, 0.0, 1.0] {
            iq.extend_from_slice(&sample.to_le_bytes());
        }
        let rec = load_offline(&iq, "cf32", 48_000).unwrap();
        assert_eq!(rec.layout, SampleLayout::Iq);
        let (i, q) = rec.channels();
        assert_eq!(i.len(), 2);
        assert!((q.unwrap()[0] + 0.5).abs() < 1e-5);
    }

    /// A stereo 16-bit WAV with left I and right Q, as the recorder writes it.
    fn stereo_wav(frames: &[(i16, i16)], rate: u32) -> Vec<u8> {
        let data_len = frames.len() * 4;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        for (i, q) in frames {
            out.extend_from_slice(&i.to_le_bytes());
            out.extend_from_slice(&q.to_le_bytes());
        }
        out
    }

    #[test]
    fn stereo_wav_opens_as_iq_or_as_mono() {
        let bytes = stereo_wav(&[(16384, -16384), (8192, 0), (0, 32767)], 48_000);
        let rec = load_offline(&bytes, "wav-iq", 0).unwrap();
        assert_eq!(rec.layout, SampleLayout::Iq);
        assert_eq!(rec.sample_rate, 48_000);
        let (i, q) = rec.channels();
        let q = q.unwrap();
        assert_eq!(i.len(), 3);
        assert!((i[0] - 0.5).abs() < 0.01 && (q[0] + 0.5).abs() < 0.01);
        assert!((i[1] - 0.25).abs() < 0.01 && q[1].abs() < 0.01);
        assert!((q[2] - 1.0).abs() < 0.01);
        // The plain WAV path still mixes to mono.
        let mono = load_offline(&bytes, "wav", 0).unwrap();
        assert_eq!(mono.layout, SampleLayout::Real);
        assert_eq!(mono.samples.len(), 3);
        assert!(mono.samples[0].abs() < 0.01);
        // A mono file is not I/Q.
        let one = crate::wav::encode_wav(8_000, &[0.1, 0.2]);
        assert!(load_offline(&one, "wav-iq", 0).is_err());
    }
}
