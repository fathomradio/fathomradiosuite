//! What this window saw happen, for **Activity**: where the radio stayed, the
//! messages to and from the operator, and equipment that went away or came
//! back. The rows never refer to a contact and are kept only when the operator
//! asks, like the reports of other apps.

use std::collections::VecDeque;

use fathomlogger_core::{Callsign, Happened, Mode};
use fathomlogger_ipc::{DecodeNotice, DecoderState, EventKind, StationEvent, SuiteEvent};

/// Who says so, in the list.
const REPORTER: &str = "fathomlogger";

/// The dial has to stay this long. What is passed over is not a place.
const SETTLED_MS: i64 = 10_000;

/// A stay is written again this often, so that little is lost with the app.
const AGAIN_MS: i64 = 60_000;

/// The station tells how long ago something was. The same event told twice
/// differs by less than this.
const SAME_MS: i64 = 2_000;

/// Station events remembered, so that each is noted once.
const REMEMBERED: usize = 100;

/// How far the dial may move within one stay: a little tuning, or on VHF and
/// above also the drift of a satellite.
fn slack(freq_hz: u64) -> u64 {
    if freq_hz < 30_000_000 {
        1_000
    } else {
        10_000
    }
}

struct Stay {
    freq_hz: u64,
    mode: String,
    since: i64,
    /// When it was last written, and none before it settled.
    kept: Option<i64>,
}

#[derive(Default)]
pub struct Diary {
    stay: Option<Stay>,
    /// Events before this are not from this run.
    from: i64,
    seen: VecDeque<(EventKind, String, i64)>,
    /// The station answered at least once, and does not now.
    lost: bool,
    connected: bool,
    /// The decoder programs that transmit now.
    sending: Vec<String>,
    /// The voice message that is sent now.
    voice: String,
}

fn row(kind: &str, id: String, at: i64, comment: impl Into<String>) -> Happened {
    Happened {
        event_id: id,
        reporter: REPORTER.into(),
        kind: kind.into(),
        state: String::new(),
        call: None,
        freq_hz: None,
        mode: None,
        comment: comment.into(),
        first_ms: at,
        last_ms: at,
    }
}

/// What an event of the station says about the equipment, or none when it is
/// about something else. Each transmission is not worth a row of its own.
fn equipment(event: &StationEvent) -> Option<&'static str> {
    Some(match event.kind {
        EventKind::RadioLost => "The radio stopped answering",
        EventKind::RadioBack => "The radio answers",
        EventKind::Watchdog => "The time limit ended a transmission",
        EventKind::TransmitStopped => "Transmitting was stopped at the station",
        EventKind::TransmitAllowed => "Transmitting was allowed again at the station",
        EventKind::AudioFault => "The station's audio failed",
        EventKind::ClockLost => "The clock reference was lost",
        EventKind::ClockBack => "The clock reference is back",
        EventKind::RadioInTheWay => "Another radio kept this one from transmitting",
        EventKind::TrackingBegan => "An app began to follow a satellite",
        EventKind::TrackingEnded => "Following a satellite ended",
        EventKind::AntennaTurns => "The antenna began to turn",
        EventKind::AntennaStopped => "The antenna stopped",
        _ => return None,
    })
}

impl Diary {
    /// Begin at `now_ms`, when the operator turns it on.
    pub fn new(now_ms: i64) -> Self {
        Self {
            from: now_ms,
            ..Self::default()
        }
    }

    /// The station answered or went away.
    pub fn connected(&mut self, on: bool, now_ms: i64) -> Vec<Happened> {
        if on == self.connected {
            return Vec::new();
        }
        self.connected = on;
        let mut rows: Vec<Happened> = self.leave(now_ms).into_iter().collect();
        self.sending.clear();
        self.voice.clear();
        let said = match (on, self.lost) {
            (false, _) => "The station went away",
            (true, true) => "The station is back",
            // The first time is only the start of the app.
            (true, false) => return rows,
        };
        self.lost = !on;
        rows.push(row("equipment", format!("station-{now_ms}"), now_ms, said));
        rows
    }

    /// Write the stay that lasted long enough, now and then while it lasts.
    pub fn tick(&mut self, now_ms: i64) -> Option<Happened> {
        let stay = self.stay.as_mut()?;
        let due = match stay.kept {
            None => now_ms - stay.since >= SETTLED_MS,
            Some(kept) => now_ms - kept >= AGAIN_MS,
        };
        due.then(|| {
            stay.kept = Some(now_ms);
            stay.row(now_ms)
        })
    }

    /// The end of the stay, when it was one.
    fn leave(&mut self, now_ms: i64) -> Option<Happened> {
        let stay = self.stay.take()?;
        (stay.kept.is_some() || now_ms - stay.since >= SETTLED_MS).then(|| stay.row(now_ms))
    }

    /// Where the radio is now, or none without one. Returns the stay that ended.
    pub fn dial(&mut self, dial: Option<(u64, &str)>, now_ms: i64) -> Option<Happened> {
        let same = |stay: &Stay| {
            dial.is_some_and(|(hz, mode)| {
                stay.freq_hz.abs_diff(hz) <= slack(hz) && stay.mode == mode
            })
        };
        if self.stay.as_ref().is_some_and(same) {
            return None;
        }
        let left = self.leave(now_ms);
        self.stay = dial.map(|(freq_hz, mode)| Stay {
            freq_hz,
            mode: mode.into(),
            since: now_ms,
            kept: None,
        });
        left
    }

    /// What one event of the station or an app adds.
    pub fn apply(&mut self, event: &SuiteEvent, now_ms: i64) -> Vec<Happened> {
        let one = |row: Option<Happened>| row.into_iter().collect();
        match event {
            SuiteEvent::RigState { snapshot: s } => {
                let open = s.radio != "none" && s.freq_hz > 0;
                one(self.dial(open.then_some((s.freq_hz, s.mode.as_str())), now_ms))
            }
            SuiteEvent::Diagnostics { report } => {
                let mut rows = Vec::new();
                for event in &report.events {
                    let at = now_ms - i64::try_from(event.ago_ms).unwrap_or(i64::MAX);
                    let Some(said) = equipment(event).filter(|_| at >= self.from) else {
                        continue;
                    };
                    if self.seen.iter().any(|(kind, name, then)| {
                        *kind == event.kind && *name == event.name && (then - at).abs() < SAME_MS
                    }) {
                        continue;
                    }
                    self.seen.push_back((event.kind, event.name.clone(), at));
                    if self.seen.len() > REMEMBERED {
                        self.seen.pop_front();
                    }
                    let id = format!("{:?}-{at}", event.kind).to_lowercase();
                    rows.push(row("equipment", id, at, said));
                }
                rows
            }
            SuiteEvent::DecoderState { state } => one(self.sent(state, now_ms)),
            SuiteEvent::VoiceState { state } => {
                let began = !state.sending.is_empty() && state.sending != self.voice;
                self.voice.clone_from(&state.sending);
                one(began.then(|| {
                    let (freq_hz, mode) = self.place();
                    Happened {
                        freq_hz,
                        mode,
                        ..row(
                            "message",
                            format!("voice-{now_ms}"),
                            now_ms,
                            format!("Sent by voice: {}", state.sending),
                        )
                    }
                }))
            }
            _ => Vec::new(),
        }
    }

    fn place(&self) -> (Option<u64>, Option<Mode>) {
        self.stay
            .as_ref()
            .map_or((None, None), |s| (Some(s.freq_hz), s.mode()))
    }

    /// A decoder program began to transmit a message.
    fn sent(&mut self, state: &DecoderState, now_ms: i64) -> Option<Happened> {
        let was = self.sending.iter().position(|p| *p == state.program);
        let now = state.transmitting && !state.closed;
        match (was, now) {
            (Some(at), false) => {
                self.sending.remove(at);
                None
            }
            (None, true) => {
                self.sending.push(state.program.clone());
                let text = state.tx_message.trim();
                (!text.is_empty()).then(|| Happened {
                    reporter: state.program.clone(),
                    call: Callsign::parse(state.dx_call.trim_matches(['<', '>'])).ok(),
                    freq_hz: Some(state.dial_hz).filter(|hz| *hz > 0),
                    mode: some_mode(&state.mode),
                    ..row(
                        "message",
                        format!("sent-{now_ms}"),
                        now_ms,
                        format!("Sent: {text}"),
                    )
                })
            }
            _ => None,
        }
    }

    /// A message that calls the operator, `mine` being the calls used here.
    pub fn called(decode: &DecodeNotice, mine: &[&str]) -> Option<Happened> {
        let to = decode.to.trim_matches(['<', '>']);
        let ours = !to.is_empty() && mine.iter().any(|call| call.eq_ignore_ascii_case(to));
        if !ours || decode.playback || decode.repeated || decode.message.len() > 200 {
            return None;
        }
        Some(Happened {
            reporter: decode.program.clone(),
            call: Callsign::parse(decode.call.trim_matches(['<', '>'])).ok(),
            freq_hz: Some(decode.freq_hz).filter(|hz| *hz > 0),
            mode: some_mode(&decode.mode),
            ..row(
                "message",
                format!("heard-{}", decode.event_id),
                decode.utc_ms,
                format!(
                    "Heard: {}{}",
                    decode.message.trim(),
                    if decode.doubtful {
                        " (not certain)"
                    } else {
                        ""
                    }
                ),
            )
        })
    }
}

fn some_mode(mode: &str) -> Option<Mode> {
    let mode = mode.trim();
    (!mode.is_empty()).then(|| Mode::parse(mode))
}

impl Stay {
    fn mode(&self) -> Option<Mode> {
        some_mode(&self.mode)
    }

    fn row(&self, now_ms: i64) -> Happened {
        Happened {
            freq_hz: Some(self.freq_hz),
            mode: self.mode(),
            last_ms: now_ms.max(self.since),
            ..row(
                "frequency",
                format!("dial-{}", self.since),
                self.since,
                "The radio stayed here",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_ipc::{RigSnapshot, StationReport};

    const T: i64 = 1_797_551_700_000;

    fn rig(freq_hz: u64, mode: &str) -> SuiteEvent {
        SuiteEvent::RigState {
            snapshot: RigSnapshot {
                freq_hz,
                mode: mode.into(),
                radio: "sim".into(),
                ..RigSnapshot::default()
            },
        }
    }

    #[test]
    fn a_place_is_noted_when_the_radio_stays_and_not_when_it_passes() {
        let mut diary = Diary::new(T);
        assert!(diary.apply(&rig(14_025_000, "CW"), T).is_empty());
        assert_eq!(diary.tick(T + 9_000), None);
        let first = diary.tick(T + 10_000).unwrap();
        assert_eq!(
            (first.first_ms, first.last_ms, first.freq_hz),
            (T, T + 10_000, Some(14_025_000))
        );
        assert_eq!(diary.tick(T + 11_000), None);
        // A little tuning is the same place, under the same name.
        assert!(diary.apply(&rig(14_025_700, "CW"), T + 20_000).is_empty());
        let again = diary.tick(T + 70_000).unwrap();
        assert_eq!((&again.event_id, again.first_ms), (&first.event_id, T));
        // Turning the knob ends it. What is passed over is not noted.
        let left = diary.apply(&rig(14_030_000, "CW"), T + 80_000);
        assert_eq!(left[0].last_ms, T + 80_000);
        assert!(diary.apply(&rig(14_040_000, "CW"), T + 81_000).is_empty());
        assert!(diary.apply(&rig(14_050_000, "CW"), T + 82_000).is_empty());
        // So does another mode, and a radio that is gone.
        assert_eq!(diary.apply(&rig(14_050_000, "USB"), T + 95_000).len(), 1);
        let gone = SuiteEvent::RigState {
            snapshot: RigSnapshot::default(),
        };
        assert_eq!(diary.apply(&gone, T + 120_000).len(), 1);
        assert_eq!(diary.tick(T + 200_000), None);
    }

    #[test]
    fn an_equipment_event_told_again_is_one_row() {
        let mut diary = Diary::new(T);
        let told = |events: &[(EventKind, u64)]| SuiteEvent::Diagnostics {
            report: Box::new(StationReport {
                interlocks: Vec::new(),
                events: events
                    .iter()
                    .map(|(kind, ago_ms)| StationEvent {
                        kind: *kind,
                        ago_ms: *ago_ms,
                        ..StationEvent::default()
                    })
                    .collect(),
                ..crate::bus::empty_report()
            }),
        };
        // One from before this run, and one of an app, are not equipment news.
        let report = told(&[
            (EventKind::RadioLost, 1_000),
            (EventKind::AppJoined, 500),
            (EventKind::RadioBack, 60_000),
        ]);
        let rows = diary.apply(&report, T + 5_000);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].comment, "The radio stopped answering");
        assert_eq!(rows[0].last_ms, T + 4_000);
        let later = told(&[(EventKind::RadioBack, 200), (EventKind::RadioLost, 6_040)]);
        let rows = diary.apply(&later, T + 10_000);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].comment, "The radio answers");
        assert!(diary.apply(&later, T + 10_020).is_empty());
    }

    #[test]
    fn the_station_going_away_is_noted_and_its_first_answer_is_not() {
        let mut diary = Diary::new(T);
        assert!(diary.connected(false, T).is_empty());
        assert!(diary.connected(true, T).is_empty());
        diary.apply(&rig(7_030_000, "CW"), T);
        let rows = diary.connected(false, T + 60_000);
        let said: Vec<_> = rows.iter().map(|r| r.kind.as_str()).collect();
        assert_eq!(said, ["frequency", "equipment"]);
        assert!(diary.connected(false, T + 61_000).is_empty());
        let back = diary.connected(true, T + 62_000);
        assert_eq!(back[0].comment, "The station is back");
    }

    #[test]
    fn messages_to_and_from_the_operator_are_noted_once() {
        let mut diary = Diary::new(T);
        let state = |transmitting, message: &str| SuiteEvent::DecoderState {
            state: DecoderState {
                program: "decoder".into(),
                dial_hz: 14_074_000,
                mode: "FT8".into(),
                my_call: "N0CALL".into(),
                dx_call: "K1ABC".into(),
                transmitting,
                tx_message: message.into(),
                ..DecoderState::default()
            },
        };
        assert!(diary.apply(&state(false, "K1ABC N0CALL -12"), T).is_empty());
        let sent = diary.apply(&state(true, "K1ABC N0CALL -12"), T);
        assert_eq!(sent[0].comment, "Sent: K1ABC N0CALL -12");
        assert_eq!(sent[0].call.as_ref().unwrap().as_str(), "K1ABC");
        assert!(diary.apply(&state(true, "K1ABC N0CALL -12"), T).is_empty());

        let mut heard = DecodeNotice {
            event_id: "7".into(),
            utc_ms: T,
            program: "decoder".into(),
            message: "N0CALL K1ABC R-09".into(),
            mode: "FT8".into(),
            freq_hz: 14_075_500,
            call: "K1ABC".into(),
            to: "N0CALL".into(),
            ..DecodeNotice::default()
        };
        let row = Diary::called(&heard, &["N0CALL"]).unwrap();
        assert_eq!(row.comment, "Heard: N0CALL K1ABC R-09");
        assert_eq!(row.mode, Some(Mode::parse("FT8")));
        // To someone else, to nobody, or from a recording.
        assert_eq!(Diary::called(&heard, &["K1ABD"]), None);
        assert_eq!(Diary::called(&heard, &[""]), None);
        heard.playback = true;
        assert_eq!(Diary::called(&heard, &["N0CALL"]), None);
    }
}
