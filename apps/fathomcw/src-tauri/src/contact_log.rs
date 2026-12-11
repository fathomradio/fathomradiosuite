//! Contact broadcasts a contest logger sends over UDP as it logs, so spots can
//! be marked as dupes and new multipliers without importing the log again.
//!
//! The logger's contact broadcast is pointed at `127.0.0.1:12060` (the usual
//! port for these `<contactinfo>` packets). Off until the operator turns it on
//! in Fathom. It only
//! listens on this computer (or the LAN address the operator types); nothing
//! is sent anywhere.

use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

/// One change to the log, in the order the logger sent them.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEvent {
    pub seq: u64,
    /// `add` or `delete`.
    pub kind: &'static str,
    pub call: String,
    /// Fathom band name: `20`, `40`, ...
    pub band: String,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogStatus {
    pub listening: bool,
    pub address: String,
    pub received: u64,
    pub error: Option<String>,
    pub events: Vec<LogEvent>,
}

#[derive(Default)]
pub struct ContactLog {
    inner: Mutex<Option<Running>>,
    events: Arc<Mutex<Vec<LogEvent>>>,
    seq: Arc<AtomicU64>,
    received: Arc<AtomicU64>,
    error: Arc<Mutex<Option<String>>>,
}

struct Running {
    address: String,
    stop: Arc<AtomicBool>,
}

impl ContactLog {
    /// Start listening on `address`, or stop with `None`.
    pub fn listen(&self, address: Option<&str>) -> LogStatus {
        let mut inner = self.inner.lock();
        if let Some(running) = inner.take() {
            running.stop.store(true, Ordering::Relaxed);
        }
        *self.error.lock() = None;
        if let Some(address) = address.map(str::trim).filter(|text| !text.is_empty()) {
            match UdpSocket::bind(address) {
                Ok(socket) => {
                    let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
                    let stop = Arc::new(AtomicBool::new(false));
                    let thread_stop = Arc::clone(&stop);
                    let events = Arc::clone(&self.events);
                    let seq = Arc::clone(&self.seq);
                    let received = Arc::clone(&self.received);
                    std::thread::Builder::new()
                        .name("fathom-contact-log".into())
                        .spawn(move || receive(socket, thread_stop, events, seq, received))
                        .ok();
                    *inner = Some(Running {
                        address: address.to_string(),
                        stop,
                    });
                }
                Err(err) => *self.error.lock() = Some(format!("UDP {address}: {err}")),
            }
        }
        drop(inner);
        self.poll(u64::MAX)
    }

    /// Status, plus every change after `since` (a `seq` the page already has).
    pub fn poll(&self, since: u64) -> LogStatus {
        let inner = self.inner.lock();
        let events = self
            .events
            .lock()
            .iter()
            .filter(|event| event.seq > since)
            .cloned()
            .collect();
        LogStatus {
            listening: inner.is_some(),
            address: inner
                .as_ref()
                .map(|r| r.address.clone())
                .unwrap_or_default(),
            received: self.received.load(Ordering::Relaxed),
            error: self.error.lock().clone(),
            events,
        }
    }
}

fn receive(
    socket: UdpSocket,
    stop: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<LogEvent>>>,
    seq: Arc<AtomicU64>,
    received: Arc<AtomicU64>,
) {
    let mut buf = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        let Ok((n, _)) = socket.recv_from(&mut buf) else {
            continue;
        };
        let text = String::from_utf8_lossy(&buf[..n]);
        let changes = parse_packet(&text);
        if changes.is_empty() {
            continue;
        }
        received.fetch_add(1, Ordering::Relaxed);
        let mut list = events.lock();
        for (kind, call, band) in changes {
            let next = seq.fetch_add(1, Ordering::Relaxed) + 1;
            list.push(LogEvent {
                seq: next,
                kind,
                call,
                band,
            });
        }
        // The page polls every few seconds; keep a generous tail.
        let excess = list.len().saturating_sub(5_000);
        list.drain(..excess);
    }
}

/// `contactinfo` adds a contact; `contactreplace` swaps `oldcall` for `call`;
/// `contactdelete` removes one. Anything else (radio info, spots) is ignored.
pub fn parse_packet(xml: &str) -> Vec<(&'static str, String, String)> {
    let root = xml
        .trim_start_matches('\u{feff}')
        .split('<')
        .filter(|part| !part.starts_with('?') && !part.starts_with('!'))
        .find_map(|part| {
            part.split(['>', ' ', '/'])
                .next()
                .filter(|name| !name.is_empty())
        })
        .unwrap_or("")
        .to_ascii_lowercase();
    let call = tag(xml, "call").to_ascii_uppercase();
    let band = band_from(&tag(xml, "band"), &tag(xml, "rxfreq"));
    if band.is_empty() {
        return Vec::new();
    }
    match root.as_str() {
        "contactinfo" if !call.is_empty() => vec![("add", call, band)],
        "contactdelete" if !call.is_empty() => vec![("delete", call, band)],
        "contactreplace" => {
            let mut out = Vec::new();
            let old = tag(xml, "oldcall").to_ascii_uppercase();
            if !old.is_empty() && old != call {
                out.push(("delete", old, band.clone()));
            }
            if !call.is_empty() {
                out.push(("add", call, band));
            }
            out
        }
        _ => Vec::new(),
    }
}

fn tag(xml: &str, name: &str) -> String {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let Some(start) = xml.find(&open).map(|at| at + open.len()) else {
        return String::new();
    };
    let end = xml[start..].find(&close).map_or(xml.len(), |at| start + at);
    xml[start..end].trim().to_string()
}

/// The logger sends the band in MHz (`14`, `3.5`, or `3,5` with a comma locale) and
/// `rxfreq` in tens of hertz.
fn band_from(band: &str, rxfreq: &str) -> String {
    let mhz: f64 = band.replace(',', ".").parse().unwrap_or(0.0);
    let from_band = match mhz {
        m if (1.7..2.1).contains(&m) => "160",
        m if (3.4..4.1).contains(&m) => "80",
        m if (5.2..5.5).contains(&m) => "60",
        m if (6.9..7.4).contains(&m) => "40",
        m if (10.0..10.2).contains(&m) => "30",
        m if (13.9..14.4).contains(&m) => "20",
        m if (18.0..18.2).contains(&m) => "17",
        m if (20.9..21.5).contains(&m) => "15",
        m if (24.8..25.0).contains(&m) => "12",
        m if (27.9..29.8).contains(&m) => "10",
        m if (49.9..54.1).contains(&m) => "6",
        m if (143.9..148.1).contains(&m) => "2",
        _ => "",
    };
    if !from_band.is_empty() {
        return from_band.to_string();
    }
    let khz = rxfreq.parse::<f64>().unwrap_or(0.0) / 100.0;
    if khz > 0.0 {
        band_from(&format!("{}", khz / 1000.0), "")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<contactinfo>
  <app>Logger</app>
  <contestname>CQWWCW</contestname>
  <timestamp>2026-11-28 16:43:38</timestamp>
  <mycall>N7AMQX</mycall>
  <band>14</band>
  <rxfreq>1402519</rxfreq>
  <txfreq>1402519</txfreq>
  <call>k1amxt</call>
  <mode>CW</mode>
</contactinfo>"#;

    #[test]
    fn a_logged_contact_is_added() {
        assert_eq!(
            parse_packet(INFO),
            vec![("add", "K1AMXT".to_string(), "20".to_string())]
        );
    }

    #[test]
    fn edits_and_deletes() {
        let replace = INFO.replace("contactinfo>", "contactreplace>").replace(
            "<call>k1amxt</call>",
            "<call>K1AMXR</call><oldcall>K1AMXT</oldcall>",
        );
        assert_eq!(
            parse_packet(&replace),
            vec![
                ("delete", "K1AMXT".to_string(), "20".to_string()),
                ("add", "K1AMXR".to_string(), "20".to_string())
            ]
        );
        let delete = "<contactdelete><call>K1AMXR</call><band>3,5</band></contactdelete>";
        assert_eq!(
            parse_packet(delete),
            vec![("delete", "K1AMXR".to_string(), "80".to_string())]
        );
        let by_freq =
            "<contactinfo><call>W1AMXY</call><band></band><rxfreq>702512</rxfreq></contactinfo>";
        assert_eq!(
            parse_packet(by_freq),
            vec![("add", "W1AMXY".to_string(), "40".to_string())]
        );
        assert!(parse_packet("<RadioInfo><Freq>1402500</Freq></RadioInfo>").is_empty());
        assert!(parse_packet("garbage").is_empty());
    }

    #[test]
    fn listens_and_reports_over_udp() {
        let log = ContactLog::default();
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        let status = log.listen(Some(&addr.to_string()));
        assert!(status.listening, "{status:?}");
        let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
        sender.send_to(INFO.as_bytes(), addr).unwrap();
        let mut got = Vec::new();
        for _ in 0..40 {
            got = log.poll(0).events;
            if !got.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].call, "K1AMXT");
        assert!(log.poll(got[0].seq).events.is_empty());
        let off = log.listen(None);
        assert!(!off.listening);
        assert!(log.listen(Some("not an address")).error.is_some());
    }
}
