//! `fathomdigital decode` and `fathomdigital encode`: keyboard modes from and
//! to WAV files. Neither opens a device or a radio.

use std::io::Write;

use crate::ale::AleReader;
use crate::ax100::Ax100Reader;
use crate::clock::ClockReader;
use crate::fax::FaxReader;
use crate::ft::{FtOptions, FtReader, SlowOptions};
use crate::funcube::FuncubeReader;
use crate::hades::HadesReader;
use crate::hell::HellReader;
use crate::listen::Listener;
use crate::navtex::{self, NavtexReader};
use crate::pocsag::PocsagReader;
use crate::rsid::RsidReader;
use crate::sstv::SstvReader;
use crate::voice::VoiceReader;
use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, SampleRate};
use fathomdigital_modes::hell::{HellConfig, HellEncoder, HellKind};
use fathomdigital_modes::psk::{PskConfig, PskDecoder, PskEncoder};
use fathomdigital_modes::psk_find::{PskFinder, PskSignal};
use fathomdigital_modes::rsid;
use fathomdigital_modes::rtty::{RttyConfig, RttyDecoder, RttyEncoder};
use fathomdigital_modes::rtty_find::{Found, RttyFinder};
use fathomdigital_modes::sitor::SitorDecoder;
use fathomdigital_modes::tones::{
    TonesConfig, TonesDecoder, TonesEncoder, TonesFinder, TonesSignal,
};
use fathomdigital_modes::{open_decoder, psk_config, rtty_speed, tones_config};

pub const USAGE: &str = "\
usage: fathomdigital decode FILE.wav [--find [rtty|psk|tones] | MODE OPTIONS]
       fathomdigital encode FILE.wav TEXT [MODE OPTIONS]
";

/// The options every command that takes a mode shares.
pub(crate) const MODE_USAGE: &str =
    "mode options: [--mode rtty-45] [--shift 170] [--center 2210] [--reverse]
              --mode psk31|qpsk31|... [--center 1000] [--reverse]
              --mode dominoex-11|thor-16|mfsk16|olivia-8-250|contestia-8-250|mt63-1000-long|... [--center 1500] [--reverse]
              --mode hell|hell-smt|hell-cmt [--center 1000]
              --mode ft8|ft4 [--depth fast|normal|deep] [--up-to 9000], and [--center 1525] for encode
              --mode wspr, and [--center 1500] for encode
              --mode jt65-a|jt9-a|jt4-a|... (to jt65-c, jt9-h and jt4-g), and [--center 1500] for encode
              --mode sitor-b [--center 1700] [--reverse], to receive only
              --mode navtex [--center 1700] [--reverse] [--messages FOLDER], to receive only
              --mode pocsag [--as numeric|text], to receive only
              --mode ale-2g, for calls between ALE stations, to receive only
              --mode rsid, for what modes the RSIDs in the audio name, to receive only
              --mode funcube, for the telemetry of FUNcube satellites, to receive only
              --mode ax100, for the frames of satellites with an AX.100 radio, to receive only
              --mode hades [--pictures FOLDER], for the telemetry of AMSAT-EA's satellites, to receive only
              --mode sstv [--pictures FOLDER], to receive only
              --mode wefax [--charts FOLDER] [--start 120/576], to receive only
              --mode wwv, for the time signals of WWV and WWVH
              --mode freedv [--speech FOLDER], for digital voice, to receive only\n";

/// Rate of a file `encode` writes.
const ENCODE_RATE: SampleRate = SampleRate::HZ_8K;

/// A mode and where its signal is, from the options every command shares.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ModeOptions {
    Rtty(RttyConfig),
    Psk(PskConfig),
    Tones(TonesConfig),
    /// Its letters are read by eye.
    Hell(HellConfig),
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
        let options = if let Some(speed) = rtty_speed(mode) {
            let mut config = RttyConfig::new(speed);
            config.shift_hz = shift.unwrap_or(config.shift_hz);
            config.centre_hz = center.unwrap_or(config.centre_hz);
            config.reverse = reverse;
            Self::Rtty(config)
        } else if let Some(mut config) = psk_config(mode) {
            if shift.is_some() {
                return Err(format!("{mode} has no --shift"));
            }
            config.centre_hz = center.unwrap_or(config.centre_hz);
            config.reverse = reverse;
            Self::Psk(config)
        } else if let Some(mut config) = tones_config(mode) {
            if shift.is_some() {
                return Err(format!("{mode} has no --shift"));
            }
            config.centre_hz = center.unwrap_or(config.centre_hz);
            config.reverse = reverse;
            Self::Tones(config)
        } else if let Some(kind) = HellKind::named(mode) {
            if shift.is_some() || reverse {
                return Err(format!("{mode} has no --shift or --reverse"));
            }
            let mut config = HellConfig::of(kind);
            config.centre_hz = center.unwrap_or(config.centre_hz);
            Self::Hell(config)
        } else {
            return Err(match open_decoder(mode) {
                Err(why) => why.to_string(),
                Ok(_) => format!("{mode} cannot be used here"),
            });
        };
        Ok((options, rest))
    }

    fn reader(&self) -> Reader {
        Reader::One(match self {
            Self::Rtty(config) => Box::new(RttyDecoder::new(*config)),
            Self::Psk(config) => Box::new(PskDecoder::new(*config)),
            Self::Tones(config) => Box::new(TonesDecoder::new(*config)),
            Self::Hell(config) => return Reader::Hell(HellReader::new(*config)),
        })
    }

    /// `text`, after the identifier of the mode when it is to be `announced`.
    pub(crate) fn message(
        &self,
        text: &str,
        announced: bool,
        rate: SampleRate,
    ) -> Result<Vec<f32>, String> {
        let text = self.encode(text, rate)?;
        if !announced {
            return Ok(text);
        }
        let (id, centre_hz, reverse) = match self {
            Self::Rtty(c) => (c.speed.id(), c.centre_hz, c.reverse),
            Self::Psk(c) => (c.id(), c.centre_hz, c.reverse),
            Self::Tones(c) => (c.mode.id, c.centre_hz, c.reverse),
            Self::Hell(c) => (c.kind.id(), c.centre_hz, false),
        };
        let mut pcm = rsid::before(id, centre_hz, reverse, rate)
            .ok_or_else(|| format!("{id} has no RSID"))?;
        pcm.extend(text);
        Ok(pcm)
    }

    fn encode(&self, text: &str, rate: SampleRate) -> Result<Vec<f32>, String> {
        let mut encoder: Box<dyn ModeEncoder> = match self {
            Self::Rtty(config) => Box::new(RttyEncoder::new(*config)),
            Self::Psk(config) => Box::new(PskEncoder::new(*config)),
            Self::Tones(config) => Box::new(TonesEncoder::new(*config)),
            Self::Hell(config) => Box::new(HellEncoder::new(*config)),
        };
        let mut pcm = Vec::new();
        encoder
            .encode(text, rate, &mut pcm)
            .map_err(|e| e.to_string())?;
        Ok(pcm)
    }
}

/// What `decode` and `listen` read with: one signal at a chosen place, or
/// every signal of one family in the audio.
pub(crate) enum Reader {
    One(Box<dyn ModeDecoder>),
    Find(Finder, Signals),
    /// The messages of whole periods.
    Ft(FtReader),
    Navtex(Box<NavtexReader>),
    Pocsag(PocsagReader),
    Ale(Box<AleReader>),
    Rsid(Box<RsidReader>),
    Funcube(Box<FuncubeReader>),
    Ax100(Box<Ax100Reader>),
    Hades(Box<HadesReader>),
    Sstv(Box<SstvReader>),
    Clock(Box<ClockReader>),
    Fax(Box<FaxReader>),
    Voice(Box<VoiceReader>),
    Hell(HellReader),
}

/// What `--find` looks for.
pub(crate) enum Finder {
    Rtty(Box<RttyFinder>),
    Psk(Box<PskFinder>),
    Tones(Box<TonesFinder>),
}

impl Finder {
    fn push(&mut self, samples: &[f32], rate: SampleRate) -> Result<Vec<Found<String>>, String> {
        let why = |e: ModeError| e.to_string();
        match self {
            Self::Rtty(finder) => {
                let mut found = Vec::new();
                finder.push(samples, rate, &mut found).map_err(why)?;
                Ok(described(found, rtty_signal))
            }
            Self::Psk(finder) => {
                let mut found = Vec::new();
                finder.push(samples, rate, &mut found).map_err(why)?;
                Ok(described(found, psk_signal))
            }
            Self::Tones(finder) => {
                let mut found = Vec::new();
                finder.push(samples, rate, &mut found).map_err(why)?;
                Ok(described(found, tones_signal))
            }
        }
    }

    fn reset(&mut self) -> Vec<Found<String>> {
        match self {
            Self::Rtty(finder) => {
                let mut found = Vec::new();
                finder.reset(&mut found);
                described(found, rtty_signal)
            }
            Self::Psk(finder) => {
                let mut found = Vec::new();
                finder.reset(&mut found);
                described(found, psk_signal)
            }
            Self::Tones(finder) => {
                let mut found = Vec::new();
                finder.reset(&mut found);
                described(found, tones_signal)
            }
        }
    }

    fn finish(&mut self) -> Result<Vec<Found<String>>, String> {
        let why = |e: ModeError| e.to_string();
        match self {
            Self::Rtty(finder) => {
                let mut found = Vec::new();
                finder.finish(&mut found).map_err(why)?;
                Ok(described(found, rtty_signal))
            }
            Self::Psk(finder) => {
                let mut found = Vec::new();
                finder.finish(&mut found).map_err(why)?;
                Ok(described(found, psk_signal))
            }
            Self::Tones(_) => Ok(Vec::new()),
        }
    }
}

/// The same news, with each signal's settings as text.
fn described<C>(found: Vec<Found<C>>, signal: impl Fn(&C) -> String) -> Vec<Found<String>> {
    let text = |item| match item {
        Found::Signal { id, config } => Found::Signal {
            id,
            config: signal(&config),
        },
        Found::Text { id, text } => Found::Text { id, text },
        Found::Lost { id } => Found::Lost { id },
    };
    found.into_iter().map(text).collect()
}

fn rtty_signal(config: &RttyConfig) -> String {
    let (mark, space) = config.tones();
    format!(
        "{}, {:.0} Hz shift, mark {mark:.0} Hz, space {space:.0} Hz{}",
        config.speed.id(),
        config.shift_hz,
        if config.reverse { ", reversed" } else { "" },
    )
}

fn tones_signal(signal: &TonesSignal) -> String {
    format!("{}, {:.0} Hz", signal.mode.id, signal.centre_hz)
}

fn psk_signal(signal: &PskSignal) -> String {
    let config = &signal.config;
    format!(
        "{}psk{:.0}, {:.0} Hz, {:.0} dB{}",
        if config.quadrature { "q" } else { "" },
        config.speed.baud().round(),
        config.centre_hz,
        signal.snr_db,
        if config.reverse { ", reversed" } else { "" },
    )
}

impl Reader {
    /// Take `--find` or the mode options out of `args`. `live` audio is timed
    /// by the clock and a file from its start.
    pub(crate) fn take(args: &[String], live: bool) -> Result<(Self, Vec<String>), String> {
        if let Some((options, rest)) = FtOptions::take(args)? {
            return Ok((Self::Ft(FtReader::new(options, live)), rest));
        }
        if let Some((slow, rest)) = SlowOptions::take(args)? {
            return Ok((Self::Ft(FtReader::slow(slow, live)), rest));
        }
        if let Some((options, rest)) = navtex::Options::take(args)? {
            let reader = if options.navtex {
                Self::Navtex(Box::new(NavtexReader::new(options, live)))
            } else {
                Self::One(Box::new(SitorDecoder::new(options.config)))
            };
            return Ok((reader, rest));
        }
        if let Some((reader, rest)) = PocsagReader::take(args, live)? {
            return Ok((Self::Pocsag(reader), rest));
        }
        if let Some((reader, rest)) = AleReader::take(args, live)? {
            return Ok((Self::Ale(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = RsidReader::take(args, live)? {
            return Ok((Self::Rsid(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = Ax100Reader::take(args, live)? {
            return Ok((Self::Ax100(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = HadesReader::take(args, live)? {
            return Ok((Self::Hades(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = FuncubeReader::take(args, live)? {
            return Ok((Self::Funcube(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = SstvReader::take(args, live)? {
            return Ok((Self::Sstv(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = ClockReader::take(args, live)? {
            return Ok((Self::Clock(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = FaxReader::take(args, live)? {
            return Ok((Self::Fax(Box::new(reader)), rest));
        }
        if let Some((reader, rest)) = VoiceReader::take(args, live)? {
            return Ok((Self::Voice(Box::new(reader)), rest));
        }
        let Some(at) = args.iter().position(|arg| arg == "--find") else {
            let (mode, rest) = ModeOptions::take(args)?;
            return Ok((mode.reader(), rest));
        };
        // The code of THOR and MFSK does not show that a signal is upside down.
        let tones = args.get(at + 1).is_some_and(|family| family == "tones");
        let reverse = tones && args.iter().any(|arg| arg == "--reverse");
        for arg in args.iter().filter(|arg| !(tones && *arg == "--reverse")) {
            if ["--mode", "--shift", "--center", "--reverse"].contains(&arg.as_str()) {
                return Err(format!("--find works out {arg} by itself"));
            }
        }
        let mut rest = args.to_vec();
        rest.remove(at);
        let (finder, named) = match rest.get(at).map(String::as_str) {
            Some("psk") => (Finder::Psk(Box::default()), true),
            Some("rtty") => (Finder::Rtty(Box::default()), true),
            Some("tones") => (Finder::Tones(Box::new(TonesFinder::new(reverse))), true),
            _ => (Finder::Rtty(Box::default()), false),
        };
        if named {
            rest.remove(at);
        }
        rest.retain(|arg| !(tones && arg == "--reverse"));
        Ok((Self::Find(finder, Signals::default()), rest))
    }
}

impl Listener for Reader {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        match self {
            Self::One(decoder) => {
                let mut events = Vec::new();
                decoder
                    .push_samples(samples, rate, &mut events)
                    .map_err(|e| e.to_string())?;
                print(&events, out)
            }
            Self::Find(finder, signals) => signals.print(finder.push(samples, rate)?, out),
            Self::Ft(reader) => reader.push(samples, rate, out),
            Self::Navtex(reader) => reader.push(samples, rate, out),
            Self::Pocsag(reader) => reader.push(samples, rate, out),
            Self::Funcube(reader) => reader.push(samples, rate, out),
            Self::Ax100(reader) => reader.push(samples, rate, out),
            Self::Hades(reader) => reader.push(samples, rate, out),
            Self::Ale(reader) => reader.push(samples, rate, out),
            Self::Rsid(reader) => reader.push(samples, rate, out),
            Self::Sstv(reader) => reader.push(samples, rate, out),
            Self::Clock(reader) => reader.push(samples, rate, out),
            Self::Fax(reader) => reader.push(samples, rate, out),
            Self::Voice(reader) => reader.push(samples, rate, out),
            Self::Hell(reader) => reader.push(samples, rate, out),
        }
    }

    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String> {
        match self {
            Self::One(decoder) => {
                decoder.reset();
                Ok(())
            }
            Self::Find(finder, signals) => signals.print(finder.reset(), out),
            Self::Ft(reader) => reader.reset(out),
            Self::Navtex(reader) => reader.reset(out),
            Self::Pocsag(reader) => reader.reset(out),
            Self::Funcube(reader) => reader.reset(out),
            Self::Ax100(reader) => reader.reset(out),
            Self::Hades(reader) => reader.reset(out),
            Self::Ale(reader) => reader.reset(out),
            Self::Rsid(reader) => reader.reset(out),
            Self::Sstv(reader) => reader.reset(out),
            Self::Clock(reader) => reader.reset(out),
            Self::Fax(reader) => reader.reset(out),
            Self::Voice(reader) => reader.reset(out),
            Self::Hell(reader) => reader.reset(out),
        }
    }

    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String> {
        match self {
            Self::One(_) => writeln!(out).map_err(io_err),
            Self::Find(finder, signals) => {
                signals.print(finder.finish()?, out)?;
                signals.flush(out)
            }
            Self::Ft(reader) => reader.finish(out),
            Self::Navtex(reader) => reader.finish(out),
            Self::Pocsag(reader) => reader.finish(out),
            Self::Funcube(reader) => reader.finish(out),
            Self::Ax100(reader) => reader.finish(out),
            Self::Hades(reader) => reader.finish(out),
            Self::Ale(reader) => reader.finish(out),
            Self::Rsid(reader) => reader.finish(out),
            Self::Sstv(reader) => reader.finish(out),
            Self::Clock(reader) => reader.finish(out),
            Self::Fax(reader) => reader.finish(out),
            Self::Voice(reader) => reader.finish(out),
            Self::Hell(reader) => reader.finish(out),
        }
    }
}

/// Lines of text of the signals being followed. Several print at once, so a
/// signal's text is held until its line is complete.
#[derive(Default)]
pub(crate) struct Signals(Vec<(u32, String)>);

/// A line this long is printed at the next space, or anyway a little later.
const LINE: usize = 60;
const LONGEST_LINE: usize = 72;

impl Signals {
    fn print(&mut self, found: Vec<Found<String>>, out: &mut dyn Write) -> Result<(), String> {
        for item in found {
            match item {
                Found::Signal { id, config } => {
                    writeln!(out, "{id}\tfound\t{config}").map_err(io_err)?;
                    self.0.push((id, String::new()));
                }
                Found::Text { id, text } => {
                    let Some((_, line)) = self.0.iter_mut().find(|held| held.0 == id) else {
                        continue;
                    };
                    for ch in text.chars() {
                        let full = line.len() >= LONGEST_LINE || line.len() >= LINE && ch == ' ';
                        if full || matches!(ch, '\r' | '\n') {
                            print_line(id, line, out)?;
                        }
                        if !ch.is_control() {
                            line.push(ch);
                        }
                    }
                }
                Found::Lost { id } => {
                    if let Some(at) = self.0.iter().position(|held| held.0 == id) {
                        let (_, mut line) = self.0.remove(at);
                        print_line(id, &mut line, out)?;
                        writeln!(out, "{id}\tlost").map_err(io_err)?;
                    }
                }
            }
        }
        out.flush().map_err(io_err)
    }

    fn flush(&mut self, out: &mut dyn Write) -> Result<(), String> {
        for (id, line) in &mut self.0 {
            print_line(*id, line, out)?;
        }
        out.flush().map_err(io_err)
    }
}

/// Print a line that has text in it, and empty it. A call to anyone is marked.
fn print_line(id: u32, line: &mut String, out: &mut dyn Write) -> Result<(), String> {
    let text = std::mem::take(line);
    match text.trim() {
        "" => Ok(()),
        text => {
            let calling = text
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|word| word.eq_ignore_ascii_case("cq"));
            let kind = if calling { "cq" } else { "text" };
            writeln!(out, "{id}\t{kind}\t{text}").map_err(io_err)
        }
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
fn print(events: &[DecodeEvent], out: &mut dyn Write) -> Result<(), String> {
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
    let (mut reader, rest) = Reader::take(args, false)?;
    let [file] = rest.as_slice() else {
        return Err(usage());
    };
    let (rate, pcm) = read_wav(file)?;
    reader.push(&pcm, rate, out)?;
    reader.finish(out)
}

/// Take `--rsid` out of `args`: name the mode before the message.
pub(crate) fn take_rsid(args: &[String]) -> (bool, Vec<String>) {
    let mut rest = args.to_vec();
    rest.retain(|arg| arg != "--rsid");
    (rest.len() < args.len(), rest)
}

/// `encode FILE.wav TEXT`. An existing file is left alone.
pub fn encode(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (pcm, file) = match (FtOptions::take(args)?, SlowOptions::take(args)?) {
        (Some((mode, rest)), _) => {
            let [file, text] = rest.as_slice() else {
                return Err(usage());
            };
            (mode.encode(text, ENCODE_RATE)?, file.clone())
        }
        (_, Some((mode, rest))) => {
            let [file, text] = rest.as_slice() else {
                return Err(usage());
            };
            (mode.encode(text, ENCODE_RATE)?, file.clone())
        }
        _ => {
            let (announced, args) = take_rsid(args);
            let (mode, rest) = ModeOptions::take(&args)?;
            let [file, text] = rest.as_slice() else {
                return Err(usage());
            };
            (mode.message(text, announced, ENCODE_RATE)?, file.clone())
        }
    };
    let target = std::fs::File::create_new(&file).map_err(|e| format!("{file}: {e}"))?;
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
pub(crate) fn read_wav(file: &str) -> Result<(SampleRate, Vec<f32>), String> {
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
