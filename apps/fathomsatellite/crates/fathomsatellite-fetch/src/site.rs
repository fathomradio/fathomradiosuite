//! The app page and its data, for a browser on this computer.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use fathom_pairing::http::{Listener, Reply, Request, Site};
use fathomsatellite_core::{import_omm_json, ContactDraft, Observer};
use fathomsatellite_station::{log_contact, Converter, Follower, Plan, Recording, Source, Uplink};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{Keeper, NewFeed, Push};

/// The same as in the built page: its own files, and WebAssembly.
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

/// What the page can ask for.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
enum Ask {
    Daily {
        on: bool,
    },
    Offline {
        on: bool,
    },
    Switch {
        id: String,
        on: bool,
    },
    Refresh {
        id: Option<String>,
    },
    Add {
        feed: NewFeed,
    },
    Remove {
        id: String,
    },
    Push {
        to: Option<Push>,
    },
    Say {
        text: String,
        again: bool,
    },
    Follow {
        pass: Wanted,
    },
    StopFollowing,
    Recenter,
    Log {
        contact: Contact,
    },
    ChooseRadio {
        name: Option<String>,
    },
    /// Off the shared list. The file stays.
    ForgetRecording {
        id: String,
    },
    /// The folder of the downloads. The page cannot name another.
    ShowFolder {},
}

/// What the page can ask about newer versions.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
enum AskVersions {
    Check,
    Set { on: bool, test: bool },
    Skip { version: String },
}

/// The pass that the operator chose on the page, and what to follow it with.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wanted {
    /// The elements the page predicts with, OMM JSON.
    elements: String,
    /// Latitude, longitude, height and mask.
    home: [f64; 4],
    start: f64,
    end: f64,
    downlink_hz: Option<f64>,
    passband: Option<(f64, f64)>,
    mode: Option<String>,
    listen_offset_hz: f64,
    uplink: Option<WantedUplink>,
    /// How much lower the radio is than what is on the air, Hz: receiving and
    /// transmitting.
    #[serde(default)]
    converter: (f64, f64),
    rotator: bool,
    clock_s: Option<f64>,
    record: Option<WantedRecording>,
    decoder: Option<String>,
}

/// What to record the pass from. The page cannot choose the folder.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WantedRecording {
    /// A sound input, or None for the receive stream.
    input: Option<String>,
    mute_keyed: bool,
    decoder: String,
    #[serde(default)]
    noise_aside: bool,
}

/// Where recordings go, and the receive stream they may come from.
#[derive(Debug, Clone)]
pub struct Records {
    pub folder: PathBuf,
    pub stream: SocketAddr,
    /// The list of recordings that the suite's apps share.
    pub library: Option<PathBuf>,
}

/// What the operator chose to transmit on.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WantedUplink {
    band: (f64, f64),
    inverting: bool,
    mode: Option<String>,
    tone_hz: Option<f64>,
    once: bool,
}

impl Wanted {
    fn plan(self, records: &Records) -> Result<Plan, String> {
        let mut read = import_omm_json(&self.elements, "page", 0);
        if read.sets.len() != 1 {
            return Err("The elements of this satellite could not be read.".into());
        }
        let [lat, lon, height, mask] = self.home;
        let mode = |m: &String| {
            !m.is_empty() && m.len() <= 12 && m.bytes().all(|b| b.is_ascii_alphanumeric())
        };
        let sends = self.uplink.as_ref().and_then(|u| u.mode.as_ref());
        if !self.mode.as_ref().into_iter().chain(sends).all(mode) {
            return Err("This is not a mode.".into());
        }
        Ok(Plan {
            set: read.sets.remove(0),
            observer: Observer::new(lat, lon, height, mask)?,
            start: self.start,
            end: self.end,
            downlink_hz: self.downlink_hz,
            passband: self.passband,
            mode: self.mode,
            listen_offset_hz: self.listen_offset_hz,
            uplink: self.uplink.map(|u| Uplink {
                band: u.band,
                inverting: u.inverting,
                mode: u.mode,
                tone_hz: u.tone_hz,
                once: u.once,
            }),
            converter: Converter {
                receive_hz: self.converter.0,
                transmit_hz: self.converter.1,
            },
            rotator: self.rotator,
            clock_s: self.clock_s,
            decoder: self.decoder,
            record: self.record.map(|r| Recording {
                folder: records.folder.clone(),
                source: match r.input {
                    Some(id) => Source::Input(Some(id).filter(|id| !id.is_empty())),
                    None => Source::Stream(records.stream),
                },
                mute_keyed: r.mute_keyed,
                noise_aside: r.noise_aside,
                library: records.library.clone(),
                decoder: r
                    .decoder
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(80)
                    .collect(),
            }),
        })
    }
}

/// A contact the operator has checked on the page.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Contact {
    utc: i64,
    satellite: String,
    catalog_id: u64,
    mode: String,
    uplink_hz: u64,
    downlink_hz: u64,
    station: String,
    station_grid: String,
    partner: String,
    partner_grid: String,
}

impl Contact {
    fn send(self, follower: &Follower) -> Result<(), String> {
        let draft = ContactDraft {
            utc: self.utc,
            satellite: self.satellite,
            catalog_id: self.catalog_id,
            mode: self.mode,
            uplink_hz: self.uplink_hz,
            downlink_hz: self.downlink_hz,
            station: self.station,
            station_grid: self.station_grid,
            partner: self.partner,
            partner_grid: self.partner_grid,
        };
        let checked = draft.review().map_err(|e| format!("Not sent: {e}."))?;
        log_contact(follower.station(), &checked)
    }
}

struct Pages {
    keeper: Keeper,
    follower: Follower,
    records: Records,
    page: PathBuf,
    /// The names of this listener. Another name means that some web page
    /// pointed its own at this computer.
    hosts: OnceLock<[String; 2]>,
}

/// The running app. Drop stops it.
pub struct App {
    listener: Listener,
}

impl App {
    /// Serve the built page in `page` on loopback. Port 0 takes a free one.
    ///
    /// # Errors
    ///
    /// The page is not there, or the port is taken.
    pub fn start(
        keeper: Keeper,
        follower: Follower,
        records: Records,
        page: &Path,
        port: u16,
    ) -> Result<Self, String> {
        let told = |e: &dyn std::fmt::Display| format!("{}: {e}", page.display());
        let root = page.canonicalize().map_err(|e| told(&e))?;
        if !root.join("index.html").is_file() {
            return Err(told(&"there is no built page here"));
        }
        let site = Arc::new(Pages {
            keeper,
            follower,
            records,
            page: root,
            hosts: OnceLock::new(),
        });
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = Listener::start(at, None, Arc::<Pages>::clone(&site) as Arc<dyn Site>)
            .map_err(|e| format!("{at}: {e}"))?;
        let port = listener.addr().port();
        let _ = site
            .hosts
            .set([format!("127.0.0.1:{port}"), format!("localhost:{port}")]);
        Ok(Self { listener })
    }

    pub fn addr(&self) -> SocketAddr {
        self.listener.addr()
    }
}

impl Site for Pages {
    fn answer(&self, request: &Request, _: IpAddr) -> Reply {
        let ours = self.hosts.get().is_some_and(|h| h.contains(&request.host));
        let same = |origin: &String| *origin == format!("http://{}", request.host);
        if !ours || request.origin.as_ref().is_some_and(|o| !same(o)) {
            return Reply::say("403 Forbidden", "Only the app's own page may ask");
        }
        match (&*request.method, &*request.path) {
            ("GET" | "HEAD", "/data/status") => self.status(),
            ("GET" | "HEAD", "/data/inputs") => self.inputs(),
            ("GET" | "HEAD", "/data/recordings") => self.recordings(),
            ("GET" | "HEAD", "/data/radios") => Reply::json(&json!(self.follower.radios())),
            ("GET" | "HEAD", "/data/identity") => Reply::json(&json!(self.follower.identity())),
            ("GET" | "HEAD", "/data/versions") => Reply::json(&json!(self.keeper.versions())),
            ("GET" | "HEAD", path) => match path.strip_prefix("/data/file/") {
                Some(id) => self.data(id),
                None => self.file(path),
            },
            // A form of another page cannot send JSON.
            ("POST", "/data/do") if request.json && request.origin.is_some() => {
                match serde_json::from_slice(&request.body) {
                    Ok(ask) => self.act(ask),
                    Err(_) => Reply::say("400 Bad Request", "This was not understood"),
                }
            }
            ("POST", "/data/versions") if request.json && request.origin.is_some() => {
                match serde_json::from_slice(&request.body) {
                    Ok(ask) => self.versions(ask),
                    Err(_) => Reply::say("400 Bad Request", "This was not understood"),
                }
            }
            _ => Reply::say("405 Method Not Allowed", "This cannot be done"),
        }
    }

    fn known(&self, _: &Request) -> bool {
        true
    }

    fn policy(&self) -> &'static str {
        POLICY
    }
}

fn missing() -> Reply {
    Reply::say("404 Not Found", "There is no such file")
}

impl Pages {
    /// What a recording can come from.
    fn inputs(&self) -> Reply {
        let (inputs, error) = match fathomsatellite_station::inputs() {
            Ok(list) => (list, None),
            Err(why) => (Vec::new(), Some(why)),
        };
        let inputs: Vec<Value> = inputs
            .into_iter()
            .map(|(id, label)| json!({ "id": id, "label": label }))
            .collect();
        Reply::json(&json!({
            "inputs": inputs,
            "error": error,
            "stream": self.records.stream.to_string(),
            "folder": self.records.folder.display().to_string(),
        }))
    }

    /// What the suite's apps recorded on this computer.
    fn recordings(&self) -> Reply {
        match self.records.library.as_deref().map(fathom_recordings::list) {
            Some(Ok(list)) => Reply::json(&json!(list)),
            Some(Err(e)) => Reply::say("409 Conflict", &e.to_string()),
            None => Reply::json(&json!([])),
        }
    }

    fn status(&self) -> Reply {
        let (site, sent) = self.keeper.push();
        Reply::json(&json!({
            "daily": self.keeper.daily(),
            "offline": self.keeper.offline(),
            "folder": self.keeper.folder().display().to_string(),
            "push": { "site": site, "sent": sent },
            "feeds": self.keeper.view(),
            "newer": self.keeper.versions().newer.map(|r| r.version),
            "follow": self.follower.view(),
        }))
    }

    fn data(&self, id: &str) -> Reply {
        match self.keeper.text(id) {
            Ok(Some(text)) => Reply::file("text/plain; charset=utf-8", &text),
            Ok(None) => missing(),
            Err(e) => Reply::say("404 Not Found", &e),
        }
    }

    fn versions(&self, ask: AskVersions) -> Reply {
        let keeper = &self.keeper;
        let done = match ask {
            AskVersions::Check => keeper.ask_versions(),
            AskVersions::Set { on, test } => {
                keeper.watch_versions(on, test).map(|()| keeper.versions())
            }
            AskVersions::Skip { version } => {
                keeper.skip_version(&version).map(|()| keeper.versions())
            }
        };
        match done {
            Ok(view) => Reply::json(&json!(view)),
            Err(e) => Reply::say("409 Conflict", &e),
        }
    }

    fn act(&self, ask: Ask) -> Reply {
        let keeper = &self.keeper;
        let done = match ask {
            Ask::Daily { on } => keeper.set_daily(on),
            Ask::Offline { on } => keeper.set_offline(on),
            Ask::Switch { id, on } => keeper.switch(&id, on),
            Ask::Refresh { id } => keeper.refresh(id.as_deref()).map(drop),
            Ask::Add { feed } => keeper.add(feed),
            Ask::Remove { id } => keeper.remove(&id),
            Ask::Push { to } => keeper.set_push(to),
            Ask::Say { text, again } => keeper.say(&text, again),
            Ask::Follow { pass } => pass
                .plan(&self.records)
                .and_then(|plan| self.follower.follow(plan)),
            Ask::StopFollowing => {
                self.follower.stop();
                Ok(())
            }
            Ask::Recenter => {
                self.follower.recenter();
                Ok(())
            }
            Ask::Log { contact } => contact.send(&self.follower),
            Ask::ChooseRadio { name } => self.follower.choose_radio(name.as_deref()),
            Ask::ForgetRecording { id } => match &self.records.library {
                Some(library) => fathom_recordings::forget(library, &id).map_err(|e| e.to_string()),
                None => Err("There is no list of recordings.".into()),
            },
            Ask::ShowFolder {} => crate::folder::show(keeper.folder())
                .map_err(|e| format!("The folder was not opened: {e}")),
        };
        match done {
            Ok(()) => self.status(),
            Err(e) => Reply::say("409 Conflict", &e),
        }
    }

    fn file(&self, path: &str) -> Reply {
        let path = if path == "/" { "/index.html" } else { path };
        let plain = |part: &str| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        let mut file = self.page.clone();
        for part in path.split('/').skip(1) {
            if !plain(part) {
                return missing();
            }
            file.push(part);
        }
        let kind = match file.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("wasm") => "application/wasm",
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("woff2") => "font/woff2",
            _ => return missing(),
        };
        // A link must not lead out of the folder.
        let inside = file
            .canonicalize()
            .is_ok_and(|real| real.starts_with(&self.page));
        match std::fs::read(&file) {
            Ok(body) if inside => Reply {
                status: "200 OK",
                kind,
                body,
                cookie: None,
            },
            _ => missing(),
        }
    }
}
