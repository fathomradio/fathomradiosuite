//! `--mode sstv` for `decode` and `listen`, and `fathomdigital picture`, which
//! makes audio of a picture. Nothing here opens a radio.

use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::sstv::{
    encode, test_picture, Picture, PictureEvent, SstvMode, SstvReceiver,
};

use crate::help::USAGE;
use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Largest PNG that `picture` reads, in pixels.
const MOST_PIXELS: u64 = 40_000_000;

/// Prints a line for each picture, and saves it.
pub(crate) struct SstvReader {
    receiver: SstvReceiver,
    folder: Option<PathBuf>,
    live: bool,
    /// The picture under way: its format and what else is known.
    now: Option<(SstvMode, bool, String)>,
}

impl SstvReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        if at.and_then(|at| args.get(at + 1)).map(String::as_str) != Some("sstv") {
            return Ok(None);
        }
        let mut reader = Self {
            receiver: SstvReceiver::new(),
            folder: None,
            live,
            now: None,
        };
        let (mut rest, mut args) = (Vec::new(), args.iter());
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mode" => {
                    args.next();
                }
                "--pictures" => {
                    let folder = PathBuf::from(args.next().ok_or("--pictures needs a folder")?);
                    if !folder.is_dir() {
                        return Err(format!("{}: not a folder", folder.display()));
                    }
                    reader.folder = Some(folder);
                }
                "--center" | "--shift" | "--reverse" | "--find" => {
                    return Err(format!("sstv has no {arg}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok(Some((reader, rest)))
    }

    fn show(&mut self, events: Vec<PictureEvent>, out: &mut dyn Write) -> Result<(), String> {
        for event in events {
            match event {
                PictureEvent::Started {
                    mode,
                    header,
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
                    let top = if header { "" } else { " | the top is missing" };
                    writeln!(
                        out,
                        "{time}{gap}{} | receiving | {off_hz:+.0} Hz{top}",
                        mode.name()
                    )
                    .map_err(io_err)?;
                    self.now = Some((mode, header, time));
                }
                PictureEvent::Rows { .. } => {}
                PictureEvent::Done {
                    picture,
                    rows,
                    clock_ppm,
                    off_hz,
                    ..
                } => {
                    let Some((mode, header, time)) = self.now.take() else {
                        continue;
                    };
                    let whole = header && rows == picture.height;
                    write!(
                        out,
                        "{} | {rows} of {} rows{} | {off_hz:+.0} Hz | clock {clock_ppm:+.0} ppm",
                        mode.name(),
                        picture.height,
                        if whole { "" } else { ", incomplete" },
                    )
                    .map_err(io_err)?;
                    if let Some(folder) = &self.folder {
                        let stamp: String = time.chars().filter(char::is_ascii_digit).collect();
                        let dash = if stamp.is_empty() { "" } else { "-" };
                        let name = format!("{}{dash}{stamp}", mode.id());
                        let size = (picture.width, picture.height);
                        let rgb = (png::ColorType::Rgb, picture.rgb.as_slice());
                        let path = save_png(size, rgb, folder, &name)?;
                        write!(out, " | {}", path.display()).map_err(io_err)?;
                    }
                    writeln!(out).map_err(io_err)?;
                }
                PictureEvent::Dropped { .. } => {
                    writeln!(out, "it was no picture").map_err(io_err)?;
                    self.now = None;
                }
            }
        }
        out.flush().map_err(io_err)
    }
}

/// Write a new PNG file. A name that is taken gets a number.
pub(crate) fn save_png(
    (width, height): (usize, usize),
    (color, data): (png::ColorType, &[u8]),
    folder: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    for n in 1..10_000 {
        let same = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = folder.join(format!("{name}{same}.png"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                let why = |e: png::EncodingError| format!("{}: {e}", path.display());
                let mut png = png::Encoder::new(BufWriter::new(file), width as u32, height as u32);
                png.set_color(color);
                let mut png = png.write_header().map_err(why)?;
                png.write_image_data(data).map_err(why)?;
                png.finish().map_err(why)?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("{}: too many files", folder.display()))
}

/// Read a PNG file, and fit it into the size of `mode` with black around it.
fn open(path: &str, mode: SstvMode) -> Result<Picture, String> {
    let why = |e: String| format!("{path}: {e}");
    let file = File::open(path).map_err(|e| why(e.to_string()))?;
    let mut png = png::Decoder::new(BufReader::new(file));
    png.set_transformations(png::Transformations::normalize_to_color8());
    let mut png = png.read_info().map_err(|e| why(e.to_string()))?;
    let (w, h) = (png.info().width as usize, png.info().height as usize);
    if w as u64 * h as u64 > MOST_PIXELS {
        return Err(why("it is too large".into()));
    }
    let size = png
        .output_buffer_size()
        .ok_or_else(|| why("it is too large".into()))?;
    let mut data = vec![0; size];
    let info = png.next_frame(&mut data).map_err(|e| why(e.to_string()))?;
    let samples = info.color_type.samples();
    // What shows through is black.
    let at = |x: usize, y: usize| -> [f64; 3] {
        let p = &data[y * info.line_size + x * samples..][..samples];
        let (color, alpha) = match *p {
            [v] => ([v; 3], 255),
            [v, a] => ([v; 3], a),
            [r, g, b] => ([r, g, b], 255),
            [r, g, b, a] => ([r, g, b], a),
            _ => ([0; 3], 0),
        };
        color.map(|v| f64::from(v) * f64::from(alpha) / 255.0)
    };
    let (width, height) = mode.size();
    let scale = (w as f64 / width as f64).max(h as f64 / height as f64);
    let (left, top) = (
        (width as f64 - w as f64 / scale) / 2.0,
        (height as f64 - h as f64 / scale) / 2.0,
    );
    let mut picture = Picture::new(width, height);
    for y in 0..height {
        for x in 0..width {
            // The mean of all pixels that end up in this one.
            let range = |n: usize, edge: f64, most: usize| {
                let from = (n as f64 - edge) * scale;
                let to = from + scale;
                if to <= 0.5 || from >= most as f64 - 0.5 {
                    return 0..0;
                }
                let from = from.max(0.0) as usize;
                from..(to.ceil() as usize).clamp(from + 1, most)
            };
            let (xs, ys) = (range(x, left, w), range(y, top, h));
            let count = (xs.len() * ys.len()) as f64;
            if count == 0.0 {
                continue;
            }
            let mut sum = [0.0; 3];
            for y in ys {
                for x in xs.clone() {
                    let color = at(x, y);
                    (0..3).for_each(|n| sum[n] += color[n]);
                }
            }
            picture.set(x, y, sum.map(|v| (v / count).round() as u8));
        }
    }
    Ok(picture)
}

/// Write samples to a WAV file.
pub(crate) fn save_wav(path: &str, pcm: &[f32], rate: SampleRate) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let why = |e: hound::Error| format!("{path}: {e}");
    let mut wav = hound::WavWriter::create(path, spec).map_err(why)?;
    for sample in pcm {
        wav.write_sample((sample * f32::from(i16::MAX)) as i16)
            .map_err(why)?;
    }
    wav.finalize().map_err(why)
}

/// Make a WAV file of a picture, or of a test picture.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let digital = args.windows(2).any(|pair| pair == ["--mode", "hamdrm"]);
    if digital {
        return crate::hamdrm::run(args, out);
    }
    let mut mode = None;
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--mode" {
            let name = args.next().ok_or("--mode needs a value")?;
            mode = Some(SstvMode::named(name).ok_or_else(|| {
                let all: Vec<_> = SstvMode::ALL.iter().map(|m| m.id()).collect();
                format!("{name} is not one of {}", all.join(", "))
            })?);
        } else {
            rest.push(arg.as_str());
        }
    }
    let (Some(mode), [path, picture @ ..]) = (mode, rest.as_slice()) else {
        return Err(USAGE.into());
    };
    let picture = match picture {
        [] => test_picture(mode),
        [png] => open(png, mode)?,
        _ => return Err(USAGE.into()),
    };
    let rate = SampleRate::HZ_12K;
    let mut pcm = vec![0.0; rate.hz() as usize / 2];
    encode(mode, &picture, rate, &mut pcm).map_err(|e| e.to_string())?;
    pcm.extend(vec![0.0; rate.hz() as usize / 2]);
    save_wav(path, &pcm, rate)?;
    let seconds = pcm.len() as f64 / f64::from(rate.hz());
    writeln!(out, "{path}: {}, {seconds:.1} s", mode.name()).map_err(io_err)
}

impl Listener for SstvReader {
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
    use super::*;

    fn text(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_string()).collect()
    }

    #[test]
    fn a_picture_goes_to_audio_and_back_to_a_file() {
        let folder = std::env::temp_dir().join(format!("fathom-sstv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let at = |name: &str| folder.join(name).display().to_string();
        // A picture of another shape, with a red half.
        let mut wide = Picture::new(100, 40);
        for (x, y) in (0..50).flat_map(|x| (0..40).map(move |y| (x, y))) {
            wide.set(x, y, [240, 20, 20]);
        }
        let save = || save_png((100, 40), (png::ColorType::Rgb, &wide.rgb), &folder, "wide");
        let png = save().unwrap();
        assert!(save().unwrap().ends_with("wide-2.png"));
        let mut said = Vec::new();
        let args = [
            &at("a.wav"),
            "--mode",
            "robot-36",
            &png.display().to_string(),
        ];
        run(&text(&args), &mut said).unwrap();
        assert!(run(&text(&args[..3]), &mut Vec::new()).is_ok());
        run(&text(&args), &mut said).unwrap();
        let mut said = Vec::new();
        let args = [&at("a.wav"), "--mode", "sstv", "--pictures", &at("")];
        crate::keyboard::decode(&text(&args), &mut said).unwrap();
        let said = String::from_utf8(said).unwrap();
        assert!(said.contains("Robot 36 | 240 of 240 rows |"), "{said}");
        let back = open(&at("robot-36.png"), SstvMode::Robot36).unwrap();
        // 320 by 128 in the middle, black above it.
        assert!(back.pixel(80, 120)[0] > 200 && back.pixel(80, 120)[1] < 60);
        assert!(back.pixel(240, 120).iter().all(|v| *v < 40));
        assert!(back.pixel(80, 20).iter().all(|v| *v < 40));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn mistakes_are_explained() {
        let failed = |args: &[&str]| run(&text(args), &mut Vec::new()).unwrap_err();
        assert!(failed(&["a.wav", "--mode", "x"]).contains("robot-36"));
        assert_eq!(failed(&["a.wav"]), USAGE);
        let bad = SstvReader::take(&text(&["--mode", "sstv", "--center", "1"]), false);
        assert!(bad.is_err());
        assert!(SstvReader::take(&text(&["--mode", "psk31"]), false)
            .unwrap()
            .is_none());
    }
}
