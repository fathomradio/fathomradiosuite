// SPDX-License-Identifier: GPL-2.0-or-later

//! The command port's text protocol.
//!
//! The host interface follows the two-port layout used by existing HF
//! mail clients: a command port that carries short text lines and a
//! data port, one number up, that carries the bytes of the transfer
//! unchanged.
//!
//! Lines end in a carriage return; a line feed or both are accepted
//! too. Commands are not case sensitive. The modem answers each command
//! with one line and sends lines of its own when something changes.
//!
//! | command               | answer                     | does                                       |
//! |-----------------------|----------------------------|--------------------------------------------|
//! | `VERSION`             | `VERSION 0.1.0`            |                                            |
//! | `MYCALL [call]`       | `MYCALL N0CALL`            | sets or shows this station's callsign      |
//! | `LISTEN [ON\|OFF]`     | `LISTEN ON`                | whether to answer connect requests         |
//! | `CONNECT call`        | `PENDING`                  | opens a session with call                  |
//! | `DISCONNECT`          | `DISCONNECTING`            | ends the session once all data is through  |
//! | `ABORT`               | `ABORT`                    | drops the session at once                  |
//! | `BUFFER`              | `BUFFER n`                 | bytes not yet confirmed by the other end   |
//! | `CLEAR`               | `BUFFER 0`                 | empties the data buffer                    |
//! | `BROADCAST name`      | `PENDING`                  | sends the data buffer as a broadcast file  |
//! | `STATE`               | `STATE IDLE`               | `IDLE`, `CONNECTING`, `CONNECTED` or `DISCONNECTING` |
//! | `BW`                  | `BW 2300`                  | occupied bandwidth in hertz                |
//!
//! Lines the modem sends on its own:
//!
//! - `CONNECTED call 2300` when a session starts;
//! - `DISCONNECTED` when it ends;
//! - `NEWSTATE state` when the state changes;
//! - `BUFFER n` when the data buffer changes;
//! - `DELIVERED n` when the other station has confirmed `n` bytes of
//!   this station's data in the session, in total;
//! - `TURN SEND` or `TURN RECEIVE` when the channel changes hands in a
//!   session;
//! - `SENT` when a broadcast has gone out;
//! - `MODE n` when the data mode changes;
//! - `FAULT text` when something failed.
//!
//! A session carries data both ways and stays up until either host
//! sends `DISCONNECT`, whichever station called. Bytes written to the
//! data port during a session join this station's stream to the other
//! one; bytes the other station sends come out of the data port in
//! order as they arrive. Outside a session, bytes written to the data
//! port wait in the buffer: `CONNECT` sends them first, an incoming
//! session takes them, and `BROADCAST` sends them as a file. The modem
//! decides when the channel changes hands, so the host never has to.
//! `DISCONNECT` ends the session once everything queued at both ends
//! has been confirmed; `ABORT` drops it at once.

use fathommodem_link::Callsign;

/// A command from the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Show the version.
    Version,
    /// Show or set this station's callsign.
    MyCall(Option<Callsign>),
    /// Show or set whether to answer connect requests.
    Listen(Option<bool>),
    /// Send the data buffer to a station.
    Connect(Callsign),
    /// End the session.
    Disconnect,
    /// Drop the session at once.
    Abort,
    /// Show the bytes in the data buffer.
    Buffer,
    /// Empty the data buffer.
    Clear,
    /// Send the data buffer as a broadcast file with this name.
    Broadcast(String),
    /// Show the session state.
    State,
    /// Show the occupied bandwidth.
    Bandwidth,
}

/// Why a line is not a command. The text is sent back after `FAULT`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandError(pub &'static str);

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for CommandError {}

fn call(text: &str) -> Result<Callsign, CommandError> {
    Callsign::new(text).map_err(|_| CommandError("bad callsign"))
}

/// Parse one command line, without its line ending.
///
/// # Errors
///
/// If the line is not a known command with valid arguments.
pub fn parse(line: &str) -> Result<Command, CommandError> {
    let line = line.trim();
    let (word, rest) = match line.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim()),
        None => (line, ""),
    };
    let none = |command| {
        if rest.is_empty() {
            Ok(command)
        } else {
            Err(CommandError("unexpected argument"))
        }
    };
    match word.to_ascii_uppercase().as_str() {
        "VERSION" => none(Command::Version),
        "MYCALL" if rest.is_empty() => Ok(Command::MyCall(None)),
        "MYCALL" => call(rest).map(|c| Command::MyCall(Some(c))),
        "LISTEN" => match rest.to_ascii_uppercase().as_str() {
            "" => Ok(Command::Listen(None)),
            "ON" | "TRUE" => Ok(Command::Listen(Some(true))),
            "OFF" | "FALSE" => Ok(Command::Listen(Some(false))),
            _ => Err(CommandError("expected ON or OFF")),
        },
        "CONNECT" if rest.is_empty() => Err(CommandError("expected a callsign")),
        "CONNECT" => {
            // A trailing station list or bandwidth is accepted and
            // ignored; the first word is the station to call.
            let target = rest.split_whitespace().next().unwrap_or("");
            call(target).map(Command::Connect)
        }
        "DISCONNECT" => none(Command::Disconnect),
        "ABORT" => none(Command::Abort),
        "BUFFER" => none(Command::Buffer),
        "CLEAR" => none(Command::Clear),
        "BROADCAST" if rest.is_empty() => Err(CommandError("expected a file name")),
        "BROADCAST" => Ok(Command::Broadcast(rest.to_string())),
        "STATE" => none(Command::State),
        "BW" => none(Command::Bandwidth),
        "" => Err(CommandError("empty command")),
        _ => Err(CommandError("unknown command")),
    }
}

/// Splits a byte stream into lines ended by CR, LF or CR LF.
#[derive(Clone, Debug, Default)]
pub struct LineReader {
    pending: Vec<u8>,
    max: usize,
    overflow: bool,
}

impl LineReader {
    /// A reader that drops lines longer than `max` bytes.
    #[must_use]
    pub fn new(max: usize) -> Self {
        Self {
            pending: Vec::new(),
            max,
            overflow: false,
        }
    }

    /// Take in `bytes` and append each complete line to `out`. Empty
    /// lines are skipped, so CR LF counts as one ending. A line that is
    /// not UTF-8 is replaced with an empty string, so the caller can
    /// answer it with a fault.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<String>) {
        for &b in bytes {
            if b == b'\r' || b == b'\n' {
                if self.overflow {
                    out.push(String::new());
                } else if !self.pending.is_empty() {
                    out.push(
                        String::from_utf8(std::mem::take(&mut self.pending)).unwrap_or_default(),
                    );
                }
                self.pending.clear();
                self.overflow = false;
            } else if self.pending.len() >= self.max {
                self.overflow = true;
            } else {
                self.pending.push(b);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{parse, Command, LineReader};
    use fathommodem_link::Callsign;

    fn call(text: &str) -> Callsign {
        Callsign::new(text).unwrap()
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse("version"), Ok(Command::Version));
        assert_eq!(parse("MYCALL"), Ok(Command::MyCall(None)));
        assert_eq!(
            parse("mycall n0call"),
            Ok(Command::MyCall(Some(call("N0CALL"))))
        );
        assert_eq!(parse("LISTEN off"), Ok(Command::Listen(Some(false))));
        assert_eq!(parse("LISTEN"), Ok(Command::Listen(None)));
        assert_eq!(
            parse("CONNECT K1AMXT 2300"),
            Ok(Command::Connect(call("K1AMXT")))
        );
        assert_eq!(parse(" DISCONNECT "), Ok(Command::Disconnect));
        assert_eq!(parse("abort"), Ok(Command::Abort));
        assert_eq!(
            parse("BROADCAST notes.txt"),
            Ok(Command::Broadcast("notes.txt".into()))
        );
        assert_eq!(parse("BW"), Ok(Command::Bandwidth));
    }

    #[test]
    fn rejects_bad_commands() {
        for line in [
            "",
            "FLY",
            "CONNECT",
            "CONNECT ???",
            "MYCALL X",
            "LISTEN MAYBE",
            "BUFFER 3",
            "BROADCAST",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn splits_lines() {
        let mut reader = LineReader::new(8);
        let mut out = Vec::new();
        reader.push(b"VERSION\r\nBU", &mut out);
        reader.push(b"FFER\rSTATE\n", &mut out);
        reader.push(b"WAY TOO LONG\rBW\r", &mut out);
        assert_eq!(out, ["VERSION", "BUFFER", "STATE", "", "BW"]);
    }
}
