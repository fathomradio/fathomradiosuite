//! `--mode ale-2g` for `decode` and `listen`. No other command takes it.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ale::{AleReceiver, Call};

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints a line for each call.
pub(crate) struct AleReader {
    receiver: AleReceiver,
    /// The audio is of now, so the time means something.
    live: bool,
}

impl AleReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        let Some(at) = at.filter(|at| args.get(at + 1).is_some_and(|mode| mode == "ale-2g")) else {
            return Ok(None);
        };
        let mut rest = args.to_vec();
        rest.drain(at..at + 2);
        for arg in &rest {
            if ["--center", "--shift", "--reverse", "--find"].contains(&arg.as_str()) {
                return Err(format!("ale-2g has no {arg}"));
            }
        }
        let receiver = AleReceiver::new();
        Ok(Some((Self { receiver, live }, rest)))
    }

    fn show(&self, calls: &[Call], out: &mut dyn Write) -> Result<(), String> {
        for call in calls {
            if self.live {
                write!(out, "{} | ", utc(now_ms())).map_err(io_err)?;
            }
            // A call is one line.
            let text = call.text().replace('\n', " | ");
            let gap = if text.is_empty() { "" } else { " | " };
            writeln!(out, "{}{gap}{text}", call.title()).map_err(io_err)?;
        }
        out.flush().map_err(io_err)
    }
}

impl Listener for AleReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut calls = Vec::new();
        self.receiver
            .push(samples, rate, &mut calls)
            .map_err(|e| e.to_string())?;
        self.show(&calls, out)
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        let mut calls = Vec::new();
        self.receiver.reset(&mut calls);
        self.show(&calls, out)
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.reset(out)
    }
}
