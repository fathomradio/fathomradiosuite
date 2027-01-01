//! Who may send CW from the page, and when it must stop.
//!
//! Times are passed in, so the rules can be tested without waiting.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use fathom_core::SendSpeed;
use fathom_pairing::registry::{Holder, OpenCode, Registry, WaitingView};
use fathom_pairing::secret;
use fathomcw_keyer::{Keyer, Message, SendStatus, Sending, ToneOut};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::SendSetup;

/// An armed page not heard from for this long is disarmed, which stops at once.
pub(crate) const LOST: Duration = Duration::from_secs(3);

/// Nothing is kept beside the devices.
#[derive(Default, Serialize, Deserialize)]
struct Nothing {}

/// Opens the sound card that feeds the radio.
pub(crate) type Card = Arc<dyn Fn() -> Result<Box<dyn ToneOut>, String> + Send + Sync>;

/// A paired device that made a request.
#[derive(Clone)]
pub struct Caller {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) from: IpAddr,
    /// The operator lets it send CW.
    pub may_send: bool,
    here: watch::Receiver<()>,
}

impl Caller {
    /// Returns when the device is removed or the listener for devices closes.
    pub async fn gone(mut self) {
        while self.here.changed().await.is_ok() {}
    }
}

/// Who holds a key.
pub(crate) enum Who {
    Nobody,
    Waiting,
    Device(Caller),
}

/// The page that is armed.
struct Armed {
    device: String,
    name: String,
    /// Known only to the page that armed.
    session: String,
    heard: Instant,
    /// Number of the last text or stop. An order that arrives late, or twice,
    /// is not newer and does nothing.
    last: u64,
}

/// What the page shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageStatus {
    /// Another page or device that is armed.
    armed_by: Option<String>,
    /// Why this page is no longer armed.
    ended: Option<String>,
    /// Only for the page that armed.
    keyer: Option<SendStatus>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct DeviceView {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) may_send: bool,
    pub(crate) added: String,
    pub(crate) seen: Option<String>,
}

/// What the operator sees. It holds the open code and no key.
#[derive(Serialize)]
pub(crate) struct Overview {
    listen: SocketAddr,
    /// Why devices cannot connect now.
    problem: Option<String>,
    fingerprint: Option<String>,
    code: Option<OpenCode>,
    waiting: Vec<WaitingView>,
    devices: Vec<DeviceView>,
    /// Name of the device that is armed.
    armed: Option<String>,
    /// Why the list could not be saved.
    fault: Option<String>,
}

pub(crate) struct Desk {
    devices: Registry<Nothing>,
    /// Dropping one tells that device's open connections to close.
    here: HashMap<String, watch::Sender<()>>,
    sending: Sending,
    armed: Option<Armed>,
    ended: Option<(String, String)>,
    setup: SendSetup,
    card: Card,
    pub(crate) listen: SocketAddr,
    pub(crate) problem: Option<String>,
    pub(crate) fingerprint: Option<String>,
    /// The operator asks to open the listener again.
    pub(crate) reopen: bool,
}

impl Desk {
    pub(crate) fn open(
        dir: &Path,
        listen: SocketAddr,
        setup: SendSetup,
        card: Card,
    ) -> io::Result<Self> {
        Ok(Self {
            devices: Registry::open(dir, "devices")?,
            here: HashMap::new(),
            sending: Sending::default(),
            armed: None,
            ended: None,
            setup,
            card,
            listen,
            problem: Some("starting".into()),
            fingerprint: None,
            reopen: false,
        })
    }

    pub(crate) fn identity(&mut self) -> Result<fathom_pairing::store::Identity, String> {
        self.devices.identity(self.listen.ip())
    }

    pub(crate) fn who(&mut self, key: &str, from: IpAddr, now: Instant) -> Who {
        match self.devices.holder(key, now) {
            None => Who::Nobody,
            Some(Holder::Waiting) => Who::Waiting,
            Some(Holder::Device { id, name }) => {
                self.devices.seen(&id, now);
                let here = self
                    .here
                    .entry(id.clone())
                    .or_insert_with(|| watch::channel(()).0)
                    .subscribe();
                Who::Device(Caller {
                    may_send: self.may_send(&id),
                    id,
                    name,
                    from,
                    here,
                })
            }
        }
    }

    pub(crate) fn join(
        &mut self,
        code: &str,
        name: &str,
        from: IpAddr,
        now: Instant,
    ) -> Result<String, String> {
        self.devices.join(code, name, from, now)
    }

    fn may_send(&self, id: &str) -> bool {
        self.devices.device(id).is_some_and(|d| d.granted)
    }

    /// Arm for one page of `caller`. Returns the key that page must show.
    pub(crate) fn arm(
        &mut self,
        caller: &Caller,
        speed: SendSpeed,
        now: Instant,
    ) -> Result<String, String> {
        self.tick(now);
        // Asked again here, because it may have been taken back since.
        if !self.may_send(&caller.id) {
            return Err("The operator has not let this device send".into());
        }
        if let Some(armed) = &self.armed {
            return Err(format!("{} may already transmit", armed.name));
        }
        let session = secret::key()?;
        let card = Arc::clone(&self.card);
        // A new keyer each time, so nothing can be left over from before.
        // What other apps ask for is not this page's to send.
        self.sending.open(
            self.setup.config(speed),
            self.setup.station,
            false,
            move || card(),
            |line| tracing::info!("CW from the page: {line}"),
        )?;
        self.sending.with(|keyer| keyer.arm(true));
        self.armed = Some(Armed {
            device: caller.id.clone(),
            name: caller.name.clone(),
            session: session.clone(),
            heard: now,
            last: 0,
        });
        self.devices
            .log("was allowed to transmit", &caller.name, Some(caller.from));
        Ok(session)
    }

    /// The armed page, when `session` is its key and it may still send.
    fn page(&mut self, caller: &Caller, session: &str, now: Instant) -> Result<&mut Armed, String> {
        self.tick(now);
        match &mut self.armed {
            Some(armed) if armed.session == session && armed.device == caller.id => {
                armed.heard = now;
                Ok(armed)
            }
            _ => Err("Transmitting is not allowed on this page".into()),
        }
    }

    /// Also tells the listener that an armed page is still there.
    pub(crate) fn status(
        &mut self,
        caller: &Caller,
        session: Option<&str>,
        now: Instant,
    ) -> PageStatus {
        let mine = session.is_some_and(|s| self.page(caller, s, now).is_ok());
        PageStatus {
            armed_by: self
                .armed
                .as_ref()
                .filter(|_| !mine)
                .map(|armed| armed.name.clone()),
            ended: self
                .ended
                .as_ref()
                .filter(|(of, _)| !mine && Some(of.as_str()) == session)
                .map(|(_, why)| why.clone()),
            keyer: mine.then(|| self.sending.status()),
        }
    }

    pub(crate) fn text(
        &mut self,
        caller: &Caller,
        session: &str,
        number: u64,
        text: &str,
        label: &str,
        now: Instant,
    ) -> Result<(), String> {
        let page = self.page(caller, session, now)?;
        if number <= page.last {
            return Err("This text came too late and was not sent".into());
        }
        page.last = number;
        let message = Message {
            text: text.into(),
            label: label.into(),
            ..Message::default()
        };
        self.sending.with(|keyer| keyer.send(message));
        Ok(())
    }

    /// Stop at once. Texts numbered before it that arrive later are refused.
    pub(crate) fn stop(
        &mut self,
        caller: &Caller,
        session: &str,
        number: u64,
        now: Instant,
    ) -> Result<(), String> {
        let page = self.page(caller, session, now)?;
        page.last = page.last.max(number);
        self.sending.with(Keyer::stop);
        Ok(())
    }

    pub(crate) fn speed(
        &mut self,
        caller: &Caller,
        session: &str,
        speed: SendSpeed,
        now: Instant,
    ) -> Result<(), String> {
        self.page(caller, session, now)?;
        let mut result = Ok(());
        self.sending.with(|keyer| result = keyer.set_speed(speed));
        result
    }

    pub(crate) fn disarm(&mut self, caller: &Caller, session: &str, now: Instant) {
        if self.page(caller, session, now).is_ok() {
            self.end("transmitting is off");
        }
    }

    /// Stop at once, unkey and disarm. Nothing is kept to send later.
    pub(crate) fn end(&mut self, why: &str) {
        let Some(armed) = self.armed.take() else {
            return;
        };
        self.sending.close();
        tracing::info!("CW from the page ended: {why}");
        self.devices.log("stopped transmitting", &armed.name, None);
        self.ended = Some((armed.session, why.into()));
    }

    /// End an armed page that went quiet, or whose keyer gave up.
    pub(crate) fn tick(&mut self, now: Instant) {
        let Some(armed) = &self.armed else { return };
        if now.saturating_duration_since(armed.heard) > LOST {
            self.end("the listener lost contact with this page");
        } else if let Some(why) = self.sending.status().off {
            self.end(&why);
        }
    }

    /// Close every connection of every device.
    pub(crate) fn close(&mut self, why: &str) {
        self.end(why);
        self.here.clear();
    }

    // The operator's side.

    pub(crate) fn overview(&self, now: Instant) -> Overview {
        Overview {
            listen: self.listen,
            problem: self.problem.clone(),
            fingerprint: self.fingerprint.clone(),
            code: self.devices.open_code_view(now),
            waiting: self.devices.waiting(now),
            devices: self
                .devices
                .devices()
                .iter()
                .map(|d| DeviceView {
                    id: d.id.clone(),
                    name: d.name.clone(),
                    may_send: d.granted,
                    added: d.added.clone(),
                    seen: d.seen.clone(),
                })
                .collect(),
            armed: self.armed.as_ref().map(|armed| armed.name.clone()),
            fault: self.devices.fault().map(str::to_string),
        }
    }

    pub(crate) fn code(&mut self, on: bool, now: Instant) -> Result<(), String> {
        if on {
            self.devices.open_code(now)
        } else {
            self.devices.close_code();
            Ok(())
        }
    }

    pub(crate) fn decide(&mut self, id: &str, accept: bool, now: Instant) -> Result<(), String> {
        if self.devices.decide(id, accept, now) {
            Ok(())
        } else {
            Err("this device no longer waits".into())
        }
    }

    pub(crate) fn grant(&mut self, id: &str, on: bool) -> Result<(), String> {
        if !on {
            self.end_of(id, "the operator took back sending");
        }
        let name = self.name(id);
        if !self.devices.grant(id, on) {
            return Err("there is no such device".into());
        }
        let what = if on {
            "sending allowed"
        } else {
            "sending taken back"
        };
        self.devices.log(what, &name, None);
        Ok(())
    }

    pub(crate) fn remove(&mut self, id: &str) -> Result<(), String> {
        self.end_of(id, "the operator removed this device");
        self.here.remove(id);
        if self.devices.remove(id) {
            Ok(())
        } else {
            Err("there is no such device".into())
        }
    }

    fn end_of(&mut self, id: &str, why: &str) {
        if self.armed.as_ref().is_some_and(|armed| armed.device == id) {
            self.end(why);
        }
    }

    fn name(&self, id: &str) -> String {
        self.devices
            .device(id)
            .map(|d| d.name.clone())
            .unwrap_or_default()
    }
}
