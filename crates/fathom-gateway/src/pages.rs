// SPDX-License-Identifier: GPL-2.0-or-later

//! The two sites: one for paired devices, one for the operator on this
//! computer.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fathom_ipc::{LogAdded, LogAsk, MessageKind};
use fathom_pairing::http::{lock, Reply, Request, Site};
use fathom_pairing::{secret, store};
use qrcode::render::svg;
use qrcode::QrCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::access::{Access, Guest, May, PASSWORD_LENGTH, SESSION_LIFE};
use crate::aerial::AerialOrder;
use crate::password;
use crate::station::{AerialView, Heard, Message, Order, Piece, Station, Text, View, ORDER_LIFE};
use crate::{Shared, LINK};

const HTML: &str = "text/html; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const STYLE: &str = include_str!("web/gateway.css");

const NOT_FOUND: &str = "404 Not Found";
const BAD: &str = "400 Bad Request";
const FORBIDDEN: &str = "403 Forbidden";
const WAIT: &str = "429 Too Many Requests";

/// Words may reach the station this long after they were spoken. A page knows
/// the station's clock only as well as its answers are quick.
const SPOKEN_LATE_MS: i128 = 900;
const SPOKEN_AHEAD_MS: i128 = 200;

/// A browser keeps a cookie at most 400 days.
const DEVICE_COOKIE_S: u64 = 400 * 24 * 60 * 60;

fn body<T: DeserializeOwned>(request: &Request) -> Result<T, Reply> {
    serde_json::from_slice(&request.body)
        .map_err(|_| Reply::say(BAD, "This request was not understood"))
}

/// What is wrong with where a request says it comes from. The Host stops a
/// website that points its own name here. The Origin stops one that sends a
/// form.
fn misplaced(request: &Request, scheme: &str, hosts: &[String]) -> Option<Reply> {
    if !hosts.contains(&request.host) {
        return Some(Reply::say(
            "421 Misdirected Request",
            "Open this page at the station's own address",
        ));
    }
    match request.method.as_str() {
        "GET" | "HEAD" => None,
        "POST" => {
            let own = format!("{scheme}://{}", request.host);
            if request.origin.as_deref() != Some(&own) || !request.json {
                return Some(Reply::say(FORBIDDEN, "This did not come from this page"));
            }
            None
        }
        _ => Some(Reply::say("405 Method Not Allowed", "Not allowed")),
    }
}

// ---------------------------------------------------------------- devices

pub(crate) const DEVICE_COOKIE: &str = "__Host-fathom";

/// What paired devices on the private network reach.
pub(crate) struct Devices {
    pub shared: Arc<Shared>,
    pub addr: SocketAddr,
    /// One password check at a time: each takes memory and a moment.
    pub hashing: Mutex<()>,
}

#[derive(Deserialize)]
struct Join {
    code: String,
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct Password {
    password: String,
}

#[derive(Deserialize)]
struct Tune {
    hz: u64,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    filter_hz: Option<i32>,
    /// The `stamp` of the newest status the page had.
    stamp: u64,
}

/// What a device wants of the antenna.
#[derive(Deserialize)]
struct Aerial {
    #[serde(rename = "do")]
    wants: AerialWish,
    #[serde(default)]
    azimuth: f64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    stamp: u64,
}

#[derive(PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AerialWish {
    Turn,
    Stop,
    Choose,
}

#[derive(Deserialize)]
struct Send {
    kind: MessageKind,
    text: String,
    #[serde(default)]
    wpm: Option<u16>,
    stamp: u64,
}

/// A piece of a voice. The first one is the press of the button.
#[derive(Deserialize)]
struct Talk {
    press: String,
    n: u32,
    #[serde(default)]
    sound: String,
    #[serde(default)]
    last: bool,
    /// When it was spoken, on the clock of `stamp`.
    at: u64,
}

#[derive(Deserialize)]
struct Switch {
    on: bool,
}

#[derive(Serialize)]
struct Status {
    state: &'static str,
    name: Option<String>,
    /// Who the operator says uses it.
    operator: Option<String>,
    may_tune: bool,
    tuning: bool,
    may_listen: bool,
    /// It can stop the station, as every device the operator accepted.
    may_stop: bool,
    may_send: bool,
    may_log: bool,
    /// It is armed to send.
    sending: bool,
    /// A program at the station sends the voice of a device.
    voice: bool,
    /// Its last text, and what became of it.
    message: Option<Message>,
    /// What the station's apps read off the air, for a device that may listen
    /// or send.
    heard: Vec<Heard>,
    /// The receiver answers. It is asked only while someone listens.
    receiver: bool,
    stamp: u64,
    station: Option<View>,
    /// None for a device that may not use it.
    aerial: Option<AerialView>,
    aerial_said: String,
}

fn device_cookie(key: &str, seconds: u64) -> String {
    format!("{DEVICE_COOKIE}={key}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={seconds}")
}

impl Devices {
    fn guest(&self, request: &Request) -> Option<Guest> {
        let key = request.cookie(DEVICE_COOKIE)?;
        lock(&self.shared.access).who(key, Instant::now())
    }

    fn stamp(&self) -> u64 {
        u64::try_from(self.shared.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn status(&self, guest: Option<Guest>) -> Reply {
        let now = Instant::now();
        let mut status = Status {
            state: "out",
            name: None,
            operator: None,
            may_tune: false,
            tuning: false,
            may_listen: false,
            may_stop: false,
            may_send: false,
            may_log: false,
            sending: false,
            voice: false,
            message: None,
            heard: Vec::new(),
            receiver: false,
            stamp: self.stamp(),
            station: None,
            aerial: None,
            aerial_said: String::new(),
        };
        let mut access = lock(&self.shared.access);
        match guest {
            None => return Reply::json(&status),
            Some(Guest::Waiting) => {
                status.state = "waiting";
                return Reply::json(&status);
            }
            Some(Guest::Password) => status.state = "in",
            Some(Guest::Device { id, name }) => {
                access.heard(&id, now);
                status.state = "in";
                status.name = Some(name);
                status.may_stop = true;
                status.operator = access.operator_name(&id);
                status.may_send = access.may(&id, May::Send);
                status.may_log = access.may(&id, May::Log);
                if status.may_send {
                    status.sending = access.is_armed(&id, now);
                    status.voice = self.shared.station.takes_voice();
                    status.message = self.shared.station.message(&id);
                }
                if status.may_send || access.may_listen(&id) {
                    status.heard = self.shared.station.heard();
                }
                if access.may(&id, May::Aerial) {
                    self.shared.aerials.look();
                    status.aerial = self.shared.station.aerial();
                    status.aerial_said = self.shared.aerials.said();
                }
                status.may_tune = access.may_tune(&id);
                status.tuning = access.is_tuning(&id, now);
                if let Some(receive) = &self.shared.receive {
                    status.may_listen = access.may_listen(&id);
                    status.receiver = status.may_listen && receive.live();
                }
            }
        }
        let callsign = access.callsign();
        drop(access);
        status.station = self.shared.station.view(callsign);
        Reply::json(&status)
    }

    fn join(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let join: Join = body(request)?;
        let key = lock(&self.shared.access)
            .devices
            .join(&join.code, &join.name, from, Instant::now())
            .map_err(|text| Reply::say(FORBIDDEN, &text))?;
        Ok(Reply::done().with_cookie(device_cookie(&key, DEVICE_COOKIE_S)))
    }

    fn password(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let given: Password = body(request)?;
        let stored = lock(&self.shared.access)
            .try_password(from, Instant::now())
            .map_err(|text| Reply::say(WAIT, &text))?;
        let fits = {
            let _one = lock(&self.hashing);
            PASSWORD_LENGTH.contains(&given.password.chars().count())
                && password::password_fits(&given.password, &stored)
        };
        let mut access = lock(&self.shared.access);
        if !fits {
            access.password_wrong(from);
            return Err(Reply::say(FORBIDDEN, "This password is wrong"));
        }
        let key = access
            .password_right(&stored, from, Instant::now())
            .map_err(|text| Reply::say(FORBIDDEN, &text))?;
        Ok(Reply::done().with_cookie(device_cookie(&key, SESSION_LIFE.as_secs())))
    }

    /// Only a device can tune: a password session never gets here.
    fn device(&self, request: &Request) -> Result<String, Reply> {
        match self.guest(request) {
            Some(Guest::Device { id, .. }) => Ok(id),
            _ => Err(Reply::say(FORBIDDEN, "This device can only view")),
        }
    }

    /// An order that was held up on the way, or from a page that has not heard
    /// from the station for too long, is not used. The operator may have
    /// changed things since.
    fn in_time(&self, stamp: u64) -> Result<(), Reply> {
        let life = u64::try_from(ORDER_LIFE.as_millis()).unwrap_or(u64::MAX);
        match self.stamp().checked_sub(stamp) {
            Some(age) if age <= life => Ok(()),
            _ => Err(Reply::say("409 Conflict", "This came too late. Try again")),
        }
    }

    /// Turn the antenna once, stop it, or choose one. Every press is an order
    /// of its own, so there is nothing to turn on before.
    fn aerial(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let aerial: Aerial = body(request)?;
        let conflict = |text: &str| Reply::say("409 Conflict", text);
        let by = {
            let mut access = lock(&self.shared.access);
            let now = Instant::now();
            access.heard(&id, now);
            if !access.may(&id, May::Aerial) {
                return Err(Reply::say(FORBIDDEN, "This device may not use the antenna"));
            }
            if !access.count_tune(&id, now) {
                return Err(Reply::say(WAIT, "Too many changes at once"));
            }
            access.who_uses(&id)
        };
        let order = match aerial.wants {
            AerialWish::Stop => AerialOrder::Stop,
            AerialWish::Turn if (0.0..360.0).contains(&aerial.azimuth) => {
                AerialOrder::Turn(aerial.azimuth)
            }
            AerialWish::Turn => {
                return Err(Reply::say(BAD, "Type a bearing from 0 to 359 degrees"))
            }
            AerialWish::Choose => AerialOrder::Choose(aerial.name),
        };
        let view = self
            .shared
            .station
            .aerial()
            .ok_or_else(|| conflict("The station has no antenna to turn or choose"))?;
        if order != AerialOrder::Stop {
            self.in_time(aerial.stamp)?;
        }
        view.fits(&order).map_err(conflict)?;
        if matches!(order, AerialOrder::Choose(_))
            && self
                .shared
                .station
                .view(None)
                .is_none_or(|v| v.transmitting)
        {
            return Err(conflict("The radio is transmitting"));
        }
        self.shared
            .aerials
            .order(order, &by)
            .map_err(|text| conflict(&text))?;
        Ok(Reply::done())
    }

    fn tuning(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let switch: Switch = body(request)?;
        let mut access = lock(&self.shared.access);
        access.heard(&id, Instant::now());
        if access.set_tuning(&id, switch.on) {
            Ok(Reply::done())
        } else {
            Err(Reply::say(FORBIDDEN, "This device can only view"))
        }
    }

    fn tune(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let tune: Tune = body(request)?;
        let order = Order::new(tune.hz, tune.mode.as_deref(), tune.filter_hz)
            .map_err(|text| Reply::say(BAD, &text))?;
        self.in_time(tune.stamp)?;
        {
            let now = Instant::now();
            let mut access = lock(&self.shared.access);
            if !access.is_tuning(&id, now) {
                return Err(Reply::say(FORBIDDEN, "Press Allow tuning first"));
            }
            if !access.count_tune(&id, now) {
                return Err(Reply::say(WAIT, "Too many changes at once"));
            }
        }
        let access = Arc::clone(&self.shared.access);
        let allowed = move || lock(&access).is_tuning(&id, Instant::now());
        self.shared
            .station
            .tune(order, Box::new(allowed))
            .map_err(|text| Reply::say("409 Conflict", &text))?;
        Ok(Reply::done())
    }

    /// Arm or disarm the device. A text that goes out ends when it is disarmed.
    fn sending(&self, request: &Request) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let switch: Switch = body(request)?;
        let mut access = lock(&self.shared.access);
        let now = Instant::now();
        access.heard(&id, now);
        if switch.on {
            access
                .arm(&id, now)
                .map_err(|text| Reply::say(FORBIDDEN, text))?;
        } else {
            access.disarm(&id);
        }
        Ok(Reply::done())
    }

    /// Ask the station's apps to send one text. The app has to be armed at the
    /// station, too, and takes the transmitter as for any other text. When the
    /// device is not heard any more, the text is stopped.
    fn send(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let send: Send = body(request)?;
        self.in_time(send.stamp)?;
        let by = {
            let now = Instant::now();
            let mut access = lock(&self.shared.access);
            if !access.is_armed(&id, now) {
                return Err(Reply::say(FORBIDDEN, "Press Allow transmitting first"));
            }
            access.sends(&id, now);
            access.who_uses(&id)
        };
        let text = Text {
            kind: send.kind,
            text: send.text.trim().to_string(),
            wpm: send.wpm,
            device: id.clone(),
            by: by.clone(),
        };
        let access = Arc::clone(&self.shared.access);
        let allowed = move || lock(&access).is_armed(&id, Instant::now());
        self.shared
            .station
            .send(text, Box::new(allowed))
            .map_err(|text| Reply::say("409 Conflict", &text))?;
        lock(&self.shared.access)
            .devices
            .log("sent a text", &by, Some(from));
        Ok(Reply::done())
    }

    /// Pass on a piece of the operator's voice. What was spoken too long ago
    /// is not sent, and ends the over: nobody should hear a word late, in the
    /// middle of an answer. It is not taken up again.
    fn talk(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let talk: Talk = body(request)?;
        if talk.press.is_empty() || talk.press.len() > 40 {
            return Err(Reply::say(BAD, "This request was not understood"));
        }
        let now = Instant::now();
        let by = {
            let mut access = lock(&self.shared.access);
            access.heard(&id, now);
            if !access.is_armed(&id, now) {
                return Err(Reply::say(FORBIDDEN, "Press Allow transmitting first"));
            }
            if talk.n == 0 {
                access.sends(&id, now);
            }
            access.who_uses(&id)
        };
        let age = i128::from(self.stamp()) - i128::from(talk.at);
        if !(-SPOKEN_AHEAD_MS..=SPOKEN_LATE_MS).contains(&age) {
            self.shared.station.hush(&id);
            return Err(Reply::say(
                "409 Conflict",
                "The connection is too slow to talk. Nothing more is sent",
            ));
        }
        let piece = Piece {
            press: talk.press,
            n: talk.n,
            sound: talk.sound,
            last: talk.last,
            device: id.clone(),
            by: by.clone(),
        };
        let first = piece.n == 0;
        let access = Arc::clone(&self.shared.access);
        let allowed = move || lock(&access).is_armed(&id, Instant::now());
        self.shared
            .station
            .talk(piece, Box::new(allowed))
            .map_err(|text| Reply::say("409 Conflict", &text))?;
        if first {
            lock(&self.shared.access)
                .devices
                .log("talked", &by, Some(from));
        }
        Ok(Reply::done())
    }

    /// The log, or one more contact in it. The logger has its own switch for
    /// both, and says what became of it.
    fn log(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let ask: LogAsk = body(request)?;
        let by = {
            let mut access = lock(&self.shared.access);
            let now = Instant::now();
            access.heard(&id, now);
            if !access.may(&id, May::Log) {
                return Err(Reply::say(FORBIDDEN, "This device may not use the log"));
            }
            access.who_uses(&id)
        };
        let access = Arc::clone(&self.shared.access);
        let allowed = move || lock(&access).may(&id, May::Log);
        let answer = self
            .shared
            .station
            .log(ask, Box::new(allowed))
            .map_err(|text| Reply::say("409 Conflict", &text))?;
        if matches!(answer.added, Some(LogAdded::Saved(_))) {
            lock(&self.shared.access)
                .devices
                .log("logged a contact", &by, Some(from));
        }
        Ok(Reply::json(&answer))
    }

    /// End its own text. It needs no arming.
    fn hush(&self, request: &Request) -> Result<Reply, Reply> {
        self.shared.station.hush(&self.device(request)?);
        Ok(Reply::done())
    }

    /// Stop everything. It needs no permission beyond being accepted, no
    /// fresh stamp and no turning on, because it only ends things. Someone
    /// with the shared password cannot: guests should not end a contest.
    fn stop(&self, request: &Request, from: IpAddr) -> Result<Reply, Reply> {
        let id = self.device(request)?;
        let name = lock(&self.shared.access).who_uses(&id);
        self.shared
            .station
            .stop(&name)
            .map_err(|text| Reply::say("409 Conflict", &text))?;
        lock(&self.shared.access)
            .devices
            .log("stopped the station", &name, Some(from));
        Ok(Reply::done())
    }

    /// Audio or lines of the waterfall from the number `from` on, or the
    /// newest for `new`. A password session never gets here.
    fn receive(&self, request: &Request, what: &str, from: &str) -> Result<Reply, Reply> {
        let not_found = || Reply::say(NOT_FOUND, "Not found");
        let from = match from {
            "new" => None,
            number => Some(number.parse().map_err(|_| not_found())?),
        };
        let receive = self.shared.receive.as_ref().ok_or_else(not_found)?;
        let Some(Guest::Device { id, .. }) = self.guest(request) else {
            return Err(Reply::say(FORBIDDEN, "This device may not listen"));
        };
        lock(&self.shared.access)
            .listens(&id, Instant::now())
            .map_err(|text| Reply::say(FORBIDDEN, text))?;
        let body = match what {
            "audio" => receive.audio(from),
            "lines" => receive.lines(from),
            _ => return Err(not_found()),
        };
        Ok(Reply {
            body,
            ..Reply::file("application/octet-stream", "")
        })
    }

    fn leave(&self, request: &Request) -> Reply {
        if let Some(Guest::Device { id, .. }) = self.guest(request) {
            lock(&self.shared.access).remove(&id);
        }
        Reply::done().with_cookie(device_cookie("", 0))
    }
}

impl Site for Devices {
    fn answer(&self, request: &Request, from: IpAddr) -> Reply {
        let mut hosts = vec![self.addr.to_string()];
        if self.addr.port() == 443 {
            // A browser leaves out the usual port.
            hosts.push(hosts[0].trim_end_matches(":443").to_string());
        }
        if let Some(reply) = misplaced(request, "https", &hosts) {
            return reply;
        }
        let post = request.method == "POST";
        let done = match (post, request.path.as_str()) {
            (false, "/") => Ok(Reply::file(HTML, include_str!("web/device.html"))),
            (false, "/device.js") => Ok(Reply::file(JS, include_str!("web/device.js"))),
            (false, "/log.js") => Ok(Reply::file(JS, include_str!("web/log.js"))),
            (false, "/talk.js") => Ok(Reply::file(JS, include_str!("web/talk.js"))),
            (false, "/gateway.css") => Ok(Reply::file(CSS, STYLE)),
            (false, "/status.json") => Ok(self.status(self.guest(request))),
            (true, "/join") => self.join(request, from),
            (true, "/password") => self.password(request, from),
            (true, "/tuning") => self.tuning(request),
            (true, "/tune") => self.tune(request),
            (true, "/stop") => self.stop(request, from),
            (true, "/aerial") => self.aerial(request),
            (true, "/sending") => self.sending(request),
            (true, "/send") => self.send(request, from),
            (true, "/talk") => self.talk(request, from),
            (true, "/log") => self.log(request, from),
            (true, "/hush") => self.hush(request),
            (true, "/leave") => Ok(self.leave(request)),
            (false, path) => match path.trim_start_matches('/').split_once('/') {
                Some((what, from)) => self.receive(request, what, from),
                None => Err(Reply::say(NOT_FOUND, "Not found")),
            },
            _ => Err(Reply::say(NOT_FOUND, "Not found")),
        };
        done.unwrap_or_else(|reply| reply)
    }

    fn known(&self, request: &Request) -> bool {
        self.guest(request).is_some()
    }
}

// --------------------------------------------------------------- operator

const CONTROLS_COOKIE: &str = "fathom-controls";
const MAX_BROWSERS: usize = 8;

/// The operator's page on this computer.
pub(crate) struct Controls {
    pub shared: Arc<Shared>,
    pub addr: SocketAddr,
    /// The key in the link, good once.
    pub link: Mutex<String>,
    /// Hashes of the keys of browsers that opened a link.
    pub browsers: Mutex<HashSet<String>>,
}

#[derive(Deserialize)]
struct Open {
    key: String,
}

#[derive(Deserialize)]
struct Answer {
    id: String,
    yes: bool,
}

#[derive(Deserialize)]
struct Grant {
    id: String,
    may: May,
    yes: bool,
}

#[derive(Deserialize)]
struct NewOperator {
    name: String,
}

#[derive(Deserialize)]
struct Give {
    id: String,
    operator: Option<String>,
}

#[derive(Deserialize)]
struct Remove {
    id: String,
}

#[derive(Deserialize)]
struct NewPassword {
    password: Option<String>,
}

#[derive(Deserialize)]
struct Callsign {
    callsign: Option<String>,
}

#[derive(Serialize)]
struct State {
    address: String,
    on: bool,
    /// Why it is off, when the operator did not turn it off.
    problem: Option<String>,
    fingerprint: Option<String>,
    /// There is a receiver that devices can be let hear.
    receive: bool,
    /// There is a rotator or a choice of antennas.
    aerial: bool,
    #[serde(flatten)]
    access: crate::access::Overview,
}

impl Controls {
    /// A fresh link, written to the file the operator can print again.
    pub(crate) fn new_link(&self) -> Result<String, String> {
        let key = secret::key()?;
        let link = format!("http://{}/#key={key}", self.addr);
        store::write_private(&self.shared.dir.join(LINK), format!("{link}\n").as_bytes())
            .map_err(|e| e.to_string())?;
        *lock(&self.link) = key;
        Ok(link)
    }

    fn open(&self, request: &Request) -> Result<Reply, Reply> {
        let open: Open = body(request)?;
        let failed = |text: String| Reply::say("500 Internal Server Error", &text);
        {
            let mut link = lock(&self.link);
            if link.is_empty() || secret::hash(&open.key) != secret::hash(&link) {
                return Err(Reply::say(
                    FORBIDDEN,
                    "This link was already used. Run fathom-stationd gateway-link for a new one",
                ));
            }
            link.clear();
        }
        self.new_link().map_err(failed)?;
        let key = secret::key().map_err(failed)?;
        let mut browsers = lock(&self.browsers);
        if browsers.len() >= MAX_BROWSERS {
            browsers.clear();
        }
        browsers.insert(secret::hash(&key));
        // It ends with the browser or the station, whichever stops first.
        Ok(Reply::done().with_cookie(format!(
            "{CONTROLS_COOKIE}={key}; Path=/; HttpOnly; SameSite=Strict"
        )))
    }

    fn state(&self) -> Reply {
        // The names of the antennas are read only while somebody looks.
        self.shared.aerials.look();
        let aerial = self.shared.station.aerial().is_some();
        let lan = lock(&self.shared.lan);
        let state = State {
            address: format!("https://{}/", self.shared.listen),
            on: lan.on,
            problem: lan.problem.clone(),
            fingerprint: lan.fingerprint.clone(),
            receive: self.shared.receive.is_some(),
            aerial,
            access: lock(&self.shared.access).overview(Instant::now()),
        };
        Reply::json(&state)
    }

    /// The address and the code for a phone's camera. The part after `#` stays
    /// in the browser. The fingerprint is for Fathom programs, which compare it
    /// themselves.
    fn qr(&self) -> Result<Reply, Reply> {
        let code = lock(&self.shared.access)
            .devices
            .code(Instant::now())
            .map(str::to_string)
            .ok_or_else(|| Reply::say(NOT_FOUND, "No code is open"))?;
        let print = lock(&self.shared.lan).fingerprint.clone();
        let print = print.unwrap_or_default().replace(' ', "");
        let text = format!("https://{}/#code={code}&sha256={print}", self.shared.listen);
        let qr = QrCode::new(text).map_err(|e| Reply::say(BAD, &e.to_string()))?;
        let image = qr.render::<svg::Color>().min_dimensions(240, 240).build();
        Ok(Reply::file("image/svg+xml", &image))
    }

    fn act(&self, request: &Request) -> Result<Reply, Reply> {
        let shared = &self.shared;
        let gone = |found: bool| {
            if found {
                Ok(Reply::done())
            } else {
                Err(Reply::say(NOT_FOUND, "This device is no longer here"))
            }
        };
        match request.path.as_str() {
            "/listen" => {
                let switch: Switch = body(request)?;
                lock(&shared.lan).wanted = switch.on;
                Ok(Reply::done())
            }
            "/code" => {
                let switch: Switch = body(request)?;
                let devices = &mut lock(&shared.access).devices;
                if switch.on {
                    devices
                        .open_code(Instant::now())
                        .map_err(|text| Reply::say(BAD, &text))?;
                } else {
                    devices.close_code();
                }
                Ok(Reply::done())
            }
            "/decide" => {
                let answer: Answer = body(request)?;
                gone(
                    lock(&shared.access)
                        .devices
                        .decide(&answer.id, answer.yes, Instant::now()),
                )
            }
            "/grant" => {
                let grant: Grant = body(request)?;
                gone(lock(&shared.access).grant(&grant.id, grant.may, grant.yes))
            }
            "/operator" => {
                let new: NewOperator = body(request)?;
                lock(&shared.access)
                    .add_operator(&new.name)
                    .map_err(|text| Reply::say(BAD, &text))?;
                Ok(Reply::done())
            }
            "/operator/may" => {
                let grant: Grant = body(request)?;
                gone(lock(&shared.access).allow_operator(&grant.id, grant.may, grant.yes))
            }
            "/operator/remove" => {
                let remove: Remove = body(request)?;
                gone(lock(&shared.access).remove_operator(&remove.id))
            }
            "/give" => {
                let give: Give = body(request)?;
                gone(lock(&shared.access).give(&give.id, give.operator.as_deref()))
            }
            "/remove" => {
                let remove: Remove = body(request)?;
                gone(lock(&shared.access).remove(&remove.id))
            }
            "/password" => {
                let new: NewPassword = body(request)?;
                let hash = match new.password {
                    Some(text) if !PASSWORD_LENGTH.contains(&text.chars().count()) => {
                        return Err(Reply::say(BAD, "Use 12 to 128 characters"));
                    }
                    Some(text) => {
                        Some(password::hash_password(&text).map_err(|e| Reply::say(BAD, &e))?)
                    }
                    None => None,
                };
                lock(&shared.access).set_password(hash);
                Ok(Reply::done())
            }
            "/callsign" => {
                let new: Callsign = body(request)?;
                let call = new.callsign.map(|c| c.trim().to_ascii_uppercase());
                let fits = |c: &String| {
                    (1..=16).contains(&c.len())
                        && c.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
                };
                if call.as_ref().is_some_and(|c| !fits(c)) {
                    return Err(Reply::say(BAD, "Type a callsign"));
                }
                lock(&shared.access).set_callsign(call);
                Ok(Reply::done())
            }
            _ => Err(Reply::say(NOT_FOUND, "Not found")),
        }
    }

    fn opened(&self, request: &Request) -> bool {
        request
            .cookie(CONTROLS_COOKIE)
            .is_some_and(|key| lock(&self.browsers).contains(&secret::hash(key)))
    }
}

impl Site for Controls {
    fn answer(&self, request: &Request, _from: IpAddr) -> Reply {
        let hosts = [
            self.addr.to_string(),
            format!("localhost:{}", self.addr.port()),
        ];
        if let Some(reply) = misplaced(request, "http", &hosts) {
            return reply;
        }
        let post = request.method == "POST";
        let done = match (post, request.path.as_str()) {
            (false, "/") => Ok(Reply::file(HTML, include_str!("web/controls.html"))),
            (false, "/controls.js") => Ok(Reply::file(JS, include_str!("web/controls.js"))),
            (false, "/gateway.css") => Ok(Reply::file(CSS, STYLE)),
            (true, "/open") => self.open(request),
            // Any program here can reach this port. Only the operator's
            // browser has the key.
            _ if !self.opened(request) => Err(Reply::say(FORBIDDEN, "Open the link first")),
            (false, "/state.json") => Ok(self.state()),
            (false, "/qr.svg") => self.qr(),
            (true, _) => self.act(request),
            _ => Err(Reply::say(NOT_FOUND, "Not found")),
        };
        done.unwrap_or_else(|reply| reply)
    }

    fn known(&self, _request: &Request) -> bool {
        true
    }
}

/// How often the watcher looks at the address.
pub(crate) const LOOK: Duration = Duration::from_secs(1);

/// Whether the private network listener should run, and how it is.
#[derive(Default)]
pub(crate) struct Lan {
    /// Why the gateway cannot be found, when it should be.
    pub(crate) hidden: Option<String>,
    pub wanted: bool,
    pub on: bool,
    pub problem: Option<String>,
    pub fingerprint: Option<String>,
}

pub(crate) type SharedAccess = Arc<Mutex<Access>>;
pub(crate) type SharedStation = Station;
