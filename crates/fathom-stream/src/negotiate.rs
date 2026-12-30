// SPDX-License-Identifier: GPL-2.0-or-later

//! Version, payload and rate agreement, and the consumer's continuity check.

use serde::{Deserialize, Serialize};

use crate::frame::Block;

/// Stream versions this build can serve and read, oldest first.
pub const STREAM_VERSIONS: (u16, u16) = (1, 1);

/// Largest queue, in blocks, a client may ask for.
pub const MAX_QUEUE_BLOCKS: usize = 256;

/// Longest client name kept, in characters.
const MAX_CLIENT_CHARS: usize = 64;

/// What the samples are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Payload {
    /// Complex baseband, I then Q, two values for each sample.
    Iq,
    /// One receiver's mono audio, one value for each sample.
    Audio,
}

impl Payload {
    /// Values for each sample.
    #[must_use]
    pub fn width(self) -> usize {
        match self {
            Self::Iq => 2,
            Self::Audio => 1,
        }
    }
}

/// What a source can provide. A source offers at most one stream of each
/// payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamOffer {
    pub versions: (u16, u16),
    pub payload: Payload,
    /// Samples per second.
    pub sample_rate: u32,
}

impl StreamOffer {
    /// An offer of the versions this build serves.
    #[must_use]
    pub fn new(payload: Payload, sample_rate: u32) -> Self {
        Self {
            versions: STREAM_VERSIONS,
            payload,
            sample_rate,
        }
    }
}

/// What a client asks for. This is the one message a client sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamRequest {
    pub client: String,
    pub versions: (u16, u16),
    pub payload: Payload,
    /// A rate the client requires, or `None` to take the offered rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    pub queue_blocks: usize,
}

impl StreamRequest {
    /// Ask for `payload` at whatever rate the source has.
    #[must_use]
    pub fn new(client: impl Into<String>, payload: Payload) -> Self {
        Self {
            client: client.into(),
            versions: STREAM_VERSIONS,
            payload,
            sample_rate: None,
            queue_blocks: 64,
        }
    }
}

/// What both sides settled on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreement {
    pub client: String,
    pub version: u16,
    pub payload: Payload,
    pub sample_rate: u32,
    pub queue_blocks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NegotiationError {
    MissingClient,
    InvalidRange {
        min: u16,
        max: u16,
    },
    NoCommonVersion {
        offered: (u16, u16),
        requested: (u16, u16),
    },
    PayloadUnavailable(Payload),
    RateMismatch {
        offered: u32,
        requested: u32,
    },
    QueueSize(usize),
}

impl std::fmt::Display for NegotiationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingClient => write!(f, "client name is required"),
            Self::InvalidRange { min, max } => write!(f, "version range {min}..={max} is empty"),
            Self::NoCommonVersion { offered, requested } => write!(
                f,
                "no common version: source {}..={}, client {}..={}",
                offered.0, offered.1, requested.0, requested.1
            ),
            Self::PayloadUnavailable(Payload::Iq) => write!(f, "I/Q is not offered"),
            Self::PayloadUnavailable(Payload::Audio) => write!(f, "audio is not offered"),
            Self::RateMismatch { offered, requested } => write!(
                f,
                "source runs at {offered} S/s, client needs {requested} S/s"
            ),
            Self::QueueSize(n) => {
                write!(f, "queue of {n} blocks is outside 1..={MAX_QUEUE_BLOCKS}")
            }
        }
    }
}

impl std::error::Error for NegotiationError {}

/// Agree on the highest common version, or say why there is none.
pub fn negotiate(
    offers: &[StreamOffer],
    request: &StreamRequest,
) -> Result<Agreement, NegotiationError> {
    let client: String = request
        .client
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_CLIENT_CHARS)
        .collect();
    if client.is_empty() {
        return Err(NegotiationError::MissingClient);
    }
    let offer = offers
        .iter()
        .find(|offer| offer.payload == request.payload)
        .ok_or(NegotiationError::PayloadUnavailable(request.payload))?;
    for (min, max) in [offer.versions, request.versions] {
        if min > max {
            return Err(NegotiationError::InvalidRange { min, max });
        }
    }
    let low = offer.versions.0.max(request.versions.0);
    let high = offer.versions.1.min(request.versions.1);
    if low > high {
        return Err(NegotiationError::NoCommonVersion {
            offered: offer.versions,
            requested: request.versions,
        });
    }
    if let Some(rate) = request.sample_rate.filter(|&r| r != offer.sample_rate) {
        return Err(NegotiationError::RateMismatch {
            offered: offer.sample_rate,
            requested: rate,
        });
    }
    if !(1..=MAX_QUEUE_BLOCKS).contains(&request.queue_blocks) {
        return Err(NegotiationError::QueueSize(request.queue_blocks));
    }
    Ok(Agreement {
        client,
        version: high,
        payload: request.payload,
        sample_rate: offer.sample_rate,
        queue_blocks: request.queue_blocks,
    })
}

/// How a block relates to the one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    First,
    Continues,
    /// A new tuning epoch. Flush filter state and use the block's centre.
    Retuned {
        epoch: u64,
    },
    /// Same epoch, but samples are missing (for example after a queue gap).
    Missing {
        samples: u64,
    },
    /// The source flagged the block as not continuing the previous one.
    Discontinuity,
    /// The block repeats or rewinds samples already seen; ignore it.
    Stale,
}

/// Tracks epoch and sample index across the blocks one client receives.
#[derive(Debug, Default, Clone)]
pub struct Continuity {
    last: Option<(u64, u64)>,
}

impl Continuity {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Place `block` after the ones seen so far.
    pub fn observe(&mut self, block: &Block) -> Step {
        self.observe_span(
            block.epoch,
            block.start_sample,
            block.samples() as u64,
            block.discontinuity,
        )
    }

    /// The same check for a source's own block type.
    pub fn observe_span(
        &mut self,
        epoch: u64,
        start_sample: u64,
        samples: u64,
        discontinuity: bool,
    ) -> Step {
        let step = match self.last {
            None => Step::First,
            Some((last, _)) if epoch < last => return Step::Stale,
            Some((last, _)) if epoch != last => Step::Retuned { epoch },
            Some((_, next)) if start_sample < next => return Step::Stale,
            Some(_) if discontinuity => Step::Discontinuity,
            Some((_, next)) if start_sample > next => Step::Missing {
                samples: start_sample - next,
            },
            Some(_) => Step::Continues,
        };
        self.last = Some((epoch, start_sample.saturating_add(samples)));
        step
    }
}
