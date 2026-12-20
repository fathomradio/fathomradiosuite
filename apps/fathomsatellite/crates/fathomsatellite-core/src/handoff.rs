//! Logger handoff for reviewed satellite contacts.
//!
//! A handoff is a log record only. It carries the frequency pair the operator
//! reviewed for the log and never a radio request, so replaying or retrying
//! it cannot tune, key or point anything.

use sha2::{Digest, Sha256};

/// A satellite contact the operator has not reviewed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactDraft {
    /// Start of the contact in UTC Unix seconds.
    pub utc: i64,
    pub satellite: String,
    pub catalog_id: u64,
    pub mode: String,
    /// Logged uplink and downlink in Hz, as the operator reviewed them.
    pub uplink_hz: u64,
    pub downlink_hz: u64,
    pub station: String,
    pub station_grid: String,
    pub partner: String,
    pub partner_grid: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffError {
    MissingField(&'static str),
    InvalidCall(&'static str),
    InvalidGrid(&'static str),
    /// The same contact ID was offered again with different content.
    Conflict(String),
    UnknownId(String),
}

impl std::fmt::Display for HandoffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingField(n) => write!(f, "{n} is required"),
            Self::InvalidCall(n) => write!(f, "{n} is not a callsign"),
            Self::InvalidGrid(n) => write!(f, "{n} is not a 4 or 6 character Maidenhead grid"),
            Self::Conflict(id) => write!(f, "contact {id} was already offered with other content"),
            Self::UnknownId(id) => write!(f, "no pending contact {id}"),
        }
    }
}

impl std::error::Error for HandoffError {}

/// A reviewed contact ready for Logger, with a stable ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactHandoff {
    id: String,
    contact: ContactDraft,
}

impl ContactDraft {
    /// Mark the draft reviewed after checking every field Logger needs.
    pub fn review(mut self) -> Result<ContactHandoff, HandoffError> {
        self.satellite = self.satellite.trim().to_string();
        self.mode = self.mode.trim().to_ascii_uppercase();
        if self.satellite.is_empty() {
            return Err(HandoffError::MissingField("satellite"));
        }
        if self.mode.is_empty() {
            return Err(HandoffError::MissingField("mode"));
        }
        if self.uplink_hz == 0 || self.downlink_hz == 0 {
            return Err(HandoffError::MissingField("frequency pair"));
        }
        for (name, call) in [
            ("station", &mut self.station),
            ("partner", &mut self.partner),
        ] {
            *call = call.trim().to_ascii_uppercase();
            if !is_call(call) {
                return Err(HandoffError::InvalidCall(name));
            }
        }
        for (name, grid) in [
            ("station grid", &mut self.station_grid),
            ("partner grid", &mut self.partner_grid),
        ] {
            *grid = normalize_grid(grid).ok_or(HandoffError::InvalidGrid(name))?;
        }
        let id = contact_id(&self);
        Ok(ContactHandoff { id, contact: self })
    }
}

impl ContactHandoff {
    /// Stable ID derived from UTC, satellite, mode, frequency pair, calls and grids.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn contact(&self) -> &ContactDraft {
        &self.contact
    }
}

fn is_call(call: &str) -> bool {
    (3..=16).contains(&call.len())
        && call.bytes().any(|b| b.is_ascii_digit())
        && call
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'/')
}

fn normalize_grid(grid: &str) -> Option<String> {
    let g = grid.trim().as_bytes();
    if g.len() != 4 && g.len() != 6 {
        return None;
    }
    let field = |b: u8| (b'A'..=b'R').contains(&b.to_ascii_uppercase());
    let sub = |b: u8| (b'a'..=b'x').contains(&b.to_ascii_lowercase());
    let ok = field(g[0])
        && field(g[1])
        && g[2].is_ascii_digit()
        && g[3].is_ascii_digit()
        && (g.len() == 4 || (sub(g[4]) && sub(g[5])));
    ok.then(|| {
        let mut out = String::from_utf8_lossy(&g[..4]).to_ascii_uppercase();
        out.push_str(&String::from_utf8_lossy(&g[4..]).to_ascii_lowercase());
        out
    })
}

fn contact_id(c: &ContactDraft) -> String {
    let canonical = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        c.utc,
        c.catalog_id,
        c.satellite,
        c.mode,
        c.uplink_hz,
        c.downlink_hz,
        c.station,
        c.station_grid,
        c.partner,
        c.partner_grid
    );
    let digest = Sha256::digest(canonical.as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Reviewed contacts waiting for Logger to acknowledge them.
#[derive(Debug, Default)]
pub struct HandoffQueue {
    pending: Vec<ContactHandoff>,
}

impl HandoffQueue {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue a reviewed contact. Offering the same contact again is a no-op
    /// that returns `false`.
    pub fn offer(&mut self, handoff: ContactHandoff) -> Result<bool, HandoffError> {
        match self.pending.iter().find(|p| p.id == handoff.id) {
            Some(p) if *p == handoff => Ok(false),
            Some(_) => Err(HandoffError::Conflict(handoff.id)),
            None => {
                self.pending.push(handoff);
                Ok(true)
            }
        }
    }

    /// Contacts to send, oldest first. Resend them all after a reconnect;
    /// Logger matches on the stable ID.
    pub fn pending(&self) -> &[ContactHandoff] {
        &self.pending
    }

    /// Drop a contact once Logger has stored it.
    pub fn acknowledge(&mut self, id: &str) -> Result<ContactHandoff, HandoffError> {
        let at = self
            .pending
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| HandoffError::UnknownId(id.to_string()))?;
        Ok(self.pending.remove(at))
    }
}
