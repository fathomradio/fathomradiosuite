//! The listener's page over TLS for paired devices, and sending CW from it.
//!
//! It is off until `pair` names one private address of this computer. A device
//! joins with a one-time code, then waits until the operator accepts it with
//! `fathom devices`. It can only look, until the operator lets it send. Then a
//! page of it must be armed, one at a time, and must keep in touch: a page
//! that goes quiet is stopped at once and never resumes.
//!
//! Sending exists only here. The plain HTTP port has no path for it, with or
//! without the API token.

mod control;
mod desk;
mod devices;
mod lan;

pub use desk::Caller;
pub use devices::{run as run_devices, DevicesArgs};

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Once};
use std::thread;
use std::time::{Duration, Instant};

use axum::Router;
use fathom_core::SendSpeed;
use fathom_pairing::address;
use fathomcw_keyer::{open_output, KeyOn, KeyerConfig};
use parking_lot::Mutex;
use serde::Deserialize;

use desk::{Card, Desk};

/// How often an armed page is checked for silence.
const TICK: Duration = Duration::from_millis(100);

/// How the page's CW reaches the radio. The operator sets it on this computer;
/// a page can change only the speed.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SendSetup {
    /// Sound card output that feeds the radio, or the system's own.
    pub audio_out: Option<String>,
    /// Serial port whose control line closes the radio's key, in place of the
    /// tone. The radio is in CW then.
    pub key_port: Option<String>,
    /// The line of `key_port` that closes the key.
    pub key_line: KeyOn,
    pub pitch_hz: f32,
    pub level: f32,
    pub ptt_lead_ms: u64,
    pub ptt_tail_ms: u64,
    /// Longest the transmitter may stay keyed.
    pub max_tx_s: u64,
    /// The station service on this computer.
    pub station: SocketAddr,
}

impl Default for SendSetup {
    fn default() -> Self {
        Self {
            audio_out: None,
            key_port: None,
            key_line: KeyOn::default(),
            pitch_hz: 600.0,
            level: 0.5,
            ptt_lead_ms: 100,
            ptt_tail_ms: 150,
            max_tx_s: 60,
            station: SocketAddr::from((Ipv4Addr::LOCALHOST, 7311)),
        }
    }
}

impl SendSetup {
    fn config(&self, speed: SendSpeed) -> KeyerConfig {
        KeyerConfig {
            speed,
            pitch_hz: self.pitch_hz,
            level: self.level,
            lead: Duration::from_millis(self.ptt_lead_ms),
            tail: Duration::from_millis(self.ptt_tail_ms),
            max_key: Duration::from_secs(self.max_tx_s),
        }
    }

    fn problem(&self) -> Option<&'static str> {
        if !(self.level > 0.0 && self.level <= 1.0) {
            Some("level must be above 0 and at most 1")
        } else if !(100.0..=3_000.0).contains(&self.pitch_hz) {
            Some("pitch_hz must be 100 to 3000")
        } else if self.ptt_lead_ms.max(self.ptt_tail_ms) > 2_000 {
            Some("ptt_lead_ms and ptt_tail_ms must be at most 2000")
        } else if !(1..=600).contains(&self.max_tx_s) {
            Some("max_tx_s must be 1 to 600")
        } else if !self.station.ip().is_loopback() {
            Some("the station must be on this computer")
        } else {
            None
        }
    }
}

/// The `[pair]` settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// The private address devices connect to.
    pub listen: SocketAddr,
    /// Where the devices and the TLS key are kept.
    pub dir: PathBuf,
    pub send: SendSetup,
}

impl Options {
    /// Why these options cannot be used, whatever the network is now.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.listen.port() == 0 {
            return Some("pair needs a port, such as 192.168.1.20:8788".into());
        }
        address::problem(self.listen).or_else(|| self.send.problem().map(|p| format!("send: {p}")))
    }
}

/// The usual folder for the devices.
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
    base.map(|base| base.join("fathom").join("listener"))
}

/// The devices and the page's keyer. Copies share them.
#[derive(Clone)]
pub struct Paired {
    desk: Arc<Mutex<Desk>>,
    dir: PathBuf,
}

impl Paired {
    /// Read the devices. Nothing is opened yet and nothing is armed.
    ///
    /// # Errors
    ///
    /// The options are refused by [`Options::problem`], or the folder cannot
    /// be used.
    pub fn open(options: &Options) -> io::Result<Self> {
        let send = options.send.clone();
        Self::open_with(
            options,
            Arc::new(move || {
                open_output(
                    send.key_port.as_deref(),
                    send.key_line,
                    send.audio_out.as_deref(),
                )
            }),
        )
    }

    fn open_with(options: &Options, card: Card) -> io::Result<Self> {
        if let Some(text) = options.problem() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, text));
        }
        // A crash unkeys. On a signal `stop` is called, and a kill drops the
        // link to the station, which unkeys.
        static PANIC: Once = Once::new();
        PANIC.call_once(fathom_rig::release_on_panic);
        let desk = Desk::open(&options.dir, options.listen, options.send.clone(), card)?;
        let desk = Arc::new(Mutex::new(desk));
        // A thread of its own, so that a busy server cannot hold it up.
        let watched = Arc::downgrade(&desk);
        thread::Builder::new()
            .name("page-watch".into())
            .spawn(move || {
                while let Some(desk) = watched.upgrade() {
                    desk.lock().tick(Instant::now());
                    drop(desk);
                    thread::sleep(TICK);
                }
            })?;
        Ok(Self {
            desk,
            dir: options.dir.clone(),
        })
    }

    /// Stop sending at once and unkey.
    pub fn stop(&self) {
        self.desk.lock().close("the listener stopped");
    }

    /// Serve `app` to paired devices, and the operator's commands, for good.
    ///
    /// # Errors
    ///
    /// The commands' port or file could not be opened.
    pub async fn serve(self, app: Router) -> io::Result<()> {
        let control = control::listen(&self).await?;
        tokio::select! {
            never = control => never,
            () = lan::keep_open(&self, app) => Ok(()),
        }
    }

    /// Use the desk away from the async threads: it may wait for the station.
    async fn ask<T: Send + 'static>(&self, act: impl FnOnce(&mut Desk) -> T + Send + 'static) -> T {
        let desk = Arc::clone(&self.desk);
        tokio::task::spawn_blocking(move || act(&mut desk.lock()))
            .await
            .expect("the desk panicked")
    }
}

#[cfg(test)]
mod tests;
