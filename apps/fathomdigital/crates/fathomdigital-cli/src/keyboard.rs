//! `fathomdigital decode` and `fathomdigital encode`: keyboard modes from and
//! to WAV files. Neither opens a device or a radio.

use std::io::Write;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, SampleRate};
use fathomdigital_modes::rtty::{RttyConfig, RttyDecoder, RttyEncoder};
use fathomdigital_modes::{open_decoder, rtty_speed};

pub const USAGE: &str = "\
usage: fathomdigital decode FILE.wav [MODE OPTIONS]
       fathomdigital encode FILE.wav TEXT [MODE OPTIONS]
";

/// The options every command that takes a mode shares.
pub(crate) const MODE_USAGE: &str =
    "mode options: [--mode rtty-45] [--shift 170] [--center 2210] [--reverse]\n";

/// Rate of a file `encode` writes.
const ENCODE_RATE: SampleRate = SampleRate::HZ_8K;

/// A mode and where its signal is, from the options every command shares.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ModeOptions {
    config: RttyConfig,
}

impl ModeOptions {
    /// Take the shared options out of `args`. What is left belongs to the command.
    pub(crate) fn take(args: &[String]) -> Result<(Self, Vec<String>), String> {
        let mut rest = Vec::new();
        let (mut mode, mut shift, mut center, mut reverse) = ("rtty-45", None, None, false);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .map(String::as_str)
                    .ok_or_else(|| format!("{arg} needs a value"))
            };
            match arg.as_str() {
                "--mode" => mode = value()?,
                "--shift" => shift = Some(hertz(arg, value()?)?),
                "--center" => center = Some(hertz(arg, value()?)?),
                "--reverse" => reverse = true,
                _ => rest.push(arg.clone()),
            }
        }
        let Some(speed) = rtty_speed(mode) else {
            return Err(match open_decoder(mode) {
                Err(why) => why.to_string(),
                Ok(_) => format!("{mode} cannot be used here"),
            });
        };
        let mut config = RttyConfig::new(speed);
        config.shift_hz = shift.unwrap_or(config.shift_hz);
        config.centre_hz = center.unwrap_or(config.centre_hz);
        config.reverse = reverse;
        Ok((Self { config }, rest))
    }

    pub(crate) fn decoder(&self) -> impl ModeDecoder {
        RttyDecoder::new(self.config)
    }

    pub(crate) fn encode(&self, text: &str, rate: SampleRate) -> Result<Vec<f32>, String> {
        let mut pcm = Vec::new();
        RttyEncoder::new(self.config)
            .encode(text, rate, &mut pcm)
            .map_err(|e| e.to_string())?;
        Ok(pcm)
    }
}

fn usage() -> String {
    format!("{USAGE}{MODE_USAGE}")
}

fn hertz(name: &str, text: &str) -> Result<f64, String> {
    text.parse()
        .map_err(|_| format!("{name}: {text} is not a frequency"))
}

/// Print decoded text as it comes.
pub(crate) fn print(events: &[DecodeEvent], out: &mut dyn Write) -> Result<(), String> {
    if events.is_empty() {
        return Ok(());
    }
    for event in events {
        out.write_all(event.text.as_bytes()).map_err(io_err)?;
    }
    out.flush().map_err(io_err)
}

pub(crate) fn io_err(err: std::io::Error) -> String {
    err.to_string()
}

/// `decode FILE.wav`.
pub fn decode(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (mode, rest) = ModeOptions::take(args)?;
    let [file] = rest.as_slice() else {
        return Err(usage());
    };
    let (rate, pcm) = read_wav(file)?;
    let mut events = Vec::new();
    mode.decoder()
        .push_samples(&pcm, rate, &mut events)
        .map_err(|e| e.to_string())?;
    print(&events, out)?;
    writeln!(out).map_err(io_err)
}

/// `encode FILE.wav TEXT`. An existing file is left alone.
pub fn encode(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (mode, rest) = ModeOptions::take(args)?;
    let [file, text] = rest.as_slice() else {
        return Err(usage());
    };
    let pcm = mode.encode(text, ENCODE_RATE)?;
    let target = std::fs::File::create_new(file).map_err(|e| format!("{file}: {e}"))?;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: ENCODE_RATE.hz(),
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let write = || -> Result<(), hound::Error> {
        let mut writer = hound::WavWriter::new(std::io::BufWriter::new(target), spec)?;
        for sample in &pcm {
            writer.write_sample((sample * f32::from(i16::MAX)).round() as i16)?;
        }
        writer.finalize()
    };
    write().map_err(|e| format!("{file}: {e}"))?;
    let seconds = pcm.len() as f64 / f64::from(ENCODE_RATE.hz());
    writeln!(out, "wrote {seconds:.1} s to {file}").map_err(io_err)
}

/// The first channel of a WAV file, scaled to one.
fn read_wav(file: &str) -> Result<(SampleRate, Vec<f32>), String> {
    let why = |e: hound::Error| format!("{file}: {e}");
    let mut reader = hound::WavReader::open(file).map_err(why)?;
    let spec = reader.spec();
    let rate = SampleRate::new(spec.sample_rate).ok_or(format!("{file}: no sample rate"))?;
    let channels = usize::from(spec.channels.max(1));
    let pcm = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .step_by(channels)
            .collect::<Result<_, _>>(),
        hound::SampleFormat::Int => {
            let full = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .step_by(channels)
                .map(|sample| sample.map(|sample| sample as f32 / full))
                .collect()
        }
    };
    Ok((rate, pcm.map_err(why)?))
}
