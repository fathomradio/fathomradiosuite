//! `--mode rsid` for `decode` and `listen`. The sending commands take `--rsid`
//! beside the mode of the message.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::rsid::{Heard, Receiver};

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints a line for each identifier.
pub(crate) struct RsidReader {
    receiver: Receiver,
    /// The audio is of now, so the time means something.
    live: bool,
}

impl RsidReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        let Some(at) = at.filter(|at| args.get(at + 1).is_some_and(|mode| mode == "rsid")) else {
            return Ok(None);
        };
        let mut rest = args.to_vec();
        rest.drain(at..at + 2);
        for arg in &rest {
            if ["--center", "--shift", "--reverse", "--find"].contains(&arg.as_str()) {
                return Err(format!("rsid has no {arg}"));
            }
        }
        let receiver = Receiver::new();
        Ok(Some((Self { receiver, live }, rest)))
    }

    fn show(&self, heard: &[Heard], out: &mut dyn Write) -> Result<(), String> {
        for one in heard {
            if self.live {
                write!(out, "{} | ", utc(now_ms())).map_err(io_err)?;
            }
            let reversed = if one.reversed { ", reversed" } else { "" };
            let read = match one.named.mode {
                Some(mode) => format!("--mode {mode}"),
                None => "not read here".into(),
            };
            let (name, hz) = (one.named.name, one.centre_hz);
            writeln!(out, "{name}, {hz:.0} Hz{reversed} | {read}").map_err(io_err)?;
        }
        out.flush().map_err(io_err)
    }
}

impl Listener for RsidReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut heard = Vec::new();
        self.receiver
            .push(samples, rate, &mut heard)
            .map_err(|e| e.to_string())?;
        self.show(&heard, out)
    }

    fn reset(&mut self, _out: &mut dyn Write) -> Result<(), String> {
        self.receiver.reset();
        Ok(())
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        // An identifier is told a little after its end.
        self.push(&[0.0; 8_000], SampleRate::HZ_8K, out)
    }
}
