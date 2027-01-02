// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! `fathom-voice`: see the crate's documentation and `--help`.

use std::io;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use fathom_client::{Identity, LeasePtt, StationLink, SuiteEvent, SuitePeer};
use fathom_ipc::{ApiVersion, MessageKind};
use fathom_rig::PttSwitch;
use fathom_voice::{Cards, Heard, Setup, Source, Voice, LONGEST_OVER};

/// The client name the lease and the other apps see.
const CLIENT: &str = "fathom-voice";
const RETRY: Duration = Duration::from_secs(5);
/// How often the state is told again, for an app that has just come.
const AGAIN: Duration = Duration::from_secs(5);

struct Station {
    addr: SocketAddr,
    who: Identity,
    max_key: Duration,
}

impl Source for Station {
    fn take(&mut self) -> io::Result<PttSwitch> {
        let lease = LeasePtt::request(self.addr, &self.who, self.max_key)?;
        PttSwitch::new(Box::new(lease), self.max_key)
    }
}

struct Args {
    setup: Setup,
    station: SocketAddr,
    /// End when the standard input does.
    with_app: bool,
}

fn args(given: &[String]) -> Result<Option<Args>, String> {
    let mut setup = Setup {
        messages: std::path::PathBuf::new(),
        output: String::new(),
        mic: None,
        most_s: 60,
        live: false,
        monitor: None,
    };
    let mut station = fathom_client::default_addr();
    let (mut send, mut with_app) = (false, false);
    let mut given = given.iter();
    while let Some(flag) = given.next() {
        let mut value = || {
            given
                .next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--messages" => setup.messages = value()?.into(),
            "--output" => setup.output = value()?,
            "--mic" => setup.mic = Some(value()?),
            "--monitor" => setup.monitor = Some(value()?),
            "--max-seconds" => {
                setup.most_s = value()?
                    .parse()
                    .ok()
                    .filter(|s| (1..=90).contains(s))
                    .ok_or("--max-seconds is 1 to 90")?;
            }
            "--station" => {
                station = value()?
                    .parse()
                    .map_err(|_| "--station is not an address")?;
            }
            "--live" => setup.live = true,
            "--send" => send = true,
            "--until-stdin-ends" => with_app = true,
            "--devices" | "--help" | "-h" | "--version" | "-V" => return Ok(None),
            other => return Err(format!("unknown option {other}. See fathom-voice --help")),
        }
    }
    if !station.ip().is_loopback() {
        return Err("the station must be on this computer".into());
    }
    if setup.output.is_empty() || setup.messages.as_os_str().is_empty() {
        return Err("--messages and --output are required. See fathom-voice --help".into());
    }
    if setup.mic.as_ref() == Some(&setup.output) {
        return Err("the microphone cannot be the card that feeds the radio".into());
    }
    if setup.monitor.as_ref() == Some(&setup.output) {
        return Err("the monitor cannot be the card that feeds the radio".into());
    }
    if !send {
        return Err("this program transmits when an app asks. Add --send to allow it".into());
    }
    Ok(Some(Args {
        setup,
        station,
        with_app,
    }))
}

fn devices() -> Result<(), String> {
    let say = |what: &str, all: Vec<fathom_audio::AudioDevice>| {
        println!("{what}:");
        for device in all {
            println!("  {}", device.name);
        }
    };
    say(
        "Outputs",
        fathom_audio::output_devices().map_err(|e| e.to_string())?,
    );
    say(
        "Microphones",
        fathom_audio::input_devices().map_err(|e| e.to_string())?,
    );
    Ok(())
}

fn main() -> ExitCode {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let parsed = args(&given).and_then(|parsed| match parsed {
        Some(parsed) => Ok(Some(parsed)),
        None if given.iter().any(|g| g == "--devices") => devices().map(|()| None),
        None if given.iter().any(|g| g == "--version" || g == "-V") => {
            println!("fathom-voice {}", env!("CARGO_PKG_VERSION"));
            Ok(None)
        }
        None => {
            println!("{HELP}");
            Ok(None)
        }
    });
    match parsed {
        Ok(Some(args)) => {
            fathom_rig::release_on_panic();
            run(args)
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("fathom-voice: {why}");
            ExitCode::from(2)
        }
    }
}

/// True once the app that started this program has ended, however it did: its
/// end of the standard input closes with it.
fn ended(with_app: bool) -> Arc<AtomicBool> {
    let ended = Arc::new(AtomicBool::new(false));
    if with_app {
        let over = Arc::clone(&ended);
        std::thread::spawn(move || {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            over.store(true, Ordering::SeqCst);
        });
    }
    ended
}

fn run(args: Args) -> ExitCode {
    let ended = ended(args.with_app);
    let who = Identity::new(SuitePeer::FathomLogger, CLIENT, env!("CARGO_PKG_VERSION"));
    let longest = LONGEST_OVER.max(Duration::from_secs(args.setup.most_s.into()));
    let source = Station {
        addr: args.station,
        who: who.clone(),
        max_key: longest + Duration::from_secs(5),
    };
    let mut voice = Voice::new(args.setup, Cards, source);
    let mut told = String::new();
    let mut say = move |text: &str| {
        if text != told {
            eprintln!("fathom-voice: {text}");
            told = text.into();
        }
    };
    loop {
        match fathom_client::connect(args.station, &who) {
            Ok(StationLink::Live(mut session)) => {
                if session.peer_api().supports(ApiVersion::VOICE) {
                    say("ready. Messages go on the air when an app asks");
                } else {
                    say("ready, but the station is older than API 1.13, so other apps cannot see what this does");
                }
                let why = serve(&mut session, &mut voice, &ended);
                voice.hear(Heard::Lost, Instant::now());
                if ended.load(Ordering::SeqCst) {
                    return ExitCode::SUCCESS;
                }
                say(&format!("the station went away: {why}"));
            }
            Ok(StationLink::Standalone { reason }) => say(&reason),
            Err(why) => say(&why.to_string()),
        }
        let again = Instant::now() + RETRY;
        while Instant::now() < again {
            if ended.load(Ordering::SeqCst) {
                return ExitCode::SUCCESS;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Follow the station until it goes away. Says why it did.
fn serve(
    session: &mut fathom_client::Session,
    voice: &mut Voice<Cards, Station>,
    ended: &AtomicBool,
) -> io::Error {
    let tells = session.peer_api().supports(ApiVersion::VOICE);
    let (mut told, mut told_at) = (None, Instant::now());
    let (mut dial, mut live) = ((0, String::new()), false);
    loop {
        if ended.load(Ordering::SeqCst) {
            return io::Error::other("the app that started this program ended");
        }
        let event = match session.recv_timeout(Duration::from_millis(3)) {
            Ok(event) => event,
            Err(why) => return why,
        };
        let now = Instant::now();
        let heard = match event {
            Some(SuiteEvent::RigState { snapshot }) => {
                dial = (snapshot.freq_hz, snapshot.mode);
                None
            }
            Some(SuiteEvent::CatHealth { health }) => {
                live = !health.stale;
                None
            }
            Some(SuiteEvent::MessageRequest { request }) if request.kind == MessageKind::Voice => {
                Some(Heard::Play {
                    client: request.client,
                    id: request.request_id,
                    name: request.text,
                })
            }
            Some(SuiteEvent::MessageStop { stop }) => Some(Heard::Stop {
                client: stop.client,
                id: stop.request_id,
            }),
            Some(SuiteEvent::VoiceSound { sound }) => Some(Heard::Sound(sound)),
            Some(SuiteEvent::VoxArm { arm }) => Some(Heard::Vox(arm)),
            _ => None,
        };
        voice.hear(
            Heard::Rig {
                hz: dial.0,
                mode: dial.1.clone(),
                live,
            },
            now,
        );
        if let Some(heard) = heard {
            voice.hear(heard, now);
        }
        voice.step(now);
        for state in voice.news() {
            if session.peer_api().supports(ApiVersion::MESSAGE_STATE) {
                if let Err(why) = session.send(&SuiteEvent::MessageState { state }) {
                    return why;
                }
            }
        }
        let state = voice.state();
        if tells && (told.as_ref() != Some(&state) || now - told_at >= AGAIN) {
            if !state.problem.is_empty()
                && told.as_ref().map(|t| &t.problem) != Some(&state.problem)
            {
                eprintln!("fathom-voice: {}", state.problem);
            }
            if let Err(why) = session.send(&SuiteEvent::VoiceState {
                state: state.clone(),
            }) {
                return why;
            }
            (told, told_at) = (Some(state), now);
        }
    }
}

const HELP: &str = concat!(
    "fathom-voice ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "\
Plays recorded voice messages to the radio when an app asks for them.

It transmits only while the radio answers and is on an amateur band in a phone
mode. It stops at once when the app asks, the band or mode changes, or the
station disconnects.

Usage:
  fathom-voice --messages DIR --output CARD --send [OPTIONS]
  fathom-voice --devices

Required:
  --messages DIR     Folder with the messages: DIR/cq.wav, or DIR/N0CALL/cq.wav
                     for one operator. One channel, 16 bits, 8 to 48 kHz
  --output CARD      Sound output to the radio, as listed by --devices
  --send             Allow transmitting

Options:
  --mic CARD         Microphone for voice keying (VOX) and push to talk
  --monitor CARD     Headphones that play a recorded message while it is sent.
                     Your live voice is left out because it would be delayed
  --live             Allow push to talk from a device connected through the
                     station gateway
  --max-seconds N    Longest message, 1 to 90 seconds. Default 60
  --station ADDR     Address of the station. Default 127.0.0.1:7311
  --until-stdin-ends End with the app that started this program, when its end
                     of the standard input closes
  --devices          List sound inputs and outputs
  -h, --help         Show this help
  -V, --version      Show the version"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_only_when_sending_is_allowed() {
        let parse = |line: &str| {
            let given: Vec<String> = line.split(' ').map(str::to_string).collect();
            args(&given)
        };
        let whole = "--messages m --output rig --mic mic --send";
        let read = parse(whole).unwrap().unwrap();
        assert_eq!(read.setup.output, "rig");
        assert!(!read.setup.live);
        assert!(
            parse(&format!("{whole} --live"))
                .unwrap()
                .unwrap()
                .setup
                .live
        );
        let why = |line: &str| parse(line).err().unwrap();
        assert!(why("--messages m --output rig").contains("--send"));
        assert!(why("--send --messages m").contains("--output"));
        assert!(why("--messages m --output rig --mic rig --send").contains("feeds the radio"));
        assert!(why(&format!("{whole} --monitor rig")).contains("feeds the radio"));
        assert!(parse(&format!("{whole} --monitor ears")).is_ok());
        assert!(why(&format!("{whole} --station 192.0.2.1:7311")).contains("this computer"));
        assert!(why(&format!("{whole} --max-seconds 900")).contains("90"));
    }
}
