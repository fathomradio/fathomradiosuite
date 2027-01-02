//! `--mode freedv` for `decode` and `listen`.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::freedv::{VoiceEvent, VoiceReceiver, VoiceSender, VoiceSignal, SPEECH_HZ};

use crate::keyboard::{io_err, read_wav};
use crate::listen::Listener;
use crate::packet::{now_ms, utc};

/// Whether `args` choose digital voice.
pub(crate) fn is_voice(args: &[String]) -> bool {
    let at = args.iter().position(|arg| arg == "--mode");
    at.and_then(|at| args.get(at + 1)).map(String::as_str) == Some("freedv")
}

/// `encode FILE.wav SPEECH.wav --mode freedv`: the audio, and the file for it.
pub(crate) fn encode(args: &[String], rate: SampleRate) -> Result<(Vec<f32>, String), String> {
    let mut rest = args.to_vec();
    if let Some(at) = rest.iter().position(|arg| arg == "--mode") {
        rest.drain(at..(at + 2).min(rest.len()));
    }
    let [file, speech] = rest.as_slice() else {
        return Err("freedv needs FILE.wav and a WAV file with speech, and nothing else".into());
    };
    let (from, samples) = read_wav(speech)?;
    let mut sender = VoiceSender::new(from, rate);
    let mut pcm = sender.push(&samples);
    pcm.extend(sender.finish());
    Ok((pcm, file.clone()))
}

/// An over that is coming in.
struct Over {
    /// When it began, for live audio.
    time: String,
    samples: usize,
    /// How it was received at its best.
    best: Option<VoiceSignal>,
    file: Option<(PathBuf, hound::WavWriter<BufWriter<File>>)>,
}

/// Prints a line for each over, and saves its speech.
pub(crate) struct VoiceReader {
    receiver: VoiceReceiver,
    folder: Option<PathBuf>,
    live: bool,
    now: Option<Over>,
    /// It was said that the signal is a carrier off.
    told: Option<i8>,
}

impl VoiceReader {
    /// Take the options out of `args`, or nothing for another mode.
    pub(crate) fn take(args: &[String], live: bool) -> Result<Option<(Self, Vec<String>)>, String> {
        if !is_voice(args) {
            return Ok(None);
        }
        let mut folder = None;
        let (mut rest, mut args) = (Vec::new(), args.iter());
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mode" => {
                    args.next();
                }
                "--speech" => {
                    let path = PathBuf::from(args.next().ok_or("--speech needs a folder")?);
                    if !path.is_dir() {
                        return Err(format!("{}: not a folder", path.display()));
                    }
                    folder = Some(path);
                }
                "--center" | "--shift" | "--reverse" | "--find" => {
                    return Err(format!("freedv has no {arg}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        let reader = Self {
            receiver: VoiceReceiver::new(),
            folder,
            live,
            now: None,
            told: None,
        };
        Ok(Some((reader, rest)))
    }

    fn show(&mut self, events: Vec<VoiceEvent>, out: &mut dyn Write) -> Result<(), String> {
        for event in events {
            match event {
                VoiceEvent::Started => {
                    let time = if self.live {
                        utc(now_ms())
                    } else {
                        String::new()
                    };
                    let stamp: String = time.chars().filter(char::is_ascii_digit).collect();
                    let dash = if stamp.is_empty() { "" } else { "-" };
                    let file = self
                        .folder
                        .as_ref()
                        .map(|folder| create(folder, &format!("freedv{dash}{stamp}")))
                        .transpose()?;
                    self.now = Some(Over {
                        time,
                        samples: 0,
                        best: None,
                        file,
                    });
                }
                VoiceEvent::Speech(speech) => {
                    let Some(over) = &mut self.now else { continue };
                    over.samples += speech.len();
                    if let Some((path, wav)) = &mut over.file {
                        for sample in speech {
                            let sample = (32_767.0 * sample.clamp(-1.0, 1.0)).round() as i16;
                            wav.write_sample(sample)
                                .map_err(|e| format!("{}: {e}", path.display()))?;
                        }
                    }
                }
                VoiceEvent::Ended { finished } => {
                    let Some(over) = self.now.take() else {
                        continue;
                    };
                    let gap = if self.live { " | " } else { "" };
                    let seconds = over.samples as f64 / f64::from(SPEECH_HZ);
                    write!(out, "{}{gap}speech | {seconds:.1} s", over.time).map_err(io_err)?;
                    if let Some(VoiceSignal { snr_db, off_hz, .. }) = over.best {
                        // Adding 0 takes the sign off a zero.
                        let off_hz = off_hz.round() + 0.0;
                        write!(out, " | {snr_db:+.0} dB | {off_hz:+.0} Hz").map_err(io_err)?;
                    }
                    let why = if finished {
                        "end of over"
                    } else {
                        "signal lost"
                    };
                    write!(out, " | {why}").map_err(io_err)?;
                    if let Some((path, wav)) = over.file {
                        wav.finalize()
                            .map_err(|e| format!("{}: {e}", path.display()))?;
                        write!(out, " | {}", path.display()).map_err(io_err)?;
                    }
                    writeln!(out).map_err(io_err)?;
                }
            }
        }
        if let (Some(over), Some(signal)) = (&mut self.now, self.receiver.signal()) {
            if over.best.is_none_or(|best| signal.snr_db > best.snr_db) {
                over.best = Some(signal);
            }
        }
        let off = self.receiver.mistuned();
        if off != self.told {
            self.told = off;
            if let Some(off) = off {
                let way = if off > 0 { "high" } else { "low" };
                writeln!(
                    out,
                    "a signal is about 62.5 Hz too {way}, tune the radio to hear it"
                )
                .map_err(io_err)?;
            }
        }
        out.flush().map_err(io_err)
    }
}

/// A new file for speech. Files that are there stay.
fn create(
    folder: &Path,
    name: &str,
) -> Result<(PathBuf, hound::WavWriter<BufWriter<File>>), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SPEECH_HZ,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    for n in 1..10_000 {
        let same = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let path = folder.join(format!("{name}{same}.wav"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                let wav = hound::WavWriter::new(BufWriter::new(file), spec);
                let wav = wav.map_err(|e| format!("{}: {e}", path.display()))?;
                return Ok((path, wav));
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Err(format!("{}: too many files", folder.display()))
}

impl Listener for VoiceReader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        // In small pieces, so that a file is watched as closely as live audio.
        for piece in samples.chunks(rate.hz() as usize / 5) {
            let events = self.receiver.push(piece, rate);
            self.show(events.map_err(|e| e.to_string())?, out)?;
        }
        Ok(())
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        let events = self.receiver.finish();
        self.receiver = VoiceReceiver::new();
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
        "/../fathomdigital-modes/tests/vectors/freedv.wav"
    );

    fn said(args: &[&str]) -> Result<String, String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
        let mut out = Vec::new();
        decode(&args, &mut out)?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn an_over_becomes_a_file_and_never_replaces_one() {
        let folder = std::env::temp_dir().join(format!("fathom-voice-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let speech = folder.display().to_string();
        let args = [PATH, "--mode", "freedv", "--speech", &speech];
        let text = said(&args).unwrap();
        assert!(text.starts_with("speech | 5."), "{text}");
        assert!(text.contains(" | end of over | "), "{text}");
        said(&args).unwrap();
        assert!(folder.join("freedv-2.wav").is_file());
        let wav = hound::WavReader::open(folder.join("freedv.wav")).unwrap();
        assert_eq!(wav.spec().sample_rate, 16_000);
        assert!(wav.duration() > 80_000);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn speech_from_a_file_is_sent_and_read_again() {
        let folder = std::env::temp_dir().join(format!("fathom-voice-out-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).unwrap();
        let path = |name: &str| folder.join(name).display().to_string();
        said(&[PATH, "--mode", "freedv", "--speech", &path("")]).unwrap();
        let args = [
            path("signal.wav"),
            path("freedv.wav"),
            "--mode".into(),
            "freedv".into(),
        ];
        crate::keyboard::encode(&args, &mut Vec::new()).unwrap();
        let text = said(&[&args[0], "--mode", "freedv"]).unwrap();
        assert!(text.starts_with("speech | 5."), "{text}");
        assert!(text.contains(" | end of over"), "{text}");
        assert!(crate::keyboard::encode(&args[..1], &mut Vec::new()).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn options_of_other_modes_are_refused() {
        assert!(said(&[PATH, "--mode", "freedv", "--center", "1500"]).is_err());
        assert!(said(&[PATH, "--mode", "freedv", "--speech", PATH]).is_err());
    }
}
