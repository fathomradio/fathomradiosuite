// SPDX-License-Identifier: GPL-2.0-or-later

//! Who has borrowed the receiver and the rotator, and until when.
//!
//! One request at a time waits for the operator. One lease at a time lasts.
//! This keeps the rules; the server loop moves the equipment.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fathom_ipc::{RotatorLimits, TrackingReport, TrackingRequest, TrackingStep, UplinkStep};

/// How long a request waits for the operator.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
const QUIET: Duration = Duration::from_millis(TrackingStep::QUIET_MS);

/// What the threads that move equipment check right before they do.
#[derive(Default)]
pub(crate) struct Gate {
    /// The lease in force. Zero is none.
    lease: AtomicU64,
    /// The pointing request that the operator lets the rotator turn for.
    turn: AtomicU64,
    /// The transmitter is keyed, or is about to be.
    keyed: AtomicBool,
    /// An app holds the transmitter or a lease.
    busy: AtomicBool,
    /// How often the meter is read, in milliseconds. Zero is not at all.
    looks: AtomicU64,
}

impl Gate {
    /// Whether this lease, or this turn, is still in force.
    pub(crate) fn lent_to(&self, lease: u64) -> bool {
        lease != 0
            && [&self.lease, &self.turn]
                .iter()
                .any(|n| n.load(Ordering::SeqCst) == lease)
    }

    /// The tracking lease in force. Zero is none.
    pub(crate) fn lease(&self) -> u64 {
        self.lease.load(Ordering::SeqCst)
    }

    /// Whether this lease may tune now.
    pub(crate) fn may_tune(&self, lease: u64) -> bool {
        self.lent_to(lease) && !self.keyed.load(Ordering::SeqCst)
    }

    /// Whether the radio's other dial has to wait.
    pub(crate) fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst) || self.is_keyed() || self.lease() != 0
    }

    pub(crate) fn set_busy(&self, busy: bool) {
        self.busy.store(busy, Ordering::SeqCst);
    }

    pub(crate) fn looks(&self) -> u64 {
        self.looks.load(Ordering::SeqCst)
    }

    pub(crate) fn set_looks(&self, every_ms: u64) {
        self.looks.store(every_ms, Ordering::SeqCst);
    }

    pub(crate) fn is_keyed(&self) -> bool {
        self.keyed.load(Ordering::SeqCst)
    }

    pub(crate) fn set_keyed(&self, keyed: bool) {
        self.keyed.store(keyed, Ordering::SeqCst);
    }
}

/// A click on the panel. Each names the request it was about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Answer {
    Allow,
    Refuse,
    Stop,
}

/// The one request or lease.
pub(crate) struct Loan {
    /// The connection that asked.
    pub(crate) from: u64,
    pub(crate) request: TrackingRequest,
    pub(crate) lease: u64,
    pub(crate) granted: bool,
    until: Instant,
    heard: Instant,
    /// The receiver has been moved into the range at least once.
    pub(crate) tuned: bool,
    /// A tuning step is still on its way to the radio.
    pub(crate) tuning: bool,
}

#[derive(Default)]
pub(crate) struct Tracking {
    last: u64,
    loan: Option<Loan>,
    pub(crate) gate: Arc<Gate>,
}

impl Tracking {
    pub(crate) fn loan(&self) -> Option<&Loan> {
        self.loan.as_ref()
    }

    pub(crate) fn loan_mut(&mut self) -> Option<&mut Loan> {
        self.loan.as_mut()
    }

    /// Put a request before the operator.
    pub(crate) fn ask(&mut self, from: u64, request: TrackingRequest, now: Instant) {
        self.last += 1;
        self.loan = Some(Loan {
            from,
            request,
            lease: self.last,
            granted: false,
            until: now + ANSWER_WITHIN,
            heard: now,
            tuned: false,
            tuning: false,
        });
    }

    /// A number for a pointing request, from the same row as the leases.
    pub(crate) fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// Let the rotator turn for the pointing request `number`. Zero is none.
    pub(crate) fn turn_for(&self, number: u64) {
        self.gate.turn.store(number, Ordering::SeqCst);
    }

    /// The operator allowed the waiting request.
    pub(crate) fn grant(&mut self, now: Instant) {
        if let Some(loan) = &mut self.loan {
            loan.granted = true;
            loan.heard = now;
            loan.until = now + Duration::from_millis(loan.request.hold_ms);
            self.gate.lease.store(loan.lease, Ordering::SeqCst);
        }
    }

    /// End it. From here on no thread moves anything for it.
    pub(crate) fn end(&mut self) -> Option<Loan> {
        self.gate.lease.store(0, Ordering::SeqCst);
        self.loan.take()
    }

    /// Why time has ended it, if it has.
    pub(crate) fn over(&self, now: Instant) -> Option<&'static str> {
        let loan = self.loan.as_ref()?;
        match loan.granted {
            false if now >= loan.until => Some("nobody answered at the station"),
            true if now >= loan.until => Some("the time is up"),
            true if now.saturating_duration_since(loan.heard) > QUIET => {
                Some("the app has gone quiet")
            }
            _ => None,
        }
    }

    /// Take a step from a connection. `Err` ends the lease. `Ok(false)` is a
    /// step for a lease that is not this connection's, or is over.
    pub(crate) fn step(
        &mut self,
        from: u64,
        step: &TrackingStep,
        limits: Option<RotatorLimits>,
        now: Instant,
    ) -> Result<bool, &'static str> {
        let Some(loan) = self
            .loan
            .as_mut()
            .filter(|l| l.granted && l.from == from && l.lease == step.lease)
        else {
            return Ok(false);
        };
        loan.heard = now;
        if let Some(dial) = &step.dial {
            if !loan.request.receive.is_some_and(|b| b.contains(dial.to_hz)) {
                return Err("the app asked for a frequency outside the range that was allowed");
            }
        }
        if let Some(up) = &step.uplink {
            if !loan.request.uplink.is_some_and(|b| b.contains(up.to_hz)) {
                return Err("the app asked for an uplink outside the range that was allowed");
            }
            let (low, high) = UplinkStep::TONES;
            if up.tone_dhz.is_some_and(|t| !(low..=high).contains(&t)) {
                return Err("the app asked for a tone that is not a CTCSS tone");
            }
        }
        if let Some(point) = &step.point {
            if !loan.request.rotator || !limits.is_some_and(|l| l.contains(point)) {
                return Err("the app asked the rotator to go past its limits");
            }
        }
        Ok(true)
    }

    pub(crate) fn report(&self, now: Instant) -> Option<TrackingReport> {
        self.loan.as_ref().map(|loan| TrackingReport {
            client: loan.request.client.clone(),
            target: loan.request.target.clone(),
            lease: loan.lease,
            granted: loan.granted,
            left_ms: u64::try_from(loan.until.saturating_duration_since(now).as_millis())
                .unwrap_or(u64::MAX),
            receive: loan.request.receive,
            rotator: loan.request.rotator,
            uplink: loan.request.uplink,
        })
    }
}
