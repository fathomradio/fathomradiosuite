//! `--mode wefax` for `decode` and `listen`.

use std::io::Write;
use std::path::PathBuf;

use fathomdigital_core::SampleRate;
use fathomdigital_modes::wefax::{Density, End, FaxEvent, FaxReceiver, RATES};

use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};
use crate::sstv::save_png;

/// Prints a line for each chart, and saves it.
pub(crate) struct FaxReader {
    receiver: FaxReceiver,
    folder: Option<PathBuf>,
    live: bool,
    /// Start at once with this density and rate.
    start: Option<(Density, u32)>,
    /// The chart under way: its name, width and points.
    now: Option<(String, usize, Vec<u8>)>,
}

impl FaxReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        if at.and_then(|at| args.get(at + 1)).map(String::as_str) != Some("wefax") {
            return Ok(None);
        }
        let mut reader = Self {
            receiver: FaxReceiver::new(),
            folder: None,
            live,
            start: None,
            now: None,
        };
        let (mut rest, mut args) = (Vec::new(), args.iter());
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mode" => {
                    args.next();
                }
                "--charts" => {
                    let folder = PathBuf::from(args.next().ok_or("--charts needs a folder")?);
                    if !folder.is_dir() {
                        return Err(format!("{}: not a folder", folder.display()));
                    }
                    reader.folder = Some(folder);
                }
                "--start" => {
                    let start = args.next().and_then(|text| {
                        let (lpm, ioc) = text.split_once('/')?;
                        let lpm = lpm.parse().ok().filter(|lpm| RATES.contains(lpm))?;
                        Some((Density::of(ioc.parse().ok()?)?, lpm))
                    });
                    reader.start = Some(start.ok_or(
                        "--start needs lines a minute and the index of cooperation, like 120/576",
                    )?);
                }
                "--center" | "--shift" | "--reverse" | "--find" => {
                    return Err(format!("wefax has no {arg}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok(Some((reader, rest)))
    }

    fn show(&mut self, events: Vec<FaxEvent>, out: &mut dyn Write) -> Result<(), String> {
        for event in events {
            match event {
                FaxEvent::Waiting => writeln!(out, "a chart is about to begin").map_err(io_err)?,
                FaxEvent::Started {
                    density,
                    lpm,
                    phased,
                    clock_ppm,
                    off_hz,
                    ago_s,
                    ..
                } => {
                    let time = if self.live {
                        utc(now_ms() - (1_000.0 * ago_s) as i64)
                    } else {
                        String::new()
                    };
                    let gap = if self.live { " | " } else { "" };
                    let edge = if phased { "" } else { " | left edge not known" };
                    writeln!(
                        out,
                        "{time}{gap}chart | {lpm} lines a minute | IOC {} | {off_hz:+.0} Hz | clock {clock_ppm:+.0} ppm{edge}",
                        density.ioc()
                    )
                    .map_err(io_err)?;
                    let stamp: String = time.chars().filter(char::is_ascii_digit).collect();
                    let dash = if stamp.is_empty() { "" } else { "-" };
                    self.now = Some((format!("wefax{dash}{stamp}"), density.width(), Vec::new()));
                }
                FaxEvent::Rows { gray, .. } => {
                    if let Some((_, _, all)) = &mut self.now {
                        all.extend(gray);
                    }
                }
                FaxEvent::Done { rows, end, .. } => {
                    let Some((name, width, mut gray)) = self.now.take() else {
                        continue;
                    };
                    gray.truncate(rows * width);
                    let why = match end {
                        End::Stop => "stop tone",
                        End::Next => "another chart began, no stop tone",
                        End::Asked => "no stop tone",
                        End::TooLong => "too long, no stop tone",
                    };
                    write!(out, "{rows} rows | {why}").map_err(io_err)?;
                    if let Some(folder) = self.folder.as_ref().filter(|_| rows > 0) {
                        let size = (width, rows);
                        let gray = (png::ColorType::Grayscale, gray.as_slice());
                        let path = save_png(size, gray, folder, &name)?;
                        write!(out, " | {}", path.display()).map_err(io_err)?;
                    }
                    writeln!(out).map_err(io_err)?;
                }
            }
        }
        out.flush().map_err(io_err)
    }
}

impl Listener for FaxReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let mut events = Vec::new();
        if let Some((density, lpm)) = self.start.take() {
            // It needs to know the rate first.
            self.receiver
                .push(&[], rate, &mut events)
                .map_err(|e| e.to_string())?;
            self.receiver.start(density, lpm, &mut events);
        }
        self.receiver
            .push(samples, rate, &mut events)
            .map_err(|e| e.to_string())?;
        self.show(events, out)
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        let mut events = Vec::new();
        self.receiver.reset(&mut events);
        self.show(events, out)
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        self.reset(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::keyboard::decode;

    const PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fathomdigital-modes/tests/vectors/wefax.wav"
    );

    fn said(args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
        let mut out = Vec::new();
        decode(&args, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn a_chart_becomes_a_file() {
        let folder = std::env::temp_dir().join(format!("fathom-fax-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let charts = folder.display().to_string();
        let args = [PATH, "--mode", "wefax", "--charts", &charts];
        let text = said(&args).unwrap();
        assert!(text.contains("240 lines a minute | IOC 288"), "{text}");
        assert!(text.contains("| stop tone | "), "{text}");
        said(&args).unwrap();
        assert!(folder.join("wefax-2.png").is_file());
        let file = std::fs::File::open(folder.join("wefax.png")).unwrap();
        let png = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .unwrap();
        assert_eq!((png.info().width, png.info().bytes_per_pixel()), (905, 1));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_chart_can_be_started_at_once() {
        let text = said(&[PATH, "--mode", "wefax", "--start", "120/576"]).unwrap();
        assert!(text.contains("left edge not known"), "{text}");
        for bad in ["120", "100/576", "120/500"] {
            assert!(said(&[PATH, "--mode", "wefax", "--start", bad]).is_err());
        }
    }
}
