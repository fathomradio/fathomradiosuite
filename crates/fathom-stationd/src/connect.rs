// SPDX-License-Identifier: GPL-2.0-or-later

//! Choose the radio of this station on its panel. The choice becomes a saved
//! setup with the options this station runs with, and the station starts
//! again with it, receive only.
//!
//! Only the settings below can be sent. A program, a file, an address on
//! another computer or `--arm-tx` cannot.

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use fathom_rig::models::{list_models, RigModel};
use fathom_rig::rigctld::{Client, Managed};
use fathom_rig::Backend;

use crate::{setups, Config};

/// How the station can start again with other options.
#[derive(Clone, Debug)]
pub struct Restart {
    /// The options it runs with, without the setups' file.
    pub options: Vec<String>,
    /// Whether the station would start with these options, and how.
    pub check: fn(&[String]) -> Result<Config, String>,
    /// Why the radio chosen last could not be used.
    pub problem: Option<String>,
}

/// The options about the radio that take a value.
const ABOUT_RADIO: [&str; 13] = [
    "--native",
    "--cat-bridge",
    "--network",
    "--network-login",
    "--baud",
    "--civ-address",
    "--line",
    "--key-by",
    "--rigctld",
    "--rigctld-password-file",
    "--cat",
    "--model",
    "--device",
];

/// What the page sends.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    /// The setup's name.
    pub name: String,
    /// Put it in the place of a setup with that name.
    #[serde(default)]
    pub replace: bool,
    pub radio: Radio,
}

/// Where the radio is.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Radio {
    /// Hamlib's `rigctld`, started by the station.
    Managed {
        model: u32,
        /// A serial port, or `host:port` of a radio on the network.
        #[serde(default)]
        port: String,
        #[serde(default)]
        baud: Option<u32>,
        /// Hexadecimal, such as `94`.
        #[serde(default)]
        civ: String,
        /// `stop=2,rts=OFF`
        #[serde(default)]
        line: String,
    },
    /// A `rigctld` on this computer that already runs.
    Rigctld {
        at: String,
        #[serde(default)]
        password: String,
    },
    /// No radio.
    None {},
}

/// The options of a station like this one with another radio.
fn options(own: &[String], radio: &Radio, password: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut own = own.iter();
    let managed = matches!(radio, Radio::Managed { .. });
    while let Some(option) = own.next() {
        let name = option.as_str();
        let replaced = ABOUT_RADIO.contains(&name) || ["--name", "--setups"].contains(&name);
        if replaced || (name == "--rigctld-port" && !managed) {
            own.next();
        } else if !["--manage-rigctld", "--arm-tx", "--tx-together"].contains(&name) {
            out.push(option.clone());
        }
    }
    let mut set = |name: &str, value: &str| {
        if !value.is_empty() {
            out.extend([name.to_string(), value.to_string()]);
        }
    };
    match radio {
        Radio::Managed {
            model,
            port,
            baud,
            civ,
            line,
        } => {
            set("--model", &model.to_string());
            set("--device", port.trim());
            set("--baud", &baud.map_or_else(String::new, |b| b.to_string()));
            set("--civ-address", civ.trim());
            set("--line", line.trim());
            out.push("--manage-rigctld".into());
        }
        Radio::Rigctld { at, password: word } => {
            set("--rigctld", at.trim());
            if !word.is_empty() {
                set("--rigctld-password-file", &password.to_string_lossy());
            }
        }
        Radio::None {} => {}
    }
    out
}

/// Keep `wanted` as a setup. The station can then start again with it.
pub(crate) fn keep(file: &Path, restart: &Restart, wanted: &Wanted) -> Result<String, String> {
    let name = wanted.name.trim();
    if let Radio::Rigctld { at, .. } = &wanted.radio {
        let here = |at: SocketAddr| at.ip().is_loopback();
        if !at.trim().parse().is_ok_and(here) {
            return Err("write the address as 127.0.0.1:4532, on this computer".into());
        }
    }
    let password = setups::beside(file, "rigctld", name, "password");
    let options = options(&restart.options, &wanted.radio, &password);
    let name = save(file, restart, name, wanted.replace, &options)?;
    if let Radio::Rigctld { password: word, .. } = &wanted.radio {
        if !word.is_empty() {
            secret(&password, word).map_err(|e| format!("{}: {e}", password.display()))?;
        }
    }
    Ok(name)
}

/// Save options that the station would start with. Another setup with that
/// name is replaced only when the operator said so.
pub(crate) fn save(
    file: &Path,
    restart: &Restart,
    name: &str,
    replace: bool,
    options: &[String],
) -> Result<String, String> {
    let name = name.trim();
    if !replace && setups::options(file, name).is_ok() {
        return Err(format!("there is a setup named {name}"));
    }
    setups::save(file, name, options, |options| {
        (restart.check)(options).map(|_| ())
    })?;
    Ok(name.into())
}

/// Write a file that only this user can read.
fn secret(file: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    // An older one could be open to others.
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    writeln!(open.open(file)?, "{text}")
}

/// What a try sends.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Try {
    radio: Radio,
}

/// What the radio answered. The operator compares it with the radio itself.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Answer {
    freq_hz: u64,
    mode: String,
}

/// A radio at another speed answers nothing, and the next one is tried.
const TRY_FOR: Duration = Duration::from_secs(6);

/// Ask the radio in the form for its dial, once and receive only, while this
/// station goes on. `taken` says who has one of the ports. Nothing is saved.
pub(crate) fn try_out(
    restart: &Restart,
    wanted: &Try,
    taken: impl Fn(&[String]) -> Option<String>,
) -> Result<Answer, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let Ok(_one) = ONE.try_lock() else {
        return Err("another try still runs".into());
    };
    if !matches!(wanted.radio, Radio::Managed { .. }) {
        return Err("only a radio connected here can be tried".into());
    }
    // The other options of this station have nothing to do with it.
    let mut config = (restart.check)(&options(&[], &wanted.radio, Path::new("")))?;
    // Another station's port is free for this one, and the other way round.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map_err(|e| e.to_string())?
        .port();
    let Backend::ManagedRigctld(rigctld) = &mut config.rig.backend else {
        return Err("only a radio connected here can be tried".into());
    };
    rigctld.port = port;
    // Another speed is tried next, so silence need not be asked for long.
    for (name, value) in [("timeout", 700), ("retry", 1)] {
        if !rigctld.extra.contains(&format!("{name}=")) {
            rigctld.extra += &format!(",{name}={value}");
        }
    }
    let rigctld = rigctld.clone();
    let own = (restart.check)(&restart.options)?;
    let uses = crate::radio::uses(&config);
    let own = crate::radio::uses(&own);
    if let Some(both) = uses.iter().find(|u| own.contains(u)) {
        return Err(format!("this station uses {both} now"));
    }
    if let Some(why) = taken(&uses) {
        return Err(why);
    }
    let program = Managed::start(&rigctld, TRY_FOR)?;
    let mut client = Client::connect(program.addr()).map_err(|e| e.to_string())?;
    client.set_passive_rx(true);
    let silent = |_| "the radio did not answer".to_string();
    let freq = client.frequency().map_err(silent)?;
    let (mode, _) = client.mode().map_err(silent)?;
    if freq < 1.0 {
        return Err(silent(io::ErrorKind::Other.into()));
    }
    Ok(Answer {
        freq_hz: freq.round() as u64,
        mode,
    })
}

/// A radio whose name is in the name of its USB port.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Found {
    /// The model's number and name in the list.
    model: u32,
    name: String,
    port: String,
}

/// Radios that say their model on USB. The longest name that fits is taken,
/// and a short one, such as K3, only beside its maker's name.
fn found(models: &[RigModel], ports: &[String]) -> Vec<Found> {
    let flat = |text: &str| -> String {
        let plain = text.chars().filter(char::is_ascii_alphanumeric);
        plain.collect::<String>().to_ascii_lowercase()
    };
    let one = |port: &String| {
        let name = port.rsplit('/').next()?;
        let name = name.strip_prefix("usb-").unwrap_or(name);
        let words: Vec<String> = name.split(['_', '.', ' ']).map(flat).collect();
        let says = |what: &str| !what.is_empty() && words.iter().any(|w| w == what);
        let fits = |m: &&RigModel| {
            let model = flat(&m.model);
            let digits = model.contains(|c: char| c.is_ascii_digit());
            digits && says(&model) && (model.len() >= 5 || says(&flat(&m.maker)))
        };
        let best = models.iter().filter(fits).max_by_key(|m| m.model.len())?;
        Some(Found {
            model: best.id,
            name: format!("{} {}", best.maker, best.model),
            port: port.clone(),
        })
    };
    ports.iter().filter_map(one).collect()
}

/// What the page can choose from.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Choices {
    /// The radios of the Hamlib on this computer: number and name.
    models: Vec<(u32, String)>,
    /// Why there are none.
    no_models: Option<String>,
    ports: Vec<String>,
    found: Vec<Found>,
    problem: Option<String>,
}

pub(crate) fn choices(restart: &Restart) -> Choices {
    let named = |m: RigModel| (m.id, format!("{} {} ({})", m.maker, m.model, m.id));
    let models = fathom_rig::rigctld::find_rigctld("").and_then(|program| list_models(&program));
    let ports = ports();
    let found = found(models.as_deref().unwrap_or_default(), &ports);
    let (models, no_models) = match models {
        Ok(models) => (models.into_iter().map(named).collect(), None),
        Err(why) => (Vec::new(), Some(why)),
    };
    Choices {
        models,
        no_models,
        ports,
        found,
        problem: restart.problem.clone(),
    }
}

/// The serial ports by name. None is opened. On Linux the lasting names come
/// first, which stay with a device in whatever order they are plugged in.
fn ports() -> Vec<String> {
    let lasting = std::fs::read_dir("/dev/serial/by-id")
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_else(|_| Vec::<PathBuf>::new());
    let mut others = serial2::SerialPort::available_ports().unwrap_or_default();
    others.sort();
    let mut all: Vec<String> = Vec::new();
    for port in lasting.into_iter().chain(others) {
        let port = port.to_string_lossy().into_owned();
        if !all.contains(&port) {
            all.push(port);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn only_the_radio_is_another_and_nothing_is_armed() {
        let own = words(
            "--name Old --panel 127.0.0.1:7310 --rigctld 127.0.0.1:4532 --arm-tx \
             --rigctld-password-file x --audio --rigctld-port 4540 --setups f --antenna Wire",
        );
        let file = Path::new("/p");
        let rest = "--panel 127.0.0.1:7310 --audio --antenna Wire";
        assert_eq!(options(&own, &Radio::None {}, file), words(rest));
        let radio = Radio::Managed {
            model: 3073,
            port: " /dev/ttyUSB0 ".into(),
            baud: Some(19_200),
            civ: "94".into(),
            line: "rts=OFF".into(),
        };
        assert_eq!(
            options(&own, &radio, file),
            words(
                "--panel 127.0.0.1:7310 --audio --rigctld-port 4540 --antenna Wire --model 3073 \
                 --device /dev/ttyUSB0 --baud 19200 --civ-address 94 --line rts=OFF --manage-rigctld"
            )
        );
        let radio = |password: &str| Radio::Rigctld {
            at: "127.0.0.1:4533".into(),
            password: password.into(),
        };
        let with = format!("{rest} --rigctld 127.0.0.1:4533");
        assert_eq!(options(&own, &radio(""), file), words(&with));
        let with = format!("{with} --rigctld-password-file /p");
        assert_eq!(options(&own, &radio("secret"), file), words(&with));
    }

    #[test]
    fn a_radio_that_says_its_name_on_usb_is_found() {
        let model = |id, maker: &str, model: &str| RigModel {
            id,
            maker: maker.into(),
            model: model.into(),
            version: String::new(),
            status: String::new(),
        };
        let models = [
            model(3073, "Icom", "IC-7300"),
            model(3085, "Icom", "IC-705"),
            model(2043, "Elecraft", "K3S"),
            model(1, "Hamlib", "Dummy"),
        ];
        let ports = [
            "/dev/serial/by-id/usb-Maker_USB_to_UART_IC-7300_00000000-if00-port0",
            "/dev/serial/by-id/usb-Elecraft_K3S_0000-if00",
            "/dev/serial/by-id/usb-Other_K3S_Dummy-if00",
            "/dev/ttyS0",
        ];
        let all = found(&models, &ports.map(String::from));
        let what: Vec<_> = all.iter().map(|f| (f.model, f.port.as_str())).collect();
        assert_eq!(what, [(3073, ports[0]), (2043, ports[1])]);
    }

    #[test]
    fn the_page_cannot_send_anything_else() {
        for bad in [
            r#"{"name":"A","radio":{"kind":"none"},"options":["--arm-tx"]}"#,
            r#"{"name":"A","radio":{"kind":"managed","model":1,"program":"/bin/x"}}"#,
            r#"{"name":"A","radio":{"kind":"rigctld"}}"#,
        ] {
            assert!(serde_json::from_str::<Wanted>(bad).is_err(), "{bad}");
        }
        assert!(serde_json::from_str::<Wanted>(r#"{"name":"A","radio":{"kind":"none"}}"#).is_ok());
    }
}
