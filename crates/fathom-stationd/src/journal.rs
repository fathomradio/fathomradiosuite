// SPDX-License-Identifier: MIT

//! What changed at the station lately, for the operator to look back on.
//!
//! It compares one report with the next, twice a second. Nothing in the
//! station waits for it, and it is not kept when the station stops.

use std::collections::VecDeque;
use std::time::Instant;

use fathom_ipc::{EventKind, StationEvent, StationReport, SuitePeer};

/// Changes that are kept.
const KEEP: usize = 100;

#[derive(Default)]
pub(crate) struct Journal {
    last: Option<StationReport>,
    /// Newest first.
    events: VecDeque<(Instant, StationEvent)>,
}

impl Journal {
    /// The changes, newest first.
    pub(crate) fn newest(&self, now: Instant) -> Vec<StationEvent> {
        self.events
            .iter()
            .map(|(at, event)| StationEvent {
                ago_ms: u64::try_from(now.saturating_duration_since(*at).as_millis())
                    .unwrap_or(u64::MAX),
                ..event.clone()
            })
            .collect()
    }

    /// Note what `now` has and the report before had not.
    pub(crate) fn watch(&mut self, report: &StationReport, now: Instant) {
        let old = self.last.replace(StationReport {
            events: Vec::new(),
            ..report.clone()
        });
        let Some(old) = old else {
            // At the start only what is wrong is worth a line.
            if report.audio_fault.is_some() {
                self.note(now, EventKind::AudioFault, None, "");
            }
            return;
        };
        for (old, new, came) in [(&old, report, true), (report, &old, false)] {
            for client in &new.clients {
                // An app opens one more connection to transmit. That is no news.
                if !old.clients.iter().any(|c| c.peer == client.peer)
                    && new.clients.iter().find(|c| c.peer == client.peer) == Some(client)
                {
                    let kind = if came {
                        EventKind::AppJoined
                    } else {
                        EventKind::AppLeft
                    };
                    self.note(now, kind, Some(client.peer), "");
                }
            }
            for decoder in &new.decoders {
                if !old.decoders.iter().any(|d| d.program == decoder.program) {
                    let kind = if came {
                        EventKind::DecoderFound
                    } else {
                        EventKind::DecoderGone
                    };
                    self.note(now, kind, None, &decoder.program);
                }
            }
        }
        if old.cat.answering != report.cat.answering {
            let kind = if report.cat.answering {
                EventKind::RadioBack
            } else {
                EventKind::RadioLost
            };
            self.note(now, kind, None, "");
        }
        let held = |r: &StationReport| r.lease.as_ref().map(|l| (l.client.clone(), l.lease));
        if held(&old) != held(report) {
            for (report, kind) in [
                (&old, EventKind::TransmitEnded),
                (report, EventKind::TransmitBegan),
            ] {
                if let Some(lease) = &report.lease {
                    self.note(now, kind, peer_of(report, &lease.client), "");
                }
            }
        }
        if report.watchdog_trips > old.watchdog_trips {
            self.note(now, EventKind::Watchdog, None, "");
        }
        for (was, is, on, off) in [
            (
                old.tx_stopped,
                report.tx_stopped,
                EventKind::TransmitStopped,
                EventKind::TransmitAllowed,
            ),
            (
                stale(&old),
                stale(report),
                EventKind::ClockLost,
                EventKind::ClockBack,
            ),
        ] {
            if was != is {
                self.note(now, if is { on } else { off }, None, "");
            }
        }
        if report.audio_fault.is_some() && old.audio_fault != report.audio_fault {
            self.note(now, EventKind::AudioFault, None, "");
        }
        for copy in report.forwards.iter().filter(|f| f.problem.is_some()) {
            if old
                .forwards
                .iter()
                .any(|f| f.name == copy.name && f.problem.is_none())
            {
                self.note(now, EventKind::CopiesFailed, None, &copy.name);
            }
        }
        let follows = |r: &StationReport| {
            let t = r.tracking.as_ref().filter(|t| t.granted)?;
            Some((t.lease, peer_of(r, &t.client)))
        };
        let (was, is) = (follows(&old), follows(report));
        if was.map(|w| w.0) != is.map(|i| i.0) {
            if let Some((_, peer)) = was {
                self.note(now, EventKind::TrackingEnded, peer, "");
            }
            if let Some((_, peer)) = is {
                self.note(now, EventKind::TrackingBegan, peer, "");
            }
        }
        let turns = |r: &StationReport| r.pointing.as_ref().is_some_and(|p| p.turning);
        if turns(&old) != turns(report) {
            let kind = if turns(report) {
                EventKind::AntennaTurns
            } else {
                EventKind::AntennaStopped
            };
            self.note(now, kind, None, "");
        }
    }

    pub(crate) fn note(
        &mut self,
        at: Instant,
        kind: EventKind,
        peer: Option<SuitePeer>,
        name: &str,
    ) {
        self.events.truncate(KEEP - 1);
        self.events.push_front((
            at,
            StationEvent {
                kind,
                ago_ms: 0,
                peer,
                name: name.to_string(),
            },
        ));
    }
}

fn stale(report: &StationReport) -> bool {
    report.clock.as_ref().is_some_and(|c| c.stale)
}

fn peer_of(report: &StationReport, client: &str) -> Option<SuitePeer> {
    let known = report.clients.iter().find(|c| c.client == client);
    known.map(|c| c.peer)
}
