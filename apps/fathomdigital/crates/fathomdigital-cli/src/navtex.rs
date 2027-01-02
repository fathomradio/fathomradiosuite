//! `--mode navtex` and `--mode sitor-b` for `decode` and `listen`. No other
//! command takes them: these are safety broadcasts and are never sent.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::navtex::{Message, NavtexReceiver, State};
use fathomdigital_modes::sitor::SitorConfig;

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Where the signal is and what to do with its messages.
pub(crate) struct Options {
    pub config: SitorConfig,
    /// Messages, or text as it comes.
    pub navtex: bool,
    folder: Option<PathBuf>,
}

impl Options {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String]) -> Result<Option<(Self, Vec<String>)>, String> {
        let mode = args.iter().position(|arg| arg == "--mode");
        let mode = mode.and_then(|at| args.get(at + 1)).map(String::as_str);
        let Some(mode @ ("navtex" | "sitor-b")) = mode else {
            return Ok(None);
        };
        let mut options = Self {
            config: SitorConfig::default(),
            navtex: mode == "navtex",
            folder: None,
        };
        let (mut rest, mut args) = (Vec::new(), args.iter());
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--mode" => {
                    value()?;
                }
                "--center" => {
                    let text = value()?;
                    options.config.centre_hz = text
                        .parse()
                        .map_err(|_| format!("{arg}: {text} is not a frequency"))?;
                }
                "--reverse" => options.config.reverse = true,
                "--messages" if options.navtex => {
                    let folder = PathBuf::from(value()?);
                    if !folder.is_dir() {
                        return Err(format!("{}: not a folder", folder.display()));
                    }
                    options.folder = Some(folder);
                }
                "--shift" | "--find" | "--messages" => {
                    return Err(format!("{mode} has no {arg}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok(Some((options, rest)))
    }
}

/// Prints each message once it is over, and keeps it when asked to.
pub(crate) struct NavtexReader {
    receiver: NavtexReceiver,
    folder: Option<PathBuf>,
    /// The audio is of now, so the time means something.
    live: bool,
}

impl NavtexReader {
    pub(crate) fn new(options: Options, live: bool) -> Self {
        Self {
            receiver: NavtexReceiver::new(options.config),
            folder: options.folder,
            live,
        }
    }

    fn now(&self) -> i64 {
        if self.live {
            now_ms()
        } else {
            0
        }
    }

    fn show(&self, messages: Vec<Message>, out: &mut dyn Write) -> Result<(), String> {
        for message in messages {
            if message.state == State::Receiving {
                continue;
            }
            let mut text = message.title();
            if self.live {
                text = format!("{} | {text}", utc(message.started_ms));
            }
            // A repeat says nothing new.
            if !message.repeat {
                text = format!("{text}\n{}\n", message.text);
            }
            writeln!(out, "{text}").map_err(io_err)?;
            if let Some(folder) = self.folder.as_ref().filter(|_| !message.repeat) {
                let file = keep(folder, &message, &text, self.live)?;
                writeln!(out, "saved {file}").map_err(io_err)?;
            }
        }
        out.flush().map_err(io_err)
    }
}

/// Write one message to a file of its own. No file is replaced.
fn keep(folder: &std::path::Path, m: &Message, text: &str, live: bool) -> Result<String, String> {
    let heading = m.heading.map_or("unknown".into(), |h| h.to_string());
    let mut name = format!("navtex-{heading}");
    if live {
        let time = utc(m.started_ms);
        let digits: String = time.chars().filter(char::is_ascii_digit).take(14).collect();
        name = format!("{name}-{digits}Z");
    }
    for n in 1..10_000 {
        let same = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = folder.join(format!("{name}{same}.txt"));
        let why = |e: std::io::Error| format!("{}: {e}", path.display());
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                file.write_all(text.as_bytes()).map_err(why)?;
                return Ok(path.display().to_string());
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(why(e)),
        }
    }
    Err(format!("{}: too many files", folder.display()))
}

impl Listener for NavtexReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut messages = Vec::new();
        let now = self.now();
        self.receiver
            .push(samples, rate, now, &mut messages)
            .map_err(|e| e.to_string())?;
        self.show(messages, out)
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        let mut messages = Vec::new();
        self.receiver.reset(self.now(), &mut messages);
        self.show(messages, out)
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.reset(out)
    }
}
