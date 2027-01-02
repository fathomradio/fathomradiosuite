//! `--mode wwv` for `decode` and `listen`.

use std::io::Write;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::wwv::{Lock, TimeEvent, TimeReceiver};

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints how far the receiver has come, and then each minute.
pub(crate) struct ClockReader {
    receiver: TimeReceiver,
    live: bool,
    /// What the last line was about.
    step: u8,
}

impl ClockReader {
    /// Take the mode out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let Some(at) = args.iter().position(|arg| arg == "--mode") else {
            return Ok(None);
        };
        if args.get(at + 1).map(String::as_str) != Some("wwv") {
            return Ok(None);
        }
        let rest: Vec<String> = [&args[..at], &args[at + 2..]].concat();
        for option in ["--center", "--shift", "--reverse", "--find"] {
            if rest.iter().any(|arg| arg == option) {
                return Err(format!("wwv has no {option}"));
            }
        }
        let reader = Self {
            receiver: TimeReceiver::new(),
            live,
            step: 0,
        };
        Ok(Some((reader, rest)))
    }

    fn show(&mut self, event: TimeEvent, out: &mut dyn Write) -> Result<(), String> {
        let TimeEvent::Second(second) = event else {
            self.step = 0;
            return writeln!(out, "no ticks").map_err(io_err);
        };
        let who = format!("{} | {:.0} dB", second.station.name(), second.tick_db);
        let step = match second.lock {
            Lock::Seconds => 1,
            Lock::Minute { .. } => 2,
            Lock::Time { .. } => 3,
        };
        let new = step > self.step;
        self.step = self.step.max(step);
        match second.lock {
            Lock::Seconds if new => writeln!(out, "{who} | ticks").map_err(io_err),
            Lock::Minute { .. } if new => writeln!(out, "{who} | minute found").map_err(io_err),
            Lock::Time { utc_ms, held } if new || utc_ms % 60_000 == 0 => {
                write!(out, "{} | {who}", utc(utc_ms)).map_err(io_err)?;
                if let Some(notes) = second.notes {
                    let summer = if notes.summer { "daylight" } else { "standard" };
                    let tenths = f64::from(notes.ut1_tenths) / 10.0;
                    write!(out, " | UT1 {tenths:+.1} s | {summer} time").map_err(io_err)?;
                    if notes.leap {
                        write!(out, " | leap second this month").map_err(io_err)?;
                    }
                }
                if self.live {
                    let ahead = now_ms() as f64 / 1_000.0 - second.ago_s - utc_ms as f64 / 1_000.0;
                    write!(out, " | this clock {ahead:+.2} s").map_err(io_err)?;
                }
                writeln!(out, "{}", if held { " | held" } else { "" }).map_err(io_err)
            }
            _ => Ok(()),
        }
    }
}

impl Listener for ClockReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut events = Vec::new();
        self.receiver
            .push(samples, rate, &mut events)
            .map_err(|e| e.to_string())?;
        for event in events {
            self.show(event, out)?;
        }
        out.flush().map_err(io_err)
    }

    fn reset(&mut self, _: &mut dyn Write) -> Result<(), String> {
        self.receiver.reset();
        self.step = 0;
        Ok(())
    }

    fn finish(&mut self, _: &mut dyn Write) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_golden_recording_is_printed_with_its_time() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../fathomdigital-modes/tests/vectors/wwv.wav"
        );
        let args = [path, "--mode", "wwv"].map(String::from);
        let mut said = Vec::new();
        crate::keyboard::decode(&args, &mut said).unwrap();
        let said = String::from_utf8(said).unwrap();
        assert!(said.contains("| ticks\n"), "{said}");
        assert!(said.contains("2027-02-05 14:0"), "{said}");
        assert!(said.contains("| UT1 +0.1 s | standard time\n"), "{said}");
        let wrong = [path, "--mode", "wwv", "--center", "1000"].map(String::from);
        assert!(crate::keyboard::decode(&wrong, &mut Vec::new()).is_err());
    }
}
