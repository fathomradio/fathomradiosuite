//! The map, the spot list and the log on other screens while the window is open. Off
//! until the operator turns it on. The page itself is in `fathomlogger-screens`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fathomlogger_core::EntryLine;
use fathomlogger_screens::{
    Book, Contact, Dial, Entry, Line, Log, Screens, Show, View, Written, DEFAULT_PORT,
};

use crate::bus::RigView;
use crate::desk::{self, Desk, Logged, Row};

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

/// What a screen typed, as an entry line of the window.
fn line_of(entry: &Entry) -> Result<EntryLine, String> {
    let mhz = entry.mhz.replace(',', ".");
    let hz = mhz
        .parse::<f64>()
        .ok()
        .map(|mhz| (mhz * 1e6).round())
        .filter(|hz| (100_000.0..1e12).contains(hz))
        .ok_or("Type the frequency in MHz, such as 14.025")?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let hz = hz as u64;
    Ok(EntryLine {
        call: entry.call.clone(),
        freq_hz: Some(hz),
        mode: entry.mode.clone(),
        rst_sent: entry.sent.clone(),
        rst_rcvd: entry.received.clone(),
        their_ref: entry.place.clone(),
        comment: entry.note.clone(),
        ..EntryLine::default()
    })
}

/// Add what a screen typed to the logbook of `desk`, as the window would.
/// During a contest the exchange, the serial numbers and the score are the
/// window's, so nothing is added then.
pub fn write(desk: &Desk, contest: bool, entry: &Entry) -> Written {
    if contest {
        return Written::Refused(
            "A contest is open in FathomLogger. Log this contact there".into(),
        );
    }
    let about = |row: Row| {
        let time = row
            .time
            .get(..4)
            .map_or(row.time.clone(), |t| format!("{}:{}z", &t[..2], &t[2..]));
        format!("{} {} {} {} {time}", row.call, row.band, row.mode, row.date)
    };
    let logged = line_of(entry).and_then(|line| desk.log_in(&line, entry.again, desk::now(), None));
    match logged {
        Ok(Logged::Saved { row }) => Written::Saved(about(row)),
        Ok(Logged::Dupe { of }) => Written::Dupe(about(of)),
        Ok(Logged::Unsure { problem } | Logged::Refused { problem }) => {
            Written::Refused(problem.message)
        }
        Err(why) => Written::Refused(why),
    }
}

/// The radio for the form. A mode that names no contact mode stays empty.
pub fn dial_of(rig: &RigView) -> Option<Dial> {
    if rig.stale || rig.freq_hz == 0 {
        return None;
    }
    let mode = rig.mode.to_ascii_uppercase();
    let mode = match mode.as_str() {
        "USB" | "LSB" | "SSB" => "SSB",
        "FM" | "FMN" | "WFM" => "FM",
        "AM" => "AM",
        m if m.starts_with("CW") => "CW",
        m if m.starts_with("RTTY") => "RTTY",
        _ => "",
    };
    #[allow(clippy::cast_precision_loss)]
    let mhz = rig.freq_hz as f64 / 1e6;
    Some(Dial {
        mhz: format!("{mhz:.4}"),
        mode: mode.into(),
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
    pub fn start(&self, at: &str, book: Book) -> Result<(), String> {
        let at = address(at)?;
        let mut running = self.lock();
        *running = None;
        *running = Some(Screens::start(at, &self.dir, book)?);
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

    fn none() -> Book {
        Book {
            log: Box::new(|_, _| Ok(Vec::new())),
            write: Box::new(|_| panic!("nothing is added")),
            dial: Box::new(|| None),
        }
    }

    #[test]
    fn what_a_screen_typed_becomes_an_entry_line() {
        let entry = |mhz: &str| Entry {
            call: "K1ABC".into(),
            mhz: mhz.into(),
            mode: "CW".into(),
            place: "US-9999".into(),
            ..Entry::default()
        };
        let line = line_of(&entry("14,0253")).unwrap();
        assert_eq!(line.freq_hz, Some(14_025_300));
        assert_eq!(line.their_ref, "US-9999");
        for bad in ["", "20m", "-14", "0.05", "NaN", "inf"] {
            assert!(line_of(&entry(bad)).is_err(), "{bad}");
        }
        let rig = |mode: &str, stale| RigView {
            freq_hz: 14_025_300,
            mode: mode.into(),
            stale,
        };
        let dial = dial_of(&rig("CW-R", false)).unwrap();
        assert_eq!((dial.mhz.as_str(), dial.mode.as_str()), ("14.0253", "CW"));
        assert_eq!(dial_of(&rig("LSB", false)).unwrap().mode, "SSB");
        assert_eq!(dial_of(&rig("PKTUSB", false)).unwrap().mode, "");
        assert!(dial_of(&rig("CW", true)).is_none());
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
