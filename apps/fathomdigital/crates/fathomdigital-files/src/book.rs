//! The list of transfers, and what each modem event does to it.
//!
//! No sockets and no files: [`Book::event`] returns [`Step`]s for the caller.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::envelope::{self, Start, VERDICT_BYTES};

/// Wait this long for the other station's verdict once it has every byte.
const VERDICT_WAIT_MS: u64 = 90_000;
/// Finished transfers kept in the list. Received files are never dropped.
const MAX_FINISHED: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Send,
    Receive,
}

/// Where a transfer has got to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum State {
    /// The modem has it and is calling, or waits for the channel.
    Calling,
    Moving,
    /// Every byte was confirmed. The other station has not yet said that the
    /// file matched.
    Checking,
    /// The receiving station has the whole file and it matched.
    Verified,
    /// Every byte was confirmed, but nobody checked the whole.
    Unchecked,
    /// The file that arrived is not the one offered.
    Damaged,
    /// A broadcast went out. Nobody confirms one.
    Sent,
    /// Stopped with something left. `can_resume` when the modem kept it.
    Stopped {
        why: String,
        can_resume: bool,
    },
}

impl State {
    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Calling | Self::Moving | Self::Checking)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub number: u32,
    pub direction: Direction,
    /// The other station, or `*` for a broadcast sent to all.
    pub peer: String,
    pub broadcast: bool,
    pub name: String,
    pub size: Option<u64>,
    /// Bytes of the file through so far.
    pub done: u64,
    #[serde(flatten)]
    pub state: State,
    pub started_ms: u64,
    pub changed_ms: u64,
    pub snr_db: Option<f64>,
    /// Bursts sent again.
    pub retries: u64,
    /// `unsigned`, or whether a signed broadcast was genuine and by whom.
    pub signature: Option<String>,
    /// The modem's name for a session that can be resumed.
    pub session: Option<String>,
    /// A received file is in the store until the operator deletes it.
    pub held: bool,
    pub saved_to: Option<String>,
    sha256: Option<[u8; 32]>,
    header: u64,
    /// Bytes received in this session so far, offer or verdict included.
    heard: u64,
    /// The part of a verdict that has arrived.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    answer: Vec<u8>,
}

impl Entry {
    /// The other station in words.
    #[must_use]
    pub fn other(&self) -> &str {
        if self.peer == "*" {
            "all"
        } else {
            &self.peer
        }
    }

    /// The file's name, or `?` until it is known.
    #[must_use]
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            "?"
        } else {
            &self.name
        }
    }

    /// How it stands, in words.
    #[must_use]
    pub fn standing(&self) -> String {
        match (&self.state, self.direction) {
            (State::Calling, _) => "waiting".into(),
            (State::Moving, _) => "under way".into(),
            (State::Checking, _) => "all sent, waiting for the check".into(),
            (State::Verified, _) => "whole and checked".into(),
            (State::Unchecked, Direction::Send) => "delivered, not checked as a whole".into(),
            (State::Unchecked, Direction::Receive) => "received, not checked".into(),
            (State::Damaged, _) => "damaged".into(),
            (State::Sent, _) => "sent, nobody confirms a broadcast".into(),
            (State::Stopped { why, can_resume }, _) => {
                let more = if *can_resume { "; can go on" } else { "" };
                format!("stopped: {why}{more}")
            }
        }
    }
}

/// What the caller has to do after an event.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Send this to the modem.
    Ask(Value),
    /// Add bytes to the part file of a transfer.
    Append(u32, Vec<u8>),
    /// Read the whole part file back and pass it to [`Book::arrived`].
    Check(u32),
    /// Store a whole file.
    Store(u32, Vec<u8>),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Book {
    next: u32,
    pub entries: Vec<Entry>,
    /// The transfer of the session that is up.
    #[serde(skip)]
    current: Option<u32>,
    /// The other station in the session, once its connection was seen.
    #[serde(skip)]
    peer: Option<String>,
}

fn text(value: &Value, key: &str) -> String {
    let text = value[key].as_str().unwrap_or_default();
    text.chars().filter(|c| !c.is_control()).take(64).collect()
}

fn stopped(why: impl Into<String>, can_resume: bool) -> State {
    State::Stopped {
        why: why.into(),
        can_resume,
    }
}

impl Book {
    #[must_use]
    pub fn get(&self, number: u32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.number == number)
    }

    pub(crate) fn get_mut(&mut self, number: u32) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.number == number)
    }

    fn current(&mut self) -> Option<&mut Entry> {
        self.get_mut(self.current?)
    }

    /// Whether a transfer is under way.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.peer.is_some() || self.entries.iter().any(|e| e.state.is_active())
    }

    fn add(&mut self, direction: Direction, peer: &str, name: &str, now: u64) -> &mut Entry {
        self.next += 1;
        let spare = |e: &Entry| !e.state.is_active() && !e.held && e.session.is_none();
        while self.entries.iter().filter(|e| spare(e)).count() >= MAX_FINISHED {
            let oldest = self.entries.iter().position(spare).expect("counted");
            self.entries.remove(oldest);
        }
        self.entries.push(Entry {
            number: self.next,
            direction,
            peer: peer.into(),
            broadcast: false,
            name: name.into(),
            size: None,
            done: 0,
            state: State::Calling,
            started_ms: now,
            changed_ms: now,
            snr_db: None,
            retries: 0,
            signature: None,
            session: None,
            held: false,
            saved_to: None,
            sha256: None,
            header: 0,
            heard: 0,
            answer: Vec::new(),
        });
        self.entries.last_mut().expect("just added")
    }

    /// Start sending a file to one station. Returns its number and the bytes
    /// for the session.
    pub fn send(&mut self, to: &str, name: &str, data: &[u8], now: u64) -> (u32, Vec<u8>) {
        let wire = envelope::wrap(name, data);
        let entry = self.add(Direction::Send, to, &envelope::plain_name(name), now);
        entry.size = Some(data.len() as u64);
        entry.sha256 = Some(envelope::digest(data));
        entry.header = (wire.len() - data.len()) as u64;
        let number = entry.number;
        self.current = Some(number);
        (number, wire)
    }

    /// Start sending a file to every station.
    pub fn broadcast(&mut self, name: &str, data: &[u8], now: u64) -> u32 {
        let entry = self.add(Direction::Send, "*", &envelope::plain_name(name), now);
        entry.broadcast = true;
        entry.size = Some(data.len() as u64);
        entry.number
    }

    /// The modem took the request for transfer `number`.
    pub fn accepted(&mut self, number: u32, reply: &Value) {
        let session = reply["session"].as_str().map(str::to_string);
        if let Some(entry) = self.get_mut(number) {
            entry.session = session.or(entry.session.take());
        }
    }

    /// The modem refused it, or could not be reached.
    pub fn refused(&mut self, number: u32, why: &str, now: u64) {
        if let Some(entry) = self.get_mut(number) {
            let can_resume =
                matches!(entry.state, State::Stopped { .. }) && entry.session.is_some();
            entry.state = stopped(why, can_resume);
            entry.changed_ms = now;
        }
        self.current = self.current.filter(|&n| n != number);
    }

    /// The operator asked to go on with a stopped transfer.
    pub fn resuming(&mut self, number: u32, now: u64) {
        if let Some(entry) = self.get_mut(number) {
            entry.state = State::Calling;
            entry.changed_ms = now;
            self.current = Some(number);
        }
    }

    /// The connection to the modem ended. A session may go on without us, and
    /// what it brings is lost to this program.
    pub fn modem_gone(&mut self, now: u64) {
        for entry in self.entries.iter_mut().filter(|e| e.state.is_active()) {
            entry.state = stopped("the modem connection ended", entry.session.is_some());
            entry.changed_ms = now;
        }
        (self.current, self.peer) = (None, None);
    }

    /// Match the list with the sessions the modem kept.
    pub fn kept(&mut self, reply: &Value) {
        let sessions = reply["sessions"].as_array().cloned().unwrap_or_default();
        for entry in &mut self.entries {
            let State::Stopped { can_resume, .. } = &mut entry.state else {
                continue;
            };
            let kept = |s: &&Value| {
                let received = s["received"].as_u64() == Some(entry.heard);
                match &entry.session {
                    Some(id) => s["session"].as_str() == Some(id) && received,
                    // The called station learns the name of a session here.
                    None => {
                        entry.direction == Direction::Receive
                            && s["peer"].as_str() == Some(&entry.peer)
                            && received
                            && entry.heard > 0
                    }
                }
            };
            let found = sessions.iter().find(kept);
            *can_resume = found.is_some();
            entry.session = found
                .and_then(|s| s["session"].as_str())
                .map(str::to_string);
        }
    }

    /// Take in one event from the modem.
    pub fn event(&mut self, event: &Value, now: u64) -> Vec<Step> {
        match event["event"].as_str().unwrap_or_default() {
            "connected" => {
                let remote = text(event, "remote");
                let ours = self.current().is_some_and(|e| e.peer == remote);
                let caller = event["caller"] == json!(true);
                if !caller || !ours {
                    self.current = None;
                }
                // Another program on this computer called: its data is not ours.
                self.peer = (!caller || ours).then_some(remote);
            }
            "resumed" => return self.resumed(event, now),
            "received" => return self.received(event, now),
            "transfer" => self.progress(event, now),
            "delivered" => {
                if let Some(entry) = self.current() {
                    if entry.direction == Direction::Send && entry.state.is_active() {
                        entry.state = State::Checking;
                        entry.done = entry.size.unwrap_or(entry.done);
                        entry.changed_ms = now;
                    }
                }
            }
            "file" => return self.file(event, now),
            "sent" => {
                let out = |e: &&mut Entry| e.broadcast && e.state.is_active();
                if let Some(entry) = self.entries.iter_mut().rev().find(out) {
                    entry.state = State::Sent;
                    entry.done = entry.size.unwrap_or(0);
                    entry.changed_ms = now;
                }
            }
            "disconnected" => self.ended(None, now),
            "failed" => {
                let why = match event["reason"].as_str() {
                    Some("no_answer") => "no answer",
                    Some("cannot_resume") => "the two stations do not agree on what was sent",
                    Some("bad_data") => "the other station sent data that makes no sense",
                    _ => "the link was lost",
                };
                let again = event["reason"] != json!("cannot_resume");
                self.ended(Some((why, again)), now);
            }
            "aborted" => {
                let out = |e: &&mut Entry| e.broadcast && e.state.is_active();
                if let Some(entry) = self.entries.iter_mut().find(out) {
                    entry.state = stopped("stopped here", false);
                    entry.changed_ms = now;
                } else {
                    self.ended(Some(("stopped here", true)), now);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn resumed(&mut self, event: &Value, now: u64) -> Vec<Step> {
        let session = text(event, "session");
        let heard = event["received"].as_u64();
        let peer = self.peer.clone().unwrap_or_default();
        let matches = |e: &&mut Entry| {
            !e.broadcast
                && e.peer == peer
                && Some(e.heard) == heard
                && match &e.session {
                    Some(id) => *id == session,
                    None => e.direction == Direction::Receive && e.heard > 0,
                }
                && matches!(e.state, State::Stopped { .. } | State::Calling)
        };
        match self.entries.iter_mut().rev().find(matches) {
            Some(entry) => {
                entry.state = State::Moving;
                entry.session = Some(session);
                entry.changed_ms = now;
                self.current = Some(entry.number);
                Vec::new()
            }
            // Bytes given to this program before are missing, so nothing whole
            // can come of it.
            None => {
                self.current = None;
                self.peer = None;
                Vec::new()
            }
        }
    }

    fn received(&mut self, event: &Value, now: u64) -> Vec<Step> {
        // A session this program joined in the middle has no known start.
        let Some(peer) = self.peer.clone() else {
            return Vec::new();
        };
        let data = crate::link::bytes(event);
        if self.current().is_none() {
            let entry = self.add(Direction::Receive, &peer, "", now);
            entry.state = State::Moving;
            entry.held = true;
            self.current = Some(self.next);
        }
        let entry = self.current().expect("set above");
        entry.heard += data.len() as u64;
        entry.changed_ms = now;
        if entry.direction == Direction::Receive {
            return vec![Step::Append(entry.number, data), Step::Check(entry.number)];
        }
        entry.answer.extend(data);
        entry.answer.truncate(VERDICT_BYTES);
        let sha256 = entry.sha256.unwrap_or_default();
        match envelope::read_verdict(&entry.answer, &sha256) {
            Some(matched) => {
                entry.state = if matched {
                    State::Verified
                } else {
                    State::Damaged
                };
                vec![Step::Ask(json!({"op": "disconnect"}))]
            }
            None => Vec::new(),
        }
    }

    /// Everything received so far in transfer `number`. Returns the answer
    /// for the other station once the file is whole.
    pub fn arrived(&mut self, number: u32, stream: &[u8], now: u64) -> Vec<Step> {
        let Some(entry) = self.get_mut(number) else {
            return Vec::new();
        };
        if entry.state != State::Moving {
            return Vec::new();
        }
        entry.changed_ms = now;
        let offer = match envelope::read_start(stream) {
            Start::Offer(offer) => offer,
            Start::More => return Vec::new(),
            Start::Other => {
                entry.name = "received data".into();
                entry.done = stream.len() as u64;
                return Vec::new();
            }
        };
        entry.name = offer.name;
        entry.size = Some(offer.size as u64);
        entry.header = offer.header as u64;
        let file = &stream[offer.header..];
        entry.done = file.len().min(offer.size) as u64;
        let Some(file) = file.get(..offer.size) else {
            return Vec::new();
        };
        let sha256 = envelope::digest(file);
        let matched = sha256 == offer.sha256;
        entry.state = if matched {
            State::Verified
        } else {
            State::Damaged
        };
        let answer = crate::link::base64(&envelope::verdict(matched, &sha256));
        vec![
            Step::Store(number, file.to_vec()),
            Step::Ask(json!({"op": "write", "base64": answer})),
        ]
    }

    fn progress(&mut self, event: &Value, now: u64) {
        let sending = event["direction"] == json!("send");
        let bytes = event["bytes"].as_u64().unwrap_or(0);
        let entry = if event["kind"] == json!("broadcast") {
            let out = |e: &&mut Entry| e.broadcast && e.state.is_active();
            self.entries.iter_mut().find(out).filter(|_| sending)
        } else {
            self.current()
        };
        let Some(entry) = entry.filter(|e| e.state.is_active()) else {
            return;
        };
        entry.snr_db = event["snr_db"].as_f64().or(entry.snr_db);
        if sending != (entry.direction == Direction::Send) {
            return;
        }
        entry.retries = event["retries"].as_u64().unwrap_or(entry.retries);
        if sending {
            let whole = entry.size.unwrap_or(0);
            // A broadcast counts packets with their repair, so it can pass 100%.
            entry.done = bytes.saturating_sub(entry.header).min(whole);
            if event["state"] == json!("transmitting") && entry.state == State::Calling {
                entry.state = State::Moving;
            }
        }
        entry.changed_ms = now;
    }

    fn file(&mut self, event: &Value, now: u64) -> Vec<Step> {
        let data = crate::link::bytes(event);
        let name = envelope::plain_name(event["name"].as_str().unwrap_or_default());
        let from = text(event, "from");
        let signed = event["signature"].as_str().unwrap_or("unsigned");
        let signature = match (signed.split(' ').next(), event["signer"].as_str()) {
            (Some("valid"), Some(_)) => format!("signed by {}", text(event, "signer")),
            (Some("valid"), None) => "signed with a key you have not listed".into(),
            (Some("invalid"), _) => "signature is not valid".into(),
            _ => "unsigned".into(),
        };
        let entry = self.add(Direction::Receive, &from, &name, now);
        entry.broadcast = true;
        entry.size = Some(data.len() as u64);
        entry.done = data.len() as u64;
        entry.state = State::Verified;
        entry.signature = Some(signature);
        entry.held = true;
        vec![Step::Store(entry.number, data)]
    }

    /// The session is over. `why` when it broke, and whether the modem may
    /// have kept it.
    fn ended(&mut self, why: Option<(&str, bool)>, now: u64) {
        self.peer = None;
        let current = self.current.take();
        let Some(entry) = current.and_then(|n| self.get_mut(n)) else {
            return;
        };
        if !entry.state.is_active() {
            entry.session = None;
            return;
        }
        entry.changed_ms = now;
        let all_received = entry.direction == Direction::Receive && entry.size.is_none();
        entry.state = match why {
            // The other station got it all but never said that it matched.
            None if entry.state == State::Checking => State::Unchecked,
            None if all_received => State::Unchecked,
            None => stopped("the other station ended the session", false),
            Some((why, again)) => stopped(why, again && entry.session.is_some()),
        };
        if why.is_none() {
            entry.session = None;
        }
    }

    /// End a session whose other station has the file but does not answer.
    pub fn tick(&mut self, now: u64) -> Vec<Step> {
        match self.current() {
            Some(e) if e.state == State::Checking && now > e.changed_ms + VERDICT_WAIT_MS => {
                e.changed_ms = now;
                vec![Step::Ask(json!({"op": "disconnect"}))]
            }
            _ => Vec::new(),
        }
    }

    /// Forget a transfer that is not under way.
    pub fn remove(&mut self, number: u32) {
        self.entries
            .retain(|e| e.number != number || e.state.is_active());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::base64;

    fn connected(remote: &str, caller: bool) -> Value {
        json!({"event": "connected", "remote": remote, "caller": caller})
    }

    fn received(data: &[u8]) -> Value {
        json!({"event": "received", "from": "K1ABC", "base64": base64(data)})
    }

    /// Give `book` a stream as the store would, and return what it asks for.
    fn feed(book: &mut Book, disk: &mut Vec<u8>, data: &[u8]) -> Vec<Step> {
        let mut out = Vec::new();
        for step in book.event(&received(data), 5) {
            match step {
                Step::Append(_, data) => disk.extend(data),
                Step::Check(number) => out.extend(book.arrived(number, disk, 5)),
                other => out.push(other),
            }
        }
        out
    }

    fn state(book: &Book) -> &State {
        &book.entries.last().unwrap().state
    }

    #[test]
    fn only_a_verdict_for_this_file_makes_it_verified() {
        let answers = [
            (
                envelope::verdict(true, &envelope::digest(b"data")),
                State::Verified,
            ),
            (
                envelope::verdict(false, &envelope::digest(b"data")),
                State::Damaged,
            ),
            (
                envelope::verdict(true, &envelope::digest(b"else")),
                State::Damaged,
            ),
        ];
        for (answer, want) in answers {
            let mut book = Book::default();
            book.send("K1ABC", "a.txt", b"data", 0);
            book.event(&connected("K1ABC", true), 1);
            book.event(&json!({"event": "delivered"}), 2);
            assert_eq!(state(&book), &State::Checking);
            // In two parts, as a slow link may bring it.
            assert_eq!(book.event(&received(&answer[..9]), 3), []);
            let end = json!({"op": "disconnect"});
            assert_eq!(book.event(&received(&answer[9..]), 4), [Step::Ask(end)]);
            book.event(&json!({"event": "disconnected"}), 5);
            assert_eq!(state(&book), &want);
            assert!(!book.busy());
        }
    }

    #[test]
    fn a_session_another_program_started_is_left_alone() {
        let mut book = Book::default();
        book.event(&connected("K1ABC", true), 1);
        assert!(!book.busy());
        assert_eq!(book.event(&received(b"not a file"), 2), []);
        assert!(book.entries.is_empty());
        // The next station that calls may send one.
        book.event(&json!({"event": "disconnected"}), 3);
        book.event(&connected("K1ABD", false), 4);
        assert!(book.busy());
    }

    #[test]
    fn a_station_that_never_answers_leaves_the_file_unchecked() {
        let mut book = Book::default();
        book.send("K1ABC", "a.txt", b"data", 0);
        book.event(&connected("K1ABC", true), 1);
        book.event(&json!({"event": "delivered"}), 2);
        assert_eq!(book.tick(VERDICT_WAIT_MS), []);
        assert_eq!(book.tick(VERDICT_WAIT_MS + 3).len(), 1);
        book.event(&json!({"event": "disconnected"}), 5);
        assert_eq!(state(&book), &State::Unchecked);
    }

    #[test]
    fn a_damaged_file_is_reported_to_the_sender() {
        let mut wire = envelope::wrap("a.txt", b"data");
        *wire.last_mut().unwrap() ^= 1;
        let (mut book, mut disk) = (Book::default(), Vec::new());
        book.event(&connected("K1ABC", false), 1);
        assert_eq!(feed(&mut book, &mut disk, &wire[..10]), []);
        assert_eq!(state(&book), &State::Moving);
        let steps = feed(&mut book, &mut disk, &wire[10..]);
        assert_eq!(state(&book), &State::Damaged);
        let answer = envelope::verdict(false, &envelope::digest(b"dat`"));
        assert_eq!(
            steps[1],
            Step::Ask(json!({"op": "write", "base64": base64(&answer)}))
        );
    }

    #[test]
    fn data_from_another_program_is_kept_but_not_called_checked() {
        let (mut book, mut disk) = (Book::default(), Vec::new());
        book.event(&connected("K1ABC", false), 1);
        assert_eq!(feed(&mut book, &mut disk, b"hello there"), []);
        book.event(&json!({"event": "disconnected"}), 5);
        assert_eq!(state(&book), &State::Unchecked);
        assert!(book.entries[0].held);
    }

    #[test]
    fn a_session_joined_in_the_middle_is_not_taken_for_a_file() {
        let (mut book, mut disk) = (Book::default(), Vec::new());
        feed(&mut book, &mut disk, b"the rest of something");
        assert!(book.entries.is_empty() && disk.is_empty());
        // Neither is one that goes on from bytes this program never got.
        book.event(&connected("K1ABC", false), 1);
        let on = json!({"event": "resumed", "session": "s", "sent": 0, "received": 700});
        book.event(&on, 2);
        feed(&mut book, &mut disk, b"the rest");
        assert!(book.entries.is_empty());
    }

    #[test]
    fn a_part_file_goes_on_only_where_it_stopped() {
        let wire = envelope::wrap("a.txt", &[7; 500]);
        for (heard, goes_on) in [(200, true), (190, false)] {
            let (mut book, mut disk) = (Book::default(), Vec::new());
            book.event(&connected("K1ABC", false), 1);
            feed(&mut book, &mut disk, &wire[..200]);
            book.event(&json!({"event": "failed", "reason": "link_lost"}), 2);
            let kept = json!({"sessions": [
                {"session": "K1ABC-1", "peer": "K1ABC", "sent": 0, "received": heard}]});
            book.kept(&kept);
            assert!(
                matches!(state(&book), State::Stopped { can_resume, .. } if *can_resume == goes_on)
            );
            book.event(&connected("K1ABC", false), 3);
            let on =
                json!({"event": "resumed", "session": "K1ABC-1", "sent": 0, "received": heard});
            book.event(&on, 4);
            feed(&mut book, &mut disk, &wire[200..]);
            assert_eq!(state(&book) == &State::Verified, goes_on);
            assert_eq!(book.entries.len(), 1);
        }
    }

    #[test]
    fn a_call_from_someone_else_does_not_touch_a_waiting_transfer() {
        let mut book = Book::default();
        let (number, _) = book.send("K1ABC", "a.txt", b"data", 0);
        book.event(&connected("K1AMXT", false), 1);
        book.event(&received(b"hello"), 2);
        assert_eq!(book.entries.len(), 2);
        assert_eq!(book.get(number).unwrap().state, State::Calling);
        book.modem_gone(3);
        assert!(!book.busy());
    }

    #[test]
    fn the_list_stays_short_and_keeps_received_files() {
        let mut book = Book::default();
        let file = json!({"event": "file", "from": "K1ABC", "name": "a", "base64": "eA=="});
        book.event(&file, 0);
        for n in 0..MAX_FINISHED as u64 + 20 {
            book.broadcast("b", b"x", n);
            book.event(&json!({"event": "sent"}), n);
        }
        assert_eq!(book.entries.len(), MAX_FINISHED + 1);
        assert_eq!(book.entries[0].number, 1);
    }
}
