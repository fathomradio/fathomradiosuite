//! Tell the station what happened, for the logger's activity list: here how each
//! transfer goes. [`Notices`] also carries what others have to say.
//!
//! It says that something happened: the file's name, its size and the other
//! station. Never what the file contains, and never a position.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_ipc::{
    open, ActivityNotice, ApiVersion, ConnectOptions, StationAt, StationLink, SuiteEvent, SuitePeer,
};

use crate::{Direction, Entry, State};

/// Try a station that is not there again after this long.
const RETRY: Duration = Duration::from_secs(5);
const ANSWER: Duration = Duration::from_secs(1);
/// Kept for a station that is not there. The oldest go first.
const MOST: usize = 100;

fn word(state: &State) -> &'static str {
    match state {
        State::Calling | State::Moving | State::Checking => "started",
        State::Verified => "verified",
        State::Unchecked => "delivered",
        State::Damaged => "damaged",
        State::Sent => "sent",
        State::Stopped { .. } => "stopped",
    }
}

fn notice(entry: &Entry) -> ActivityNotice {
    let way = match entry.direction {
        Direction::Send => "to",
        Direction::Receive => "from",
    };
    let size = entry.size.map_or(String::new(), |n| format!(", {n} bytes"));
    let standing = match word(&entry.state) {
        "started" => "started".into(),
        _ => entry.standing(),
    };
    let text = format!(
        "{} {way} {}{size}: {standing}",
        entry.title(),
        entry.other()
    );
    let is_call =
        |c: &str| c.len() <= 20 && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/');
    ActivityNotice {
        // The number starts over in a new folder, the time does not.
        event_id: format!("transfer-{}-{}", entry.started_ms, entry.number),
        kind: "transfer".into(),
        state: word(&entry.state).into(),
        text: text
            .chars()
            .filter(|c| !c.is_control())
            .take(ActivityNotice::MAX_TEXT)
            .collect(),
        call: Some(entry.peer.clone())
            .filter(|c| is_call(c))
            .unwrap_or_default(),
        utc_ms: i64::try_from(entry.changed_ms).unwrap_or(i64::MAX),
        freq_hz: None,
        source: "fathomdigital".into(),
    }
}

/// Hands notices to the station on a thread of its own, and waits for one that
/// is not there.
pub struct Notices {
    waiting: Option<Sender<ActivityNotice>>,
    thread: Option<JoinHandle<()>>,
}

impl Notices {
    /// `station` is a loopback address or the chosen radio. It does not have
    /// to run yet. `client` is what the station calls this connection.
    #[must_use]
    pub fn start(station: impl Into<StationAt>, client: &'static str) -> Self {
        let station = station.into();
        let (to, waiting) = channel();
        Self {
            waiting: Some(to),
            thread: Some(thread::spawn(move || run(&station, client, &waiting))),
        }
    }

    pub fn send(&self, notice: ActivityNotice) {
        if let Some(waiting) = &self.waiting {
            let _ = waiting.send(notice);
        }
    }
}

impl Drop for Notices {
    fn drop(&mut self) {
        self.waiting = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Tells the station of each transfer that began or ended.
pub struct Teller {
    /// What each transfer was when it was last looked at.
    told: Option<HashMap<u32, &'static str>>,
    notices: Notices,
}

impl Teller {
    /// `station` is a loopback address or the chosen radio. It does not have
    /// to run yet.
    #[must_use]
    pub fn start(station: impl Into<StationAt>) -> Self {
        Self {
            told: None,
            notices: Notices::start(station, "fathomdigital-files"),
        }
    }

    /// Look at the transfers. The first look says nothing: those are old.
    pub fn tell(&mut self, entries: &[Entry]) {
        let told = self.told.take();
        let now: HashMap<_, _> = entries.iter().map(|e| (e.number, word(&e.state))).collect();
        if let Some(told) = told {
            for entry in entries {
                if told.get(&entry.number) != now.get(&entry.number) {
                    self.notices.send(notice(entry));
                }
            }
        }
        self.told = Some(now);
    }
}

fn run(station: &StationAt, client: &str, waiting: &Receiver<ActivityNotice>) {
    let mut queue = VecDeque::new();
    loop {
        let next = if queue.is_empty() {
            waiting.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            waiting.recv_timeout(RETRY)
        };
        let over = matches!(next, Err(RecvTimeoutError::Disconnected));
        queue.extend(next.ok());
        queue.extend(waiting.try_iter());
        while queue.len() > MOST {
            queue.pop_front();
        }
        if !queue.is_empty() && pass_on(station, client, &queue) {
            queue.clear();
        }
        if over {
            return;
        }
    }
}

/// False when they have to be sent again. A repeated one changes nothing.
fn pass_on(station: &StationAt, client: &str, queue: &VecDeque<ActivityNotice>) -> bool {
    // The chosen radio is off: try again later.
    let Ok(addr) = station.now() else {
        return false;
    };
    let options = ConnectOptions {
        addr,
        peer: SuitePeer::FathomDigital,
        version: env!("CARGO_PKG_VERSION").into(),
        client: fathomdigital_core::instance().title(client),
        timeout: ANSWER,
    };
    let Ok(StationLink::Live(mut session)) = open(&options) else {
        return false;
    };
    if !session.peer_api().supports(ApiVersion::ACTIVITY) {
        // An older station has no use for them.
        return true;
    }
    let sent = queue.iter().all(|activity| {
        let activity = activity.clone();
        session.send(&SuiteEvent::Activity { activity }).is_ok()
    });
    // The station answers in order, so it has them all by then.
    sent && session.report(ANSWER).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(number: u32, peer: &str, state: State) -> Entry {
        let mut entry = serde_json::json!({
            "number": number, "direction": "receive", "peer": peer, "broadcast": false,
            "name": "net\u{7}.txt", "size": 40, "done": 40, "state": "moving",
            "started_ms": 1000, "changed_ms": 2000, "snr_db": null, "retries": 0,
            "signature": null, "session": null, "held": false, "saved_to": null,
            "sha256": null, "header": 0, "heard": 0,
        });
        for (key, value) in serde_json::to_value(&state).unwrap().as_object().unwrap() {
            entry[key] = value.clone();
        }
        serde_json::from_value(entry).unwrap()
    }

    #[test]
    fn a_notice_is_one_the_station_takes() {
        let stopped = State::Stopped {
            why: "x".repeat(300),
            can_resume: true,
        };
        for (state, word) in [
            (State::Moving, "started"),
            (State::Verified, "verified"),
            (State::Unchecked, "delivered"),
            (State::Damaged, "damaged"),
            (State::Sent, "sent"),
            (stopped, "stopped"),
        ] {
            let said = notice(&entry(3, "K1ABC", state));
            assert_eq!(said.problem(), None);
            assert_eq!((&*said.state, &*said.call), (word, "K1ABC"));
        }
        let said = notice(&entry(3, "*", State::Verified));
        assert_eq!(said.text, "net.txt from all, 40 bytes: whole and checked");
        assert_eq!(said.call, "");
        assert_eq!(notice(&entry(3, "K1ABC-7", State::Sent)).call, "");
    }

    #[test]
    fn a_logger_hears_what_is_new_even_when_the_station_starts_later() {
        // A free port for a station that is not there yet.
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = free.local_addr().unwrap();
        drop(free);
        let mut teller = Teller::start(addr);
        teller.tell(&[entry(1, "K1ABC", State::Verified)]);
        let old = entry(1, "K1ABC", State::Verified);
        teller.tell(&[old.clone(), entry(2, "K1ABD", State::Moving)]);
        thread::sleep(Duration::from_millis(100));

        let station = fathom_stationd::start(fathom_stationd::Config {
            listen: addr,
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let options = ConnectOptions {
            addr,
            peer: SuitePeer::FathomLogger,
            timeout: Duration::from_secs(5),
            ..ConnectOptions::default()
        };
        let StationLink::Live(mut logger) = open(&options).unwrap() else {
            panic!("the station did not answer");
        };
        teller.tell(&[old.clone(), entry(2, "K1ABD", State::Moving)]);
        teller.tell(&[old, entry(2, "K1ABD", State::Verified)]);
        // What is left goes out before the program ends.
        drop(teller);
        let mut heard = Vec::new();
        while heard.len() < 2 {
            if let Some(SuiteEvent::Activity { activity }) =
                logger.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                heard.push(activity);
            }
        }
        assert!(heard.iter().all(|a| a.event_id == "transfer-1000-2"));
        let states: Vec<_> = heard.iter().map(|a| a.state.as_str()).collect();
        assert_eq!(states, ["started", "verified"]);
        drop(station);
    }
}
