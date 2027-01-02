//! `--mode hamdrm` for `decode` and `listen`, and for `fathomdigital picture`:
//! digital pictures. Nothing here opens a radio.

use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::drm::{
    DrmEvent, DrmReceiver, DrmSend, File, Form, Points, Robustness, Signal,
};

use crate::help::USAGE;
use crate::keyboard::io_err;
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Prints a line for each signal and file, and saves the files.
pub(crate) struct HamdrmReader {
    receiver: DrmReceiver,
    folder: Option<PathBuf>,
    live: bool,
    /// The last line about a signal.
    signal: String,
    /// Files that were named.
    named: HashSet<u16>,
    /// The file under way.
    now: Option<File>,
}

impl HamdrmReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        let at = args.iter().position(|arg| arg == "--mode");
        if at.and_then(|at| args.get(at + 1)).map(String::as_str) != Some("hamdrm") {
            return Ok(None);
        }
        let mut reader = Self {
            receiver: DrmReceiver::new(),
            folder: None,
            live,
            signal: String::new(),
            named: HashSet::new(),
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
                    return Err(format!("hamdrm has no {arg}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok(Some((reader, rest)))
    }

    fn say(&self, text: &str, out: &mut dyn Write) -> Result<(), String> {
        let time = if self.live {
            format!("{} | ", utc(now_ms()))
        } else {
            String::new()
        };
        writeln!(out, "{time}{text}").map_err(io_err)
    }

    /// Say how far the file came that is not whole.
    fn leave(&mut self, out: &mut dyn Write) -> Result<(), String> {
        let Some(file) = self.now.take() else {
            return Ok(());
        };
        self.say(&format!("{} | incomplete", parts(&file)), out)
    }

    fn show(&mut self, events: Vec<DrmEvent>, out: &mut dyn Write) -> Result<(), String> {
        for event in events {
            match event {
                DrmEvent::Signal(signal) => {
                    let about = about(&signal);
                    if !signal.call.is_empty() && self.signal != about {
                        let heard = format!(
                            "{about} | {:.0} dB | {:+.0} Hz",
                            signal.snr_db,
                            signal.zero_hz - 350.0
                        );
                        self.say(&heard, out)?;
                        self.signal = about;
                    }
                }
                DrmEvent::File(file) => self.file(file, out)?,
                DrmEvent::Lost => {
                    self.signal.clear();
                    self.leave(out)?;
                }
            }
        }
        out.flush().map_err(io_err)
    }

    fn file(&mut self, file: File, out: &mut dyn Write) -> Result<(), String> {
        if self.now.as_ref().is_some_and(|old| old.id != file.id) {
            self.leave(out)?;
        }
        let Some(data) = &file.data else {
            if !file.name.is_empty() && self.named.insert(file.id) {
                self.say(&format!("{} | receiving", file.safe_name()), out)?;
            }
            self.now = Some(file);
            return Ok(());
        };
        self.now = None;
        // The same number can come with another file.
        self.named.remove(&file.id);
        if file.is_request() {
            return self.say("the station asks for missing parts of a file", out);
        }
        let mut text = format!("{} | {} bytes", parts(&file), data.len());
        if let Some(folder) = &self.folder {
            let path = save(folder, &file.safe_name(), data)?;
            text = format!("{text} | {}", path.display());
        }
        self.say(&text, out)
    }
}

fn about(signal: &Signal) -> String {
    let form = signal.form;
    let what = if signal.audio {
        " | speech or text"
    } else {
        ""
    };
    format!(
        "{} | mode {}, {} kHz, {} points, {} code, {}{what}",
        signal.call,
        signal.robustness.letter(),
        if form.wide { "2.5" } else { "2.3" },
        form.points.count(),
        if form.strong { "strong" } else { "weak" },
        if form.long { "long" } else { "short" },
    )
}

fn parts(file: &File) -> String {
    let of = file.of.map_or(String::new(), |of| format!(" of {of}"));
    format!("{} | {}{of} parts", file.safe_name(), file.parts)
}

/// Write a new file. A name that is taken gets a number.
fn save(folder: &Path, name: &str, data: &[u8]) -> Result<PathBuf, String> {
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, "bin"));
    for n in 1..10_000 {
        let same = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = folder.join(format!("{stem}{same}.{ending}"));
        let why = |e: std::io::Error| format!("{}: {e}", path.display());
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(data).map_err(why)?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(why(e)),
        }
    }
    Err(format!("{}: too many files", folder.display()))
}

/// `picture FILE.wav --mode hamdrm --call CALL PICTURE`.
pub(crate) fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let mut send = DrmSend {
        robustness: Robustness::B,
        form: Form {
            wide: false,
            long: true,
            points: Points::Sixteen,
            strong: true,
        },
        call: String::new(),
        spare: 0,
    };
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if !arg.starts_with("--") {
            files.push(arg.as_str());
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match (arg.as_str(), value.as_str()) {
            ("--mode", _) => {}
            ("--call", call) => send.call = call.to_ascii_uppercase(),
            ("--robust", "a") => send.robustness = Robustness::A,
            ("--robust", "b") => send.robustness = Robustness::B,
            ("--robust", "e") => send.robustness = Robustness::E,
            ("--points", "4") => send.form.points = Points::Four,
            ("--points", "16") => send.form.points = Points::Sixteen,
            ("--points", "64") => send.form.points = Points::SixtyFour,
            ("--spare", "0" | "1" | "2" | "3" | "4") => {
                send.spare = value.parse().unwrap_or(0);
            }
            ("--robust" | "--points" | "--spare", _) => {
                return Err(format!("{arg} does not take {value}"));
            }
            _ => return Err(USAGE.into()),
        }
    }
    let [path, picture] = files[..] else {
        return Err(USAGE.into());
    };
    if send.call.is_empty() {
        return Err("--call is needed: it is sent with the picture".into());
    }
    let data = fs::read(picture).map_err(|e| format!("{picture}: {e}"))?;
    let name = Path::new(picture).file_name().unwrap_or_default();
    let rate = SampleRate::HZ_12K;
    let pause = vec![0.0; rate.hz() as usize / 2];
    let pcm = send
        .audio(&name.to_string_lossy(), &data, rate)
        .map_err(|e| format!("{picture}: {e}"))?;
    let pcm = [&pause[..], &pcm, &pause].concat();
    crate::sstv::save_wav(path, &pcm, rate)?;
    let seconds = pcm.len() as f64 / f64::from(rate.hz());
    writeln!(out, "{path}: HamDRM, {seconds:.1} s").map_err(io_err)
}

impl Listener for HamdrmReader {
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
        self.receiver.reset();
        self.signal.clear();
        self.leave(out)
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
        let folder = std::env::temp_dir().join(format!("fathom-hamdrm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        let at = |name: &str| folder.join(name).display().to_string();
        fs::write(at("a b.jpg"), [7; 400]).unwrap();
        let args = [
            &at("a.wav"),
            "--mode",
            "hamdrm",
            "--call",
            "n0call",
            &at("a b.jpg"),
        ];
        crate::sstv::run(&text(&args), &mut Vec::new()).unwrap();
        for bad in [&["--points", "8"][..], &["--spare", "5"], &["--spare"]] {
            let args = [&text(&args)[..], &text(bad)].concat();
            assert!(run(&args, &mut Vec::new()).is_err());
        }
        assert!(run(&text(&args[..3]), &mut Vec::new()).is_err());
        let mut said = Vec::new();
        let args = [&at("a.wav"), "--mode", "hamdrm", "--pictures", &at("")];
        crate::keyboard::decode(&text(&args), &mut said).unwrap();
        crate::keyboard::decode(&text(&args), &mut said).unwrap();
        let said = String::from_utf8(said).unwrap();
        assert!(
            said.contains("N0CALL | mode B, 2.3 kHz, 16 points"),
            "{said}"
        );
        assert!(
            said.contains("a_b.jpg | 5 of 5 parts | 400 bytes | "),
            "{said}"
        );
        for name in ["a_b.jpg", "a_b-2.jpg"] {
            assert_eq!(fs::read(at(name)).unwrap(), [7; 400]);
        }
        fs::remove_dir_all(&folder).unwrap();
        let bad = HamdrmReader::take(&text(&["--mode", "hamdrm", "--center", "1"]), false);
        assert!(bad.is_err());
    }
}
