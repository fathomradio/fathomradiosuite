// SPDX-License-Identifier: GPL-2.0-or-later

//! Sends a stream to a TV or another player on the same network, over DLNA.
//!
//! From the public documents of the UPnP Forum: UPnP Device Architecture 1.0,
//! `AVTransport:1` and `ConnectionManager:1`. It asks who is there only when it is told
//! to, over the address that was chosen, and talks only to the address that
//! answered. What a player says is not trusted: it is short, it is read as
//! plain XML without a document type, and it cannot name another computer.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use socket2::{Domain, Protocol, Socket, Type};
use ureq::Agent;

const GROUP: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1900);
const PLAYER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
const TRANSPORT: &str = "urn:schemas-upnp-org:service:AVTransport:";
const KINDS: &str = "urn:schemas-upnp-org:service:ConnectionManager:";
/// How long players have to answer.
const LISTEN: Duration = Duration::from_secs(3);
/// How long one answer may take.
const PATIENCE: Duration = Duration::from_secs(5);
/// Players looked at, at most.
const MOST: usize = 24;
const LARGEST: u64 = 256 * 1024;
/// A live stream: no jumps, converted, and the flags of a stream that plays.
pub(crate) const FEATURES: &str =
    "DLNA.ORG_OP=00;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// A TV or another player that answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Player {
    /// The same each time.
    pub id: String,
    pub name: String,
    /// Who made it and what it is, if it says so.
    pub model: String,
    pub address: String,
    #[serde(skip)]
    transport: Service,
    #[serde(skip)]
    kinds: Option<Service>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Service {
    kind: String,
    control: String,
}

/// What a player does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Doing {
    Starting,
    Playing,
    Paused,
    Stopped,
    /// It plays something that is not ours.
    Other,
}

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            // Players are on this network, so no proxy knows them.
            .proxy(None)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(PATIENCE))
            .user_agent(concat!("FathomLogger/", env!("CARGO_PKG_VERSION")))
            .build()
            .into()
    })
}

/// `http://address:port/path` on `host` alone, or none.
fn on(host: IpAddr, url: &str) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
    let at: SocketAddr = at
        .parse()
        .or_else(|_| at.parse().map(|ip: IpAddr| SocketAddr::new(ip, 80)))
        .ok()?;
    let plain = url.bytes().all(|b| b.is_ascii_graphic());
    (plain && at.ip() == host).then(|| format!("http://{at}/{path}"))
}

/// An address in a description, which may be short for one beside `base`.
fn beside(host: IpAddr, base: &str, url: &str) -> Option<String> {
    if url.contains("://") {
        return on(host, url);
    }
    let path = base.strip_prefix("http://")?.find('/')? + "http://".len();
    let start = match url.strip_prefix('/') {
        Some(_) => &base[..path],
        None => &base[..=base.rfind('/')?],
    };
    on(host, &format!("{start}{url}"))
}

/// The address of the description in an answer to the search.
fn location(answer: &[u8], from: IpAddr) -> Option<String> {
    let text = std::str::from_utf8(answer).ok()?;
    let mut lines = text.lines();
    if !lines.next()?.starts_with("HTTP/1.1 200") {
        return None;
    }
    lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("location"))
        .and_then(|(_, url)| on(from, url.trim()))
}

/// What a name on a screen may hold.
fn tidy(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect()
}

/// The player in a description, or none when it cannot be told to play.
fn read(text: &str, at: &str, host: IpAddr) -> Option<Player> {
    let page = roxmltree::Document::parse(text).ok()?;
    let says = |node: roxmltree::Node<'_, '_>, name: &str| {
        let found = node.children().find(|n| n.tag_name().name() == name)?;
        found.text().map(|t| t.trim().to_string())
    };
    let base = says(page.root_element(), "URLBase")
        .and_then(|b| on(host, &b))
        .unwrap_or_else(|| at.into());
    page.descendants()
        .filter(|n| n.tag_name().name() == "device")
        .find_map(|device| {
            let services = device
                .children()
                .find(|n| n.tag_name().name() == "serviceList")?;
            let service = |kind: &str| {
                services.children().find_map(|s| {
                    let full = says(s, "serviceType")?;
                    full.strip_prefix(kind)?.parse::<u8>().ok()?;
                    let control = beside(host, &base, &says(s, "controlURL")?)?;
                    Some(Service {
                        kind: full,
                        control,
                    })
                })
            };
            let of = |name| tidy(&says(device, name).unwrap_or_default());
            let name = of("friendlyName");
            Some(Player {
                transport: service(TRANSPORT)?,
                kinds: service(KINDS),
                id: says(device, "UDN").map_or_else(|| at.into(), |u| tidy(&u)),
                name: if name.is_empty() {
                    host.to_string()
                } else {
                    name
                },
                model: tidy(&format!("{} {}", of("manufacturer"), of("modelName"))),
                address: host.to_string(),
            })
        })
}

fn fetch(at: &str) -> Option<String> {
    let mut answer = agent().get(at).call().ok()?;
    if answer.status() != 200 {
        return None;
    }
    answer
        .body_mut()
        .with_config()
        .limit(LARGEST)
        .read_to_string()
        .ok()
}

/// Everybody who answers at `from`, an address of this computer.
///
/// # Errors
///
/// The search cannot be sent.
pub fn find(from: Ipv4Addr) -> Result<Vec<Player>, String> {
    look(from, GROUP.into(), LISTEN).map_err(|e| format!("The network cannot be searched: {e}"))
}

fn look(from: Ipv4Addr, group: SocketAddr, wait: Duration) -> std::io::Result<Vec<Player>> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.bind(&SocketAddr::from((from, 0)).into())?;
    socket.set_multicast_if_v4(&from)?;
    socket.set_multicast_ttl_v4(2)?;
    let socket = UdpSocket::from(socket);
    socket.set_read_timeout(Some(Duration::from_millis(200)))?;
    let search = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: {}:{}\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {PLAYER}\r\n\r\n",
        GROUP.0, GROUP.1
    );
    // Twice, because nothing repeats a lost packet.
    for _ in 0..2 {
        socket.send_to(search.as_bytes(), group)?;
    }
    let (start, mut seen, mut asked) = (Instant::now(), HashSet::new(), Vec::new());
    let mut part = [0; 2048];
    while start.elapsed() < wait {
        let (n, who) = match socket.recv_from(&mut part) {
            Ok(got) => got,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                ) =>
            {
                continue
            }
            Err(e) => return Err(e),
        };
        let Some(at) = location(&part[..n], who.ip()) else {
            continue;
        };
        if seen.len() < MOST && crate::near(who.ip()) && seen.insert(at.clone()) {
            asked.push(thread::spawn(move || read(&fetch(&at)?, &at, who.ip())));
        }
    }
    let mut found: Vec<Player> = Vec::new();
    for player in asked.into_iter().filter_map(|t| t.join().ok().flatten()) {
        if !found.iter().any(|f| f.id == player.id) {
            found.push(player);
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
    Ok(found)
}

fn escaped(text: &str) -> String {
    text.chars().fold(String::new(), |mut out, c| {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
        out
    })
}

/// The text of the first element with this name.
fn said(answer: &str, name: &str) -> Option<String> {
    let page = roxmltree::Document::parse(answer).ok()?;
    let found = page.descendants().find(|n| n.tag_name().name() == name)?;
    Some(found.text().unwrap_or_default().trim().to_string())
}

impl Service {
    fn ask(&self, action: &str, with: &[(&str, &str)]) -> Result<String, String> {
        let with: String = with
            .iter()
            .map(|(name, value)| format!("<{name}>{}</{name}>", escaped(value)))
            .collect();
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{}\">{with}</u:{action}></s:Body></s:Envelope>",
            self.kind
        );
        let mut answer = agent()
            .post(&self.control)
            .header("Content-Type", "text/xml; charset=\"utf-8\"")
            .header("SOAPAction", format!("\"{}#{action}\"", self.kind))
            .send(&body)
            .map_err(|_| "it does not answer".to_string())?;
        let status = answer.status();
        let text = answer
            .body_mut()
            .with_config()
            .limit(LARGEST)
            .read_to_string()
            .map_err(|_| "its answer cannot be read".to_string())?;
        if status == 200 {
            return Ok(text);
        }
        let why = said(&text, "errorDescription").map(|w| tidy(&w));
        let code = said(&text, "errorCode").map(|w| tidy(&w));
        Err(match (why.filter(|w| !w.is_empty()), code) {
            (Some(why), Some(code)) => format!("it says {why} ({code})"),
            (None, Some(code)) => format!("it says error {code}"),
            _ => format!("it says error {}", status.as_u16()),
        })
    }
}

impl Player {
    /// The name for a transport stream that this player takes.
    fn kind(&self) -> &'static str {
        let takes = self
            .kinds
            .as_ref()
            .and_then(|k| k.ask("GetProtocolInfo", &[]).ok())
            .and_then(|a| said(&a, "Sink"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        // DLNA calls a transport stream `video/mpeg`.
        if takes.contains(":video/mp2t:") && !takes.contains(":video/mpeg:") {
            "video/mp2t"
        } else {
            "video/mpeg"
        }
    }

    /// Play the stream at `url`, whose name ends in `map.ts`. Gives the address the player was told.
    ///
    /// # Errors
    ///
    /// The player refuses or does not answer.
    pub fn play(&self, url: &str) -> Result<String, String> {
        let kind = self.kind();
        // The name says which kind the stream is sent as.
        let url = match (kind, url.strip_suffix(".ts")) {
            ("video/mpeg", Some(start)) => format!("{start}.mpg"),
            _ => url.to_string(),
        };
        let about = format!(
            "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\"><item id=\"1\" parentID=\"0\" restricted=\"1\"><dc:title>FathomLogger map</dc:title><upnp:class>object.item.videoItem.videoBroadcast</upnp:class><res protocolInfo=\"http-get:*:{kind}:{FEATURES}\">{}</res></item></DIDL-Lite>",
            escaped(&url)
        );
        let tell = |action, with: &[(&str, &str)]| {
            self.transport
                .ask(action, with)
                .map_err(|why| format!("{} did not start: {why}", self.name))
        };
        // Some players take nothing new while they play. One that is idle refuses this.
        let _ = self.transport.ask("Stop", &[("InstanceID", "0")]);
        tell(
            "SetAVTransportURI",
            &[
                ("InstanceID", "0"),
                ("CurrentURI", &url),
                ("CurrentURIMetaData", &about),
            ],
        )?;
        tell("Play", &[("InstanceID", "0"), ("Speed", "1")])?;
        Ok(url)
    }

    /// What it does, when `ours` is the address it was told to play.
    ///
    /// # Errors
    ///
    /// It does not answer.
    pub fn doing(&self, ours: &str) -> Result<Doing, String> {
        let now = &[("InstanceID", "0")];
        let media = self.transport.ask("GetMediaInfo", now);
        let plays = media.ok().and_then(|a| said(&a, "CurrentURI"));
        if plays.is_some_and(|p| !p.is_empty() && p != ours) {
            return Ok(Doing::Other);
        }
        let state = self.transport.ask("GetTransportInfo", now)?;
        Ok(
            match said(&state, "CurrentTransportState")
                .unwrap_or_default()
                .as_str()
            {
                "PLAYING" => Doing::Playing,
                "TRANSITIONING" => Doing::Starting,
                "PAUSED_PLAYBACK" => Doing::Paused,
                _ => Doing::Stopped,
            },
        )
    }

    /// Stop it, unless it plays something else by now.
    ///
    /// # Errors
    ///
    /// It refuses or does not answer.
    pub fn stop(&self, ours: &str) -> Result<(), String> {
        let stopped = match self.doing(ours) {
            Ok(Doing::Other | Doing::Stopped) => Ok(()),
            Ok(_) => self.transport.ask("Stop", &[("InstanceID", "0")]).map(drop),
            Err(why) => Err(why),
        };
        stopped.map_err(|why| format!("{} did not stop: {why}", self.name))
    }
}

#[cfg(test)]
mod tests;
