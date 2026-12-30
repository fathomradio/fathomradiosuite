// SPDX-License-Identifier: GPL-2.0-or-later

//! One transmit lease at a time.
//!
//! A second client waits until the station has processed release or expiry.
//! The same client may refresh the deadline and keeps the same lease number.
//! Disconnect and expiry clear the holder. This type does not touch a radio.

use std::time::{Duration, Instant};

/// A granted lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Lease number.
    pub id: u64,
    /// Hold after the cap, in milliseconds.
    pub hold_ms: u64,
}

/// Why a key was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// Nobody holds a lease.
    None,
    /// The deadline has passed.
    Expired,
    /// `holder` still has it.
    Busy(String),
}

/// The single PTT lease.
#[derive(Debug)]
pub struct Arbiter {
    holder: Option<Hold>,
    next: u64,
    max_hold: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Hold {
    client: String,
    id: u64,
    deadline: Instant,
}

impl Arbiter {
    /// Leases last at most `max_hold`.
    #[must_use]
    pub fn new(max_hold: Duration) -> Self {
        Self {
            holder: None,
            next: 0,
            max_hold: if max_hold.is_zero() {
                Duration::from_secs(120)
            } else {
                max_hold
            },
        }
    }

    /// Grant or refresh `client`.
    ///
    /// `hold` of zero uses the maximum. A longer request is cut to the maximum.
    ///
    /// # Errors
    ///
    /// The string is the client that already holds the lease.
    pub fn request(&mut self, client: &str, now: Instant, hold: Duration) -> Result<Grant, String> {
        let hold = clamp(hold, self.max_hold);
        if let Some(current) = &mut self.holder {
            if current.client == client && current.deadline > now {
                current.deadline = now + hold;
                return Ok(Grant {
                    id: current.id,
                    hold_ms: millis(hold),
                });
            }
            // The station loop must unkey and publish expiry before a new grant.
            return Err(current.client.clone());
        }
        self.next = self.next.saturating_add(1);
        let id = self.next;
        self.holder = Some(Hold {
            client: client.to_string(),
            id,
            deadline: now + hold,
        });
        Ok(Grant {
            id,
            hold_ms: millis(hold),
        })
    }

    /// Whether `client` may key `id` at `now`.
    ///
    /// # Errors
    ///
    /// The lease is missing, expired, or held by someone else.
    pub fn authorize(&self, client: &str, id: u64, now: Instant) -> Result<(), AuthError> {
        match &self.holder {
            Some(hold) if hold.deadline <= now => Err(AuthError::Expired),
            Some(hold) if hold.client == client && hold.id == id => Ok(()),
            Some(hold) => Err(AuthError::Busy(hold.client.clone())),
            None => Err(AuthError::None),
        }
    }

    /// Drop the lease when the client and the number match.
    pub fn release(&mut self, client: &str, id: u64) -> Option<(String, u64)> {
        if self
            .holder
            .as_ref()
            .is_some_and(|hold| hold.client == client && hold.id == id)
        {
            self.holder.take().map(|hold| (hold.client, hold.id))
        } else {
            None
        }
    }

    /// Drop the lease when its deadline has passed.
    pub fn expire(&mut self, now: Instant) -> Option<(String, u64)> {
        if self
            .holder
            .as_ref()
            .is_some_and(|hold| hold.deadline <= now)
        {
            self.holder.take().map(|hold| (hold.client, hold.id))
        } else {
            None
        }
    }

    /// Drop the lease unconditionally.
    pub fn take(&mut self) -> Option<(String, u64)> {
        self.holder.take().map(|hold| (hold.client, hold.id))
    }

    pub(crate) fn current_id(&self) -> Option<u64> {
        self.holder.as_ref().map(|hold| hold.id)
    }

    /// Who holds it, when someone does.
    #[must_use]
    pub fn holder(&self) -> Option<&str> {
        self.holder.as_ref().map(|hold| hold.client.as_str())
    }
}

fn clamp(hold: Duration, max: Duration) -> Duration {
    let hold = if hold.is_zero() { max } else { hold.min(max) };
    if hold.is_zero() {
        Duration::from_millis(1)
    } else {
        hold
    }
}

fn millis(hold: Duration) -> u64 {
    u64::try_from(hold.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_client_holds_the_lease() {
        let mut arbiter = Arbiter::new(Duration::from_secs(30));
        let t0 = Instant::now();
        let first = arbiter.request("cw", t0, Duration::from_secs(10)).unwrap();
        let err = arbiter
            .request("modem", t0, Duration::from_secs(10))
            .unwrap_err();
        assert_eq!(err, "cw");
        assert!(arbiter.authorize("modem", first.id, t0).is_err());
        assert!(arbiter.authorize("cw", first.id, t0).is_ok());
        let again = arbiter
            .request("cw", t0 + Duration::from_secs(1), Duration::from_secs(10))
            .unwrap();
        assert_eq!(again.id, first.id);
        assert!(arbiter.release("modem", first.id).is_none());
        assert!(arbiter.release("cw", first.id).is_some());
        arbiter
            .request("modem", t0 + Duration::from_secs(2), Duration::from_secs(5))
            .unwrap();
        assert_eq!(arbiter.holder(), Some("modem"));
    }

    #[test]
    fn expiry_and_disconnect_clear_the_holder() {
        let mut arbiter = Arbiter::new(Duration::from_secs(30));
        let t0 = Instant::now();
        arbiter
            .request("cw", t0, Duration::from_millis(20))
            .unwrap();
        let deadline = t0 + Duration::from_millis(20);
        for name in ["cw", "modem"] {
            assert!(arbiter
                .request(name, deadline, Duration::from_secs(1))
                .is_err());
        }
        let (client, id) = arbiter.expire(t0 + Duration::from_millis(21)).unwrap();
        assert_eq!((client.as_str(), id), ("cw", 1));
        assert!(arbiter.holder().is_none());
        let logger = arbiter
            .request("logger", t0, Duration::from_secs(5))
            .unwrap();
        assert!(arbiter.release("logger", logger.id).is_some());
        assert!(arbiter
            .request("digital", t0, Duration::from_secs(5))
            .is_ok());
    }
}
