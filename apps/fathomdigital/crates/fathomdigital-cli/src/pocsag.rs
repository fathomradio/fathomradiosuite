//! `--mode pocsag` for `decode` and `listen`. No other command takes it, and
//! nothing is kept.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::pocsag::{Format, Page, PocsagReceiver};

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints a line for each page.
pub(crate) struct PocsagReader {
    receiver: PocsagReceiver,
    /// What the text is, whatever the function bits say.
    format: Option<Format>,
    /// The audio is of now, so the time means something.
    live: bool,
}

impl PocsagReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        if at.and_then(|at| args.get(at + 1)).map(String::as_str) != Some("pocsag") {
            return Ok(None);
        }
        let mut reader = Self {
            receiver: PocsagReceiver::new(),
            format: None,
            live,
        };
        let (mut rest, mut args) = (Vec::new(), args.iter());
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mode" => {
                    args.next();
                }
                "--as" => {
                    reader.format = Some(match args.next().map(String::as_str) {
                        Some("numeric") => Format::Numeric,
                        Some("text") => Format::Alphanumeric,
                        _ => return Err("--as is numeric or text".into()),
                    });
                }
                "--center" | "--shift" | "--reverse" | "--find" => {
                    return Err(format!("pocsag has no {arg}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok(Some((reader, rest)))
    }

    fn show(&self, pages: &[Page], out: &mut dyn Write) -> Result<(), String> {
        for page in pages {
            if self.live {
                write!(out, "{} | ", utc(now_ms())).map_err(io_err)?;
            }
            let format = self.format.unwrap_or(page.format());
            // A page is one line. What it says is not to look like another.
            let text = page.text_as(format).replace('\n', " ");
            let title = page.title();
            let gap = if text.is_empty() { "" } else { " | " };
            writeln!(out, "{title}{gap}{text}").map_err(io_err)?;
        }
        out.flush().map_err(io_err)
    }
}

impl Listener for PocsagReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut pages = Vec::new();
        self.receiver
            .push(samples, rate, &mut pages)
            .map_err(|e| e.to_string())?;
        self.show(&pages, out)
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        let mut pages = Vec::new();
        self.receiver.reset(&mut pages);
        self.show(&pages, out)
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.reset(out)
    }
}
