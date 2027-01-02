//! `--mode funcube` for `decode` and `listen`. No other command takes it.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::funcube::FuncubeReceiver;

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints a title for each frame and what it says below.
pub(crate) struct FuncubeReader {
    receiver: FuncubeReceiver,
    /// The audio is of now, so the time means something.
    live: bool,
}

impl FuncubeReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        let Some(at) = at.filter(|at| args.get(at + 1).is_some_and(|mode| mode == "funcube"))
        else {
            return Ok(None);
        };
        let mut rest = args.to_vec();
        rest.drain(at..at + 2);
        for arg in &rest {
            if ["--center", "--shift", "--reverse", "--find"].contains(&arg.as_str()) {
                return Err(format!("funcube has no {arg}"));
            }
        }
        let receiver = FuncubeReceiver::new();
        Ok(Some((Self { receiver, live }, rest)))
    }
}

impl Listener for FuncubeReader {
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
            for report in self.receiver.reports(frame) {
                if self.live {
                    write!(out, "{} | ", utc(now_ms())).map_err(io_err)?;
                }
                writeln!(out, "{}\n{}", report.title, report.text).map_err(io_err)?;
            }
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
