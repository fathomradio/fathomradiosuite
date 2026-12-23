use thiserror::Error;

/// A mode could not be opened, registered, or fed.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ModeError {
    #[error("unknown mode {0}")]
    Unknown(String),
    #[error("{0} is not implemented")]
    NotImplemented(String),
    #[error("duplicate mode id {0}")]
    Duplicate(String),
    #[error("invalid mode: {0}")]
    Invalid(&'static str),
    #[error("{0} is an external TNC bridge and has no in-process codec")]
    ExternalOnly(String),
    #[error("{0} runs in FathomModem and has no in-process codec")]
    ModemOnly(String),
    #[error("sample rate {got} is not supported; expected {expected}")]
    SampleRate { expected: u32, got: u32 },
    #[error("text is outside the {0} alphabet")]
    Alphabet(String),
    #[error("{0}")]
    Message(String),
}
