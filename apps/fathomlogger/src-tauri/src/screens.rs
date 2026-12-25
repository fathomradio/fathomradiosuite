//! The map, the spot list and the log on other screens while the window is open. Off
//! until the operator turns it on. The page itself is in `fathomlogger-screens`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fathomlogger_screens::{Contact, Line, Log, Screens, Show, View, DEFAULT_PORT};

use crate::desk::{Desk, Row};

/// The running page, and the folder that remembers the accepted screens.
pub struct Wall {
    dir: PathBuf,
    running: Mutex<Option<Screens>>,
}

/// `192.168.1.20` or `192.168.1.20:7340`.
fn address(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    text.parse()
        .or_else(|_| {
            text.parse::<IpAddr>()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        })
        .map_err(|_| "type an address such as 192.168.1.20:7340".to_string())
}

/// `usual`, or the next of its ten ports that is free, so that another copy of
/// the logger on this computer is offered one of its own. What is typed in is
/// taken as it is.
pub fn free_port(usual: SocketAddr) -> SocketAddr {
    (0..10)
        .map(|more| SocketAddr::new(usual.ip(), usual.port() + more))
        .find(|at| std::net::TcpListener::bind(at).is_ok())
        .unwrap_or(usual)
}

/// This computer alone comes first, then its private addresses.
pub fn addresses() -> Vec<String> {
    std::iter::once(IpAddr::from(Ipv4Addr::LOCALHOST))
        .chain(fathomlogger_live::own_addresses())
        .map(|ip| free_port(SocketAddr::new(ip, DEFAULT_PORT)).to_string())
        .collect()
}

fn contact(row: Row) -> Contact {
    Contact {
        date: row.date,
        time: row.time,
        call: row.call,
        band: row.band,
        mode: row.mode,
        sent: row.rst_sent,
        received: row.rst_rcvd,
        place: row.their_ref,
    }
}

/// The logbook of `desk`, for a screen that shows it.
pub fn log_of(desk: Arc<Desk>) -> Log {
    Box::new(move |text, most| {
        let found = desk.find(text, None, most)?;
        Ok(found.into_iter().map(contact).collect())
    })
}

impl Wall {
    /// `path` is the log's file.
    pub fn open(path: &std::path::Path) -> Self {
        Self {
            dir: path.with_file_name("screens"),
            running: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Screens>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, act: impl FnOnce(&Screens) -> T) -> Result<T, String> {
        let running = self.lock();
        running
            .as_ref()
            .map(act)
            .ok_or_else(|| "the screens are off".into())
    }

    /// Listen at `at`, in place of what ran.
    pub fn start(&self, at: &str, log: Log) -> Result<(), String> {
        let at = address(at)?;
        let mut running = self.lock();
        *running = None;
        *running = Some(Screens::start(at, &self.dir, log)?);
        Ok(())
    }

    pub fn stop(&self) {
        *self.lock() = None;
    }

    pub fn view(&self) -> Option<View> {
        self.lock().as_ref().map(Screens::view)
    }

    pub fn show(&self, map: Option<String>, spots: Vec<Line>) -> Result<(), String> {
        self.with(|s| s.show(map, spots))?
    }

    pub fn invite(&self, open: bool) -> Result<(), String> {
        self.with(|s| s.invite(open))?
    }

    pub fn decide(&self, id: &str, accept: bool) -> Result<(), String> {
        if self.with(|s| s.decide(id, accept))? {
            Ok(())
        } else {
            Err("this screen no longer asks".into())
        }
    }

    pub fn choose(&self, id: &str, show: Show) -> Result<(), String> {
        if self.with(|s| s.choose(id, show))? {
            Ok(())
        } else {
            Err("this screen is no longer here".into())
        }
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.with(|s| s.remove(id)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Log {
        Box::new(|_, _| Ok(Vec::new()))
    }

    #[test]
    fn nothing_is_shown_before_it_is_turned_on() {
        let dir = std::env::temp_dir().join(format!("fathom-wall-{}", std::process::id()));
        let wall = Wall::open(&dir.join("log.db"));
        assert!(wall.view().is_none() && !dir.exists());
        assert!(wall.show(None, Vec::new()).is_err() && wall.invite(true).is_err());
        assert!(wall.start("somewhere", none()).is_err() && wall.start("8.8.8.8", none()).is_err());
        wall.start("127.0.0.1:0", none()).unwrap();
        wall.show(None, Vec::new()).unwrap();
        assert!(wall.view().unwrap().fingerprint.is_none());
        assert!(wall.decide("1", true).is_err());
        wall.stop();
        assert!(wall.view().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn this_computer_is_offered_first() {
        assert!(addresses()[0].starts_with("127.0.0.1:73"));
        let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let usual = taken.local_addr().unwrap();
        if usual.port() < u16::MAX - 10 {
            let next = free_port(usual);
            assert!(next.ip() == usual.ip() && next.port() > usual.port());
        }
        drop(taken);
        assert_eq!(free_port(usual), usual);
        assert_eq!(address(" 192.168.1.20 ").unwrap().port(), DEFAULT_PORT);
    }
}
