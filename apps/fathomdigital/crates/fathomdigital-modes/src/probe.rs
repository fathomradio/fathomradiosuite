use std::f32::consts::PI;

use fathomdigital_core::{
    DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeFamily, ModeInfo, ModeStatus, SampleRate,
};

const RATE: u32 = 8_000;
const SYMBOL: usize = 160;
const TONE_HZ: f32 = 1_000.0;
const AMP: f32 = 0.5;
const ON_ENERGY: f32 = 0.01;

/// Description of the in-tree probe. It is not part of [`catalog`](crate::catalog).
#[must_use]
pub fn probe_info() -> ModeInfo {
    ModeInfo {
        id: "probe",
        family: ModeFamily::Utility,
        name: "Channel probe",
        status: ModeStatus::InTree,
        nominal_bandwidth_hz: 100.0,
        spec: "Aligned 1 kHz tone probe for the codec traits. Not an on-air mode.",
    }
}

/// Encoder for [`probe_info`].
#[derive(Debug, Default)]
pub struct ProbeEncoder;

/// Decoder for [`probe_info`]. Symbols are 160 samples at 8 kHz, aligned.
#[derive(Debug)]
pub struct ProbeDecoder {
    buf: [f32; SYMBOL],
    filled: usize,
}

impl Default for ProbeDecoder {
    fn default() -> Self {
        Self {
            buf: [0.0; SYMBOL],
            filled: 0,
        }
    }
}

/// A new probe encoder.
#[must_use]
pub fn probe_encoder() -> ProbeEncoder {
    ProbeEncoder
}

/// A new probe decoder.
#[must_use]
pub fn probe_decoder() -> ProbeDecoder {
    ProbeDecoder::default()
}

impl ModeEncoder for ProbeEncoder {
    fn info(&self) -> ModeInfo {
        probe_info()
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        if rate.hz() != RATE {
            return Err(ModeError::SampleRate {
                expected: RATE,
                got: rate.hz(),
            });
        }
        if text.chars().any(|ch| ch != '0' && ch != '1') {
            return Err(ModeError::Alphabet("probe".into()));
        }
        out.reserve(text.len().saturating_mul(SYMBOL));
        for ch in text.chars() {
            let on = ch == '1';
            for n in 0..SYMBOL {
                let sample = if on {
                    let phase = 2.0 * PI * TONE_HZ * n as f32 / RATE as f32;
                    AMP * phase.sin()
                } else {
                    0.0
                };
                out.push(sample);
            }
        }
        Ok(())
    }
}

impl ModeDecoder for ProbeDecoder {
    fn info(&self) -> ModeInfo {
        probe_info()
    }

    fn reset(&mut self) {
        self.filled = 0;
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        if rate.hz() != RATE {
            return Err(ModeError::SampleRate {
                expected: RATE,
                got: rate.hz(),
            });
        }
        for &sample in samples {
            self.buf[self.filled] = sample;
            self.filled += 1;
            if self.filled == SYMBOL {
                let energy = self.buf.iter().map(|s| s * s).sum::<f32>() / SYMBOL as f32;
                out.push(DecodeEvent {
                    mode_id: "probe".to_string(),
                    text: if energy > ON_ENERGY { "1" } else { "0" }.to_string(),
                    snr_db: None,
                    offset_hz: Some(TONE_HZ),
                });
                self.filled = 0;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_roundtrip_is_aligned() {
        let mut encoder = probe_encoder();
        let mut pcm = Vec::new();
        encoder.encode("1011", SampleRate::HZ_8K, &mut pcm).unwrap();
        assert_eq!(pcm.len(), 4 * SYMBOL);
        let mut decoder = probe_decoder();
        let mut events = Vec::new();
        decoder
            .push_samples(&pcm[..100], SampleRate::HZ_8K, &mut events)
            .unwrap();
        assert!(events.is_empty());
        decoder
            .push_samples(&pcm[100..], SampleRate::HZ_8K, &mut events)
            .unwrap();
        let text: String = events.iter().map(|event| event.text.as_str()).collect();
        assert_eq!(text, "1011");
    }

    #[test]
    fn probe_rejects_a_wrong_rate_without_writing() {
        let mut pcm = vec![1.0];
        let err = probe_encoder()
            .encode("1", SampleRate::HZ_12K, &mut pcm)
            .unwrap_err();
        assert!(matches!(err, ModeError::SampleRate { .. }));
        assert_eq!(pcm, vec![1.0]);
        assert!(probe_encoder()
            .encode("2", SampleRate::HZ_8K, &mut pcm)
            .is_err());
        assert_eq!(pcm, vec![1.0]);
    }
}
