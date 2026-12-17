use thiserror::Error;

/// A QSO or reference value that cannot be stored.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid callsign `{0}`")]
    Callsign(String),
    #[error("invalid date `{0}`")]
    Date(String),
    #[error("invalid time `{0}`")]
    Time(String),
    #[error("invalid grid `{0}`")]
    Grid(String),
    #[error("invalid band `{0}`")]
    Band(String),
    #[error("invalid frequency `{0}`")]
    Frequency(String),
    #[error("frequency is outside the selected band")]
    FrequencyOffBand,
    #[error("invalid park reference `{0}`")]
    Park(String),
    #[error("invalid summit reference `{0}`")]
    Summit(String),
    #[error("missing field `{0}`")]
    Missing(&'static str),
    #[error("{0}")]
    Message(String),
}

/// Failure from a [`crate::LogbookStore`] implementation or the logbook thread.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum StoreError {
    #[error("invalid qso: {0}")]
    Invalid(String),
    #[error("{0}")]
    Storage(String),
}
