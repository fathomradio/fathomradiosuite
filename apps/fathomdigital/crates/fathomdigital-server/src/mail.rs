//! APRS messages over a KISS TNC, for a window.
//!
//! A connected [`Worker`] only listens. [`Ask::Send`] and [`Ask::Acknowledge`]
//! hand one frame to the TNC, which keys its own radio. Each is one operator
//! action. Nothing is sent again or acknowledged by itself.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fathom_ipc::{ActivityNotice, StationAt};
use fathomdigital_core::store::Store;
use fathomdigital_files::Notices;
use fathomdigital_modes::packet::mailbox::{Change, Incoming, Mailbox, Outgoing, State};
use fathomdigital_modes::packet::stations::Stations;
use fathomdigital_modes::packet::{kiss, Frame, Receiver as Frames};
use fathomdigital_rig::{TncEndpoint, TncKind};
use serde::{Deserialize, Serialize};

use crate::receive::now_ms;
use crate::stations::{self, StationNews};

const TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(100);
/// Try a TNC that is not there again after this long.
const RETRY: Duration = Duration::from_secs(5);
/// Look this often for what another program did to the mailbox.
const REREAD: Duration = Duration::from_secs(2);

/// What [`Listener::poll`] says when the TNC hangs up.
pub const CLOSED: &str = "the TNC closed the connection";

/// Connect to a KISS TNC on this computer.
///
/// # Errors
///
/// It does not answer.
pub fn connect(addr: SocketAddr) -> Result<TcpStream, String> {
    let why = |e: io::Error| format!("KISS TNC at {addr}: {e}");
    let stream = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(why)?;
    stream.set_write_timeout(Some(TIMEOUT)).map_err(why)?;
    stream.set_read_timeout(Some(POLL)).map_err(why)?;
    Ok(stream)
}

/// Hand one frame to the TNC.
///
/// # Errors
///
/// The TNC did not take it.
pub fn hand_over(stream: &mut TcpStream, frame: &Frame) -> Result<(), String> {
    stream
        .write_all(&kiss::encode(0, kiss::DATA, &frame.encode()))
        .map_err(|e| format!("the TNC did not take it: {e}"))
}

/// Send queued message `number` once.
///
/// # Errors
///
/// The message cannot be sent, or the TNC did not take it.
pub fn send(
    store: &Store<Mailbox>,
    stream: &mut TcpStream,
    number: u32,
    call: &str,
    path: &[String],
) -> Result<(), String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    // Saved before the first byte leaves, so a crash cannot hide a transmission.
    let frame = store.change(|mailbox| mailbox.start(number, call, &path, now_ms()))?;
    let result = hand_over(stream, &frame);
    store.change(|mailbox| mailbox.handed_over(number, result.clone(), now_ms()))?;
    result
}

/// Acknowledge received message `number` once.
///
/// # Errors
///
/// The message asks for no acknowledgement, or the TNC did not take it.
pub fn acknowledge(
    store: &Store<Mailbox>,
    stream: &mut TcpStream,
    number: u32,
    path: &[String],
) -> Result<(), String> {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    let frame = store.read()?.acknowledgement(number, &path);
    hand_over(stream, &frame.map_err(|e| e.to_string())?)?;
    store.change(|mailbox| {
        mailbox.acknowledged(number);
        Ok::<_, String>(())
    })
}

/// Listens to a TNC and keeps the mailbox up to date.
#[derive(Default)]
pub struct Listener {
    frames: Frames,
    stations: Stations,
    news: Vec<StationNews>,
}

impl Listener {
    /// Begin a new connection. Half a frame of the last one is dropped.
    fn restart(&mut self) {
        self.frames = Frames::default();
    }

    /// What the frames since the last call said about stations.
    pub fn take_news(&mut self) -> Vec<StationNews> {
        std::mem::take(&mut self.news)
    }

    /// Read once, and put what came into the mailbox. The result is one line
    /// for each change, and the mailbox if there was one.
    ///
    /// # Errors
    ///
    /// The TNC is gone, or the mailbox cannot be saved.
    pub fn poll(
        &mut self,
        stream: &mut TcpStream,
        store: &Store<Mailbox>,
        call: &str,
    ) -> Result<Option<(Vec<String>, Mailbox)>, String> {
        let mut buffer = [0; 4096];
        let read = match stream.read(&mut buffer) {
            Ok(0) => return Err(CLOSED.into()),
            Ok(read) => read,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                0
            }
            Err(e) => return Err(format!("KISS TNC: {e}")),
        };
        let now = now_ms();
        let mut changes = Vec::new();
        let mut reports = self.frames.push(&buffer[..read], now);
        for report in reports.iter().flatten() {
            self.news.extend(stations::news(&mut self.stations, report));
        }
        // Files are touched only when something can have changed.
        let due = |mailbox: &Mailbox| !mailbox.clone().expire(now).is_empty();
        if reports.is_empty() && !due(&store.read()?) {
            return Ok(None);
        }
        let mailbox = store.change(|mailbox| {
            for number in mailbox.expire(now) {
                changes.push(format!("message {number} expired without an answer"));
            }
            for report in reports.drain(..).flatten() {
                changes.extend(mailbox.receive(&report, call).map(|change| match change {
                    Change::New(n) => {
                        let message = mailbox.inbox.last().expect("just added");
                        format!("{n} from {}: {}", message.from, message.text)
                    }
                    Change::Again(n) => format!("{n} was sent again"),
                    Change::Acknowledged(n) => format!("message {n} acknowledged"),
                    Change::Rejected(n) => format!("message {n} rejected"),
                }));
            }
            Ok::<_, String>(mailbox.clone())
        })?;
        Ok(Some((changes, mailbox)))
    }
}

fn activity(
    id: String,
    state: &str,
    said: String,
    with: &str,
    at_ms: i64,
) -> (String, ActivityNotice) {
    // The logger knows a station by its call, without the SSID.
    let call = with.split('-').next().unwrap_or_default();
    let call = if call.len() <= 20 && call.bytes().all(|b| b.is_ascii_alphanumeric()) {
        call.to_string()
    } else {
        String::new()
    };
    let notice = ActivityNotice {
        event_id: id.clone(),
        kind: "message".into(),
        state: state.into(),
        text: said
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(ActivityNotice::MAX_TEXT)
            .collect(),
        call,
        utc_ms: at_ms,
        freq_hz: None,
        source: "fathomdigital".into(),
    };
    (id, notice)
}

/// What is said of a message that was sent. Nothing while it only waits here.
fn outgoing(message: &Outgoing) -> Option<(String, ActivityNotice)> {
    let (state, words, at_ms) = match &message.state {
        State::Queued | State::Sending { .. } => return None,
        State::Sent { at_ms } => ("sent", "sent, no answer yet", *at_ms),
        State::Acknowledged { at_ms } => ("acknowledged", "acknowledged", *at_ms),
        State::Expired { at_ms } => ("expired", "no answer came", *at_ms),
        State::Failed { at_ms, why } => ("failed", why.as_str(), *at_ms),
    };
    let (number, to) = (message.number, &message.to);
    // A message sent by an older version has no time of its first sending.
    let id = format!(
        "mail-sent-{}-{number}",
        message.first_sent_ms.unwrap_or_default()
    );
    let said = format!("APRS message {number} to {to}: {words}");
    Some(activity(id, state, said, to, at_ms))
}

fn incoming(message: &Incoming) -> (String, ActivityNotice) {
    let from = &message.from;
    activity(
        format!(
            "mail-received-{}-{}",
            message.first_heard_ms, message.number
        ),
        "received",
        format!("APRS message from {from}"),
        from,
        message.first_heard_ms,
    )
}

/// Tells the station that a message came or what became of one that was sent,
/// for the logger's activity list. Never what a message says.
pub struct Teller {
    /// The state of each message when it was last looked at.
    told: Option<HashMap<String, String>>,
    notices: Notices,
}

impl Teller {
    /// `station` does not have to run yet.
    #[must_use]
    pub fn start(station: impl Into<StationAt>) -> Self {
        Self {
            told: None,
            notices: Notices::start(station, "fathomdigital-mail"),
        }
    }

    /// Look at the mailbox. The first look says nothing: those are old.
    pub fn tell(&mut self, mailbox: &Mailbox) {
        let sent = mailbox.outbox.iter().filter_map(outgoing);
        let mut now = HashMap::new();
        for (id, notice) in sent.chain(mailbox.inbox.iter().map(incoming)) {
            let old = self.told.as_ref().map(|told| told.get(&id));
            if old.is_some_and(|old| old != Some(&notice.state)) {
                self.notices.send(notice.clone());
            }
            now.insert(id, notice.state);
        }
        self.told = Some(now);
    }
}

/// What the window can ask. Only `send` and `acknowledge` lead to a
/// transmission, each once.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Ask {
    /// Stay connected to the TNC at this address as `call`, or to none.
    Tnc {
        addr: Option<SocketAddr>,
        call: String,
    },
    Queue {
        to: String,
        text: String,
    },
    Send {
        number: u32,
        path: Vec<String>,
    },
    Acknowledge {
        number: u32,
        path: Vec<String>,
    },
    RemoveSent {
        number: u32,
    },
    RemoveReceived {
        number: u32,
    },
}

/// The messages as the window shows them.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct View {
    /// This station's call while the TNC is connected.
    pub call: Option<String>,
    #[serde(flatten)]
    pub mailbox: Mailbox,
    pub problem: Option<String>,
}

type Job = (Ask, Sender<Result<(), String>>);

/// The mailbox on a thread of its own.
pub struct Worker {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Use the mailbox in `store` and pass each change to `show`, and what
    /// the TNC hears of stations to `heard`. The station at `station` hears
    /// what became of each message, when it runs.
    #[must_use]
    pub fn start(
        store: Store<Mailbox>,
        station: Option<StationAt>,
        show: impl FnMut(View) + Send + 'static,
        heard: impl FnMut(StationNews) + Send + 'static,
    ) -> Self {
        let (to, jobs) = channel();
        let desk = Desk {
            store,
            teller: station.map(Teller::start),
            show,
            heard,
            shown: None,
            wanted: None,
            stream: None,
            problem: None,
        };
        Self {
            jobs: Some(to),
            thread: Some(thread::spawn(move || desk.run(&jobs))),
        }
    }

    /// Do one thing, and say how it went.
    ///
    /// # Errors
    ///
    /// What went wrong, for the operator.
    pub fn ask(&self, ask: Ask) -> Result<(), String> {
        let gone = || "the mailbox has stopped".to_string();
        let (to, answer) = channel();
        let jobs = self.jobs.as_ref().ok_or_else(gone)?;
        jobs.send((ask, to)).map_err(|_| gone())?;
        answer.recv().map_err(|_| gone())?
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Desk<S, H> {
    store: Store<Mailbox>,
    teller: Option<Teller>,
    show: S,
    heard: H,
    shown: Option<View>,
    wanted: Option<(SocketAddr, String)>,
    stream: Option<TcpStream>,
    problem: Option<String>,
}

impl<S: FnMut(View), H: FnMut(StationNews)> Desk<S, H> {
    fn run(mut self, jobs: &Receiver<Job>) {
        let mut ear = Listener::default();
        let (mut retry, mut reread) = (Instant::now(), Instant::now());
        loop {
            // While connected, waiting for the TNC paces the loop.
            let wait = if self.stream.is_some() {
                Duration::ZERO
            } else {
                POLL
            };
            let mut look = false;
            match jobs.recv_timeout(wait) {
                Ok((ask, answer)) => {
                    if matches!(ask, Ask::Tnc { .. }) {
                        retry = Instant::now();
                    }
                    let _ = answer.send(self.perform(ask));
                    // A new page has seen nothing yet.
                    (look, self.shown) = (true, None);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if let (Some(stream), Some((_, call))) = (&mut self.stream, &self.wanted) {
                match ear.poll(stream, &self.store, call) {
                    Ok(changed) => look |= changed.is_some(),
                    Err(why) => {
                        (self.stream, self.problem, look) = (None, Some(why), true);
                        retry = Instant::now() + RETRY;
                    }
                }
                ear.take_news().into_iter().for_each(&mut self.heard);
            } else if let Some((addr, _)) = self.wanted.as_ref().filter(|_| Instant::now() >= retry)
            {
                match connect(*addr) {
                    Ok(stream) => (self.stream, self.problem) = (Some(stream), None),
                    Err(why) => self.problem = Some(why),
                }
                ear.restart();
                look = true;
                retry = Instant::now() + RETRY;
            }
            if look || Instant::now() >= reread {
                reread = Instant::now() + REREAD;
                self.look();
            }
        }
    }

    fn look(&mut self) {
        let (mailbox, unreadable) = match self.store.read() {
            Ok(mailbox) => (mailbox, None),
            Err(why) => (Mailbox::default(), Some(why)),
        };
        // A file that cannot be read says nothing of what happened.
        if let (Some(teller), None) = (&mut self.teller, &unreadable) {
            teller.tell(&mailbox);
        }
        let connected = self.stream.as_ref().and(self.wanted.as_ref());
        let view = View {
            call: connected.map(|(_, call)| call.clone()),
            mailbox,
            problem: unreadable.or_else(|| self.problem.clone()),
        };
        if self.shown.as_ref() != Some(&view) {
            (self.show)(view.clone());
            self.shown = Some(view);
        }
    }

    fn perform(&mut self, ask: Ask) -> Result<(), String> {
        let none = || "connect to a TNC first".to_string();
        match ask {
            Ask::Tnc { addr, call } => {
                let call = call.trim().to_ascii_uppercase();
                if let Some(addr) = addr {
                    TncEndpoint::parse(TncKind::Kiss, &addr.to_string(), false)
                        .map_err(|e| e.to_string())?;
                    if call.is_empty() {
                        return Err("messages need your callsign".into());
                    }
                }
                let wanted = addr.map(|addr| (addr, call));
                if self.wanted != wanted {
                    (self.wanted, self.stream, self.problem) = (wanted, None, None);
                }
                Ok(())
            }
            Ask::Queue { to, text } => self.store.change(|m| m.queue(&to, &text)).map(|_| ()),
            Ask::Send { number, path } => {
                let (_, call) = self.wanted.as_ref().ok_or_else(none)?;
                let stream = self.stream.as_mut().ok_or_else(none)?;
                send(&self.store, stream, number, call, &path)
            }
            Ask::Acknowledge { number, path } => {
                let stream = self.stream.as_mut().ok_or_else(none)?;
                acknowledge(&self.store, stream, number, &path)
            }
            Ask::RemoveSent { number } => self.change(|m| m.outbox.retain(|m| m.number != number)),
            Ask::RemoveReceived { number } => {
                self.change(|m| m.inbox.retain(|m| m.number != number))
            }
        }
    }

    fn change(&self, change: impl FnOnce(&mut Mailbox)) -> Result<(), String> {
        self.store.change(|mailbox| {
            change(mailbox);
            Ok::<_, String>(())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::path::PathBuf;

    use fathomdigital_modes::packet::mailbox::State;

    use super::*;

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn until(views: &Receiver<View>, good: impl Fn(&View) -> bool) -> View {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let view = views.recv_timeout(left).expect("the view did not come");
            if good(&view) {
                return view;
            }
        }
    }

    fn heard(stream: &mut TcpStream) -> Vec<String> {
        let mut bytes = [0; 1024];
        let read = stream.read(&mut bytes).unwrap_or(0);
        let frames = Frames::new().push(&bytes[..read], 0);
        let info = |r: Result<_, _>| {
            let report: fathomdigital_modes::packet::Report = r.ok()?;
            String::from_utf8(report.frame.info).ok()
        };
        frames.into_iter().filter_map(info).collect()
    }

    fn say(stream: &mut TcpStream, from: &str, info: &str) {
        let frame = Frame::ui(from, "APZ001", &[], info.as_bytes()).unwrap();
        hand_over(stream, &frame).unwrap();
    }

    #[test]
    fn each_transmission_is_one_request_of_the_operator() {
        let folder =
            Folder(std::env::temp_dir().join(format!("fathomdigital-desk-{}", std::process::id())));
        let store = || Store::new(Some(folder.0.join("mail.json")), "").unwrap();
        let tnc = TcpListener::bind("127.0.0.1:0").unwrap();
        let (tell, views) = channel();
        let (tell_station, stations) = channel();
        let worker = Worker::start(
            store(),
            None,
            move |view| {
                let _ = tell.send(view);
            },
            move |news| {
                let _ = tell_station.send(news);
            },
        );
        worker
            .ask(Ask::Queue {
                to: "N0CALL-7".into(),
                text: "hello".into(),
            })
            .unwrap();
        let send = || {
            worker.ask(Ask::Send {
                number: 1,
                path: vec!["WIDE1-1".into()],
            })
        };
        assert!(send().unwrap_err().contains("connect"));
        let connect = |call: &str| {
            worker.ask(Ask::Tnc {
                addr: Some(tnc.local_addr().unwrap()),
                call: call.into(),
            })
        };
        assert!(connect(" ").is_err());
        connect("n0call").unwrap();
        let (mut radio, _) = tnc.accept().unwrap();
        radio
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        until(&views, |v| v.call.as_deref() == Some("N0CALL"));
        assert!(heard(&mut radio).is_empty(), "connecting sent something");

        send().unwrap();
        assert_eq!(heard(&mut radio), [":N0CALL-7 :hello{1"]);
        until(&views, |v| {
            matches!(v.mailbox.outbox[0].state, State::Sent { .. })
        });
        say(&mut radio, "N0CALL-7", ":N0CALL   :ack1");
        until(&views, |v| {
            matches!(v.mailbox.outbox[0].state, State::Acknowledged { .. })
        });

        // A message that wants an answer gets one only when it is asked for.
        say(&mut radio, "N0CALL-7", ":N0CALL   :are you there{42");
        until(&views, |v| v.mailbox.inbox.len() == 1);
        assert!(heard(&mut radio).is_empty(), "it answered by itself");
        worker
            .ask(Ask::Acknowledge {
                number: 1,
                path: vec![],
            })
            .unwrap();
        assert_eq!(heard(&mut radio), [":N0CALL-7 :ack42"]);

        // Positions are heard on the way, and never answered.
        say(&mut radio, "K1ABC", "!4130.00N/07300.00W>on the road");
        let news = loop {
            let news = stations.recv_timeout(Duration::from_secs(10)).unwrap();
            if news.key == "K1ABC" {
                break news;
            }
        };
        assert_eq!(news.map_notice().unwrap().lat, Some(41.5));
        assert!(heard(&mut radio).is_empty());

        // What another program adds shows up too.
        store().change(|m| m.queue("N0CALL-9", "later")).unwrap();
        until(&views, |v| v.mailbox.outbox.len() == 2);
        worker.ask(Ask::RemoveSent { number: 1 }).unwrap();
        until(&views, |v| v.mailbox.outbox.len() == 1);

        drop(radio);
        let view = until(&views, |v| v.call.is_none());
        assert!(view.problem.is_some());
    }

    #[test]
    fn a_logger_hears_what_became_of_a_message_and_not_what_it_says() {
        let station = fathom_stationd::start(fathom_stationd::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            ..fathom_stationd::Config::default()
        })
        .unwrap();
        let options = fathom_ipc::ConnectOptions {
            addr: station.addr(),
            peer: fathom_ipc::SuitePeer::FathomLogger,
            timeout: Duration::from_secs(5),
            ..fathom_ipc::ConnectOptions::default()
        };
        let fathom_ipc::StationLink::Live(mut logger) = fathom_ipc::open(&options).unwrap() else {
            panic!("the station did not answer");
        };
        let mut teller = Teller::start(station.addr());
        let mut mailbox = Mailbox::default();
        let old = mailbox.queue("K1ABD", "SECRET").unwrap();
        mailbox.start(old, "N0CALL", &[], 500).unwrap();
        mailbox.handed_over(old, Ok(()), 600).unwrap();
        teller.tell(&mailbox);

        let number = mailbox.queue("K1ABC-7", "SECRET").unwrap();
        teller.tell(&mailbox);
        mailbox.start(number, "N0CALL", &[], 1_000).unwrap();
        teller.tell(&mailbox);
        mailbox.handed_over(number, Ok(()), 1_001).unwrap();
        teller.tell(&mailbox);
        teller.tell(&mailbox);
        // Sent again, and then answered.
        mailbox.start(number, "N0CALL", &[], 2_000).unwrap();
        mailbox
            .handed_over(number, Err("the TNC did not take it".into()), 2_001)
            .unwrap();
        teller.tell(&mailbox);
        let frame = Frame::ui("K1ABC-7", "APZ001", &[], b":N0CALL   :SECRET{4").unwrap();
        let report = Frames::default()
            .push(&kiss::encode(0, kiss::DATA, &frame.encode()), 3_000)
            .remove(0)
            .unwrap();
        mailbox.receive(&report, "N0CALL").unwrap();
        teller.tell(&mailbox);
        drop(teller);

        let mut said = Vec::new();
        while said.len() < 3 {
            if let Some(fathom_ipc::SuiteEvent::Activity { activity }) =
                logger.recv_timeout(Duration::from_secs(5)).unwrap()
            {
                assert_eq!((&*activity.kind, &*activity.call), ("message", "K1ABC"));
                assert!(!activity.text.contains("SECRET"));
                said.push((activity.event_id, activity.state, activity.text));
            }
        }
        let row = |id: &str, state: &str, text: &str| (id.into(), state.into(), text.into());
        assert_eq!(
            said,
            [
                row(
                    "mail-sent-1000-2",
                    "sent",
                    "APRS message 2 to K1ABC-7: sent, no answer yet"
                ),
                row(
                    "mail-sent-1000-2",
                    "failed",
                    "APRS message 2 to K1ABC-7: the TNC did not take it"
                ),
                row(
                    "mail-received-3000-1",
                    "received",
                    "APRS message from K1ABC-7"
                ),
            ]
        );
    }
}
