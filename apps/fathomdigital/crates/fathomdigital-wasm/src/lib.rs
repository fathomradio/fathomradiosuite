//! API the browser shell will call.
//!
//! This crate is an `rlib` so `cargo test --workspace` can run it on the host.
//! A `cdylib` and wasm-bindgen exports land with the Tauri shell. The functions
//! here are the ones that export will wrap: the mode catalog, and one
//! waterfall column from a power-of-two PCM block.

#![forbid(unsafe_code)]

use fathomdigital_core::{ModeSummary, SampleRate, WaterfallFrame};
use fathomdigital_dsp::{power_db, Spectrum};
use fathomdigital_modes::catalog;
use thiserror::Error;

/// A column could not be built from the samples the page passed in.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WasmError {
    #[error("sample rate must not be zero")]
    SampleRate,
    #[error(transparent)]
    Dsp(#[from] fathomdigital_dsp::DspError),
}

/// Workspace version.
#[must_use]
pub fn version() -> &'static str {
    fathomdigital_core::version()
}

/// Catalog entries for the mode picker.
#[must_use]
pub fn mode_catalog() -> Vec<ModeSummary> {
    catalog().iter().map(|info| info.summary()).collect()
}

/// Hann-windowed spectrum column.
///
/// `samples` must be a power of two, at least 16. The function allocates
/// because it is the JS boundary; the native hot path reuses [`Spectrum`].
pub fn waterfall_column(samples: &[f32], sample_rate: u32) -> Result<WaterfallFrame, WasmError> {
    let rate = SampleRate::new(sample_rate).ok_or(WasmError::SampleRate)?;
    let mut spec = Spectrum::new(samples.len())?;
    let mut power = vec![0.0; spec.bin_count()];
    spec.power(samples, &mut power)?;
    let mut db = vec![0.0; power.len()];
    power_db(&power, &mut db);
    let (db_min, db_max) = span(&db);
    let hz_per_bin = sample_rate as f32 / samples.len() as f32;
    Ok(WaterfallFrame::from_db(
        &db, db_min, db_max, rate, hz_per_bin,
    ))
}

fn span(db: &[f32]) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for value in db.iter().copied().filter(|value| value.is_finite()) {
        min = min.min(value);
        max = max.max(value);
    }
    if min.is_finite() && max.is_finite() {
        (min, max)
    } else {
        (0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_non_empty_and_a_tone_makes_a_column() {
        assert!(mode_catalog().iter().any(|mode| mode.id == "ft8"));
        let len = 1024;
        let samples: Vec<f32> = (0..len)
            .map(|i| (2.0 * std::f32::consts::PI * 128.0 * i as f32 / len as f32).sin())
            .collect();
        let frame = waterfall_column(&samples, 8_000).unwrap();
        assert_eq!(frame.levels.len(), len / 2);
        assert!(frame.hz_per_bin > 7.0 && frame.hz_per_bin < 8.0);
        let peak = frame
            .levels
            .iter()
            .enumerate()
            .max_by_key(|(_, level)| *level)
            .map(|(index, _)| index);
        assert_eq!(peak, Some(128));
    }

    #[test]
    fn zero_rate_is_rejected() {
        assert!(waterfall_column(&[0.0; 32], 0).is_err());
    }
}
