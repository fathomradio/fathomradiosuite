// SPDX-License-Identifier: MIT

//! Choose the radio of this station on its panel. The choice becomes a saved
//! setup with the options this station runs with, and the station starts
//! again with it, receive only.
//!
//! Only the settings below can be sent. A program, a file, an address on
//! another computer or `--arm-tx` cannot.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use fathom_rig::models::{list_models, RigModel};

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
const ABOUT_RADIO: [&str; 11] = [
    "--native",
    "--cat-bridge",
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
    if !wanted.replace && setups::options(file, name).is_ok() {
        return Err(format!("there is a setup named {name}"));
    }
    if let Radio::Rigctld { at, .. } = &wanted.radio {
        let here = |at: SocketAddr| at.ip().is_loopback();
        if !at.trim().parse().is_ok_and(here) {
            return Err("write the address as 127.0.0.1:4532, on this computer".into());
        }
    }
    let password = setups::beside(file, "rigctld", name, "password");
    let options = options(&restart.options, &wanted.radio, &password);
    setups::save(file, name, &options, |options| {
        (restart.check)(options).map(|_| ())
    })?;
    if let Radio::Rigctld { password: word, .. } = &wanted.radio {
        if !word.is_empty() {
            secret(&password, word).map_err(|e| format!("{}: {e}", password.display()))?;
        }
    }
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

/// What the page can choose from.
#[derive(Clone, Debug, serde::Serialize)]
pub(crate) struct Choices {
    /// The radios of the Hamlib on this computer: number and name.
    models: Vec<(u32, String)>,
    /// Why there are none.
    no_models: Option<String>,
    ports: Vec<String>,
    problem: Option<String>,
}

pub(crate) fn choices(restart: &Restart) -> Choices {
    let named = |m: RigModel| (m.id, format!("{} {} ({})", m.maker, m.model, m.id));
    let models = fathom_rig::rigctld::find_rigctld("").and_then(|program| list_models(&program));
    let (models, no_models) = match models {
        Ok(models) => (models.into_iter().map(named).collect(), None),
        Err(why) => (Vec::new(), Some(why)),
    };
    Choices {
        models,
        no_models,
        ports: ports(),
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
