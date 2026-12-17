use serde::{Deserialize, Serialize};

use crate::audio::SampleRate;
use crate::error::ModeError;

/// Which part of the suite a mode belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeFamily {
    WeakSignal,
    Keyboard,
    Image,
    Winlink,
    Utility,
}

/// Whether this process can turn samples into text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeStatus {
    /// Public specification, codec still a later milestone.
    Planned,
    /// Waveform runs in FathomModem. This process owns the session.
    FathomModem,
    /// Closed protocol. The operator's TNC is reached over TCP.
    ExternalTnc,
    /// Codec is in this tree. The channel probe is the only one so far.
    InTree,
}

/// Static description of one operator-facing mode.
///
/// `nominal_bandwidth_hz` is the waterfall passband used until that mode's
/// tone table is implemented. It is not the specification's occupied bandwidth.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeInfo {
    pub id: &'static str,
    pub family: ModeFamily,
    pub name: &'static str,
    pub status: ModeStatus,
    pub nominal_bandwidth_hz: f32,
    /// Short citation. Not a copy of the specification text.
    pub spec: &'static str,
}

/// Mode metadata that can cross a process or a JS boundary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeSummary {
    pub id: String,
    pub family: ModeFamily,
    pub name: String,
    pub status: ModeStatus,
    pub nominal_bandwidth_hz: f32,
    pub spec: String,
}

impl ModeInfo {
    /// Owned summary for JSON and the UI.
    #[must_use]
    pub fn summary(self) -> ModeSummary {
        ModeSummary {
            id: self.id.to_string(),
            family: self.family,
            name: self.name.to_string(),
            status: self.status,
            nominal_bandwidth_hz: self.nominal_bandwidth_hz,
            spec: self.spec.to_string(),
        }
    }
}

/// One decoded symbol or message. Allocated only when a decode exists.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecodeEvent {
    pub mode_id: String,
    pub text: String,
    pub snr_db: Option<f32>,
    pub offset_hz: Option<f32>,
}

/// Turns audio into [`DecodeEvent`]s.
///
/// Object-safe and `Send`, so one instance can live on one worker. The same
/// instance is not shared. `push_samples` may allocate only into `out`.
pub trait ModeDecoder: Send {
    /// Static description, including the mode id.
    fn info(&self) -> ModeInfo;

    /// Drop buffered samples and decoder memory.
    fn reset(&mut self);

    /// Feed the next block. Append any finished text to `out`.
    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError>;
}

/// Turns operator text into PCM appended to `out`.
pub trait ModeEncoder: Send {
    /// Static description, including the mode id.
    fn info(&self) -> ModeInfo;

    /// Append samples. On error, `out` is left unchanged.
    fn encode(&mut self, text: &str, rate: SampleRate, out: &mut Vec<f32>)
        -> Result<(), ModeError>;
}

/// Id-addressed list of [`ModeInfo`].
#[derive(Clone, Debug, Default)]
pub struct ModeRegistry {
    modes: Vec<ModeInfo>,
}

impl ModeRegistry {
    /// Empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self { modes: Vec::new() }
    }

    /// Insert `info`. Rejects an empty id or name, and a repeated id.
    pub fn register(&mut self, info: ModeInfo) -> Result<(), ModeError> {
        if info.id.is_empty() {
            return Err(ModeError::Invalid("empty id"));
        }
        if info.name.is_empty() {
            return Err(ModeError::Invalid("empty name"));
        }
        if !info.nominal_bandwidth_hz.is_finite() || info.nominal_bandwidth_hz < 0.0 {
            return Err(ModeError::Invalid("bandwidth"));
        }
        if self.modes.iter().any(|mode| mode.id == info.id) {
            return Err(ModeError::Duplicate(info.id.to_string()));
        }
        self.modes.push(info);
        Ok(())
    }

    /// Mode with this id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<ModeInfo> {
        self.modes.iter().copied().find(|mode| mode.id == id)
    }

    /// Every registered mode, in registration order.
    #[must_use]
    pub fn list(&self) -> &[ModeInfo] {
        &self.modes
    }
}
