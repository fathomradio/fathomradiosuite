//! FT8 and FT4 for `decode`, `encode` and `listen`: one line a message.

use std::io::Write;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::{self, JoinHandle};

use fathomdigital_core::{ModeEncoder, SampleRate};
use fathomdigital_modes::ft::decode::{Decode, Depth, PeriodDecoder};
use fathomdigital_modes::ft::message::CallBook;
use fathomdigital_modes::ft::periods::{Period, Periods};
use fathomdigital_modes::ft::{FtEncoder, FtMode, USUAL_HZ};
use fathomdigital_modes::ft_mode;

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
                    options.depth = match value()? {
                        "fast" => Depth::Fast,
                        "normal" => Depth::Normal,
                        "deep" => Depth::Deep,
                        _ => return Err("--depth is fast, normal or deep".into()),
                    }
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

/// The messages of one period.
struct Read {
    start_ms: i64,
    found: Vec<Decode>,
}

/// Prints the messages of each period, in a file or as they are heard.
pub(crate) struct FtReader {
    periods: Periods,
    /// Samples so far of a file, which has no clock. A period starts with it.
    file: Option<u64>,
    work: Option<Sender<Period>>,
    done: Receiver<Read>,
    thread: Option<JoinHandle<()>>,
    waiting: usize,
}

impl FtReader {
    pub(crate) fn new(options: FtOptions, live: bool) -> Self {
        let (work, periods) = channel::<Period>();
        let (tell, done) = channel();
        // Reading a period may take longer than the sound device waits.
        let thread = thread::spawn(move || {
            let mut decoder = PeriodDecoder::new(options.mode);
            decoder.set_depth(options.depth);
            let mut calls = CallBook::default();
            for period in periods {
                let found = decoder.decode(&period.audio, period.rate, &mut calls);
                let start_ms = period.start_ms;
                if tell.send(Read { start_ms, found }).is_err() {
                    break;
                }
            }
        });
        Self {
            periods: Periods::new(options.mode),
            file: (!live).then_some(0),
            work: Some(work),
            done,
            thread: Some(thread),
            waiting: 0,
        }
    }

    fn hand_over(&mut self, periods: Vec<Period>) {
        for period in periods {
            if self.work.as_ref().is_some_and(|w| w.send(period).is_ok()) {
                self.waiting += 1;
            }
        }
    }

    fn print(&mut self, read: Read, out: &mut dyn Write) -> Result<(), String> {
        self.waiting -= 1;
        let time = utc(read.start_ms);
        // Only the time of day, and for a file the time from its start.
        let time = &time[11..19];
        for decode in read.found {
            writeln!(
                out,
                "{time}\t{:.0} dB\t{:+.1} s\t{:.0} Hz\t{}",
                decode.snr_db, decode.dt_s, decode.freq_hz, decode.text
            )
            .map_err(io_err)?;
        }
        out.flush().map_err(io_err)
    }
}

impl Listener for FtReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        if let Some(heard) = &mut self.file {
            let mut periods = Vec::new();
            for piece in samples.chunks(rate.hz() as usize / 10 + 1) {
                *heard += piece.len() as u64;
                let now = (*heard * 1_000).div_ceil(u64::from(rate.hz()));
                periods.extend(self.periods.push(piece, rate, now as i64));
            }
            self.hand_over(periods);
        } else {
            let periods = self.periods.push(samples, rate, now_ms());
            self.hand_over(periods);
        }
        while let Ok(read) = self.done.try_recv() {
            self.print(read, out)?;
        }
        Ok(())
    }

    fn reset(&mut self, _out: &mut dyn Write) -> Result<(), String> {
        self.periods.reset();
        Ok(())
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        while self.waiting > 0 {
            let Ok(read) = self.done.recv() else {
                return Err("reading a period failed".into());
            };
            self.print(read, out)?;
        }
        Ok(())
    }
}

impl Drop for FtReader {
    fn drop(&mut self) {
        self.work = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
