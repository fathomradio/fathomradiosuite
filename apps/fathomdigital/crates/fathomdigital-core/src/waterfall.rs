use serde::{Deserialize, Serialize};

use crate::audio::SampleRate;

/// One spectrum column for the GPU waterfall.
///
/// `levels` is one byte per FFT bin, 0 at `db_min` and 255 at `db_max`.
/// The GPU looks those bytes up in a 256-entry palette. History stays in a
/// texture ring; a new column is the only upload on a normal frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterfallFrame {
    pub levels: Vec<u8>,
    pub db_min: f32,
    pub db_max: f32,
    pub sample_rate: SampleRate,
    pub hz_per_bin: f32,
}

impl WaterfallFrame {
    /// Quantize `db` into a column. A flat or invalid span stores zeros and
    /// reports a 1 dB span so the shader still has a range.
    #[must_use]
    pub fn from_db(
        db: &[f32],
        db_min: f32,
        db_max: f32,
        sample_rate: SampleRate,
        hz_per_bin: f32,
    ) -> Self {
        let mut levels = vec![0; db.len()];
        let (db_min, db_max) = if db_min.is_finite() && db_max.is_finite() && db_max > db_min {
            quantize_db(db, db_min, db_max, &mut levels);
            (db_min, db_max)
        } else {
            (0.0, 1.0)
        };
        Self {
            levels,
            db_min,
            db_max,
            sample_rate,
            hz_per_bin,
        }
    }
}

/// Map dB values into `out` (only `db.len()` bytes are written).
///
/// Values outside `[db_min, db_max]` clamp. Non-finite inputs become 0.
pub fn quantize_db(db: &[f32], db_min: f32, db_max: f32, out: &mut [u8]) {
    let span = db_max - db_min;
    for (value, slot) in db.iter().zip(out.iter_mut()) {
        if !span.is_finite() || span <= 0.0 || !value.is_finite() {
            *slot = 0;
            continue;
        }
        let t = ((*value - db_min) / span).clamp(0.0, 1.0);
        *slot = (t * 255.0).round().clamp(0.0, 255.0) as u8;
    }
}

/// A mode passband drawn over the waterfall, in audio hertz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PassbandOverlay {
    pub mode_id: String,
    pub low_hz: f32,
    pub high_hz: f32,
}

impl PassbandOverlay {
    /// `high_hz` must be above `low_hz`, and both must be finite and non-negative.
    /// The mode id must be non-empty.
    #[must_use]
    pub fn new(mode_id: impl Into<String>, low_hz: f32, high_hz: f32) -> Option<Self> {
        let mode_id = mode_id.into();
        if !mode_id.is_empty()
            && low_hz.is_finite()
            && high_hz.is_finite()
            && high_hz > low_hz
            && low_hz >= 0.0
        {
            Some(Self {
                mode_id,
                low_hz,
                high_hz,
            })
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_ramps_and_clamps() {
        let db = [-5.0, 0.0, 10.0, 20.0, 40.0, f32::NAN];
        let mut out = [9; 6];
        quantize_db(&db, 0.0, 20.0, &mut out);
        assert_eq!(out, [0, 0, 128, 255, 255, 0]);
    }

    #[test]
    fn flat_column_is_dark() {
        let frame = WaterfallFrame::from_db(&[1.0, 1.0], 1.0, 1.0, SampleRate::HZ_12K, 12.0);
        assert_eq!(frame.levels, [0, 0]);
        assert!(frame.db_max > frame.db_min);
    }

    #[test]
    fn passband_rejects_an_inverted_span() {
        assert!(PassbandOverlay::new("ft8", 200.0, 250.0).is_some());
        assert!(PassbandOverlay::new("ft8", 250.0, 200.0).is_none());
        assert!(PassbandOverlay::new("ft8", -1.0, 50.0).is_none());
        assert!(PassbandOverlay::new("", 0.0, 50.0).is_none());
    }
}
