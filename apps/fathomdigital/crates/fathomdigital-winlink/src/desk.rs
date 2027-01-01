//! Winlink for a window and a command line: the messages, and one session at
//! a time that the operator starts.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::book::{own_call, Book, Desk, Draft, List};
use crate::message::{is_call, Message};
use crate::session::{self, Account, Caller, Summary};
use crate::ways;

/// Progress is shown at most this often.
const SHOW: Duration = Duration::from_millis(250);

/// How to reach a gateway.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "way", rename_all = "snake_case")]
pub enum Way {
    /// Over the internet, to the network's servers or the one named.
    Internet {
        #[serde(default)]
        server: Option<String>,
    },
    /// By packet radio, through a TNC program with the AGWPE interface.
    Packet {
        tnc: SocketAddr,
        #[serde(default)]
        port: u8,
        to: String,
        #[serde(default)]
        via: Vec<String>,
    },
    /// Through `FathomModem`.
    Modem { addr: SocketAddr, to: String },
}

/// At most so many more calls in one session.
const MOST_CALLS: usize = 16;

/// `also` as it goes out: each call once, and never the one that logs in.
fn others(own: &str, also: &[Account]) -> Result<Vec<Account>, String> {
    let mut others: Vec<Account> = Vec::new();
    for one in also.iter().filter(|a| !a.call.trim().is_empty()) {
        let call = one.call.trim().to_ascii_uppercase();
        if !is_call(&call) {
            return Err(format!("{call:?} is no callsign or tactical address"));
        }
        let password = one.password.clone();
        if call != own && others.iter().all(|o| o.call != call) {
            others.push(Account { call, password });
        }
    }
    if others.len() > MOST_CALLS {
        return Err(format!(
            "at most {MOST_CALLS} more callsigns fit one session"
        ));
    }
    Ok(others)
}

/// Do one session, and say how it went. `also` are other calls and tactical
/// addresses whose messages are fetched with it. Only this connects or keys anything.
///
/// # Errors
///
/// The internet is turned off, nobody answers, or the session broke off.
pub fn connect(
    book: &Book,
    way: &Way,
    own: &Account,
    also: &[Account],
    stop: &AtomicBool,
    mut show: impl FnMut(&str, usize, usize),
) -> (Summary, Result<(), String>) {
    let mut opened = || {
        let call = own_call(&own.call)?;
        let also = others(&call, also)?;
        let claim = book.claim()?;
        let gateway = |to: &str| {
            let to = to.trim().to_ascii_uppercase();
            if to.is_empty() {
                return Err("which station is the gateway?".to_string());
            }
            Ok(to)
        };
        let (wire, to) = match way {
            Way::Internet { server } => {
                if !book.list()?.internet {
                    return Err("the internet is turned off for Winlink".into());
                }
                let server = server.as_deref().unwrap_or(ways::SERVER);
                show(&format!("connecting to {server}"), 0, 0);
                let wire = ways::internet(server, &call, stop)?;
                (wire, ways::SERVER_CALL.to_string())
            }
            Way::Packet { tnc, port, to, via } => {
                let to = gateway(to)?;
                let via = via.iter().map(|v| v.trim().to_ascii_uppercase());
                let via: Vec<String> = via.filter(|v| !v.is_empty()).collect();
                show(&format!("calling {to}"), 0, 0);
                (ways::packet(*tnc, *port, &call, &to, &via, stop)?, to)
            }
            Way::Modem { addr, to } => {
                let to = gateway(to)?;
                show(&format!("calling {to}"), 0, 0);
                (ways::modem(*addr, &call, &to, stop)?, to)
            }
        };
        let password = own.password.clone();
        let own = Account { call, password };
        Ok((wire, Caller { own, also, to }, claim))
    };
    match opened() {
        Ok((wire, caller, _claim)) => session::run(wire, &caller, &mut Desk { book, show }),
        Err(why) => (Summary::default(), Err(why)),
    }
}

/// What the window can ask. Only `connect` leads to a connection or a
/// transmission, once for each time. It holds a password, so it has no `Debug`.
#[derive(Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Ask {
    /// Show everything again.
    Look,
    Internet {
        on: bool,
    },
    Write(Draft),
    Position {
        call: String,
        lat: f64,
        lon: f64,
        comment: String,
    },
    Seen {
        number: u32,
    },
    Again {
        number: u32,
    },
    Remove {
        number: u32,
    },
    Save {
        number: u32,
        index: usize,
        path: PathBuf,
    },
    Connect {
        #[serde(flatten)]
        way: Way,
        /// Its password is kept only until the session ends.
        #[serde(flatten)]
        own: Account,
        #[serde(default)]
        also: Vec<Account>,
    },
    Stop,
}

/// What a session does now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Doing {
    pub what: String,
    pub done: usize,
    pub total: usize,
}

/// Everything as the window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct View {
    #[serde(flatten)]
    pub list: List,
    pub doing: Option<Doing>,
    /// How the last session went.
    pub ended: Option<String>,
    pub problem: Option<String>,
}

/// One line about a session that ended.
#[must_use]
pub fn said(summary: Summary) -> String {
    let Summary {
        sent,
        received,
        left,
    } = summary;
    let left = match left {
        0 => String::new(),
        left => format!(", {left} left at the gateway"),
    };
    format!("{sent} sent, {received} received{left}")
}

type Show = Box<dyn FnMut(View) + Send>;

struct Shared {
    book: Book,
    stop: AtomicBool,
    now: Mutex<(Option<Doing>, Option<String>, Option<String>)>,
    show: Mutex<Show>,
}

impl Shared {
    fn show(&self) {
        // One after the other, so that the newest is shown last.
        let mut show = self.show.lock().unwrap_or_else(PoisonError::into_inner);
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        let (doing, ended, problem) = now.clone();
        drop(now);
        let (list, unreadable) = match self.book.list() {
            Ok(list) => (list, None),
            Err(why) => (List::default(), Some(why)),
        };
        show(View {
            list,
            doing,
            ended,
            problem: unreadable.or(problem),
        });
    }
}

/// The messages for a window, with a session on a thread of its own.
pub struct Worker {
    shared: Arc<Shared>,
    session: Mutex<Option<JoinHandle<()>>>,
}

impl Worker {
    /// Use the folder `dir`, and pass each change to `show`.
    ///
    /// # Errors
    ///
    /// The folder cannot be used.
    pub fn start(dir: &Path, show: impl FnMut(View) + Send + 'static) -> Result<Self, String> {
        Ok(Self {
            shared: Arc::new(Shared {
                book: Book::open(dir)?,
                stop: AtomicBool::new(false),
                now: Mutex::default(),
                show: Mutex::new(Box::new(show)),
            }),
            session: Mutex::new(None),
        })
    }

    /// A message with its text.
    ///
    /// # Errors
    ///
    /// There is no such message.
    pub fn read(&self, number: u32) -> Result<Message, String> {
        self.shared.book.read(number)
    }

    /// Whether no session is under way.
    pub fn is_over(&self) -> bool {
        let session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        session.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Do one thing. A session goes on after this returns.
    ///
    /// # Errors
    ///
    /// What went wrong, for the operator.
    pub fn ask(&self, ask: Ask) -> Result<(), String> {
        let book = &self.shared.book;
        let done = match ask {
            Ask::Look => Ok(()),
            Ask::Internet { on } => book.allow_internet(on),
            Ask::Write(draft) => book.write(&draft).map(|_| ()),
            Ask::Position {
                call,
                lat,
                lon,
                comment,
            } => book.position(&call, lat, lon, &comment).map(|_| ()),
            Ask::Seen { number } => book.seen(number),
            Ask::Again { number } => book.again(number),
            Ask::Remove { number } => book.remove(number),
            Ask::Save {
                number,
                index,
                path,
            } => book.save(number, index, &path),
            Ask::Connect { way, own, also } => self.connect(way, own, also),
            Ask::Stop => {
                self.shared.stop.store(true, Ordering::SeqCst);
                Ok(())
            }
        };
        self.shared.show();
        done
    }

    fn connect(&self, way: Way, own: Account, also: Vec<Account>) -> Result<(), String> {
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        if session.as_ref().is_some_and(|s| !s.is_finished()) {
            return Err("a Winlink session is under way already".into());
        }
        self.shared.stop.store(false, Ordering::SeqCst);
        let set = |shared: &Shared, now| {
            *shared.now.lock().unwrap_or_else(PoisonError::into_inner) = now;
        };
        set(&self.shared, (Some(Doing::default()), None, None));
        let shared = Arc::clone(&self.shared);
        *session = Some(thread::spawn(move || {
            let mut shown: Option<(String, Instant)> = None;
            let show = |what: &str, done: usize, total: usize| {
                let recent = |(last, at): &(String, Instant)| last == what && at.elapsed() < SHOW;
                if shown.as_ref().is_some_and(recent) {
                    return;
                }
                shown = Some((what.into(), Instant::now()));
                let what = what.to_string();
                set(&shared, (Some(Doing { what, done, total }), None, None));
                shared.show();
            };
            let (summary, result) = connect(&shared.book, &way, &own, &also, &shared.stop, show);
            set(&shared, (None, Some(said(summary)), result.err()));
            shared.show();
        }));
        Ok(())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        let session = self
            .session
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = session.take() {
            let _ = session.join();
        }
    }
}
