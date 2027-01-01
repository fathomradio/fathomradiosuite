//! The radio of another logging program, read and tuned through its own
//! published interface.
//!
//! Two are known: the API of the N3FJP programs (TCP, port 1100) and the
//! directives of DXLab Commander (TCP, port 52002). The logger never opens a
//! port the program holds. It connects only when the operator switches it on,
//! to this computer or the local network. The program's frequency fills the
//! entry line while the station has no radio. A spot tunes it only when the
//! operator chose the spot and allowed that. Reading a frequency never sets
//! one, so two programs that follow each other cannot go round in circles.
//! Nothing here asks a program to transmit.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use fathomlogger_adif::AdifFile;
use fathomlogger_core::{AdifField, Band};
use fathomlogger_ipc::{derived_event_id, QsoNotice, SuiteEvent};
use serde::{Deserialize, Serialize};

use crate::bus::RigView;
use crate::contestlog::Told;
use crate::desk::Desk;
use crate::relay::local;

const TICK: Duration = Duration::from_millis(250);
const CONNECT: Duration = Duration::from_secs(2);
/// How often to ask for the frequency, which also shows it still answers.
const ASK: Duration = Duration::from_millis(1_500);
/// Without an answer this long, it is gone.
const QUIET: Duration = Duration::from_secs(8);
const RETRY: Duration = Duration::from_secs(5);
/// A request to tune older than this is dropped.
const FRESH: Duration = Duration::from_secs(3);
const MOST: usize = 262_144;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    N3fjp,
    Commander,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::N3fjp => "N3FJP",
            Self::Commander => "Commander",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub on: bool,
    pub kind: Kind,
    pub address: String,
    /// A spot the operator picks may tune it.
    pub tune: bool,
    /// The spot's call goes into its entry box too. Only N3FJP.
    pub fill: bool,
    /// Contacts entered there are stored here. Only N3FJP.
    pub contacts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: false,
            kind: Kind::N3fjp,
            address: "127.0.0.1:1100".into(),
            tune: false,
            fill: false,
            contacts: false,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    pub settings: Settings,
    pub connected: bool,
    /// What the program calls itself.
    pub program: String,
    /// The radio's frequency there, or 0 when it has no radio.
    pub freq_hz: u64,
    pub stored: usize,
    pub problem: String,
}

/// What the window needs to choose where a spot goes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Holder {
    pub name: String,
    pub connected: bool,
    pub radio: bool,
    pub tune: bool,
}

struct Tune {
    freq_hz: u64,
    mode: String,
    call: String,
    asked: Instant,
}

pub struct RadioHolder {
    file: PathBuf,
    view: Mutex<View>,
    tune: Mutex<Option<Tune>>,
}

impl RadioHolder {
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("radioholder.json");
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
            tune: Mutex::new(None),
        }
    }

    fn lock(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn view(&self) -> View {
        self.lock().clone()
    }

    pub fn set(&self, mut settings: Settings) -> Result<(), String> {
        settings.address = local(&settings.address)?.to_string();
        let text = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("cannot keep this choice: {e}"))?;
        let mut view = self.lock();
        *view = View {
            stored: view.stored,
            settings,
            ..View::default()
        };
        Ok(())
    }

    /// For the choice of where a spot goes. None while it is off.
    pub fn holder(&self) -> Option<Holder> {
        let view = self.lock();
        view.settings.on.then(|| Holder {
            name: view.settings.kind.name().into(),
            connected: view.connected,
            radio: view.freq_hz > 0,
            tune: view.settings.tune,
        })
    }

    /// Ask the program to tune to a spot the operator picked. False when it
    /// cannot: nothing waits for later.
    pub fn tune(&self, freq_hz: u64, mode: &str, call: &str) -> bool {
        let ready = self
            .holder()
            .is_some_and(|h| h.connected && h.radio && h.tune);
        if ready {
            *self.tune.lock().unwrap_or_else(|p| p.into_inner()) = Some(Tune {
                freq_hz,
                mode: mode.trim().to_ascii_uppercase(),
                call: call.trim().to_ascii_uppercase(),
                asked: Instant::now(),
            });
        }
        ready
    }

    fn asked(&self) -> Option<Tune> {
        self.tune
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
            .filter(|t| t.asked.elapsed() < FRESH)
    }

    fn radio(&self, rig: Option<RigView>, tell: &mut dyn FnMut(Told)) {
        self.lock().freq_hz = rig.as_ref().map_or(0, |r| r.freq_hz);
        tell(Told::Radio(rig));
    }

    /// Follow the program while it is switched on, until `stop`.
    pub fn run(&self, desk: &Arc<Desk>, stop: impl Fn() -> bool, mut tell: impl FnMut(Told)) {
        while !stop() {
            let settings = self.lock().settings.clone();
            if !settings.on {
                std::thread::sleep(TICK);
                continue;
            }
            let same = || !stop() && self.lock().settings == settings;
            let done = match settings.kind {
                Kind::N3fjp => self.n3fjp(&settings, desk, &same, &mut tell),
                Kind::Commander => self.commander(&settings, &same, &mut tell),
            };
            self.radio(None, &mut tell);
            if !same() {
                continue;
            }
            {
                let mut view = self.lock();
                view.connected = false;
                view.problem = done.err().unwrap_or_default();
            }
            tell(Told::Radio(None));
            let since = Instant::now();
            while same() && since.elapsed() < RETRY {
                std::thread::sleep(TICK);
            }
        }
    }

    /// Stay connected to an N3FJP program. `Err` says why it ended.
    fn n3fjp(
        &self,
        settings: &Settings,
        desk: &Desk,
        same: &dyn Fn() -> bool,
        tell: &mut dyn FnMut(Told),
    ) -> Result<(), String> {
        let mut link = connect(&settings.address)?;
        link.set_read_timeout(Some(TICK))
            .map_err(|e| e.to_string())?;
        let mut say = |text: &str| {
            link.write_all(format!("{text}\r\n").as_bytes())
                .map_err(|e| format!("the connection ended: {e}"))
        };
        say("<CMD><PROGRAM></CMD>")?;
        let (mut heard, mut asked) = (Instant::now(), None::<Instant>);
        let mut rig_there = false;
        let mut text = String::new();
        let mut buf = [0; 8_192];
        while same() {
            if asked.is_none_or(|at| at.elapsed() > ASK) {
                asked = Some(Instant::now());
                let mut say = |text: &str| link.write_all(format!("{text}\r\n").as_bytes());
                say("<CMD><RIGENABLED></CMD>")
                    .and_then(|()| say("<CMD><READBMF></CMD>"))
                    .map_err(|e| format!("the connection ended: {e}"))?;
            }
            if let Some(tune) = self.asked().filter(|_| settings.tune) {
                for line in n3fjp_tune(&tune, settings.fill) {
                    link.write_all(format!("{line}\r\n").as_bytes())
                        .map_err(|e| format!("the connection ended: {e}"))?;
                    // It wants a moment after each action.
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            match link.read(&mut buf) {
                Ok(0) => return Err("the program closed the connection".into()),
                Ok(n) => {
                    heard = Instant::now();
                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(format!("the connection ended: {e}")),
            }
            if heard.elapsed() > QUIET {
                return Err("it is not responding. Is this the port of its API?".into());
            }
            while let Some(end) = text.find("</CMD>") {
                let one: String = text.drain(..end + 6).collect();
                let Some(at) = one.find("<CMD>") else {
                    continue;
                };
                let one = &one[at + 5..one.len() - 6];
                self.lock().connected = true;
                if one.starts_with("<PROGRAMRESPONSE>") {
                    self.lock().program = inside(one, "PGM").chars().take(60).collect();
                } else if one.starts_with("<RIGRESPONSE>") {
                    let rig = inside(one, "RIG");
                    rig_there = !rig.is_empty() && !rig.eq_ignore_ascii_case("none");
                    if !rig_there {
                        self.radio(None, tell);
                    }
                } else if one.starts_with("<READBMFRESPONSE>") && rig_there {
                    self.radio(n3fjp_rig(one), tell);
                } else if one.starts_with("<ENTEREVENT>") && settings.contacts {
                    let said = match n3fjp_contact(one) {
                        Ok(qso) => desk.ingest(&SuiteEvent::QsoLogged { qso }),
                        Err(why) => Some(why),
                    };
                    if let Some(said) = said {
                        self.lock().stored += usize::from(said.starts_with("Stored"));
                        tell(Told::Said(said));
                        tell(Told::Changed);
                    }
                }
            }
            if text.len() > MOST {
                return Err("it is not responding as an N3FJP program does".into());
            }
        }
        // An empty line ends the connection politely.
        let _ = link.write_all(b"\r\n");
        Ok(())
    }

    /// Ask Commander again and again. Each question has its own connection.
    fn commander(
        &self,
        settings: &Settings,
        same: &dyn Fn() -> bool,
        tell: &mut dyn FnMut(Told),
    ) -> Result<(), String> {
        let ask = |command: &str| commander_ask(&settings.address, command);
        let mut last: Option<Instant> = None;
        while same() {
            if last.is_none_or(|at| at.elapsed() > ASK) {
                last = Some(Instant::now());
                let khz = ask("CmdGetFreq")?;
                let freq_hz = khz_to_hz(&khz.replace(',', ""));
                let mode = ask("CmdSendMode")?;
                {
                    let mut view = self.lock();
                    view.connected = true;
                    view.program = "DXLab Commander".into();
                }
                let rig = freq_hz.map(|freq_hz| RigView {
                    freq_hz,
                    mode: mode.trim_end_matches("-R").into(),
                    stale: false,
                });
                self.radio(rig, tell);
            }
            if let Some(tune) = self.asked().filter(|_| settings.tune) {
                if ask("CmdSendTX")?.eq_ignore_ascii_case("ON") {
                    tell(Told::Said(
                        "Commander says the radio transmits, so it was not tuned".into(),
                    ));
                    continue;
                }
                // It reads a frequency the way this computer writes one.
                let shown = ask("CmdSendFreq")?;
                let point = shown
                    .chars()
                    .rev()
                    .find(|c| !c.is_ascii_digit())
                    .unwrap_or('.');
                tell_commander(&settings.address, &commander_tune(&tune, point))?;
                last = None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }
}

fn connect(address: &str) -> Result<TcpStream, String> {
    let to = local(address)?;
    TcpStream::connect_timeout(&to, CONNECT).map_err(|e| match e.kind() {
        ErrorKind::ConnectionRefused => {
            format!("nothing listens at {to}. Start the program, or switch its API on")
        }
        _ => format!("{to}: {e}"),
    })
}

/// What is between `<name>` and `</name>`.
fn inside<'a>(text: &'a str, name: &str) -> &'a str {
    text.split_once(&format!("<{name}>"))
        .and_then(|(_, rest)| rest.split_once(&format!("</{name}>")))
        .map_or("", |(value, _)| value.trim())
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hertz(value: &str, unit: f64) -> Option<u64> {
    let hz = (value.trim().parse::<f64>().ok()? * unit).round();
    (1_000.0..1e12).contains(&hz).then_some(hz as u64)
}

fn khz_to_hz(khz: &str) -> Option<u64> {
    hertz(khz, 1e3)
}

fn n3fjp_rig(one: &str) -> Option<RigView> {
    let freq_hz = hertz(&inside(one, "FREQ").replace(',', "."), 1e6)?;
    let mode = [inside(one, "MODE"), inside(one, "MODETEST")]
        .into_iter()
        .find(|m| !m.is_empty())
        .unwrap_or_default();
    let mode = match mode {
        "PH" => "SSB",
        "DIG" => "",
        other => other,
    };
    Some(RigView {
        freq_hz,
        mode: mode.into(),
        stale: false,
    })
}

/// The radio's own mode for a spot's. None for one only a decoder makes: the
/// radio stays in the mode it has.
fn radio_mode(mode: &str, freq_hz: u64) -> Option<&'static str> {
    Some(match mode {
        "CW" => "CW",
        "SSB" if (5_300_000..5_500_000).contains(&freq_hz) || freq_hz >= 10_000_000 => "USB",
        "SSB" => "LSB",
        "USB" => "USB",
        "LSB" => "LSB",
        "AM" => "AM",
        "FM" => "FM",
        "RTTY" => "RTTY",
        _ => return None,
    })
}

#[allow(clippy::cast_precision_loss)]
fn n3fjp_tune(tune: &Tune, fill: bool) -> Vec<String> {
    let mhz = tune.freq_hz as f64 / 1e6;
    let mut lines = Vec::new();
    if let Some(mode) = radio_mode(&tune.mode, tune.freq_hz) {
        lines.push(format!("<CMD><CHANGEMODE><VALUE>{mode}</VALUE></CMD>"));
    }
    lines.push(format!("<CMD><CHANGEFREQ><VALUE>{mhz:.6}</VALUE><SUPPRESSMODEDEFAULT>TRUE</SUPPRESSMODEDEFAULT></CMD>"));
    let plain = tune
        .call
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'/');
    if fill && plain && !tune.call.is_empty() {
        lines.push(format!(
            "<CMD><UPDATE><CONTROL>TXTENTRYCALL</CONTROL><VALUE>{}</VALUE></CMD>",
            tune.call
        ));
        lines.push("<CMD><ACTION><VALUE>CALLTAB</VALUE></CMD>".into());
    }
    lines
}

/// A contact entered there. It tells the call, band, mode and time, and no
/// reports.
fn n3fjp_contact(one: &str) -> Result<QsoNotice, String> {
    let call = inside(one, "CALL").to_ascii_uppercase();
    let lost = |what: &str| format!("N3FJP logged {call}, but {what}. It is not in this log");
    let band = inside(one, "BAND");
    let band = Band::parse(band)
        .or_else(|_| Band::parse(&format!("{band}M")))
        .map_err(|_| lost("its band is not known"))?;
    let mode = match (inside(one, "MODE"), inside(one, "MODETEST")) {
        ("" | "PH", "PH") => "SSB",
        ("", "CW") => "CW",
        ("" | "DIG", _) => return Err(lost("only as digital, without the mode")),
        (mode, _) => mode,
    };
    let (date, time) = (inside(one, "QSO_DATE"), inside(one, "TIME_ON"));
    let digits = |text: &str, n: &[usize]| {
        n.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
    };
    if !digits(date, &[8]) || !digits(time, &[4, 6]) {
        return Err(lost("its time is not known"));
    }
    let record = [
        ("CALL", call.as_str()),
        ("QSO_DATE", date),
        ("TIME_ON", time),
        ("BAND", band.as_adif()),
        ("MODE", mode),
    ]
    .into_iter()
    .map(|(name, value)| AdifField::new(name, value))
    .collect();
    let mut file = AdifFile::export(&[], env!("CARGO_PKG_VERSION"), &[]);
    file.records = vec![record];
    Ok(QsoNotice {
        event_id: derived_event_id("n3fjp", &[&call, date, time, band.as_adif(), mode]),
        freq_hz: 0,
        mode: mode.into(),
        grid: String::new(),
        time_on: format!("{date} {time}"),
        rst_sent: String::new(),
        rst_rcvd: String::new(),
        adif: fathomlogger_adif::write(&file),
        utc_ms: None,
        call,
    })
}

/// One field the way the directives write it.
fn field(name: &str, value: &str) -> String {
    format!("<{name}:{}>{value}", value.len())
}

fn directive(command: &str, parameters: &str) -> String {
    field("command", command) + &field("parameters", parameters)
}

fn commander_tune(tune: &Tune, point: char) -> String {
    let (khz, rest) = (tune.freq_hz / 1_000, tune.freq_hz % 1_000);
    let khz = if rest == 0 {
        khz.to_string()
    } else {
        format!("{khz}{point}{rest:03}")
    };
    let freq = field("xcvrfreq", &khz);
    match radio_mode(&tune.mode, tune.freq_hz) {
        Some(mode) => directive("CmdSetFreqMode", &(freq + &field("xcvrmode", mode))),
        None => directive("CmdSetFreq", &freq),
    }
}

fn tell_commander(address: &str, directive: &str) -> Result<TcpStream, String> {
    let mut link = connect(address)?;
    link.write_all(directive.as_bytes())
        .and_then(|()| link.set_read_timeout(Some(Duration::from_secs(1))))
        .map_err(|e| format!("Commander: {e}"))?;
    Ok(link)
}

/// The value of the one field Commander answers with.
fn commander_ask(address: &str, command: &str) -> Result<String, String> {
    let mut link = tell_commander(address, &directive(command, ""))?;
    let (mut got, mut buf) = (Vec::new(), [0; 512]);
    loop {
        let text = String::from_utf8_lossy(&got);
        if let Some((head, rest)) = text.split_once('>') {
            let length = head.rsplit(':').next().and_then(|n| n.trim().parse().ok());
            let length: usize = length.ok_or("it is not responding as Commander does")?;
            if let Some(value) = rest.get(..length) {
                return Ok(value.trim().into());
            }
        }
        match link.read(&mut buf) {
            Ok(n) if n > 0 && got.len() < 4_096 => got.extend(&buf[..n]),
            // Not every radio says whether it transmits.
            _ if command == "CmdSendTX" => return Ok(String::new()),
            _ => return Err("it is not responding. Is this the port of Commander?".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    fn tune(freq_hz: u64, mode: &str) -> Tune {
        Tune {
            freq_hz,
            mode: mode.into(),
            call: "K1ABC".into(),
            asked: Instant::now(),
        }
    }

    fn desk(name: &str) -> (PathBuf, Arc<Desk>) {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-hold-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        (dir, Arc::new(desk))
    }

    #[test]
    fn directives_are_written_as_published() {
        assert_eq!(
            commander_tune(&tune(14_080_000, "RTTY"), '.'),
            "<command:14>CmdSetFreqMode<parameters:33><xcvrfreq:5>14080<xcvrmode:4>RTTY"
        );
        assert_eq!(
            commander_tune(&tune(14_074_500, "FT8"), ','),
            "<command:10>CmdSetFreq<parameters:21><xcvrfreq:9>14074,500"
        );
        assert_eq!(khz_to_hz(&"14,010.500".replace(',', "")), Some(14_010_500));
        assert_eq!(khz_to_hz(".000"), None);
        assert_eq!(
            n3fjp_tune(&tune(7_200_000, "SSB"), true),
            [
                "<CMD><CHANGEMODE><VALUE>LSB</VALUE></CMD>",
                "<CMD><CHANGEFREQ><VALUE>7.200000</VALUE><SUPPRESSMODEDEFAULT>TRUE</SUPPRESSMODEDEFAULT></CMD>",
                "<CMD><UPDATE><CONTROL>TXTENTRYCALL</CONTROL><VALUE>K1ABC</VALUE></CMD>",
                "<CMD><ACTION><VALUE>CALLTAB</VALUE></CMD>"
            ]
        );
        assert_eq!(n3fjp_tune(&tune(14_074_000, "FT8"), false).len(), 1);
    }

    #[test]
    fn a_contact_without_a_mode_or_band_is_told_and_not_stored() {
        let event = |band: &str, mode: &str, test: &str| {
            format!("<ENTEREVENT><QSOCOUNT>7</QSOCOUNT><CALL>K1ABC</CALL><BAND>{band}</BAND><MODE>{mode}</MODE><MODETEST>{test}</MODETEST><QSO_DATE>20261220</QSO_DATE><TIME_ON>144300</TIME_ON>")
        };
        let qso = n3fjp_contact(&event("40", "", "PH")).unwrap();
        assert_eq!((qso.mode.as_str(), qso.call.as_str()), ("SSB", "K1ABC"));
        assert!(qso.adif.contains("40M") && qso.event_id.starts_with("n3fjp"));
        assert!(n3fjp_contact(&event("40", "", "DIG"))
            .unwrap_err()
            .contains("without the mode"));
        assert!(n3fjp_contact(&event("33", "CW", "CW"))
            .unwrap_err()
            .contains("band"));
    }

    /// Run a holder against `address` until the test is over.
    fn follow(
        name: &str,
        settings: Settings,
        during: impl FnOnce(&RadioHolder, &Desk, &mpsc::Receiver<Told>),
    ) {
        let (dir, desk) = desk(name);
        let holder = Arc::new(RadioHolder::open(&dir.join("log.sqlite")));
        holder.set(settings).unwrap();
        let (stop, (tx, rx)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
        let thread = {
            let (holder, desk, stop) = (Arc::clone(&holder), Arc::clone(&desk), Arc::clone(&stop));
            std::thread::spawn(move || {
                holder.run(&desk, || stop.load(Ordering::Relaxed), |t| drop(tx.send(t)));
            })
        };
        during(&holder, &desk, &rx);
        stop.store(true, Ordering::Relaxed);
        thread.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let since = Instant::now();
        while !done() {
            assert!(since.elapsed() < Duration::from_secs(6), "not {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn an_n3fjp_program_is_read_and_tuned_only_when_allowed() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap().to_string();
        let (tx, got) = mpsc::channel();
        std::thread::spawn(move || {
            // The first connection may not tune, the second may.
            for _ in 0..2 {
                let (mut link, _) = server.accept().unwrap();
                let mut lines = std::io::BufReader::new(link.try_clone().unwrap());
                let mut line = String::new();
                while std::io::BufRead::read_line(&mut lines, &mut line).unwrap_or(0) > 0 {
                    let answer = match line.trim() {
                        "<CMD><PROGRAM></CMD>" => "<CMD><PROGRAMRESPONSE><PGM>Example Log</PGM><VER>5.5</VER></CMD>\r\n<CMD><ENTEREVENT><CALL>K1ABD</CALL><BAND>20</BAND><MODE>CW</MODE><MODETEST>CW</MODETEST><QSO_DATE>20261220</QSO_DATE><TIME_ON>144300</TIME_ON></CMD>\r\n",
                        "<CMD><RIGENABLED></CMD>" => "<CMD><RIGRESPONSE><RIG>Example</RIG></CMD>\r\n",
                        // In two pieces, as TCP may bring it.
                        "<CMD><READBMF></CMD>" => {
                            let _ = link.write_all(b"<CMD><READBMFRESPONSE><BAND>40</BAND><MODE>SSB</MO");
                            std::thread::sleep(Duration::from_millis(30));
                            "DE><MODETEST>PH</MODETEST><FREQ>7.22802</FREQ></CMD>\r\n"
                        }
                        other => {
                            let _ = tx.send(other.to_string());
                            ""
                        }
                    };
                    if link.write_all(answer.as_bytes()).is_err() {
                        break;
                    }
                    line.clear();
                }
            }
        });
        let settings = Settings {
            on: true,
            address,
            contacts: true,
            ..Settings::default()
        };
        follow("n3", settings.clone(), |holder, desk, _| {
            until("connected", || holder.view().freq_hz == 7_228_020);
            assert_eq!(holder.view().program, "Example Log");
            until("stored", || holder.view().stored == 1);
            assert_eq!(desk.search("", 9).unwrap()[0].call, "K1ABD");
            assert!(!holder.tune(14_025_000, "CW", "K1ABC"));
            let settings = Settings {
                tune: true,
                ..settings.clone()
            };
            holder.set(settings).unwrap();
            until("back", || holder.tune(14_025_000, "CW", "K1ABC"));
            let mut told = Vec::new();
            while let Ok(line) = got.recv_timeout(Duration::from_millis(700)) {
                told.push(line);
            }
            told.retain(|l| !l.is_empty());
            assert_eq!(told.len(), 2, "{told:?}");
            assert!(told[0].contains("CHANGEMODE") && told[1].contains("14.025000"));
        });
    }

    #[test]
    fn commander_is_asked_and_left_alone_while_it_transmits() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap().to_string();
        let sending = Arc::new(AtomicBool::new(true));
        let (tx, got) = mpsc::channel();
        let on = Arc::clone(&sending);
        std::thread::spawn(move || {
            for link in server.incoming() {
                let mut link = link.unwrap();
                let mut buf = [0; 512];
                let n = link.read(&mut buf).unwrap_or(0);
                let asked = String::from_utf8_lossy(&buf[..n]).into_owned();
                let answer = if asked.contains("CmdGetFreq") || asked.contains("CmdSendFreq") {
                    "<CmdFreq:10>14,010.500"
                } else if asked.contains("CmdSendMode") {
                    "<CmdMode:4>CW-R"
                } else if asked.contains("CmdSendTX") {
                    if on.load(Ordering::Relaxed) {
                        "<CmdTX:2>ON"
                    } else {
                        "<CmdTX:3>OFF"
                    }
                } else {
                    let _ = tx.send(asked);
                    ""
                };
                let _ = link.write_all(answer.as_bytes());
            }
        });
        let settings = Settings {
            on: true,
            kind: Kind::Commander,
            address,
            tune: true,
            ..Settings::default()
        };
        follow("commander", settings, |holder, _, told| {
            until("read", || holder.view().freq_hz == 14_010_500);
            assert!(holder.tune(7_030_500, "CW", "K1ABC"));
            let since = Instant::now();
            loop {
                assert!(since.elapsed() < Duration::from_secs(5));
                match told.recv_timeout(Duration::from_secs(5)).unwrap() {
                    Told::Said(said) => break assert!(said.contains("transmits")),
                    Told::Radio(Some(rig)) => assert_eq!(rig.mode, "CW"),
                    _ => {}
                }
            }
            assert!(got.try_recv().is_err());
            sending.store(false, Ordering::Relaxed);
            assert!(holder.tune(7_030_500, "CW", "K1ABC"));
            let sent = got.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(
                sent.contains("<xcvrfreq:8>7030.500<xcvrmode:2>CW"),
                "{sent}"
            );
        });
    }

    #[test]
    fn an_address_elsewhere_is_refused_and_nobody_there_is_said() {
        let (dir, _) = desk("far");
        let holder = RadioHolder::open(&dir.join("log.sqlite"));
        assert!(!holder.view().settings.on && holder.holder().is_none());
        let far = Settings {
            address: "8.8.8.8:1100".into(),
            ..Settings::default()
        };
        assert!(holder.set(far).is_err());
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(connect(&closed.to_string())
            .unwrap_err()
            .contains("nothing listens"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
