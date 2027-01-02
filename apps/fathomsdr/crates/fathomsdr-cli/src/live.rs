//! Where I/Q comes from: a recording, or a receiver named `live:NAME`.
//!
//! `live:test` makes signals on this computer, to try everything without a
//! receiver, `live:sound` reads I/Q from a sound input, `live:rtl` an
//! RTL-SDR through its `rtl_tcp`, `live:kiwi` a KiwiSDR over the network, and
//! `live:soapy` any receiver that SoapySDR has a driver for, in a build with
//! the feature `soapy`.

use std::fs::File;
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::mpsc::{channel, Receiver};

use fathomsdr_core::{
    format_utc, Block, BlockReader, Control, Converter, Datatype, Live, LiveSource, Recording,
    RecordingWriter, TestSource, Tuning,
};

use crate::control::{self, Takes, Turn};
use crate::dial::Dial;
use crate::last::{self, Last};
use crate::rtl::{self, Direct, RtlSetup, RtlSource};
use crate::sound::{Center, SoundSource};
use crate::{number, open_recording, split_flags, tell, write_new, Flag, USAGE};
use fathom_receivers::kiwi::{KiwiSource, Visitor};

/// Options of a receiver, which each take a value.
pub const OPTIONS: [&str; 13] = [
    "--center",
    "--rate-in",
    "--gain",
    "--seconds",
    "--order",
    "--offset",
    "--dial-of",
    "--ppm",
    "--direct",
    "--bias-tee",
    "--antenna",
    "--converter",
    "--control",
];

/// Those that only some receivers have.
const SPECIAL: [(&str, &[&str]); 5] = [
    ("--ppm", &["rtl", "soapy"]),
    ("--direct", &["rtl"]),
    ("--bias-tee", &["rtl", "soapy"]),
    ("--antenna", &["soapy"]),
    ("--converter", &["rtl", "soapy", "kiwi"]),
];

/// Fastest and slowest a receiver may run.
const RATES: std::ops::RangeInclusive<f64> = 8_000.0..=20_000_000.0;

/// An overload that goes on is told again after this many seconds.
const OVERLOAD_AGAIN_S: f64 = 10.0;

/// Where a command puts the centre at a rate when the operator does not say.
type Usual<'a> = &'a dyn Fn(f64) -> Result<f64, String>;

/// Where the centre comes from.
#[derive(Clone, Copy)]
enum Middle<'a> {
    At(f64),
    Usual(Usual<'a>),
    /// The dial of the station's radio.
    Dial,
    /// Where the receiver was last used.
    Last,
}

pub struct Setup<'a> {
    middle: Middle<'a>,
    /// From that dial up to the centre.
    offset_hz: Option<f64>,
    station: Option<SocketAddr>,
    /// None for a receiver that has one rate and tells it.
    sample_rate: Option<f64>,
    gain_db: Option<f64>,
    /// Q comes first.
    swapped: bool,
    ppm: Option<i32>,
    direct: Option<Direct>,
    bias_tee: bool,
    antenna: Option<String>,
    /// How far a converter before the receiver moves signals up.
    converter_hz: Option<f64>,
}

impl Setup<'_> {
    fn rate(&self) -> Result<f64, String> {
        self.sample_rate
            .ok_or("a live receiver needs --rate-in".into())
    }

    /// The centre on the air, for the receiver of this name after `live:`,
    /// which runs at `rate`.
    fn center_hz(&self, receiver: &str, rate: f64) -> Result<f64, String> {
        match self.middle {
            Middle::At(hz) => Ok(hz),
            Middle::Usual(at) => at(rate),
            Middle::Dial => Err("--center dial is for live:sound".into()),
            Middle::Last => last::read(receiver)
                .map(|last| last.center_hz)
                .ok_or("this receiver was not used before, so say where with --center HZ".into()),
        }
    }

    /// And what the receiver itself is tuned to for that.
    fn tuned_hz(&self, center_hz: f64) -> Result<f64, String> {
        let tuned = center_hz + self.converter_hz.unwrap_or(0.0);
        if tuned < 0.0 {
            return Err(format!(
                "with this --converter the receiver would be at {tuned} Hz"
            ));
        }
        Ok(tuned)
    }

    fn converted(&self, source: Box<dyn LiveSource>) -> Box<dyn LiveSource> {
        match self.converter_hz {
            Some(shift) => Box::new(Converter::new(source, shift)),
            None => source,
        }
    }
}

/// A receiver that is open, and the name under which it is remembered.
type Opened = (Box<dyn LiveSource>, Option<String>);

pub enum Input {
    Recording {
        recording: Recording,
        path: String,
        file: File,
    },
    Live {
        name: String,
        source: Box<dyn LiveSource>,
        seconds: Option<f64>,
        remembered: Option<String>,
        /// Changes come on standard input.
        asks: bool,
    },
}

type Blocks = Box<dyn Iterator<Item = Result<Block, String>> + Send>;

impl Input {
    /// Open `from`, a recording's metadata or `live:NAME`, and take the
    /// receiver's options out of `flags`.
    pub fn open(
        from: &str,
        data: Option<&String>,
        flags: &mut Vec<Flag<'_>>,
    ) -> Result<Self, String> {
        Self::open_for(from, data, flags, None)
    }

    /// As [`open`](Self::open), with where to put the centre of a receiver at
    /// a rate when the operator does not say. A sound input is tuned
    /// elsewhere, so there it still has to be said.
    pub fn open_for(
        from: &str,
        data: Option<&String>,
        flags: &mut Vec<Flag<'_>>,
        usual_hz: Option<Usual<'_>>,
    ) -> Result<Self, String> {
        let own: Vec<Flag<'_>> = flags
            .extract_if(.., |(flag, _)| OPTIONS.contains(flag))
            .collect();
        let Some(name) = from.strip_prefix("live:") else {
            if let Some((flag, _)) = own.first() {
                return Err(format!("{flag} is for a live receiver"));
            }
            let (recording, path) = open_recording(from, data)?;
            let file = File::open(&path).map_err(|err| format!("{path}: {err}"))?;
            return Ok(Self::Recording {
                recording,
                path,
                file,
            });
        };
        if data.is_some() {
            return Err("a live receiver has no data file".into());
        }
        let last = |name: &str| {
            let found = own.iter().rev().find(|(flag, _)| *flag == name);
            found.map(|(_, value)| *value)
        };
        let get = |name: &str| last(name).map(|value| number(name, value)).transpose();
        let need = |name: &str| get(name)?.ok_or_else(|| format!("a live receiver needs {name}"));
        let kind = name.split('=').next().unwrap_or_default();
        let middle = match (last("--center"), usual_hz) {
            (Some(Some("dial")), _) => Middle::Dial,
            (Some(Some("last")), _) if ["rtl", "soapy", "kiwi"].contains(&kind) => Middle::Last,
            (None, Some(usual)) if kind != "sound" => Middle::Usual(usual),
            _ => Middle::At(need("--center")?),
        };
        let sample_rate = if kind == "kiwi" {
            None
        } else {
            Some(need("--rate-in")?)
        };
        if sample_rate.is_none() && last("--rate-in").is_some() {
            return Err("a KiwiSDR has a rate of its own, so leave --rate-in out".into());
        }
        let setup = Setup {
            middle,
            offset_hz: get("--offset")?,
            station: match last("--dial-of") {
                None => None,
                Some(value) => Some(
                    value
                        .and_then(|v| v.parse::<SocketAddr>().ok())
                        .filter(|addr| addr.ip().is_loopback())
                        .ok_or("--dial-of takes a loopback address such as 127.0.0.1:7311")?,
                ),
            },
            sample_rate,
            gain_db: get("--gain")?,
            swapped: match last("--order") {
                None | Some(Some("iq")) => false,
                Some(Some("qi")) => true,
                _ => return Err("--order is iq or qi".into()),
            },
            ppm: get("--ppm")?
                .map(|ppm| {
                    let fits = ppm.fract() == 0.0 && ppm.abs() <= 1_000.0;
                    fits.then_some(ppm as i32)
                        .ok_or("--ppm must be a whole number from -1000 to 1000")
                })
                .transpose()?,
            direct: match last("--direct") {
                None => None,
                Some(Some("i")) => Some(Direct::I),
                Some(Some("q")) => Some(Direct::Q),
                _ => return Err("--direct is i or q".into()),
            },
            bias_tee: match last("--bias-tee") {
                None | Some(Some("off")) => false,
                Some(Some("on")) => true,
                _ => return Err("--bias-tee is on or off".into()),
            },
            antenna: last("--antenna").flatten().map(str::to_owned),
            converter_hz: get("--converter")?,
        };
        let asks = match last("--control") {
            None => false,
            Some(Some("stdin")) => true,
            _ => return Err("--control takes stdin".into()),
        };
        if matches!(setup.middle, Middle::At(hz) if hz < 0.0) {
            return Err("--center must not be negative".into());
        }
        if !matches!(setup.middle, Middle::Dial)
            && (setup.offset_hz.is_some() || setup.station.is_some())
        {
            return Err("--offset and --dial-of go with --center dial".into());
        }
        if sample_rate.is_some_and(|rate| !RATES.contains(&rate) || rate.fract() != 0.0) {
            return Err("--rate-in must be a whole number from 8000 to 20000000".into());
        }
        for (flag, kinds) in SPECIAL {
            if own.iter().any(|(f, _)| *f == flag) && !kinds.contains(&kind) {
                return Err(format!("{flag} is for live:{}", kinds.join(" and live:")));
            }
        }
        if setup.converter_hz.is_some() && setup.direct.is_some() {
            return Err("--direct goes around the tuner, which --converter needs".into());
        }
        let seconds = get("--seconds")?;
        if seconds.is_some_and(|s| s <= 0.0) {
            return Err("--seconds must be more than 0".into());
        }
        let (source, remembered) = receiver(name, &setup)?;
        Ok(Self::Live {
            name: name.into(),
            source,
            seconds,
            remembered,
            asks,
        })
    }

    pub fn is_live(&self) -> bool {
        matches!(self, Self::Live { .. })
    }

    /// What to name in a message.
    pub fn name(&self) -> &str {
        match self {
            Self::Recording { path, .. } => path,
            Self::Live { name, .. } => name,
        }
    }

    pub fn sample_rate(&self) -> f64 {
        match self {
            Self::Recording { recording, .. } => recording.sample_rate,
            Self::Live { source, .. } => source.sample_rate(),
        }
    }

    /// The centre at the start, if it is known.
    pub fn center_hz(&self) -> Option<f64> {
        match self {
            Self::Recording { recording, .. } => recording.segments[0].frequency_hz,
            Self::Live { source, .. } => Some(source.center_hz()),
        }
    }

    /// Whether a live receiver was told when to end.
    pub fn is_endless(&self) -> bool {
        matches!(self, Self::Live { seconds: None, .. })
    }

    /// Start. A receiver tells on standard error when samples are missing and
    /// when it is overloaded, with `label` first.
    pub fn blocks(self, label: &str) -> Blocks {
        self.start(label, false, Takes::Center).0
    }

    /// Start a receiver that this program will move, so that a move is
    /// nothing to tell. A recording has no control.
    pub fn moving_blocks(self) -> (Blocks, Option<Control>) {
        self.start("", true, Takes::Gain)
    }

    /// Start for the window, which tells what happens itself.
    pub fn shown_blocks(self) -> (Blocks, Option<Control>) {
        self.start("", false, Takes::Center)
    }

    /// How a live receiver gives its samples.
    pub fn datatype(&self) -> Datatype {
        match self {
            Self::Recording { recording, .. } => recording.datatype,
            Self::Live { source, .. } => source.native().into(),
        }
    }

    /// Start for one signal, whose dial can be turned while it is heard.
    pub fn turned_blocks(self) -> (Blocks, Option<Control>, Receiver<Turn>) {
        let (to, turns) = channel();
        let (blocks, control) = self.start("", false, Takes::Dial(to));
        (blocks, control, turns)
    }

    fn start(self, label: &str, moves: bool, takes: Takes) -> (Blocks, Option<Control>) {
        match self {
            Self::Recording {
                recording,
                path,
                file,
            } => {
                let blocks = BlockReader::new(recording, BufReader::new(file), 4096)
                    .map(move |block| block.map_err(|err| format!("{path}: {err}")));
                (Box::new(blocks), None)
            }
            Self::Live {
                name,
                source,
                seconds,
                remembered,
                asks,
            } => {
                let end = seconds.map(|s| (s * source.sample_rate()).ceil() as u64);
                let mut tuned = (Some(source.center_hz()), source.gain_db());
                let label = label.to_owned();
                let mut overloaded = None;
                // Where a search goes is nothing to come back to.
                let remembered = remembered.filter(|_| !moves);
                let keep = move |(center_hz, gain_db): (Option<f64>, Option<f64>), sample_rate| {
                    if let (Some(receiver), Some(center_hz)) = (&remembered, center_hz) {
                        let last = Last {
                            center_hz,
                            sample_rate,
                            gain_db,
                        };
                        last::keep(receiver, last);
                    }
                };
                keep(tuned, source.sample_rate());
                let live = Live::start(source);
                let control = live.control();
                if asks {
                    control::listen(control.clone(), takes);
                }
                let blocks = live
                    .map(move |block| block.map_err(|err| format!("{name}: {err}")))
                    .take_while(move |block| {
                        let Ok(block) = block else { return true };
                        end.is_none_or(|end| block.start_sample < end)
                    })
                    .inspect(move |block| {
                        if let Ok(b) = block {
                            let same = (b.center_hz, b.gain_db) == tuned;
                            if b.discontinuity && b.start_sample > 0 && (same || !moves) {
                                let utc = b.utc_ns.and_then(format_utc).unwrap_or_default();
                                let what = if same {
                                    "samples were lost before this"
                                } else {
                                    "the receiver was changed before this"
                                };
                                eprintln!("{label}{utc} | {what}");
                            }
                            let at = b.start_sample as f64 / b.sample_rate;
                            if b.clipped > 0
                                && overloaded.is_none_or(|told| at - told >= OVERLOAD_AGAIN_S)
                            {
                                overloaded = Some(at);
                                let utc = b.utc_ns.and_then(format_utc).unwrap_or_default();
                                eprintln!("{label}{utc} | the receiver is overloaded");
                            }
                            if !same {
                                tuned = (b.center_hz, b.gain_db);
                                keep(tuned, b.sample_rate);
                            }
                        }
                    });
                (Box::new(blocks), Some(control))
            }
        }
    }
}

fn receiver(name: &str, setup: &Setup<'_>) -> Result<Opened, String> {
    if let Some(rest) = name.strip_prefix("kiwi") {
        if rest.is_empty() || rest.starts_with('=') {
            return through_kiwi(rest.trim_start_matches('='), setup);
        }
    }
    if let Some(rest) = name.strip_prefix("sound") {
        let device = match rest.strip_prefix('=') {
            Some(device) if !device.is_empty() => Some(device),
            None if rest.is_empty() => None,
            _ => return Err("write live:sound or live:sound=NAME".into()),
        };
        let center = match setup.middle {
            Middle::At(hz) => Center::At(hz),
            _ => {
                let usual = SocketAddr::from((Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT));
                let dial = Dial::follow(setup.station.unwrap_or(usual))?;
                Center::Above(dial, setup.offset_hz.unwrap_or(0.0))
            }
        };
        let mut source = SoundSource::open(device, center, setup.rate()?, setup.swapped)?;
        if setup.gain_db.is_some() {
            source.set_gain(setup.gain_db)?;
        }
        return Ok((Box::new(source), None));
    }
    let rtl = match name.strip_prefix("rtl") {
        Some("") => Some(rtl::USUAL),
        Some(rest) => rest.strip_prefix('='),
        None => None,
    };
    let soapy = match name.strip_prefix("soapy") {
        Some("") => Some(""),
        Some(rest) => rest.strip_prefix('='),
        None => None,
    };
    if name != "test" && rtl.is_none() && soapy.is_none() {
        return Err(format!(
            "there is no receiver {name}. There are live:test, live:sound, live:rtl, \
             live:kiwi and live:soapy"
        ));
    }
    if setup.swapped {
        return Err("--order is for live:sound".into());
    }
    let rate = setup.rate()?;
    if let Some(wanted) = soapy {
        return through_soapy(wanted, setup);
    }
    if let Some(addr) = rtl {
        let remembered = format!("rtl={addr}");
        let center_hz = setup.tuned_hz(setup.center_hz(&remembered, rate)?)?;
        let source = RtlSource::open(
            addr,
            &RtlSetup {
                center_hz,
                sample_rate: rate,
                gain_db: setup.gain_db,
                ppm: setup.ppm,
                direct: setup.direct,
                bias_tee: setup.bias_tee,
            },
        )?;
        let gain = gain_words(source.gain_db());
        eprintln!("RTL-SDR at {addr} | {} tuner | {gain}", source.tuner());
        tell_supply(setup);
        return Ok((setup.converted(Box::new(source)), Some(remembered)));
    }
    let mut source = TestSource::new(setup.center_hz(name, rate)?, rate);
    source.set_gain(setup.gain_db)?;
    Ok((Box::new(source), None))
}

/// How a KiwiSDR sees this program.
const VISITOR: Visitor<'_> = Visitor {
    name: "FathomSDR",
    password_in: "FATHOMSDR_KIWI_PASSWORD",
};

fn kiwi_at(addr: &str) -> Result<&str, String> {
    match addr {
        "" => Err("say where the KiwiSDR is: live:kiwi=HOST or live:kiwi=HOST:PORT".into()),
        _ => Ok(addr),
    }
}

fn through_kiwi(addr: &str, setup: &Setup<'_>) -> Result<Opened, String> {
    let addr = kiwi_at(addr)?;
    if setup.swapped {
        return Err("--order is for live:sound".into());
    }
    let remembered = format!("kiwi={addr}");
    let mut source = KiwiSource::open(addr, &VISITOR)?;
    let center_hz = setup.center_hz(&remembered, source.sample_rate())?;
    source.start(setup.tuned_hz(center_hz)?, setup.gain_db)?;
    let [name, ..] = source.about();
    let gain = gain_words(source.gain_db());
    eprintln!("{name} | {} samples/s | {gain}", source.sample_rate());
    Ok((setup.converted(Box::new(source)), Some(remembered)))
}

fn tell_supply(setup: &Setup<'_>) {
    if setup.bias_tee {
        eprintln!("there is a voltage on the antenna socket until this ends");
    }
}

/// `fathomsdr inputs live:rtl`, `live:kiwi` or `live:soapy`: what one receiver is.
pub fn about(from: &str) -> Result<(), String> {
    let name = from.strip_prefix("live:").unwrap_or(from);
    let (kind, wanted) = name.split_once('=').unwrap_or((name, ""));
    let (lines, remembered) = match kind {
        "rtl" => {
            let addr = if wanted.is_empty() {
                rtl::USUAL
            } else {
                wanted
            };
            (rtl::about(addr)?, format!("rtl={addr}"))
        }
        "kiwi" => {
            let addr = kiwi_at(wanted)?;
            let mut lines = KiwiSource::open(addr, &VISITOR)?.about().to_vec();
            lines.push(format!("a password goes into {}", VISITOR.password_in));
            (lines, format!("kiwi={addr}"))
        }
        "soapy" => about_soapy(wanted)?,
        _ => return Err("inputs tells about live:rtl, live:kiwi or live:soapy".into()),
    };
    println!("{}", lines.join("\n"));
    match last::read(&remembered) {
        Some(last) => println!("last used at {last}"),
        None => println!("not used before"),
    }
    Ok(())
}

#[cfg(feature = "soapy")]
use fathom_receivers::soapy::{SoapyDevice, SoapySetup};

#[cfg(feature = "soapy")]
fn about_soapy(wanted: &str) -> Result<(Vec<String>, String), String> {
    let device = SoapyDevice::open(wanted)?;
    let about = device.about()?;
    let itself = if about.sets_gain_itself {
        ", or automatic"
    } else {
        ""
    };
    let supplies = if about.supplies { "has" } else { "no" };
    let lines = vec![
        about.model,
        format!("tunes {} Hz, says its driver", about.tunes),
        format!("takes --rate-in {}", about.rates),
        format!("gain {} dB{itself}", about.gain),
        format!("--antenna {}", about.antennas.join(", ")),
        format!("{supplies} --bias-tee"),
    ];
    Ok((lines, format!("soapy={}", device.name)))
}

#[cfg(feature = "soapy")]
fn through_soapy(wanted: &str, setup: &Setup<'_>) -> Result<Opened, String> {
    let device = SoapyDevice::open(wanted)?;
    let remembered = format!("soapy={}", device.name);
    let rate = setup.rate()?;
    let source = device.start(&SoapySetup {
        center_hz: setup.tuned_hz(setup.center_hz(&remembered, rate)?)?,
        sample_rate: rate,
        gain_db: setup.gain_db,
        ppm: setup.ppm.map(f64::from),
        antenna: setup.antenna.clone(),
        bias_tee: setup.bias_tee,
    })?;
    eprintln!("{} | {}", source.name(), gain_words(source.gain_db()));
    tell_supply(setup);
    Ok((setup.converted(Box::new(source)), Some(remembered)))
}

#[cfg(not(feature = "soapy"))]
const NO_SOAPY: &str = "this build has no SoapySDR. Build it with --features soapy";

#[cfg(not(feature = "soapy"))]
fn about_soapy(_: &str) -> Result<(Vec<String>, String), String> {
    Err(NO_SOAPY.into())
}

#[cfg(not(feature = "soapy"))]
fn through_soapy(_: &str, setup: &Setup<'_>) -> Result<Opened, String> {
    // Read here too, so that both builds take the same options.
    let _ = &setup.antenna;
    Err(NO_SOAPY.into())
}

pub fn gain_words(gain_db: Option<f64>) -> String {
    gain_db.map_or_else(|| "automatic gain".into(), |db| format!("gain {db:.1} dB"))
}

/// `fathomsdr record live:NAME OUT.sigmf-meta`.
///
/// The metadata is written again whenever an epoch starts, so a recording
/// that is cut off by a power failure can still be read.
pub fn record(from: &str, args: &[String]) -> Result<(), String> {
    let known = [&OPTIONS[..], &["--station"]].concat();
    let (positional, mut flags) = split_flags(args, &known, &[])?;
    let station = tell::station_option(&mut flags)?;
    let [out] = positional.as_slice() else {
        return Err(USAGE.into());
    };
    let base = out
        .strip_suffix(".sigmf-meta")
        .ok_or("the name of a recording must end in .sigmf-meta")?;
    let input = Input::open(from, None, &mut flags)?;
    let Input::Live { source, .. } = &input else {
        return Err("record takes a live receiver, such as live:test".into());
    };
    let (datatype, rate) = (Datatype::from(source.native()), source.sample_rate());
    let data_path = format!("{base}.sigmf-data");
    if std::path::Path::new(out.as_str()).exists() {
        return Err(format!("{out}: File exists"));
    }
    let data = File::create_new(&data_path).map_err(|err| format!("{data_path}: {err}"))?;
    let mut writer =
        RecordingWriter::new(datatype, rate, data).map_err(|err| format!("{out}: {err}"))?;
    println!("recording {rate} samples/s as {} to {out}", datatype.name());
    let (mut epoch, mut clipped, mut losses) = (None, 0, 0);
    let meta = |recording: &Recording| -> Result<(), String> {
        let text = recording.to_sigmf_meta().map_err(|err| err.to_string())?;
        // In one step, so that there is always a whole file.
        let partial = format!("{out}.partial");
        let _ = std::fs::remove_file(&partial);
        write_new(&partial, &text)?;
        std::fs::rename(&partial, out).map_err(|err| format!("{out}: {err}"))
    };
    let mut result = Ok(());
    for block in input.blocks("") {
        let block = match block {
            Ok(block) => block,
            Err(why) => {
                result = Err(why);
                break;
            }
        };
        let starts = epoch != Some(block.epoch);
        if starts {
            losses += usize::from(epoch.is_some());
            epoch = Some(block.epoch);
            let tuning = Tuning {
                frequency_hz: block.center_hz,
                utc_ns: block.utc_ns,
                gain_db: block.gain_db,
            };
            writer
                .begin_segment(tuning, block.discontinuity)
                .map_err(|err| err.to_string())?;
        }
        clipped += block.clipped;
        writer
            .write_iq(&block.samples)
            .map_err(|err| format!("{data_path}: {err}"))?;
        if starts {
            meta(&writer.recording())?;
        }
    }
    let written = writer.samples_written();
    let (mut data, recording) = writer.finish().map_err(|err| err.to_string())?;
    data.flush().map_err(|err| format!("{data_path}: {err}"))?;
    meta(&recording)?;
    println!(
        "recorded {:.2} s | {losses} gaps | {clipped} clipped samples",
        written as f64 / rate
    );
    let text = match &result {
        Ok(()) => format!("Recorded {:.0} s to {out}", written as f64 / rate),
        Err(why) => format!("The recording {out} ended early: {why}"),
    };
    let first = recording.segments.first();
    let hz = first.and_then(|s| s.frequency_hz).map(|hz| hz as u64);
    tell::recording(station, result.is_ok(), &text, hz);
    if written > 0 {
        keep(out, &recording, written as f64 / rate);
    }
    result
}

/// Put a recording on the list that the suite's apps share. The recording is
/// whole without it, so a list that cannot be written is only told.
fn keep(out: &str, recording: &Recording, seconds: f64) {
    let Some(library) = fathom_recordings::library_dir() else {
        return;
    };
    let mut entry =
        fathom_recordings::Recording::new(std::path::Path::new(out), fathom_recordings::Kind::Iq);
    entry.from = "FathomSDR".into();
    entry.seconds = seconds;
    let first = recording.segments.first();
    entry.start_ms = first
        .and_then(|s| s.utc_ns)
        .map_or(0, |ns| (ns / 1_000_000) as i64);
    entry.freq_hz = first.and_then(|s| s.frequency_hz).map(|hz| hz as u64);
    if let Err(err) = fathom_recordings::add(&library, &entry) {
        eprintln!("not on the shared list of recordings: {err}");
    }
}

/// `fathomsdr recordings`: what the suite's apps recorded on this computer.
pub fn recordings() -> Result<(), String> {
    let library = fathom_recordings::library_dir().ok_or("this computer has no data folder")?;
    let all = fathom_recordings::list(&library).map_err(|err| err.to_string())?;
    if all.is_empty() {
        println!("nothing is recorded yet");
    }
    for found in all {
        let r = found.recording;
        let hz = r.freq_hz.map_or("-".into(), |hz| format!("{hz} Hz"));
        println!(
            "{} | {hz} | {:.0} s | {}",
            r.from,
            r.seconds,
            r.file.display()
        );
    }
    Ok(())
}
