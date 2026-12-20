//! Local stream negotiation and consumer-side continuity checks.
//!
//! A client asks for a version range, a payload and optionally a sample rate.
//! The source answers with one agreement or a reason. Requests carry no
//! device or radio control: a client can only choose what it receives.

use crate::stream::Block;

/// Stream versions this build can serve, oldest first.
pub const STREAM_VERSIONS: (u16, u16) = (1, 1);

/// Largest per-client queue, in blocks, a client may ask for.
pub const MAX_QUEUE_BLOCKS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload {
    /// Complex I/Q blocks as captured.
    Iq,
    /// Mono audio from a virtual receiver.
    Audio,
}

/// What a source can provide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamOffer {
    pub versions: (u16, u16),
    pub payloads: Vec<Payload>,
    /// Samples per second of the offered payload.
    pub sample_rate: u32,
}

/// What a client asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamRequest {
    pub client: String,
    pub versions: (u16, u16),
    pub payload: Payload,
    /// A rate the client requires, or `None` to take the offered rate.
    pub sample_rate: Option<u32>,
    pub queue_blocks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
            Self::PayloadUnavailable(p) => write!(f, "{p:?} is not offered"),
            Self::RateMismatch { offered, requested } => {
                write!(
                    f,
                    "source runs at {offered} S/s, client needs {requested} S/s"
                )
            }
            Self::QueueSize(n) => {
                write!(f, "queue of {n} blocks is outside 1..={MAX_QUEUE_BLOCKS}")
            }
        }
    }
}

impl std::error::Error for NegotiationError {}

/// Agree on the highest common version, or say why there is none.
pub fn negotiate(
    offer: &StreamOffer,
    request: &StreamRequest,
) -> Result<Agreement, NegotiationError> {
    if request.client.trim().is_empty() {
        return Err(NegotiationError::MissingClient);
    }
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
    if !offer.payloads.contains(&request.payload) {
        return Err(NegotiationError::PayloadUnavailable(request.payload));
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
        client: request.client.trim().to_string(),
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
    /// A new tuning epoch. Flush filter state and drop stale commands.
    Retuned {
        epoch: usize,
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
    last: Option<(usize, u64)>,
}

impl Continuity {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, block: &Block) -> Step {
        let end = block.start_sample + block.samples.len() as u64;
        let step = match self.last {
            None => Step::First,
            Some((epoch, _)) if block.epoch < epoch => return Step::Stale,
            Some((epoch, _)) if block.epoch != epoch => Step::Retuned { epoch: block.epoch },
            Some((_, next)) if block.start_sample < next => return Step::Stale,
            Some(_) if block.discontinuity => Step::Discontinuity,
            Some((_, next)) if block.start_sample > next => Step::Missing {
                samples: block.start_sample - next,
            },
            Some(_) => Step::Continues,
        };
        self.last = Some((block.epoch, end));
        step
    }
}
