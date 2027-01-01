// SPDX-License-Identifier: GPL-2.0-or-later

//! Where the decoder programs of this computer send their reports, from
//! their own settings files, so that the operator need not copy an address.
//!
//! The files are only read, when the operator asks. What the station uses of
//! them is the address and the port, and only after the operator chose one.
//! The names of the files and of the two settings are those that WSJT-X and
//! JTDX write.

use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::Duration;

use fathom_ipc::wsjtx::DEFAULT_UDP_PORT;

use crate::connect::{self, Restart};
use crate::forward::Place;
use crate::Config;

const PROGRAMS: [&str; 2] = ["WSJT-X", "JTDX"];
/// These files hold window positions and frequencies as well.
const LARGEST: u64 = 8 << 20;
/// Most copies of the programs, each with settings of its own.
const MOST: usize = 16;
/// Looking up a computer's name can hang for much longer.
const LOOK_UP: Duration = Duration::from_secs(2);

/// What the page sends.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chosen {
    /// A program in the list. Its address is read again, and never sent.
    program: String,
    /// The setup's name.
    name: String,
    #[serde(default)]
    replace: bool,
}

/// A program with settings on this computer.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Decoder {
    /// `WSJT-X`, or `WSJT-X - Name` for a copy started with a name.
    program: String,
    /// Where it sends its reports.
    at: String,
    /// The station listens there already.
    heard: bool,
    /// Why the station cannot listen there.
    problem: Option<String>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Decoders {
    found: Vec<Decoder>,
    /// Why the setup chosen last did not start.
    problem: Option<String>,
}

/// The folder in which the programs keep their settings.
fn folder() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Preferences")
    } else {
        var("XDG_CONFIG_HOME")
            .filter(|dir| dir.is_absolute())
            .or_else(|| Some(var("HOME")?.join(".config")))?
    };
    dir.is_absolute().then_some(dir)
}

/// The settings files in the folder by program. Windows gives each program a
/// folder of its own there.
fn files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut all: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (program, file) = match name.strip_suffix(".ini") {
                Some(program) => (program.to_string(), entry.path()),
                None => (name.clone(), entry.path().join(format!("{name}.ini"))),
            };
            let ours = PROGRAMS.iter().any(|p| {
                program
                    .strip_prefix(p)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(" - "))
            });
            (ours && file.is_file()).then_some((program, file))
        })
        .collect();
    all.sort();
    all.dedup_by(|a, b| a.0 == b.0);
    all.truncate(MOST);
    all
}

/// The server and the port in a settings file, or what the program uses when
/// it names none. Port 0 or an empty server means that it sends nothing.
fn server(text: &str) -> (String, u16) {
    let mut server = ("127.0.0.1".to_string(), DEFAULT_UDP_PORT);
    let mut ours = false;
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[') {
            ours = section == "Configuration]";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| ours) {
            let value = value.trim().trim_matches('"').trim();
            match key.trim() {
                "UDPServer" => server.0 = value.into(),
                "UDPServerPort" => server.1 = value.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    server
}

/// The address of a server on this computer, or a group that the station can
/// join there.
fn resolve(host: &str, port: u16) -> Result<SocketAddr, String> {
    if host.is_empty() || port == 0 {
        return Err(
            "It does not send reports. Enter 127.0.0.1 and port 2237 as its UDP server".into(),
        );
    }
    let found: Vec<IpAddr> = if let Ok(ip) = host.parse() {
        vec![ip]
    } else if host.eq_ignore_ascii_case("localhost") {
        vec![Ipv4Addr::LOCALHOST.into()]
    } else {
        let (tell, told) = channel();
        let name = host.to_string();
        // It ends by itself when the lookup does.
        std::thread::spawn(move || {
            let found = (name.as_str(), port).to_socket_addrs();
            let _ = tell.send(found.map(|all| all.map(|a| a.ip()).collect()));
        });
        match told.recv_timeout(LOOK_UP) {
            Ok(Ok(found)) => found,
            _ => return Err(format!("{host} was not found on the network")),
        }
    };
    let near = |ip: &&IpAddr| ip.is_loopback() || ip.is_multicast();
    found
        .iter()
        .filter(near)
        .min_by_key(|ip| ip.is_ipv6())
        .map(|ip| SocketAddr::new(*ip, port))
        .ok_or_else(|| {
            format!(
                "It sends to {host}, which is not this computer. Enter 127.0.0.1 as its UDP server"
            )
        })
}

/// Whether the station could listen at `at`.
fn usable(at: SocketAddr, own: &Config) -> Result<(), String> {
    let back = own.forward.iter().find(|to| match &to.place {
        Place::Addr(addr) => *addr == at,
        Place::Host { host, port } => *port == at.port() && host.eq_ignore_ascii_case("localhost"),
    });
    if let Some(to) = back {
        return Err(format!(
            "The station forwards reports to {} at {at}, so it cannot listen there too",
            to.name
        ));
    }
    crate::datagrams::bind(at)
        .map(|_: UdpSocket| ())
        .map_err(|err| {
            format!("The station cannot listen at {at}. Another program may use it: {err}")
        })
}

fn decoder(program: String, file: &Path, own: &Config) -> (Decoder, Option<SocketAddr>) {
    let read = || {
        let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
        if size > LARGEST {
            return Err("the file is too large".into());
        }
        std::fs::read(file).map_err(|e| e.to_string())
    };
    let (host, port) = match read() {
        Ok(bytes) => server(&String::from_utf8_lossy(&bytes)),
        Err(why) => {
            let problem = Some(format!("Its settings cannot be read: {why}"));
            let (at, heard) = (String::new(), false);
            let decoder = Decoder {
                program,
                at,
                heard,
                problem,
            };
            return (decoder, None);
        }
    };
    let addr = resolve(&host, port);
    let heard = addr.as_ref().is_ok_and(|at| own.wsjtx == Some(*at));
    let usable = match addr {
        Ok(at) if !heard => usable(at, own).map(|()| at),
        other => other,
    };
    let decoder = Decoder {
        program,
        at: format!("{host}:{port}"),
        heard,
        problem: usable.as_ref().err().cloned(),
    };
    (decoder, usable.ok())
}

/// The decoder programs of this computer.
pub(crate) fn find(restart: &Restart) -> Decoders {
    let own = (restart.check)(&restart.options).unwrap_or_default();
    let files = folder().map(|dir| files(&dir)).unwrap_or_default();
    Decoders {
        found: files
            .into_iter()
            .map(|(program, file)| decoder(program, &file, &own).0)
            .collect(),
        problem: restart.problem.clone(),
    }
}

/// Keep a setup that listens to the chosen program. The station can then
/// start again with it.
pub(crate) fn keep(file: &Path, restart: &Restart, chosen: &Chosen) -> Result<String, String> {
    let own = (restart.check)(&restart.options)?;
    let files = folder().map(|dir| files(&dir)).unwrap_or_default();
    let (program, settings) = files
        .into_iter()
        .find(|(program, _)| *program == chosen.program)
        .ok_or("that program has no settings on this computer")?;
    let (decoder, at) = decoder(program, &settings, &own);
    if decoder.heard {
        return Err(format!(
            "the station listens to {} already",
            decoder.program
        ));
    }
    let at = at.ok_or_else(|| decoder.problem.unwrap_or_default())?;
    let options = options(&restart.options, at);
    connect::save(file, restart, &chosen.name, chosen.replace, &options)
}

/// The options of a station like this one that listens at `at`.
fn options(own: &[String], at: SocketAddr) -> Vec<String> {
    let mut out = Vec::new();
    let mut own = own.iter().peekable();
    while let Some(option) = own.next() {
        match option.as_str() {
            "--name" | "--setups" => drop(own.next()),
            "--wsjtx-udp" => drop(own.next_if(|next| !next.starts_with('-'))),
            "--arm-tx" | "--tx-together" => {}
            _ => out.push(option.clone()),
        }
    }
    out.extend(["--wsjtx-udp".into(), at.to_string()]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ForwardTo;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_server_is_read_from_its_own_section() {
        let text = "[MainWindow]\nUDPServer=1.2.3.4\n\n[Configuration]\r\nMyCall=N0CALL\r\n\
                    UDPServer=\"224.0.0.1\"\r\nUDPServerPort=2240\r\n[MultiSettings]\n\
                    Other\\Configuration\\UDPServer=5.6.7.8\nUDPServerPort=9\n";
        assert_eq!(server(text), ("224.0.0.1".into(), 2240));
        // What the program does when it never saved the settings.
        assert_eq!(server("[Common]\n"), ("127.0.0.1".into(), 2237));
        let off = server("[Configuration]\nUDPServer=\nUDPServerPort=x\n");
        assert_eq!(off, (String::new(), 0));
    }

    #[test]
    fn only_this_computer_or_a_group_is_taken() {
        let at = |host, port| resolve(host, port).map(|at| at.to_string());
        assert_eq!(at("127.0.0.1", 2237).unwrap(), "127.0.0.1:2237");
        assert_eq!(at("localhost", 2237).unwrap(), "127.0.0.1:2237");
        assert_eq!(at("239.255.0.1", 2237).unwrap(), "239.255.0.1:2237");
        for (host, port) in [("192.0.2.7", 2237), ("", 2237), ("127.0.0.1", 0)] {
            assert!(at(host, port).is_err(), "{host}:{port}");
        }
    }

    #[test]
    fn an_address_in_use_and_one_that_gets_the_copies_are_refused() {
        let other = UdpSocket::bind("127.0.0.1:0").unwrap();
        let at = other.local_addr().unwrap();
        let mut own = Config::default();
        assert!(usable(at, &own).unwrap_err().contains("Another program"));
        drop(other);
        assert_eq!(usable(at, &own), Ok(()));
        own.forward = vec![ForwardTo::parse(&format!("Clock={at}")).unwrap()];
        assert!(usable(at, &own).unwrap_err().contains("Clock"));
    }

    #[test]
    fn only_the_address_is_another_and_nothing_is_armed() {
        let at = "127.0.0.1:2240".parse().unwrap();
        let own = words("--name A --wsjtx-udp --panel 127.0.0.1:7310 --arm-tx --setups f --audio");
        let then = words("--panel 127.0.0.1:7310 --audio --wsjtx-udp 127.0.0.1:2240");
        assert_eq!(options(&own, at), then);
        let own = words("--wsjtx-udp 127.0.0.1:2237 --audio");
        assert_eq!(
            options(&own, at),
            words("--audio --wsjtx-udp 127.0.0.1:2240")
        );
    }
}
