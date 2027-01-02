// SPDX-License-Identifier: GPL-2.0-or-later

//! Several radios on one computer: simulated ones, each with its own station.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use fathom_client::{Identity, LeasePtt};
use fathom_ipc::{
    open, ChosenRadio, ConnectOptions, RadioReport, RadioState, ReleaseReason, Session,
    StationLink, SuiteEvent, SuitePeer,
};
use fathom_rig::ptt::{FakePtt, Ptt};
use fathom_rig::rigctld::fake::FakeRigctld;
use fathom_rig::{Backend, RigOptions};
use fathom_stationd::radios::{change_radio, list_radios, RadiosChange};
use fathom_stationd::{setups, start_with, Config, RadiosConfig, Running};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("fathom-radios-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn one(&self, name: &str) -> RadioReport {
        let all = list_radios(&self.0).unwrap();
        all.into_iter().find(|r| r.name == name).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A simulated radio with a station of its own.
struct Radio {
    rig: FakeRigctld,
    ptt: FakePtt,
    station: Running,
    panel: SocketAddr,
}

impl Radio {
    fn config(dir: &Path, name: &str, rig: &FakeRigctld) -> Config {
        Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            panel: Some("127.0.0.1:0".parse().unwrap()),
            rig: RigOptions {
                passive_rx: false,
                backend: Backend::Rigctld { addr: rig.addr() },
            },
            passive_rx: false,
            radios: Some(RadiosConfig::new(dir, name)),
            ..Config::default()
        }
    }

    fn start(dir: &Path, name: &str, hz: u64, change: impl FnOnce(&mut Config)) -> Self {
        let rig = FakeRigctld::start();
        rig.state().frequency = hz;
        let mut config = Self::config(dir, name, &rig);
        change(&mut config);
        let ptt = FakePtt::new();
        let station = start_with(config, Some(Box::new(ptt.clone()))).unwrap();
        let panel = station.panel_addr().unwrap();
        let radio = Self {
            rig,
            ptt,
            station,
            panel,
        };
        until("the dial is written down", || {
            let all = list_radios(dir).unwrap();
            all.iter().any(|r| r.name == name && r.freq_hz == hz)
        });
        radio
    }

    fn app(&self) -> App {
        App::new(self.station.addr())
    }

    fn post(&self, path: &str, body: &str) -> String {
        post(self.panel, path, body)
    }
}

fn together(config: &mut Config) {
    config.radios.as_mut().unwrap().together = true;
}

struct App {
    session: Session,
    lease: u64,
}

impl App {
    fn new(addr: SocketAddr) -> Self {
        let options = ConnectOptions {
            addr,
            peer: SuitePeer::FathomCw,
            version: "0.1.0".into(),
            client: "cw".into(),
            timeout: Duration::from_secs(2),
        };
        let StationLink::Live(session) = open(&options).unwrap() else {
            panic!("the station did not answer");
        };
        Self { session, lease: 0 }
    }

    fn hear<T>(&mut self, what: impl Fn(&SuiteEvent) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(8);
        loop {
            assert!(Instant::now() < end, "the station did not say it");
            let event = self
                .session
                .recv_timeout(Duration::from_millis(50))
                .unwrap();
            if let Some(found) = event.as_ref().and_then(&what) {
                return found;
            }
        }
    }

    /// Ask for the transmitter for `hold_ms` and key it.
    fn key_for(&mut self, hold_ms: u64) -> Result<(), String> {
        let client = "cw".to_string();
        self.session
            .send(&SuiteEvent::PttRequest {
                client: client.clone(),
                hold_ms,
            })
            .unwrap();
        self.lease = self.hear(|e| match e {
            SuiteEvent::PttGrant { lease, .. } => Some(*lease),
            _ => None,
        });
        let lease = self.lease;
        self.session
            .send(&SuiteEvent::PttKey { client, lease })
            .unwrap();
        self.hear(|e| match e {
            SuiteEvent::PttState { keyed: true, .. } => Some(Ok(())),
            SuiteEvent::Fault { text } => Some(Err(text.clone())),
            _ => None,
        })
    }

    fn key(&mut self) -> Result<(), String> {
        self.key_for(60_000)
    }

    fn release(&mut self) {
        let lease = self.lease;
        self.session
            .send(&SuiteEvent::PttRelease {
                client: "cw".into(),
                lease,
            })
            .unwrap();
        self.hear(|e| matches!(e, SuiteEvent::PttReleased { .. }).then_some(()));
    }
}

#[test]
fn one_radio_transmits_at_a_time_however_the_first_one_ends() {
    let folder = Folder::new("turns");
    let short = |config: &mut Config| config.max_key = Duration::from_millis(900);
    let a = Radio::start(&folder.0, "Main", 14_025_000, short);
    let b = Radio::start(&folder.0, "Second", 7_025_000, |_| {});
    let mut second = b.app();
    let refused = |second: &mut App| {
        let why = second.key().unwrap_err();
        assert!(why.contains("Main transmits"), "{why}");
        assert!(!b.ptt.log().iter().any(|(on, _)| *on), "never told to key");
        second.release();
    };
    // The app gives it back.
    let mut first = a.app();
    first.key().unwrap();
    assert!(a.ptt.is_keyed());
    assert_eq!(folder.one("Main").state, RadioState::Transmits);
    refused(&mut second);
    first.release();
    // The app goes away while it transmits.
    first.key().unwrap();
    refused(&mut second);
    drop(first);
    until("unkeyed", || !a.ptt.is_keyed());
    // Its lease runs out.
    let mut first = a.app();
    first.key_for(400).unwrap();
    refused(&mut second);
    first.hear(|e| {
        matches!(
            e,
            SuiteEvent::PttReleased {
                reason: ReleaseReason::Timeout,
                ..
            }
        )
        .then_some(())
    });
    // Its key sticks, and the time limit ends it.
    first.key().unwrap();
    refused(&mut second);
    until("the time limit", || a.station.watchdog_trips() > 0);
    until("the mark is gone", || {
        folder.one("Main").state == RadioState::Receives
    });
    second.key().unwrap();
    assert!(b.ptt.is_keyed() && !a.ptt.is_keyed());
    let why = a.app().key().unwrap_err();
    assert!(why.contains("Second transmits"), "{why}");
}

#[test]
fn two_that_ask_at_the_same_moment_do_not_both_get_it() {
    let folder = Folder::new("race");
    let a = Radio::start(&folder.0, "Main", 14_025_000, |_| {});
    let b = Radio::start(&folder.0, "Second", 7_025_000, |_| {});
    let (mut one, mut two) = (a.app(), b.app());
    for _ in 0..12 {
        let gate = Arc::new(Barrier::new(2));
        let got = std::thread::scope(|s| {
            let runs = [&mut one, &mut two].map(|app| {
                let gate = Arc::clone(&gate);
                s.spawn(move || {
                    gate.wait();
                    app.key().is_ok()
                })
            });
            runs.map(|run| run.join().unwrap())
        });
        assert_eq!(got.iter().filter(|ok| **ok).count(), 1, "{got:?}");
        assert!(a.ptt.is_keyed() != b.ptt.is_keyed());
        one.release();
        two.release();
    }
}

#[test]
fn two_transmit_together_only_when_both_may_and_nothing_is_shared() {
    let folder = Folder::new("together");
    let a = Radio::start(&folder.0, "Main", 14_025_000, |c| {
        together(c);
        c.radios.as_mut().unwrap().shares = vec!["Tower".into()];
    });
    let b = Radio::start(&folder.0, "Second", 7_025_000, together);
    let c = Radio::start(&folder.0, "Third", 21_025_000, |c| {
        together(c);
        c.radios.as_mut().unwrap().shares = vec!["Amp".into(), "tower".into()];
    });
    let d = Radio::start(&folder.0, "Fourth", 28_025_000, |_| {});
    let mut first = a.app();
    first.key().unwrap();
    let mut second = b.app();
    second.key().unwrap();
    assert!(a.ptt.is_keyed() && b.ptt.is_keyed());
    let why = c.app().key().unwrap_err();
    assert!(
        why.contains("both use Amp") || why.contains("both use tower"),
        "{why}"
    );
    let why = d.app().key().unwrap_err();
    assert!(why.ends_with("transmits"), "{why}");

    // An app does not take a transmitting radio to another band.
    second
        .session
        .send(&SuiteEvent::SetDial {
            freq_hz: 14_030_000,
            mode: None,
            passband_hz: None,
        })
        .unwrap();
    let why = second.hear(|e| match e {
        SuiteEvent::Fault { text } => Some(text.clone()),
        _ => None,
    });
    assert!(why.contains("the radio transmits"), "{why}");
    assert_eq!(b.rig.state().frequency, 7_025_000);

    // Somebody at the knob does. The one that moved gives way.
    b.rig.state().frequency = 14_030_000;
    let why = second.hear(|e| match e {
        SuiteEvent::Fault { text } => Some(text.clone()),
        _ => None,
    });
    assert!(why.contains("Main transmits on this band"), "{why}");
    until("Second is quiet", || !b.ptt.is_keyed());
    assert!(a.ptt.is_keyed());
    until("the mark is gone", || {
        folder.one("Second").state == RadioState::Receives
    });
    let why = second.key().unwrap_err();
    assert!(why.contains("on this band"), "{why}");
    second.release();
    // A dial in no amateur band could be anywhere.
    b.rig.state().frequency = 9_500_000;
    until("the dial is known", || {
        folder.one("Second").freq_hz == 9_500_000
    });
    let why = second.key().unwrap_err();
    assert!(why.contains("not known"), "{why}");
}

#[test]
fn a_name_and_a_port_belong_to_one_station() {
    let folder = Folder::new("names");
    let a = Radio::start(&folder.0, "Main", 14_025_000, |_| {});
    let other = FakeRigctld::start();
    let fails = |config: Config| {
        let done = start_with(config, Some(Box::new(FakePtt::new())));
        done.err().expect("it must not start").to_string()
    };
    let why = fails(Radio::config(&folder.0, "MAIN", &other));
    assert!(why.contains("already runs"), "{why}");
    let why = fails(Radio::config(&folder.0, "Second", &a.rig));
    assert!(
        why.contains("Main already uses the radio control at"),
        "{why}"
    );
    let mut config = Radio::config(&folder.0, "Second", &other);
    config.radios.as_mut().unwrap().follow = Some("second".into());
    assert!(fails(config).contains("follow itself"));
    // Neither of them took a place or touched the radio of the other.
    assert_eq!(list_radios(&folder.0).unwrap().len(), 1);
    assert!(other.state().commands.is_empty());

    // At most eight are remembered, running or not.
    let quiet = |name: &str| Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        radios: Some(RadiosConfig::new(&folder.0, name)),
        ..Config::default()
    };
    for n in 2..=8 {
        drop(start_with(quiet(&format!("R{n}")), None).unwrap());
    }
    assert!(fails(quiet("R9")).contains("8 radios"));
    let names = || {
        let all = list_radios(&folder.0).unwrap();
        all.into_iter().map(|r| r.name).collect::<Vec<_>>()
    };
    assert_eq!(names()[..3], ["Main", "R2", "R3"]);
    assert_eq!(folder.one("R2").state, RadioState::Off);
    assert!(a
        .post("/radios", r#"{"do":"up","name":"R3"}"#)
        .contains("204"));
    assert!(a
        .post("/radios", r#"{"do":"forget","name":"R2"}"#)
        .contains("204"));
    let own = a.post("/radios", r#"{"do":"forget","name":"Main"}"#);
    assert!(
        own.contains("409") && own.contains("Stop it first"),
        "{own}"
    );
    assert_eq!(names()[..3], ["Main", "R3", "R4"]);
    drop(start_with(quiet("R9"), None).unwrap());
    assert_eq!(names().last().unwrap(), "R9");
}

#[test]
fn what_cannot_be_read_blocks() {
    let folder = Folder::new("broken");
    let a = Radio::start(&folder.0, "Main", 14_025_000, |_| {});
    let file = folder.0.join("radio-0000000000000000.json");
    std::fs::write(&file, "{").unwrap();
    let mut app = a.app();
    let why = app.key().unwrap_err();
    assert!(why.contains("cannot be read"), "{why}");
    assert!(!a.ptt.is_keyed());
    app.release();
    change_radio(&folder.0, "radio-0000000000000000", RadiosChange::Clear).unwrap();
    app.key().unwrap();
}

#[test]
fn a_radio_follows_another_until_it_is_tuned_itself() {
    let folder = Folder::new("follow");
    let a = Radio::start(&folder.0, "Main", 14_025_000, |_| {});
    let b = Radio::start(&folder.0, "Second", 14_025_000, |c| {
        c.radios.as_mut().unwrap().follow = Some("main".into());
    });
    a.rig.state().frequency = 14_040_000;
    until("it followed", || b.rig.state().frequency == 14_040_000);
    assert_eq!(folder.one("Second").follows.as_deref(), Some("main"));
    // Not under a transmission of its own.
    let mut app = b.app();
    app.key().unwrap();
    a.rig.state().frequency = 7_010_000;
    until("the news is there", || {
        folder.one("Main").freq_hz == 7_010_000
    });
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(b.rig.state().frequency, 14_040_000);
    app.release();
    until("it caught up", || b.rig.state().frequency == 7_010_000);
    until("it knows", || folder.one("Second").freq_hz == 7_010_000);
    // The operator takes the knob.
    b.rig.state().frequency = 7_030_000;
    until("it stopped following", || {
        folder.one("Second").paused.is_some()
    });
    a.rig.state().frequency = 7_015_000;
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(b.rig.state().frequency, 7_030_000);
    assert!(b.post("/follow", r#"{"do":"follow"}"#).contains("204"));
    until("it follows again", || b.rig.state().frequency == 7_015_000);
    assert!(a
        .rig
        .state()
        .commands
        .iter()
        .all(|c| !c.starts_with(['F', 'M', 'T', 't'])));
}

fn post(at: SocketAddr, path: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(at).unwrap();
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {at}\r\nOrigin: http://{at}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn the_panel_starts_a_saved_radio_and_that_one_stops_itself() {
    let folder = Folder::new("start");
    let kept = Folder::new("start-setups");
    let file = kept.0.join("setups.json");
    let second = FakeRigctld::start();
    second.state().frequency = 7_030_000;
    let words = |text: String| -> Vec<String> { text.split(' ').map(String::from).collect() };
    let fine = |_: &[String]| Ok(());
    let options = words(format!(
        "--listen 127.0.0.1:0 --panel 127.0.0.1:0 --rigctld {} --radio Second --radios-dir {}",
        second.addr(),
        folder.0.display()
    ));
    setups::save(&file, "Second rig", &options, fine).unwrap();
    // The same name and the same radio: this one cannot start beside it.
    setups::save(&file, "Again", &options, fine).unwrap();
    let rig = FakeRigctld::start();
    rig.state().frequency = 14_025_000;
    // A process of its own, as it starts its own program again.
    let _main = Process::with(&folder, "Main", &rig.addr().to_string(), |command| {
        command
            .args(["--panel", "127.0.0.1:0", "--setups"])
            .arg(&file);
    });
    let main = folder.one("Main").panel.unwrap();
    let start = |name: &str| post(main, "/start", &format!(r#"{{"setup":"{name}"}}"#));

    assert!(start("Nothing").starts_with("HTTP/1.1 409"));
    let reply = start("Second rig");
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    until("it answers", || folder.one("Second").freq_hz == 7_030_000);
    let one = folder.one("Second");
    assert_eq!((one.state, one.armed), (RadioState::Receives, false));
    let reply = start("Again");
    assert!(reply.starts_with("HTTP/1.1 409"), "{reply}");

    // A hand made file cannot arm one with a click.
    std::fs::write(&file, r#"{"Armed":["--arm-tx","--radio","Third"]}"#).unwrap();
    let reply = start("Armed");
    assert!(reply.contains("by hand"), "{reply}");

    let panel = one.panel.unwrap();
    assert!(post(panel, "/quit", "{}").starts_with("HTTP/1.1 400"));
    assert!(post(panel, "/quit", r#"{"do":"quit"}"#).starts_with("HTTP/1.1 204"));
    until("it stopped", || {
        folder.one("Second").state == RadioState::Off
    });
}

#[test]
fn the_panel_starts_the_station_again_with_another_radio_or_as_it_was() {
    let folder = Folder::new("again");
    let kept = Folder::new("again-setups");
    let file = kept.0.join("setups.json");
    let (first, other) = (FakeRigctld::start(), FakeRigctld::start());
    first.state().frequency = 14_025_000;
    {
        // MD5 of `test secret`.
        let mut other = other.state();
        other.frequency = 7_030_000;
        other.password = Some("2fa959d2db491f91659a3473ffaaded9".into());
    }
    let free = || {
        let bound = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        bound.local_addr().unwrap()
    };
    // The page stays where it is, so the ports are named.
    let (panel, listen) = (free(), free());
    let _station = Process::with(&folder, "Main", &first.addr().to_string(), |command| {
        command.args(["--panel", &panel.to_string()]);
        command.args(["--listen", &listen.to_string()]);
        command.arg("--setups").arg(&file);
    });
    until("the first answers", || {
        folder.one("Main").freq_hz == 14_025_000
    });
    let connect = |name: &str, replace: bool, at: SocketAddr, password: &str| {
        post(
            panel,
            "/connect",
            &format!(
                r#"{{"name":"{name}","replace":{replace},"radio":{{"kind":"rigctld","at":"{at}","password":"{password}"}}}}"#
            ),
        )
    };
    // Nowhere but on this computer.
    let reply = connect("Far", false, "192.0.2.1:4532".parse().unwrap(), "");
    assert!(reply.starts_with("HTTP/1.1 409"), "{reply}");
    assert!(!file.exists());

    let reply = connect("Other", false, other.addr(), "test secret");
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    until("the other answers", || {
        folder.one("Main").freq_hz == 7_030_000
    });
    let one = folder.one("Main");
    assert_eq!((one.station, one.panel), (Some(listen), Some(panel)));
    assert_eq!((one.state, one.armed), (RadioState::Receives, false));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("secret") && !text.contains("arm"), "{text}");

    // It is not replaced unasked.
    let reply = connect("Other", false, first.addr(), "");
    assert!(reply.contains("there is a setup named Other"), "{reply}");
    let _second = Radio::start(&folder.0, "Second", 21_025_000, |_| ());
    let taken = folder.one("Second").station;
    assert!(taken.is_some());
    let reply = connect("Other", true, _second.rig.addr(), "");
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    // Another station has that radio, so this one goes on with its own.
    let choices = || {
        let mut stream = TcpStream::connect(panel).ok()?;
        let request = format!("GET /choices.json HTTP/1.1\r\nHost: {panel}\r\n\r\n");
        stream.write_all(request.as_bytes()).ok()?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).ok()?;
        Some(reply)
    };
    until("it says why", || {
        choices().is_some_and(|c| c.contains("Other did not start"))
    });
    until("it goes on", || folder.one("Main").freq_hz == 7_030_000);
    for rig in [&first, &other] {
        let sent = rig.state().commands.clone();
        assert!(!sent.iter().any(|c| c == "t" || c.starts_with("T ")));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_panel_takes_the_address_of_a_decoder_from_its_settings() {
    use fathom_ipc::wsjtx::{encode, Status, WsjtxMessage};
    let folder = Folder::new("decoder");
    let kept = Folder::new("decoder-settings");
    std::fs::create_dir_all(&kept.0).unwrap();
    let (file, ini) = (kept.0.join("setups.json"), kept.0.join("WSJT-X.ini"));
    let rig = FakeRigctld::start();
    rig.state().frequency = 14_074_000;
    let free = || {
        let bound = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        bound.local_addr().unwrap()
    };
    let (panel, sends_to) = (free(), free());
    let settings = |host: &str| {
        let text = format!(
            "[Configuration]\nUDPServer={host}\nUDPServerPort={}\n",
            sends_to.port()
        );
        std::fs::write(&ini, text).unwrap();
    };
    settings("192.0.2.1");
    std::fs::write(kept.0.join("WSJT-Xtra.ini"), "").unwrap();
    let _station = Process::with(&folder, "Main", &rig.addr().to_string(), |command| {
        command.env("XDG_CONFIG_HOME", &kept.0);
        command.args(["--panel", &panel.to_string(), "--setups"]);
        command.arg(&file);
    });
    until("it runs", || folder.one("Main").freq_hz == 14_074_000);
    let get = |path: &str| {
        let mut stream = TcpStream::connect(panel).ok()?;
        let request = format!("GET {path} HTTP/1.1\r\nHost: {panel}\r\n\r\n");
        stream.write_all(request.as_bytes()).ok()?;
        let mut reply = String::new();
        stream.read_to_string(&mut reply).ok()?;
        Some(reply)
    };
    let choose = |program: &str| {
        let body = format!(r#"{{"name":"Digital","program":"{program}"}}"#);
        post(panel, "/decoder", &body)
    };

    let list = get("/decoders.json").unwrap();
    assert!(
        list.contains("not this computer") && !list.contains("Xtra"),
        "{list}"
    );
    assert!(choose("WSJT-X").starts_with("HTTP/1.1 409"));
    assert!(choose("../x").starts_with("HTTP/1.1 409"));
    // The page cannot name an address.
    let body = format!(r#"{{"name":"A","program":"WSJT-X","at":"{sends_to}"}}"#);
    assert!(post(panel, "/decoder", &body).starts_with("HTTP/1.1 400"));
    assert!(!file.exists());

    settings("127.0.0.1");
    let reply = choose("WSJT-X");
    assert!(reply.starts_with("HTTP/1.1 204"), "{reply}");
    until("it listens there", || {
        get("/decoders.json").is_some_and(|l| l.contains(r#""heard":true"#))
    });
    let status = encode(&WsjtxMessage::Status(Status::empty(
        "WSJT-X", 14_074_000, "FT8",
    )));
    let program = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    until("the decoder is shown", || {
        program.send_to(&status, sends_to).unwrap();
        get("/status.json").is_some_and(|s| s.contains(r#""decoders":[{"#))
    });
    assert_eq!(folder.one("Main").freq_hz, 14_074_000);
    assert!(!folder.one("Main").armed);
}

#[test]
fn an_app_keeps_to_the_radio_that_was_chosen() {
    let folder = Folder::new("chosen");
    let kept = Folder::new("chosen-file");
    let file = kept.0.join("radio.json");
    let main = Radio::start(&folder.0, "Main", 14_025_000, |_| ());
    let second = Radio::start(&folder.0, "Second", 7_030_000, |_| ());
    let usual = main.station.addr();
    let open = || ChosenRadio::open(Some(file.clone()), SuitePeer::FathomLogger).usual(usual);

    let app = open();
    assert_eq!(app.station(), Ok(usual));
    assert!(app.choose(Some("Third")).is_err());
    until("both are listed", || app.look().radios.len() == 2);
    app.choose(Some("second")).unwrap();
    assert_eq!(app.station(), Ok(second.station.addr()));

    // It is kept, and found again where its station is now.
    let app = open();
    assert_eq!(app.look().chosen.as_deref(), Some("Second"));
    let before = second.station.addr();
    drop(second);
    let err = app.station().unwrap_err();
    assert!(err.contains("Second is not running"), "{err}");
    assert!(app.look().problem.is_some());
    // Another radio at the old address is not taken for it.
    let third = Radio::start(&folder.0, "Third", 21_025_000, |c| c.listen = before);
    assert!(app.station().is_err());
    let second = Radio::start(&folder.0, "Second", 7_030_000, |_| ());
    until("it is found", || app.station() == Ok(second.station.addr()));
    assert_eq!(open().addr(), second.station.addr());

    // Keying goes to the chosen one, or nowhere.
    let app = Arc::new(app);
    let who = Identity::new(SuitePeer::FathomCw, "cw", "0.1.0");
    let lease = || LeasePtt::request(Arc::clone(&app), &who, Duration::from_secs(5));
    let mut key = lease().unwrap();
    key.set(true).unwrap();
    until("the second one is keyed", || second.ptt.is_keyed());
    assert!(!main.ptt.is_keyed() && !third.ptt.is_keyed());
    drop(key);
    until("it is unkeyed", || !second.ptt.is_keyed());
    drop(second);
    assert!(lease().is_err());
    assert!(!main.ptt.is_keyed() && !third.ptt.is_keyed());

    app.choose(None).unwrap();
    assert_eq!(app.station(), Ok(usual));
    assert!(!file.exists());
    drop(third);
}

/// The station as its own process, so that it can be killed.
struct Process(Child, SocketAddr);

impl Process {
    fn start(folder: &Folder, name: &str, rig: &str, arm: bool) -> Self {
        Self::with(folder, name, rig, |command| {
            if arm {
                command.arg("--arm-tx");
            }
        })
    }

    fn with(folder: &Folder, name: &str, rig: &str, more: impl FnOnce(&mut Command)) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fathom-stationd"));
        command
            .args(["--listen", "127.0.0.1:0", "--rigctld", rig])
            .args(["--radio", name, "--radios-dir"])
            .arg(&folder.0)
            .stderr(Stdio::piped());
        more(&mut command);
        let mut child = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stderr.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let addr = line.split("listening on ").nth(1).expect(&line);
        let addr = addr.split(' ').next().unwrap().parse().unwrap();
        Self(child, addr)
    }

    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_station_that_dies_while_it_transmits_blocks_the_others() {
    let folder = Folder::new("dies");
    let rig = FakeRigctld::start();
    let at = rig.addr().to_string();
    let b = Radio::start(&folder.0, "Second", 7_025_000, |_| {});
    let mut second = b.app();
    let kept = |name: &str, second: &mut App| {
        let why = second.key().unwrap_err();
        assert!(why.contains(&format!("{name} may still transmit")), "{why}");
        second.release();
        assert_eq!(folder.one(name).state, RadioState::Unsure);
    };
    // The app has to live as long as the key is wanted.
    let first = Process::start(&folder, "Main", &at, true);
    let mut app = App::new(first.1);
    app.key().unwrap();
    assert!(rig.state().ptt);
    first.kill();
    assert!(rig.state().ptt, "nobody unkeyed the radio");
    kept("Main", &mut second);
    let no = b.post("/radios", r#"{"do":"forget","name":"Main"}"#);
    assert!(
        no.contains("409") && no.contains("may still transmit"),
        "{no}"
    );

    // A station that only receives never unkeys, so it settles nothing. Nor
    // does one that does not reach the radio.
    let passive = Process::start(&folder, "Main", &at, false);
    kept("Main", &mut second);
    assert!(rig.state().ptt);
    passive.kill();
    let nowhere = Process::start(&folder, "Main", "127.0.0.1:1", true);
    kept("Main", &mut second);
    nowhere.kill();

    // One that may transmit unkeys its radio first. That settles it.
    let again = Process::start(&folder, "Main", &at, true);
    until("the radio is unkeyed", || !rig.state().ptt);
    second.key().unwrap();
    second.release();

    // Or the operator looks.
    let mut app = App::new(again.1);
    app.key().unwrap();
    again.kill();
    kept("Main", &mut second);
    assert!(b
        .post("/radios", r#"{"do":"clear","name":"Main"}"#)
        .contains("204"));
    second.key().unwrap();
}
