// SPDX-License-Identifier: GPL-2.0-or-later

//! What changed at the station lately, for the operator to look back on.
//!
//! It compares one report with the next, twice a second. Nothing in the
//! station waits for it, and it is not kept when the station stops.

use std::collections::VecDeque;
use std::time::Instant;

use fathom_ipc::{ActivityNotice, EventKind, StationEvent, StationReport, SuitePeer};

/// Changes that are kept.
const KEEP: usize = 100;
/// How many of them may be lines of apps, so that these leave room for what
/// the station itself has to say.
const KEEP_LINES: usize = 50;

#[derive(Default)]
pub(crate) struct Journal {
    last: Option<StationReport>,
    /// Newest first.
    events: VecDeque<Entry>,
    /// Who asked for the stop that the next report shows, when it was not the
    /// operator on the panel.
    pub(crate) stopped_by: String,
}

struct Entry {
    at: Instant,
    /// The app and `event_id` of a line that an app sent.
    line: Option<String>,
    what: StationEvent,
}

impl Journal {
    /// The changes, newest first.
    pub(crate) fn newest(&self, now: Instant) -> Vec<StationEvent> {
        self.events
            .iter()
            .map(|e| StationEvent {
                ago_ms: u64::try_from(now.saturating_duration_since(e.at).as_millis())
                    .unwrap_or(u64::MAX),
                ..e.what.clone()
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
        if old.tx_stopped != report.tx_stopped {
            let by = std::mem::take(&mut self.stopped_by);
            if report.tx_stopped {
                self.note(now, EventKind::TransmitStopped, None, &by);
            } else {
                self.note(now, EventKind::TransmitAllowed, None, "");
            }
        }
        if stale(&old) != stale(report) {
            let kind = if stale(report) {
                EventKind::ClockLost
            } else {
                EventKind::ClockBack
            };
            self.note(now, kind, None, "");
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

    /// Note the line of an app. A later one with the same `event_id` takes
    /// the place of the earlier one, and the same one again is no news.
    pub(crate) fn line(&mut self, at: Instant, peer: SuitePeer, notice: &ActivityNotice) {
        let id = format!("{} {}", peer.as_str(), notice.event_id);
        let kind = match notice.state.as_str() {
            "failed" | "problem" => EventKind::ActivityFailed,
            _ => EventKind::Activity,
        };
        let there = self
            .events
            .iter()
            .position(|e| e.line.as_ref() == Some(&id));
        if there.is_some_and(|n| {
            self.events[n].what.kind == kind && self.events[n].what.name == notice.text
        }) {
            return;
        }
        let lines = self.events.iter().filter(|e| e.line.is_some()).count();
        let gone = there.or_else(|| {
            let oldest = self.events.iter().rposition(|e| e.line.is_some());
            oldest.filter(|_| lines >= KEEP_LINES)
        });
        if let Some(n) = gone {
            self.events.remove(n);
        }
        self.note(at, kind, Some(peer), &notice.text);
        self.events[0].line = Some(id);
    }

    pub(crate) fn note(
        &mut self,
        at: Instant,
        kind: EventKind,
        peer: Option<SuitePeer>,
        name: &str,
    ) {
        self.events.truncate(KEEP - 1);
        self.events.push_front(Entry {
            at,
            line: None,
            what: StationEvent {
                kind,
                ago_ms: 0,
                peer,
                name: name.to_string(),
            },
        });
    }
}

fn stale(report: &StationReport) -> bool {
    report.clock.as_ref().is_some_and(|c| c.stale)
}

fn peer_of(report: &StationReport, client: &str) -> Option<SuitePeer> {
    let known = report.clients.iter().find(|c| c.client == client);
    known.map(|c| c.peer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, state: &str, text: &str) -> ActivityNotice {
        ActivityNotice {
            event_id: id.into(),
            kind: "upload".into(),
            state: state.into(),
            text: text.into(),
            utc_ms: 1,
            source: "fathomlogger".into(),
            ..ActivityNotice::default()
        }
    }

    #[test]
    fn a_later_line_takes_the_place_of_the_earlier_one() {
        let (mut journal, now) = (Journal::default(), Instant::now());
        let logger = SuitePeer::FathomLogger;
        journal.line(now, logger, &line("a", "started", "Sending 3 contacts"));
        journal.line(now, logger, &line("b", "alert", "K1ABC is on 20 m"));
        journal.line(now, logger, &line("a", "failed", "No answer"));
        journal.line(now, logger, &line("a", "failed", "No answer"));
        // Another app can use the same ID for something of its own.
        journal.line(now, SuitePeer::FathomDigital, &line("a", "done", "Saved"));
        let seen: Vec<_> = journal
            .newest(now)
            .into_iter()
            .map(|e| (e.kind, e.name))
            .collect();
        let (good, bad) = (EventKind::Activity, EventKind::ActivityFailed);
        assert_eq!(
            seen,
            [
                (good, "Saved".to_string()),
                (bad, "No answer".into()),
                (good, "K1ABC is on 20 m".into())
            ]
        );
    }

    #[test]
    fn many_lines_leave_what_the_station_says() {
        let (mut journal, now) = (Journal::default(), Instant::now());
        journal.note(now, EventKind::RadioLost, None, "");
        for n in 0..200 {
            let id = n.to_string();
            journal.line(now, SuitePeer::FathomLogger, &line(&id, "alert", &id));
        }
        let all = journal.newest(now);
        assert_eq!(all.len(), KEEP_LINES + 1);
        assert_eq!(
            (all[0].name.as_str(), all[KEEP_LINES].kind),
            ("199", EventKind::RadioLost)
        );
    }
}
