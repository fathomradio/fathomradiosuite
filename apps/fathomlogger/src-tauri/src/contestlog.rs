//! Contacts and the radio from N1MM Logger+, which announces both by UDP.
//!
//! Written from its "External UDP Messages" page. It is off until the
//! operator switches it on, and listens on this computer only. A contact goes
//! the way any app's contact does, known by N1MM's own id, so hearing it twice
//! stores it once. A correction there corrects it here, as a revision. A
//! deletion there is only told: this log deletes nothing by itself. N1MM keeps
//! the radio. Its frequency is read, never asked for or changed.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use fathomlogger_adif::AdifFile;
use fathomlogger_core::{AdifField, Band};
use fathomlogger_ipc::{QsoNotice, SuiteEvent};
use serde::{Deserialize, Serialize};

use crate::bus::RigView;
use crate::desk::Desk;

/// The port N1MM recommends for programs that listen.
const PORT: u16 = 12_060;
/// N1MM tells the radio at least every 10 seconds.
const RADIO_MS: i64 = 25_000;
/// An edit there is a deletion and then the contact again.
const REPLACE_MS: i64 = 5_000;
const TICK: Duration = Duration::from_millis(400);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub on: bool,
    pub port: u16,
    /// Use its frequency and mode while the station has no radio.
    pub radio: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: false,
            port: PORT,
            radio: true,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    pub settings: Settings,
    /// When anything was last heard from it, or 0.
    pub heard_ms: i64,
    /// The computer it says it runs on.
    pub station: String,
    /// Contacts stored or corrected since the start.
    pub contacts: usize,
    pub problem: String,
}

pub struct ContestLog {
    file: PathBuf,
    view: Mutex<View>,
}

/// What to do about one datagram.
#[derive(Clone, Debug, PartialEq)]
enum Heard {
    New(QsoNotice),
    Again(QsoNotice),
    Gone {
        id: String,
        call: String,
    },
    Radio(RigView),
    /// Something else from N1MM.
    Other,
}

/// What the listener found, for the window.
pub enum Told {
    Said(String),
    /// A contact is new or changed.
    Changed,
    /// The radio, or none when it has gone quiet.
    Radio(Option<RigView>),
}

/// The root element's name and its children, all names in lower case. The
/// packets are flat, and their capitals differ between messages.
fn flat(xml: &str) -> Option<(String, HashMap<String, String>)> {
    let mut rest = xml.trim_start_matches('\u{feff}');
    let mut root = None;
    let mut fields = HashMap::new();
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let end = rest.find('>')?;
        let tag = &rest[..end];
        rest = &rest[end + 1..];
        if tag.starts_with(['?', '!', '/']) || tag.ends_with('/') {
            continue;
        }
        let name = tag.split_whitespace().next()?.to_ascii_lowercase();
        if root.is_none() {
            root = Some(name);
            continue;
        }
        let value = &rest[..rest.find('<')?];
        fields.entry(name).or_insert_with(|| plain(value));
    }
    Some((root?, fields))
}

fn plain(value: &str) -> String {
    let value = value.trim();
    let mut out = String::new();
    for (coded, real) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
    ] {
        if out.is_empty() {
            out = value.into();
        }
        out = out.replace(coded, real);
    }
    let out = out.replace("&amp;", "&");
    out.chars().filter(|c| !c.is_control()).take(200).collect()
}

/// N1MM's logging mode as ADIF's mode and submode.
fn mode_of(mode: &str) -> (&str, &str) {
    match mode {
        "USB" | "LSB" => ("SSB", mode),
        "FSK" => ("RTTY", ""),
        "FMHELL" | "HELL80" => ("HELL", mode),
        "MFSK8" | "MFSK16" => ("MFSK", mode),
        m if m.starts_with("PSK") && m.len() > 3 => ("PSK", m),
        m if m.starts_with("QPSK") => ("PSK", m),
        m => (m, ""),
    }
}

/// Tens of hertz.
fn hertz(text: Option<&String>) -> Option<u64> {
    let tens: u64 = text?.parse().ok()?;
    (tens > 0).then(|| tens.saturating_mul(10))
}

fn read(xml: &str) -> Option<Heard> {
    let (root, fields) = flat(xml)?;
    if fields.get("app").map(String::as_str) != Some("N1MM") {
        return None;
    }
    let get = |name: &str| fields.get(name).map_or("", String::as_str);
    let number = |name: &str| Some(get(name)).filter(|v| v.parse::<u32>().is_ok_and(|n| n > 0));
    let id = get("id").to_string();
    match root.as_str() {
        "contactinfo" | "contactreplace" => {}
        "contactdelete" => {
            return Some(Heard::Gone {
                id,
                call: get("call").to_ascii_uppercase(),
            })
        }
        "radioinfo" => {
            // The other radio, or the second receiver, is not what is logged.
            if get("radionr") != get("activeradionr") {
                return Some(Heard::Other);
            }
            let dial = hertz(fields.get("txfreq")).or_else(|| hertz(fields.get("freq")));
            return Some(dial.map_or(Heard::Other, |freq_hz| {
                Heard::Radio(RigView {
                    freq_hz,
                    mode: get("mode").to_ascii_uppercase(),
                    stale: false,
                })
            }));
        }
        _ => return Some(Heard::Other),
    }
    // The page's own example has a space before a colon.
    let digits: String = get("timestamp")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let (date, time) = (digits.get(..8)?, digits.get(8..14)?);
    let (rx, tx) = (hertz(fields.get("rxfreq")), hertz(fields.get("txfreq")));
    let freq = tx.or(rx);
    let upper = get("mode").to_ascii_uppercase();
    let (mode, submode) = mode_of(&upper);
    let mhz = |hz: u64| format!("{}.{:06}", hz / 1_000_000, hz % 1_000_000);
    let first = |names: &[&str]| {
        let found = names.iter().map(|n| get(n)).find(|v| !v.is_empty());
        found.unwrap_or_default().to_string()
    };
    // As an operator types it: the number, the precedence and check of a
    // contest that has them, and the rest. What `section` means differs by
    // contest, so it is only ever part of this text.
    let exchange = [
        number("rcvnr").unwrap_or("").to_string(),
        get("prec").to_string(),
        number("ck").unwrap_or("").to_string(),
        first(&["exchange1", "exchangel"]),
        get("section").to_string(),
    ];
    let exchange: Vec<_> = exchange.into_iter().filter(|p| !p.is_empty()).collect();
    let contest = match get("contestname") {
        // Its everyday log, which is no contest.
        "DX" | "DXPEDITION" | "DXSATELLIT" => "",
        name => name,
    };
    let record: Vec<AdifField> = [
        ("CALL", get("call").to_ascii_uppercase()),
        ("QSO_DATE", date.into()),
        ("TIME_ON", time.into()),
        ("FREQ", freq.map(mhz).unwrap_or_default()),
        (
            "FREQ_RX",
            rx.filter(|rx| Some(*rx) != freq)
                .map(mhz)
                .unwrap_or_default(),
        ),
        (
            "BAND",
            freq.and_then(Band::from_hz)
                .map_or(String::new(), |b| b.as_adif().into()),
        ),
        ("MODE", mode.into()),
        ("SUBMODE", submode.into()),
        ("RST_SENT", get("snt").into()),
        ("RST_RCVD", get("rcv").into()),
        ("STX", number("sntnr").unwrap_or("").into()),
        ("SRX", exchange.join(" ")),
        ("GRIDSQUARE", get("gridsquare").into()),
        ("NAME", get("name").into()),
        ("COMMENT", get("comment").into()),
        ("RX_PWR", number("power").unwrap_or("").into()),
        ("CONTEST_ID", contest.into()),
        ("STATION_CALLSIGN", get("mycall").to_ascii_uppercase()),
        ("OPERATOR", get("operator").to_ascii_uppercase()),
    ]
    .into_iter()
    .filter(|(_, value)| !value.is_empty())
    .map(|(name, value)| AdifField::new(name, value))
    .collect();
    let mut file = AdifFile::export(&[], env!("CARGO_PKG_VERSION"), &[]);
    file.records = vec![record];
    let notice = QsoNotice {
        call: get("call").to_ascii_uppercase(),
        freq_hz: freq.unwrap_or(0),
        mode: mode.into(),
        grid: String::new(),
        time_on: format!("{date} {time}"),
        rst_sent: String::new(),
        rst_rcvd: String::new(),
        adif: fathomlogger_adif::write(&file),
        event_id: if id.is_empty() {
            String::new()
        } else {
            format!("n1mm-{id}")
        },
        utc_ms: None,
    };
    Some(if root == "contactinfo" {
        Heard::New(notice)
    } else {
        Heard::Again(notice)
    })
}

/// What has been heard and not settled yet.
#[derive(Default)]
struct Follower {
    /// Deleted there a moment ago: when, and the call.
    gone: HashMap<String, (i64, String)>,
    /// When the radio was last told.
    radio_ms: Option<i64>,
}

impl Follower {
    /// Deal with one datagram. Gives how many contacts it stored or changed.
    fn hear(
        &mut self,
        heard: Heard,
        desk: &Desk,
        now_ms: i64,
        tell: &mut dyn FnMut(Told),
    ) -> usize {
        let mut say = |said: Option<String>| {
            let Some(said) = said else { return 0 };
            tell(Told::Said(said));
            tell(Told::Changed);
            1
        };
        match heard {
            Heard::New(qso) => say(desk.ingest(&SuiteEvent::QsoLogged { qso })),
            Heard::Again(notice) => {
                self.gone.remove(&notice.event_id);
                say(match desk.follow(&notice) {
                    Ok(said) => said,
                    Err(why) => Some(format!(
                        "N1MM's change to {} was not made: {why}",
                        notice.call
                    )),
                })
            }
            Heard::Gone { id, call } => {
                self.gone.insert(format!("n1mm-{id}"), (now_ms, call));
                0
            }
            Heard::Radio(rig) => {
                self.radio_ms = Some(now_ms);
                tell(Told::Radio(Some(rig)));
                0
            }
            Heard::Other => 0,
        }
    }

    /// What has become clear because nothing more was heard.
    fn wait(&mut self, desk: &Desk, now_ms: i64, tell: &mut dyn FnMut(Told)) {
        self.gone.retain(|key, (at, call)| {
            if now_ms - *at < REPLACE_MS {
                return true;
            }
            if desk.has_event(key) {
                tell(Told::Said(format!(
                    "N1MM deleted {call}. It is still in this log"
                )));
            }
            false
        });
        if self.radio_ms.is_some_and(|at| now_ms - at > RADIO_MS) {
            self.radio_ms = None;
            tell(Told::Radio(None));
        }
    }
}

impl ContestLog {
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("contestlog.json");
        let settings = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            view: Mutex::new(View {
                settings,
                ..View::default()
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn view(&self) -> View {
        self.lock().clone()
    }

    pub fn set(&self, settings: Settings) -> Result<(), String> {
        if settings.port < 1024 {
            return Err("the port must be 1024 or more".into());
        }
        let text = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("cannot keep the N1MM settings: {e}"))?;
        let mut view = self.lock();
        view.settings = settings;
        view.problem.clear();
        Ok(())
    }

    /// Listen while it is switched on, until `stop`.
    pub fn run(&self, desk: &Arc<Desk>, stop: impl Fn() -> bool, mut tell: impl FnMut(Told)) {
        let mut open: Option<(UdpSocket, u16)> = None;
        let mut follower = Follower::default();
        let mut buf = vec![0; 65_536];
        while !stop() {
            let settings = self.lock().settings.clone();
            if !settings.on
                || open
                    .as_ref()
                    .is_some_and(|(_, port)| *port != settings.port)
            {
                open = None;
            }
            if !(settings.on && settings.radio) && follower.radio_ms.take().is_some() {
                tell(Told::Radio(None));
            }
            if settings.on && open.is_none() {
                let bound = UdpSocket::bind((Ipv4Addr::LOCALHOST, settings.port))
                    .and_then(|s| s.set_read_timeout(Some(TICK)).map(|()| s));
                match bound {
                    Ok(socket) => {
                        self.lock().problem.clear();
                        open = Some((socket, settings.port));
                    }
                    Err(e) => {
                        self.lock().problem = match e.kind() {
                            ErrorKind::AddrInUse => format!(
                                "another program already listens on port {}. Choose another port, and add it in N1MM too",
                                settings.port
                            ),
                            _ => format!("port {}: {e}", settings.port),
                        };
                    }
                }
            }
            let now_ms = crate::desk::now_ms();
            follower.wait(desk, now_ms, &mut tell);
            let Some((socket, _)) = &open else {
                std::thread::sleep(TICK);
                continue;
            };
            let Ok((n, _)) = socket.recv_from(&mut buf) else {
                continue;
            };
            let text = String::from_utf8_lossy(&buf[..n]);
            let Some(heard) = read(&text) else { continue };
            {
                let mut view = self.lock();
                view.heard_ms = now_ms;
                if let Some(name) = flat(&text).and_then(|(_, mut f)| f.remove("stationname")) {
                    view.station = name;
                }
            }
            if matches!(heard, Heard::Radio(_)) && !settings.radio {
                continue;
            }
            let contacts = follower.hear(heard, desk, now_ms, &mut tell);
            self.lock().contacts += contacts;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTACT: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<contactinfo>
 <app>N1MM</app><contestname>ARRL-SS-CW</contestname><contestnr>73</contestnr>
 <timestamp>2026-12-17 16 :43:38</timestamp><mycall>N0CALL</mycall><band>3,5</band>
 <rxfreq>352519</rxfreq><txfreq>352519</txfreq><operator></operator><mode>CW</mode>
 <call>K1ABC</call><snt>599</snt><sntnr>5</sntnr><rcv>599</rcv><rcvnr>12</rcvnr>
 <gridsquare></gridsquare><exchange1></exchange1><section>EMA</section><comment>a &amp; b</comment>
 <name>Avery</name><prec>A</prec><ck>71</ck><run1run2>1<run1run2><IsOriginal>True</IsOriginal>
 <StationName>CONTEST-PC</StationName><ID>f9ffac4fcd3e479ca86e137df1338531</ID>
</contactinfo>"#;

    fn desk(name: &str) -> (PathBuf, Arc<Desk>) {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-n1mm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (
            dir.clone(),
            Arc::new(Desk::open(&dir.join("log.sqlite")).unwrap()),
        )
    }

    #[test]
    fn a_contact_a_correction_and_a_deletion_are_followed() {
        let (dir, desk) = desk("follow");
        let mut follower = Follower::default();
        let said = std::cell::RefCell::new(Vec::new());
        let mut tell = |t: Told| {
            if let Told::Said(s) = t {
                said.borrow_mut().push(s);
            }
        };
        let mut hear = |xml: &str, at: i64| {
            follower.hear(read(xml).unwrap(), &desk, at, &mut tell);
            follower.wait(&desk, at, &mut tell);
            std::mem::take(&mut *said.borrow_mut())
        };
        assert_eq!(hear(CONTACT, 0), ["Stored K1ABC from the bus"]);
        assert!(
            hear(CONTACT, 1).is_empty(),
            "told again by another computer"
        );
        let id = desk.search("", 9).unwrap()[0].id;
        let edit = desk.contact(id).unwrap().edit;
        assert_eq!(
            (edit.mhz.as_str(), edit.band.as_str(), edit.mode.as_str()),
            ("3.52519", "80M", "CW")
        );
        assert_eq!(
            (edit.exchange_rcvd.as_str(), edit.exchange_sent.as_str()),
            ("12 A 71 EMA", "5")
        );
        assert_eq!(
            (
                edit.comment.as_str(),
                edit.name.as_str(),
                edit.station_call.as_str()
            ),
            ("a & b", "Avery", "N0CALL")
        );

        // The operator added a note here. N1MM changes the call and the time.
        let noted = fathomlogger_core::ContactEdit {
            their_ref: "US-9998".into(),
            ..edit
        };
        desk.edit_contact(id, &noted).unwrap();
        let gone = CONTACT.replace("contactinfo", "contactdelete");
        let again = CONTACT
            .replace("contactinfo", "contactreplace")
            .replace("K1ABC", "K1ABD")
            .replace("16 :43", "16:44");
        assert!(hear(&gone, 10).is_empty());
        assert_eq!(hear(&again, 20), ["N1MM corrected K1ABD"]);
        assert!(
            hear(&again, 30_000).is_empty(),
            "no change, and not deleted"
        );
        let rows = desk.search("", 9).unwrap();
        assert_eq!(
            (rows.len(), rows[0].call.as_str(), rows[0].time.as_str()),
            (1, "K1ABD", "1644")
        );
        assert_eq!(desk.contact(id).unwrap().edit.their_ref, "US-9998");

        // Deleted there: told, and kept here. One this log never had is not news.
        let never = gone.replace("f9ff", "0000");
        assert!(hear(&gone, 40_000).is_empty() && hear(&never, 40_001).is_empty());
        assert_eq!(
            hear(
                &again.replace("f9ff", "1111").replace("K1ABD", "K1AMXT"),
                50_000
            ),
            [
                "Stored K1AMXT from the bus",
                "N1MM deleted K1ABC. It is still in this log"
            ]
        );
        assert_eq!(desk.search("", 9).unwrap().len(), 2);
        // One the operator deleted here stays deleted.
        desk.delete_contact(id).unwrap();
        assert!(hear(&again, 60_000).is_empty());
        assert_eq!(desk.search("", 9).unwrap().len(), 1);
        drop(desk);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_radio_in_use_is_read_and_strangers_are_not() {
        let radio = "<RadioInfo><app>N1MM</app><RadioNr>1</RadioNr><Freq>1402500</Freq><TXFreq>1402700</TXFreq><Mode>USB</Mode><ActiveRadioNr>1</ActiveRadioNr></RadioInfo>";
        let Some(Heard::Radio(rig)) = read(radio) else {
            panic!()
        };
        assert_eq!((rig.freq_hz, rig.mode.as_str()), (14_027_000, "USB"));
        assert_eq!(
            read(&radio.replace("<RadioNr>1", "<RadioNr>2")),
            Some(Heard::Other)
        );
        for odd in [
            "",
            "<",
            "<a",
            "<a>",
            "<contactinfo><app>N1MM</app><call>",
            "<contactinfo></contactinfo>",
            "{}",
            "<contactinfo><app>N1MM</app></contactinfo>",
        ] {
            assert_eq!(read(odd), None, "{odd}");
        }
        assert_eq!(read(&radio.replace("N1MM", "Other")), None);
        for (theirs, ours) in [
            ("USB", ("SSB", "USB")),
            ("PSK31", ("PSK", "PSK31")),
            ("RTTY", ("RTTY", "")),
            ("FSK", ("RTTY", "")),
        ] {
            assert_eq!(mode_of(theirs), ours);
        }
    }

    #[test]
    fn it_listens_on_this_computer_only_while_it_is_on() {
        let (dir, desk) = desk("listen");
        let free = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        let log = Arc::new(ContestLog::open(&dir.join("log.sqlite")));
        assert!(!log.view().settings.on);
        assert!(log
            .set(Settings {
                port: 80,
                ..Settings::default()
            })
            .is_err());
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread = {
            let (log, desk, done) = (Arc::clone(&log), Arc::clone(&desk), Arc::clone(&done));
            std::thread::spawn(move || {
                log.run(
                    &desk,
                    || done.load(std::sync::atomic::Ordering::Relaxed),
                    |_| {},
                );
            })
        };
        let until = |what: &str, ok: &dyn Fn() -> bool| {
            for _ in 0..100 {
                if ok() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            panic!("{what}");
        };
        // The port is taken, and then it is not.
        log.set(Settings {
            on: true,
            port,
            radio: true,
        })
        .unwrap();
        until("in use", &|| log.view().problem.contains("already listens"));
        drop(free);
        until("listening", &|| log.view().problem.is_empty());
        let from = UdpSocket::bind("127.0.0.1:0").unwrap();
        from.send_to(CONTACT.as_bytes(), ("127.0.0.1", port))
            .unwrap();
        until("stored", &|| log.view().contacts == 1);
        assert_eq!(log.view().station, "CONTEST-PC");
        log.set(Settings {
            on: false,
            port,
            radio: true,
        })
        .unwrap();
        until("closed", &|| UdpSocket::bind(("127.0.0.1", port)).is_ok());
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        thread.join().unwrap();
        drop(desk);
        let _ = std::fs::remove_dir_all(dir);
    }
}
