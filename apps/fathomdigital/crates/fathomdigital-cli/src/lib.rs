//! Text interface over the mode catalog.
//!
//! `fathomdigital version` prints the workspace version. `fathomdigital modes`
//! lists every catalog entry. `fathomdigital packet` monitors APRS and
//! AX.25 from a KISS file or TNC, receive only. There is no transmit command.

#![forbid(unsafe_code)]

pub mod packet;

use std::fmt::Write as _;

/// Status and text from one invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exit {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Run `args` as the program would see them, without the binary name.
#[must_use]
pub fn command(args: &[String]) -> Exit {
    match args.first().map(String::as_str) {
        None | Some("help") | Some("--help") | Some("-h") => Exit {
            code: 0,
            stdout: format!(
                "fathomdigital version\nfathomdigital modes\n{}",
                packet::USAGE.replace("usage: ", "")
            ),
            stderr: String::new(),
        },
        Some("version") | Some("--version") => Exit {
            code: 0,
            stdout: format!("fathomdigital {}\n", fathomdigital_core::version()),
            stderr: String::new(),
        },
        Some("modes") => Exit {
            code: 0,
            stdout: mode_table(),
            stderr: String::new(),
        },
        Some("packet") => {
            let mut out = Vec::new();
            match packet::run(&args[1..], &mut out) {
                Ok(()) => Exit {
                    code: 0,
                    stdout: String::from_utf8_lossy(&out).into_owned(),
                    stderr: String::new(),
                },
                Err(e) => Exit {
                    code: 1,
                    stdout: String::from_utf8_lossy(&out).into_owned(),
                    stderr: format!("{e}\n"),
                },
            }
        }
        Some(other) => Exit {
            code: 2,
            stdout: String::new(),
            stderr: format!("unknown command {other}\n"),
        },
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
        assert!(unknown.stderr.contains("unknown command"));
    }
}
