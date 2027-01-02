//! Text interface over the mode catalog.
//!
//! `fathomdigital version` prints the workspace version. `fathomdigital modes`
//! lists every catalog entry. `fathomdigital decode` and `encode` read and
//! write keyboard modes in WAV files. `fathomdigital listen` decodes live audio
//! from a sound device or a receive stream. `fathomdigital packet` monitors APRS and
//! AX.25 from a KISS file or TNC, receive only. `fathomdigital send`
//! transmits one keyboard-mode message and is the only command that keys a
//! radio itself. `fathomdigital mail` keeps APRS messages, and hands one to a TNC when
//! the operator says so. `fathomdigital form` writes and reads a message form.
//! `fathomdigital files` sends and receives files over a running modem.
//! `fathomdigital winlink` keeps Winlink messages, and exchanges them with a
//! gateway when the operator says so.
//! `fathomdigital picture` makes audio of a picture.
//! `fathomdigital split` asks the station for a separate transmit frequency.

#![forbid(unsafe_code)]

mod ale;
mod ax100;
mod capture;
mod clock;
mod fax;
pub mod files;
pub mod form;
mod ft;
mod funcube;
mod hades;
mod hamdrm;
mod hell;
mod help;
pub mod keyboard;
pub mod listen;
pub mod macros;
pub mod mail;
mod navtex;
pub mod packet;
mod pocsag;
mod rsid;
pub mod send;
pub mod split;
pub mod ssdv;
pub mod sstv;
mod voice;
pub mod winlink;

pub use help::explain;
use std::fmt::Write as _;
use std::io::Write;

/// Status and text from one invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Exit {
    fn said(text: Result<String, String>) -> Self {
        let code = if text.is_ok() { 0 } else { 2 };
        let line = |text: &str| format!("{text}\n");
        Self {
            code,
            stdout: text.as_deref().map(line).unwrap_or_default(),
            stderr: text.as_deref().err().map_or_else(String::new, |e| line(e)),
        }
    }
}

/// The printing command that `args` start, unless they ask for its help.
#[must_use]
pub fn asked(args: &[String]) -> Option<(&str, Printing)> {
    let (name, rest) = args.split_first()?;
    let help = rest.iter().any(|arg| arg == "--help" || arg == "-h");
    printing(name)
        .filter(|_| !help)
        .map(|run| (name.as_str(), run))
}

/// A command that writes to its output as it goes.
pub type Printing = fn(&[String], &mut dyn Write) -> Result<(), String>;

/// The printing command called `name`.
#[must_use]
pub fn printing(name: &str) -> Option<Printing> {
    match name {
        "decode" => Some(keyboard::decode),
        "devices" => Some(listen::devices),
        "encode" => Some(keyboard::encode),
        "files" => Some(files::run),
        "form" => Some(form::run),
        "listen" => Some(listen::listen),
        "macro" => Some(macros::run),
        "mail" => Some(mail::run),
        "packet" => Some(packet::run),
        "ssdv" => Some(ssdv::run),
        "picture" => Some(sstv::run),
        "send" => Some(send::send),
        "split" => Some(split::run),
        "winlink" => Some(winlink::run),
        _ => None,
    }
}

/// Run `args` as the program would see them, without the binary name.
#[must_use]
pub fn command(args: &[String]) -> Exit {
    match args.first().map(String::as_str) {
        None => Exit::said(help::help(None)),
        Some("help") => Exit::said(help::help(args.get(1).map(String::as_str))),
        Some("--help" | "-h") => Exit::said(help::help(None)),
        Some(name) if args[1..].iter().any(|a| a == "--help" || a == "-h") => {
            Exit::said(help::help(Some(name)))
        }
        Some("version" | "--version" | "-V") => Exit::said(Ok(help::version())),
        Some("modes") => Exit {
            code: 0,
            stdout: mode_table(),
            stderr: String::new(),
        },
        Some(name) => {
            let Some(run) = printing(name) else {
                return Exit {
                    code: 2,
                    stdout: String::new(),
                    stderr: format!("{}\n", help::misused(name)),
                };
            };
            let mut out = Vec::new();
            let result = run(&args[1..], &mut out);
            Exit {
                code: i32::from(result.is_err()),
                stdout: String::from_utf8_lossy(&out).into_owned(),
                stderr: result.map_or_else(
                    |e| format!("{}\n", help::explain(name, e)),
                    |()| String::new(),
                ),
            }
        }
    }
}

fn mode_table() -> String {
    let mut out = String::from("id\tfamily\tstatus\thz\tname\n");
    for info in fathomdigital_modes::catalog() {
        let _ = writeln!(
            out,
            "{id}\t{family:?}\t{status:?}\t{hz}\t{name}",
            id = info.id,
            family = info.family,
            status = info.status,
            hz = info.nominal_bandwidth_hz,
            name = info.name,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_and_modes_and_unknown() {
        let version = command(&["version".into()]);
        assert_eq!(version.code, 0);
        assert!(version.stdout.starts_with("fathomdigital "));
        let modes = command(&["modes".into()]);
        assert!(modes.stdout.contains("ft8"));
        assert!(modes.stdout.contains("vara-bridge"));
        assert!(!modes.stdout.contains("probe"));
        assert!(!modes.stdout.lines().any(|line| line.starts_with("cw\t")));
        let unknown = command(&["transmit".into()]);
        assert_eq!(unknown.code, 2);
        assert!(unknown.stderr.contains("there is no command"));
    }
}
