use crate::band::Band;
use crate::callsign::Callsign;
use crate::mode::Mode;

/// Reports of one station this close in time are one stay on the frequency.
pub const STAY_GAP_MS: i64 = 10 * 60_000;
/// Reports of one station this close in frequency are one stay.
pub const STAY_TOLERANCE_HZ: u64 = 1_000;
/// Heard stations are forgotten after this long.
pub const HEARD_KEEP_MS: i64 = 90 * 86_400_000;

/// A station someone reported hearing: evidence of reception, not a contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    /// The feed it came through, such as `suite` or `cluster`.
    pub source: String,
    /// Who heard it.
    pub reporter: String,
    pub call: Callsign,
    pub freq_hz: u64,
    pub mode: Option<Mode>,
    pub comment: String,
    pub first_ms: i64,
    pub last_ms: i64,
}

/// Something another app says has happened, such as a file that arrived. It
/// is never a contact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    /// The app's own name for it. A later report with the same one replaces
    /// the earlier.
    pub event_id: String,
    /// The app that says so.
    pub reporter: String,
    /// A short word, such as `transfer`.
    pub kind: String,
    /// How it stands, such as `started` or `verified`.
    pub state: String,
    /// The other station, when there is one.
    pub call: Option<Callsign>,
    pub freq_hz: Option<u64>,
    pub mode: Option<Mode>,
    pub comment: String,
    pub first_ms: i64,
    pub last_ms: i64,
}

impl Heard {
    pub fn band(&self) -> Option<Band> {
        Band::from_hz(self.freq_hz)
    }
}
