// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Optional access to the station from paired devices on a private network.
//!
//! [`Gateway::start`] opens two listeners: a page for the operator on
//! loopback, and a page over TLS at one private address for devices the
//! operator accepted. See `docs/gateway-design.md` for the rules and why.
//!
//! The gateway reaches the station as a client on loopback, like any app. A
//! device can see the dial and, when the operator allows it, set the dial and
//! mode, turn the antenna, or hear a receiver of this computer and see its
//! waterfall. It can ask the station's own apps to send a
//! text. There is no message for keying, so no fault here can key by itself.

mod access;
mod aerial;
mod pages;
mod password;
mod receive;
mod station;

pub use aerial::{AerialOrder, Aerials};
pub use fathom_pairing::address;

use std::collections::HashSet;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use access::Access;
use fathom_pairing::http::{lock, Listener};
use fathom_pairing::nearby::{Announce, Service};
use fathom_pairing::registry::Registry;
use fathom_pairing::{identity, secret};
use pages::{Controls, Devices, Lan, SharedAccess, SharedStation};
use receive::Receive;
use station::Station;

/// The file that holds the link to the operator's page.
pub(crate) const LINK: &str = "controls-link.txt";
/// Where the operator's page is served unless told otherwise.
pub const DEFAULT_CONTROLS_PORT: u16 = 7321;

/// How to run the gateway.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// The private address devices connect to. See [`address::problem`].
    pub listen: SocketAddr,
    /// The operator's page. Loopback only.
    pub controls: SocketAddr,
    /// Where devices, the password's hash and the TLS key are kept.
    pub dir: PathBuf,
    /// Answer programs on that network that look for a station. Off unless
    /// the operator asks.
    pub announce: bool,
    /// The receive stream on this computer that devices can be let hear. Off
    /// unless the operator names one.
    pub receive: Option<SocketAddr>,
}

impl Options {
    /// Listen at `listen`, with the usual page, and the usual folder unless
    /// `dir` names one.
    ///
    /// # Errors
    ///
    /// This user has no folder for data.
    pub fn at(listen: SocketAddr, dir: Option<PathBuf>) -> Result<Self, String> {
        Ok(Self {
            listen,
            controls: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_CONTROLS_PORT)),
            dir: dir
                .or_else(default_dir)
                .ok_or("this user has no data folder; name one with --gateway-dir")?,
            announce: false,
            receive: None,
        })
    }

    /// Why these options cannot be used, whatever the network is now.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if !self.controls.ip().is_loopback() {
            return Some(format!(
                "the gateway's controls stay on this computer, not {}",
                self.controls
            ));
        }
        if let Some(addr) = self.receive.filter(|addr| !addr.ip().is_loopback()) {
            return Some(format!(
                "a receive stream is on this computer, not at {addr}"
            ));
        }
        address::problem(self.listen)
    }
}

/// The usual folder: `fathom/gateway` in the user's data folder.
#[must_use]
pub fn default_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|home| home.join(".local/share")))
    };
    base.map(|base| base.join("fathom").join("gateway"))
}

/// The link to the operator's page of a gateway that uses `dir`. It works once.
///
/// # Errors
///
/// No gateway has run with this folder, or this user may not read it.
pub fn controls_link(dir: &Path) -> io::Result<String> {
    std::fs::read_to_string(dir.join(LINK)).map(|text| text.trim().to_string())
}

pub(crate) struct Shared {
    pub(crate) listen: SocketAddr,
    pub(crate) started: Instant,
    pub(crate) dir: PathBuf,
    announce: bool,
    pub(crate) access: SharedAccess,
    pub(crate) station: SharedStation,
    pub(crate) receive: Option<Receive>,
    pub(crate) aerials: Arc<Aerials>,
    pub(crate) lan: Mutex<Lan>,
    /// Whether this computer has an address. Tests take one away.
    present: fn(IpAddr) -> bool,
}

/// A running gateway. Drop closes its listeners and connections.
pub struct Gateway {
    stop: Arc<AtomicBool>,
    watch: Option<JoinHandle<()>>,
    controls: Option<Listener>,
    shared: Arc<Shared>,
    link: String,
}

impl Gateway {
    /// Start beside the station that listens at `station` and takes what is
    /// wanted of its antenna from `aerials`.
    ///
    /// The operator's page opens even when the private address is not there, so
    /// it can say so and turn the gateway on later.
    ///
    /// # Errors
    ///
    /// The options are refused by [`Options::problem`], the folder cannot be
    /// used, or the operator's page could not be opened.
    pub fn start(
        options: &Options,
        station: SocketAddr,
        aerials: Arc<Aerials>,
    ) -> io::Result<Self> {
        Self::start_where(options, station, aerials, address::present)
    }

    fn start_where(
        options: &Options,
        station: SocketAddr,
        aerials: Arc<Aerials>,
        present: fn(IpAddr) -> bool,
    ) -> io::Result<Self> {
        if let Some(text) = options.problem() {
            return Err(io::Error::new(ErrorKind::InvalidInput, text));
        }
        let devices = Registry::open(&options.dir, "gateway")?;
        let shared = Arc::new(Shared {
            listen: options.listen,
            started: Instant::now(),
            dir: options.dir.clone(),
            announce: options.announce,
            access: Arc::new(Mutex::new(Access::new(devices))),
            station: Station::start(station)?,
            receive: options.receive.map(Receive::start).transpose()?,
            aerials,
            lan: Mutex::new(Lan {
                wanted: true,
                ..Lan::default()
            }),
            present,
        });
        // The page checks its own address, which is known once it is bound.
        let controls = free_port(options.controls)?;
        let site = Arc::new(Controls {
            shared: Arc::clone(&shared),
            addr: controls,
            link: Mutex::default(),
            browsers: Mutex::new(HashSet::new()),
        });
        let listener = Listener::start(controls, None, Arc::clone(&site) as _).map_err(|e| {
            io::Error::new(e.kind(), format!("gateway controls at {controls}: {e}"))
        })?;
        let link = site.new_link().map_err(io::Error::other)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (stop_thread, shared_thread) = (Arc::clone(&stop), Arc::clone(&shared));
        // The first look is made here, so the caller can say how it went.
        let mut lan = None;
        look(&shared, &mut lan);
        let watch = thread::Builder::new()
            .name("gateway-watch".into())
            .spawn(move || watch(&shared_thread, lan, &stop_thread))?;
        Ok(Self {
            stop,
            watch: Some(watch),
            controls: Some(listener),
            shared,
            link,
        })
    }

    /// The operator's page, with the key that opens it once.
    #[must_use]
    pub fn link(&self) -> &str {
        &self.link
    }

    /// The operator's page, without the key.
    #[must_use]
    pub fn controls_addr(&self) -> Option<SocketAddr> {
        self.controls.as_ref().map(Listener::addr)
    }

    /// Where devices connect, or why they cannot.
    ///
    /// # Errors
    ///
    /// The text says why the listener is closed.
    pub fn listening(&self) -> Result<SocketAddr, String> {
        let lan = lock(&self.shared.lan);
        if lan.on {
            Ok(self.shared.listen)
        } else {
            Err(lan
                .problem
                .clone()
                .unwrap_or_else(|| "turned off".to_string()))
        }
    }

    /// Why other programs cannot find the gateway, when they were meant to.
    #[must_use]
    pub fn hidden(&self) -> Option<String> {
        lock(&self.shared.lan).hidden.clone()
    }

    /// The certificate's SHA-256, in groups of four.
    #[must_use]
    pub fn fingerprint(&self) -> Option<String> {
        lock(&self.shared.lan).fingerprint.clone()
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.controls = None;
        if let Some(watch) = self.watch.take() {
            let _ = watch.join();
        }
    }
}

/// Port 0 asks for a free one, which tests use.
fn free_port(addr: SocketAddr) -> io::Result<SocketAddr> {
    if addr.port() != 0 {
        return Ok(addr);
    }
    std::net::TcpListener::bind(addr)?.local_addr()
}

/// The open listener, and what answers for it while it is open.
type Open = (Listener, Option<Announce>);

fn watch(shared: &Arc<Shared>, mut lan: Option<Open>, stop: &AtomicBool) {
    let mut next = Instant::now() + pages::LOOK;
    while !stop.load(Ordering::SeqCst) {
        if let Some(receive) = &shared.receive {
            receive.tidy();
        }
        // A press of the button should not wait a whole second.
        let changed = {
            let state = lock(&shared.lan);
            state.wanted != state.on
        };
        if changed || Instant::now() >= next {
            next = Instant::now() + pages::LOOK;
            look(shared, &mut lan);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Bring the listener in line with what the operator wants and the network
/// allows. When it has to close it stays closed until the operator acts.
fn look(shared: &Arc<Shared>, lan: &mut Option<Open>) {
    let wanted = lock(&shared.lan).wanted;
    let gone = !(shared.present)(shared.listen.ip());
    let problem = match (wanted, lan.is_some()) {
        (true, true) if gone => {
            *lan = None;
            lock(&shared.access)
                .devices
                .log("closed: the address went away", "", None);
            Some("This address went away, so every connection was closed".to_string())
        }
        (true, true) => return,
        (true, false) => match open_lan(shared) {
            Ok((listener, print)) => {
                let told = shared
                    .announce
                    .then(|| Announce::start(Service::Station, shared.listen));
                let (nearby, hidden) = match told {
                    Some(Ok(on)) => (Some(on), None),
                    Some(Err(e)) => (None, Some(e.to_string())),
                    None => (None, None),
                };
                *lan = Some((listener, nearby));
                let mut state = lock(&shared.lan);
                state.hidden = hidden;
                state.fingerprint = Some(print);
                state.on = true;
                state.problem = None;
                return;
            }
            Err(text) => Some(text),
        },
        (false, true) => {
            *lan = None;
            None
        }
        (false, false) => return,
    };
    let mut state = lock(&shared.lan);
    state.on = false;
    state.wanted = false;
    state.problem = problem;
}

fn open_lan(shared: &Arc<Shared>) -> Result<(Listener, String), String> {
    let addr = shared.listen;
    let identity = lock(&shared.access).devices.identity(addr.ip())?;
    let (tls, certificate) = identity::tls(&identity)?;
    let site = Arc::new(Devices {
        shared: Arc::clone(shared),
        addr,
        hashing: Mutex::new(()),
    });
    let listener = Listener::start(addr, Some(tls), site).map_err(|e| match e.kind() {
        ErrorKind::AddrNotAvailable => format!("this computer does not have {} now", addr.ip()),
        _ => format!("{addr}: {e}"),
    })?;
    Ok((listener, secret::fingerprint(&certificate)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::TcpStream;

    static HERE: AtomicBool = AtomicBool::new(true);

    fn until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn losing_the_address_closes_everything_until_the_operator_acts() {
        let dir = std::env::temp_dir().join(format!("fathom-gateway-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let listen = free_port("127.0.0.1:0".parse().unwrap()).unwrap();
        let options = Options {
            listen,
            controls: "127.0.0.1:0".parse().unwrap(),
            announce: false,
            receive: None,
            dir: dir.clone(),
        };
        // Nothing answers as the station, which the gateway must survive too.
        let station = free_port("127.0.0.1:0".parse().unwrap()).unwrap();
        let gateway = Gateway::start_where(&options, station, Arc::default(), |_| {
            HERE.load(Ordering::SeqCst)
        })
        .unwrap();
        assert_eq!(gateway.listening(), Ok(listen));
        let print = gateway.fingerprint();
        let mut held = TcpStream::connect(listen).unwrap();

        HERE.store(false, Ordering::SeqCst);
        until("closed", || gateway.listening().is_err());
        assert!(gateway.listening().unwrap_err().contains("went away"));
        held.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert!(matches!(held.read(&mut [0; 8]), Ok(0)), "still open");
        assert!(TcpStream::connect(listen).is_err());

        HERE.store(true, Ordering::SeqCst);
        thread::sleep(pages::LOOK + Duration::from_millis(500));
        assert!(gateway.listening().is_err(), "it must not open by itself");
        lock(&gateway.shared.lan).wanted = true;
        until("open again", || gateway.listening().is_ok());
        assert_eq!(gateway.fingerprint(), print, "the same certificate");
        drop(gateway);
        assert!(TcpStream::connect(listen).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
