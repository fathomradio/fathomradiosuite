//! `--mode hades` for `decode` and `listen`. No other command takes it.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::hades::HadesReceiver;

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};
use crate::ssdv::Keeper;

/// Prints a title for each packet and what it says below, and keeps pictures.
pub(crate) struct HadesReader {
    receiver: HadesReceiver,
    /// The audio is of now, so the time means something.
    live: bool,
    /// With `--pictures`.
    pictures: Option<Keeper>,
}

impl HadesReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        let Some(at) = at.filter(|at| args.get(at + 1).is_some_and(|mode| mode == "hades")) else {
            return Ok(None);
        };
        let mut rest = args.to_vec();
        rest.drain(at..at + 2);
        for arg in &rest {
            if ["--center", "--shift", "--reverse", "--find"].contains(&arg.as_str()) {
                return Err(format!("hades has no {arg}"));
            }
        }
        let mut pictures = None;
        if let Some(at) = rest.iter().position(|arg| arg == "--pictures") {
            let folder = rest.get(at + 1).ok_or("--pictures needs a folder")?;
            pictures = Some(Keeper::new(folder.as_ref()));
            rest.drain(at..at + 2);
        }
        let reader = Self {
            receiver: HadesReceiver::new(),
            live,
            pictures,
        };
        Ok(Some((reader, rest)))
    }
}

impl Listener for HadesReader {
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
            if let (Some(keeper), Some(packet)) = (&mut self.pictures, frame.picture()) {
                keeper.keep(packet, now_ms(), out)?;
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
