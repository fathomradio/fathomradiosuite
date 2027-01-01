//! Telling other logging programs about each new contact, by datagram or over TCP.
//!
//! Two datagram forms are widely read: an ADIF record as plain text, and the
//! "logged ADIF" message of WSJT-X. DXKeeper and the N3FJP programs take a
//! record over TCP instead, each as its maker published. Every program is added and switched on by the
//! operator, and has an address on this computer or the local network. Only a
//! contact that is new here goes out, once: no import, correction or replay,
//! so two programs that tell each other cannot go round in circles.
//!
//! Nothing comes back from a datagram. On this computer the system says when
//! nobody listens; anywhere else a lost contact is not noticed.

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use fathomlogger_adif::AdifFile;
use fathomlogger_core::Qso;
use fathomlogger_ipc::wsjtx::{encode, WsjtxMessage};
use serde::{Deserialize, Serialize};

const MOST: usize = 8;
/// The most one datagram carries.
const MOST_BYTES: usize = 65_507;
/// How long this computer takes to say that nobody listens.
const REFUSAL: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    #[default]
    Adif,
    Wsjtx,
    /// DXKeeper's `log` directive. It never asks for an upload.
    Dxkeeper,
    /// The `ADDADIFRECORD` command of the N3FJP programs.
    N3fjp,
}

/// Which contacts a program is told about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Takes {
    #[default]
    All,
    /// Only those logged in a contest.
    Contest,
    /// Only those outside one.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Program {
    pub name: String,
    /// `127.0.0.1:2333`
    pub address: String,
    pub form: Form,
    pub takes: Takes,
    pub on: bool,
    /// Also contacts WSJT-X logged. Off, since WSJT-X can tell the program
    /// itself, and the contact would be there twice.
    pub from_wsjtx: bool,
    /// Also contacts that came from a contest logger. It is never the program
    /// to choose this for, since it has them.
    pub from_contest_log: bool,
}

/// Which program a new contact was logged in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Here, or in an app of the suite.
    Own,
    Wsjtx,
    ContestLog,
}

#[derive(Clone, Debug, Default)]
struct Stand {
    program: Program,
    sent: usize,
    problem: String,
}

/// A program and how sending to it goes since the start.
#[derive(Clone, Debug, Serialize)]
pub struct ProgramView {
    #[serde(flatten)]
    pub program: Program,
    pub sent: usize,
    pub problem: String,
}

pub struct Relay {
    file: PathBuf,
    all: Arc<Mutex<Vec<Stand>>>,
}

fn locked(all: &Mutex<Vec<Stand>>) -> MutexGuard<'_, Vec<Stand>> {
    all.lock().unwrap_or_else(|p| p.into_inner())
}

/// An address and port on this computer or the local network.
pub fn local(address: &str) -> Result<SocketAddr, String> {
    let addr: SocketAddr = address
        .trim()
        .parse()
        .map_err(|_| "type an address and port, such as 127.0.0.1:2333")?;
    let near = match addr.ip() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    };
    if !near || addr.port() == 0 {
        return Err("the address must be on this computer or your own network".into());
    }
    Ok(addr)
}

fn message(form: Form, qso: &Qso) -> Vec<u8> {
    let file = AdifFile::export(std::slice::from_ref(qso), env!("CARGO_PKG_VERSION"), &[]);
    let adif = fathomlogger_adif::write(&file);
    // The record alone. A line break would end the message, and a space in its
    // place keeps every length right.
    let record = || {
        let at = adif
            .to_ascii_uppercase()
            .find("<EOH>")
            .map_or(0, |at| at + 5);
        adif[at..].trim().replace(['\r', '\n'], " ")
    };
    match form {
        Form::Dxkeeper => {
            let record = record();
            format!("<command:3>log<parameters:{}>{record}", record.len()).into_bytes()
        }
        Form::N3fjp => {
            format!("<CMD><ADDADIFRECORD><VALUE>{}</VALUE></CMD>\r\n", record()).into_bytes()
        }
        Form::Adif => adif.into_bytes(),
        Form::Wsjtx => encode(&WsjtxMessage::LoggedAdif {
            id: "FathomLogger".into(),
            adif,
        }),
    }
}

/// Hand one message to a program that takes them over TCP. DXKeeper closes its
/// port for a moment after each one, so a refusal is tried again.
fn send_stream(to: SocketAddr, bytes: &[u8]) -> Result<(), String> {
    let mut tries = 0;
    let mut link = loop {
        tries += 1;
        match TcpStream::connect_timeout(&to, Duration::from_secs(2)) {
            Ok(link) => break link,
            Err(e) if e.kind() == ErrorKind::ConnectionRefused && tries < 4 => {
                std::thread::sleep(Duration::from_millis(400));
            }
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                return Err(format!(
                    "nothing listens at {to}. Start the program or check its port"
                ))
            }
            Err(e) => return Err(format!("{to}: {e}")),
        }
    };
    let sent = link.write_all(bytes).and_then(|()| {
        link.set_read_timeout(Some(Duration::from_millis(500)))?;
        // Closing at once could cut the message off. What it says is not used.
        let _ = link.read(&mut [0; 1_024]);
        Ok(())
    });
    sent.map_err(|e| format!("{to}: {e}"))
}

fn send(form: Form, to: SocketAddr, bytes: &[u8]) -> Result<(), String> {
    if matches!(form, Form::Dxkeeper | Form::N3fjp) {
        return send_stream(to, bytes);
    }
    if bytes.len() > MOST_BYTES {
        return Err("the contact is too long for one message".into());
    }
    let from: SocketAddr = match to {
        SocketAddr::V4(_) if to.ip().is_loopback() => ([127, 0, 0, 1], 0).into(),
        SocketAddr::V4(_) => ([0, 0, 0, 0], 0).into(),
        SocketAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let sent = UdpSocket::bind(from).and_then(|socket| {
        socket.connect(to)?;
        socket.send(bytes)?;
        if to.ip().is_loopback() {
            socket.set_read_timeout(Some(REFUSAL))?;
            match socket.recv(&mut [0; 16]) {
                Err(e)
                    if matches!(
                        e.kind(),
                        ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset
                    ) =>
                {
                    return Err(e)
                }
                _ => {}
            }
        }
        Ok(())
    });
    sent.map_err(|e| match e.kind() {
        ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset => {
            format!("nothing listens at {to}. Start the program or check its port")
        }
        _ => format!("{to}: {e}"),
    })
}

impl Relay {
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("programs.json");
        let programs: Vec<Program> = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        let stand = |program| Stand {
            program,
            ..Stand::default()
        };
        Self {
            file,
            all: Arc::new(Mutex::new(programs.into_iter().map(stand).collect())),
        }
    }

    pub fn view(&self) -> Vec<ProgramView> {
        locked(&self.all)
            .iter()
            .map(|s| ProgramView {
                program: s.program.clone(),
                sent: s.sent,
                problem: s.problem.clone(),
            })
            .collect()
    }

    /// Replace the list. One that cannot be used changes nothing.
    pub fn set(&self, programs: Vec<Program>) -> Result<(), String> {
        if programs.len() > MOST {
            return Err(format!("at most {MOST} programs"));
        }
        let mut next: Vec<Stand> = Vec::new();
        let mut all = locked(&self.all);
        for mut program in programs {
            program.name = program.name.trim().chars().take(60).collect();
            program.address = local(&program.address)?.to_string();
            if program.name.is_empty() {
                return Err("give the program a name".into());
            }
            if next.iter().any(|s| s.program.address == program.address) {
                return Err(format!("{} is in the list twice", program.address));
            }
            let before = all.iter().find(|s| s.program.address == program.address);
            let mut stand = before.cloned().unwrap_or_default();
            if stand.program.on != program.on {
                stand.problem.clear();
            }
            stand.program = program;
            next.push(stand);
        }
        let list: Vec<&Program> = next.iter().map(|s| &s.program).collect();
        let text = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("cannot keep the list of programs: {e}"))?;
        *all = next;
        Ok(())
    }

    /// Tell the programs about a contact that is new in the log. It returns
    /// at once and can never keep a contact from being logged.
    pub fn tell(&self, qso: &Qso, origin: Origin) {
        let contest = qso.contest_id.is_some();
        let wanted: Vec<(String, SocketAddr, Form)> = locked(&self.all)
            .iter()
            .map(|s| &s.program)
            .filter(|p| p.on)
            .filter(|p| match origin {
                Origin::Own => true,
                Origin::Wsjtx => p.from_wsjtx,
                Origin::ContestLog => p.from_contest_log,
            })
            .filter(|p| match p.takes {
                Takes::All => true,
                Takes::Contest => contest,
                Takes::Other => !contest,
            })
            .filter_map(|p| Some((p.address.clone(), local(&p.address).ok()?, p.form)))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let (all, qso) = (Arc::clone(&self.all), qso.clone());
        std::thread::spawn(move || {
            for (address, to, form) in wanted {
                let done = send(form, to, &message(form, &qso));
                let mut all = locked(&all);
                let Some(stand) = all.iter_mut().find(|s| s.program.address == address) else {
                    continue;
                };
                match done {
                    Ok(()) => {
                        stand.sent += 1;
                        stand.problem.clear();
                    }
                    Err(why) => {
                        stand.problem = format!("{} was not sent: {why}", qso.call.as_str());
                    }
                }
            }
        });
    }

    /// Send one contact again to the program at `address`, on or off, because
    /// the operator asked.
    pub fn send_again(&self, address: &str, qso: &Qso) -> Result<String, String> {
        let program = self.view().into_iter().map(|v| v.program);
        let program = program
            .into_iter()
            .find(|p| p.address == address)
            .ok_or("that program is not in the list")?;
        send(program.form, local(address)?, &message(program.form, qso))?;
        Ok(format!(
            "Sent {} to {}. Look for it there",
            qso.call.as_str(),
            program.name
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathomlogger_core::{AdifField, Callsign, UtcDate, UtcTime};
    use fathomlogger_ipc::wsjtx::decode;
    use std::time::Instant;

    fn qso(call: &str) -> Qso {
        let mut qso = Qso::new(
            Callsign::parse(call).unwrap(),
            UtcDate::parse_adif("20261220").unwrap(),
            UtcTime::parse_adif("1300").unwrap(),
        );
        qso.my_sig = Some("POTA".into());
        qso.my_sig_info = Some("US-9998".into());
        qso.adif_fields = vec![AdifField::new("MY_POTA_REF", "US-9998")];
        qso
    }

    fn listener() -> (UdpSocket, String) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        let at = socket.local_addr().unwrap().to_string();
        (socket, at)
    }

    fn heard(socket: &UdpSocket) -> Option<Vec<u8>> {
        let mut buf = vec![0; 9_000];
        let n = socket.recv(&mut buf).ok()?;
        buf.truncate(n);
        Some(buf)
    }

    fn relay(name: &str) -> (PathBuf, Relay) {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-relay-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let relay = Relay::open(&dir.join("log.sqlite"));
        (dir, relay)
    }

    fn program(address: &str) -> Program {
        Program {
            name: "Other".into(),
            address: address.into(),
            on: true,
            ..Program::default()
        }
    }

    #[test]
    fn dxkeeper_and_n3fjp_get_the_record_over_tcp_as_published() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap().to_string();
        let (dir, relay) = relay("tcp");
        let mut noted = qso("K1ABC");
        noted.comment = Some("two\r\nlines".into());
        let got = |form| {
            let program = Program {
                form,
                ..program(&at)
            };
            relay.set(vec![program]).unwrap();
            relay.tell(&noted, Origin::Own);
            let (mut link, _) = server.accept().unwrap();
            let mut buf = [0; 4_096];
            let n = link.read(&mut buf).unwrap();
            String::from_utf8_lossy(&buf[..n]).into_owned()
        };
        let text = got(Form::Dxkeeper);
        let (head, record) = text.split_once("<parameters:").unwrap();
        let (length, record) = record.split_once('>').unwrap();
        assert_eq!(head, "<command:3>log");
        assert_eq!(length.parse(), Ok(record.len()));
        assert!(record.to_uppercase().contains("<CALL:5>K1ABC"), "{record}");
        assert!(
            record.starts_with('<') && !record.contains('\n'),
            "{record}"
        );
        assert!(record.to_uppercase().ends_with("<EOR>"));
        let text = got(Form::N3fjp);
        assert!(text.starts_with("<CMD><ADDADIFRECORD><VALUE><"), "{text}");
        assert!(text.ends_with("</VALUE></CMD>\r\n") && text.matches('\n').count() == 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn each_program_gets_a_new_contact_in_its_own_form() {
        let (dir, relay) = relay("forms");
        let ((one, a), (two, b), (off, c)) = (listener(), listener(), listener());
        relay
            .set(vec![
                program(&a),
                Program {
                    form: Form::Wsjtx,
                    takes: Takes::Other,
                    ..program(&b)
                },
                Program {
                    on: false,
                    ..program(&c)
                },
            ])
            .unwrap();
        relay.tell(&qso("K1ABC"), Origin::Own);
        let text = String::from_utf8(heard(&one).unwrap()).unwrap();
        let record = &fathomlogger_adif::parse(&text).unwrap().records[0];
        let has = |n: &str, v: &str| record.iter().any(|f| f.name == n && f.value == v);
        assert!(has("CALL", "K1ABC") && has("MY_SIG_INFO", "US-9998"));
        assert!(has("MY_POTA_REF", "US-9998"), "both park fields stay");
        let WsjtxMessage::LoggedAdif { id, adif } = decode(&heard(&two).unwrap()).unwrap() else {
            panic!("another message");
        };
        assert_eq!(id, "FathomLogger");
        assert_eq!(fathomlogger_adif::parse(&adif).unwrap().records.len(), 1);

        // A contest contact goes only where those are wanted, and one that
        // WSJT-X logged only where that is switched on.
        let mut contest = qso("K1ABD");
        contest.contest_id = Some("ARRL-FD".into());
        relay.tell(&contest, Origin::Own);
        assert!(heard(&one).is_some() && heard(&two).is_none());
        relay.tell(&qso("K1AMXT"), Origin::Wsjtx);
        assert!(heard(&one).is_none());
        assert!(heard(&off).is_none(), "switched off");
        relay.send_again(&c, &qso("K1ABC")).unwrap();
        assert!(heard(&off).is_some(), "asked for");
        assert_eq!(relay.view()[0].sent, 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_that_is_not_running_is_told_and_nothing_waits_for_it() {
        let (dir, relay) = relay("gone");
        let (gone, at) = listener();
        drop(gone);
        relay.set(vec![program(&at)]).unwrap();
        let start = Instant::now();
        relay.tell(&qso("K1ABC"), Origin::Own);
        assert!(start.elapsed() < Duration::from_millis(50));
        std::thread::sleep(REFUSAL * 4);
        let view = &relay.view()[0];
        assert!(
            view.problem.starts_with("K1ABC was not sent"),
            "{}",
            view.problem
        );
        assert_eq!(view.sent, 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_near_addresses_are_kept_and_a_bad_list_changes_nothing() {
        let (dir, relay) = relay("list");
        relay.set(vec![program(" 192.168.1.20:2333 ")]).unwrap();
        for bad in [
            "8.8.8.8:2333",
            "0.0.0.0:2333",
            "255.255.255.255:2333",
            "127.0.0.1",
            "127.0.0.1:0",
            "example.com:2333",
            "",
        ] {
            assert!(relay.set(vec![program(bad)]).is_err(), "{bad}");
        }
        assert!(relay
            .set(vec![program("127.0.0.1:1"), program("127.0.0.1:1")])
            .is_err());
        let nameless = Program {
            name: " ".into(),
            ..program("127.0.0.1:1")
        };
        assert!(relay.set(vec![nameless]).is_err());
        let again = Relay::open(&dir.join("log.sqlite")).view();
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].program.address, "192.168.1.20:2333");
        let _ = std::fs::remove_dir_all(dir);
    }
}
