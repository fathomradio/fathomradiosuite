//! `--mode ax100` for `decode` and `listen`. No other command takes it.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::ax100::Ax100Receiver;

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints a title for each frame and its bytes below.
pub(crate) struct Ax100Reader {
    receiver: Ax100Receiver,
    /// The audio is of now, so the time means something.
    live: bool,
}

impl Ax100Reader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        let Some(at) = at.filter(|at| args.get(at + 1).is_some_and(|mode| mode == "ax100")) else {
            return Ok(None);
        };
        let mut rest = args.to_vec();
        rest.drain(at..at + 2);
        for arg in &rest {
            if ["--center", "--shift", "--reverse", "--find"].contains(&arg.as_str()) {
                return Err(format!("ax100 has no {arg}"));
            }
        }
        let receiver = Ax100Receiver::new();
        Ok(Some((Self { receiver, live }, rest)))
    }
}

impl Listener for Ax100Reader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut frames = Vec::new();
        self.receiver
            .push(samples, rate, &mut frames)
            .map_err(|e| e.to_string())?;
        for frame in &frames {
            if self.live {
                write!(out, "{} | ", utc(now_ms())).map_err(io_err)?;
            }
            writeln!(out, "{}\n{}", frame.title(), frame.text()).map_err(io_err)?;
        }
        out.flush().map_err(io_err)
    }

    fn reset(&mut self, _: &mut dyn Write) -> Result<(), String> {
        self.receiver.reset();
        Ok(())
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.reset(out)
    }
}
