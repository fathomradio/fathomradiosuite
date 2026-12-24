//! FT8 and FT4 for `decode`, `encode` and `listen`: one line a message.

use std::io::Write;

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::ft::decode::Depth;
use fathomdigital_modes::ft::{FtEncoder, FtMode, USUAL_HZ};
use fathomdigital_modes::ft_mode;
use fathomdigital_server::periods::{PeriodReader, ReadPeriod};

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// The options after the mode.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FtOptions {
    pub mode: FtMode,
    pub depth: Depth,
    /// Lowest tone of what `encode` makes.
    pub base_hz: f64,
    /// How far up to look. Below 3500 Hz nothing changes.
    pub top_hz: f64,
}

impl FtOptions {
    /// Take the options out of `args`, if they name one of these modes. What
    /// is left belongs to the command.
    pub(crate) fn take(args: &[String]) -> Result<Option<(Self, Vec<String>)>, String> {
        let named = args.iter().position(|arg| arg == "--mode");
        let Some(mode) = named
            .and_then(|at| args.get(at + 1))
            .and_then(|id| ft_mode(id))
        else {
            return Ok(None);
        };
        let mut options = Self {
            mode,
            depth: Depth::default(),
            base_hz: USUAL_HZ,
            top_hz: 0.0,
        };
        let mut rest = Vec::new();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .map(String::as_str)
                    .ok_or_else(|| format!("{arg} needs a value"))
            };
            match arg.as_str() {
                "--mode" => _ = value()?,
                "--depth" => {
                    options.depth =
                        Depth::named(value()?).ok_or("--depth is fast, normal or deep")?;
                }
                "--up-to" => {
                    options.top_hz = value()?
                        .parse()
                        .ok()
                        .filter(|hz| (1_000.0..=9_000.0).contains(hz))
                        .ok_or("--up-to is a frequency from 1000 to 9000 Hz")?;
                }
                "--center" => {
                    let center: f64 = value()?
                        .parse()
                        .map_err(|_| "--center needs a frequency".to_string())?;
                    options.base_hz = center - mode.width_hz() / 2.0;
                    if !(100.0..=3_900.0).contains(&options.base_hz) {
                        return Err("choose a place between 100 and 3900 Hz".into());
                    }
                }
                "--shift" | "--reverse" => return Err(format!("{} has no {arg}", mode.id())),
                _ => rest.push(arg.clone()),
            }
        }
        Ok(Some((options, rest)))
    }

    pub(crate) fn encode(&self, text: &str, rate: SampleRate) -> Result<Vec<f32>, String> {
        let mut pcm = Vec::new();
        FtEncoder::new(self.mode, self.base_hz)
            .encode(text, rate, &mut pcm)
            .map_err(|e| e.to_string())?;
        Ok(pcm)
    }
}

/// Prints the messages of each period, in a file or as they are heard.
pub(crate) struct FtReader {
    periods: PeriodReader,
    /// Samples so far of a file, which has no clock. A period starts with it.
    file: Option<u64>,
}

impl FtReader {
    pub(crate) fn new(options: FtOptions, live: bool) -> Self {
        let mut periods = PeriodReader::new(options.mode, options.depth, live);
        periods.set_top(options.top_hz);
        Self {
            periods,
            file: (!live).then_some(0),
        }
    }
}

fn print(read: ReadPeriod, out: &mut dyn Write) -> Result<(), String> {
    let time = utc(read.start_ms);
    // Only the time of day, and for a file the time from its start.
    let time = &time[11..19];
    let Some(found) = read.found else {
        writeln!(
            out,
            "{time}\tleft out, this computer is too slow. Try --depth fast"
        )
        .map_err(io_err)?;
        return out.flush().map_err(io_err);
    };
    for decode in found {
        writeln!(
            out,
            "{time}\t{:.0} dB\t{:+.1} s\t{:.0} Hz\t{}",
            decode.snr_db, decode.dt_s, decode.freq_hz, decode.text
        )
        .map_err(io_err)?;
    }
    out.flush().map_err(io_err)
}

impl Listener for FtReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        if let Some(heard) = &mut self.file {
            for piece in samples.chunks(rate.hz() as usize / 10 + 1) {
                *heard += piece.len() as u64;
                let now = (*heard * 1_000).div_ceil(u64::from(rate.hz()));
                self.periods.push(piece, rate, now as i64);
            }
        } else {
            self.periods.push(samples, rate, now_ms());
        }
        self.periods
            .take()
            .into_iter()
            .try_for_each(|r| print(r, out))
    }

    fn reset(&mut self, _out: &mut dyn Write) -> Result<(), String> {
        self.periods.reset();
        Ok(())
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        while let Some(read) = self.periods.wait() {
            print(read, out)?;
        }
        Ok(())
    }
}
