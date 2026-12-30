//! Where I/Q comes from: a recording, or a receiver named `live:NAME`.
//!
//! `live:test` makes signals on this computer, to try everything without a
//! receiver, `live:sound` reads I/Q from a sound input, `live:rtl` an
//! RTL-SDR through its `rtl_tcp`, and `live:soapy` any receiver that SoapySDR
//! has a driver for, in a build with the feature `soapy`.

use std::fs::File;
use std::io::{BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr};

use fathomsdr_core::{
    format_utc, Block, BlockReader, Control, Live, LiveSource, Recording, RecordingWriter,
    TestSource, Tuning,
};

use crate::dial::Dial;
use crate::rtl::{self, Direct, RtlSetup, RtlSource};
use crate::sound::{Center, SoundSource};
use crate::{number, open_recording, split_flags, tell, write_new, Flag, USAGE};

/// Options of a receiver, which each take a value.
pub const OPTIONS: [&str; 11] = [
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
];

/// Those that only some receivers have.
const SPECIAL: [(&str, &[&str]); 4] = [
    ("--ppm", &["rtl", "soapy"]),
    ("--direct", &["rtl"]),
    ("--bias-tee", &["rtl"]),
    ("--antenna", &["soapy"]),
];

/// Fastest and slowest a receiver may run.
const RATES: std::ops::RangeInclusive<f64> = 8_000.0..=20_000_000.0;

/// Where to put the centre to hear a passband `width_hz` wide around
/// `dial_hz`. Many receivers make a signal of their own at the centre, so it
/// goes a quarter of the rate above, when there is room for that.
pub fn beside(dial_hz: f64, width_hz: f64, rate: f64) -> f64 {
    let off = rate / 4.0;
    if width_hz < off && off + width_hz < 0.45 * rate {
        dial_hz + off
    } else {
        dial_hz
    }
}

/// An overload that goes on is told again after this many seconds.
const OVERLOAD_AGAIN_S: f64 = 10.0;

pub struct Setup {
    /// None takes it from the dial of the station's radio.
    center_hz: Option<f64>,
    /// From that dial up to the centre.
    offset_hz: Option<f64>,
    station: Option<SocketAddr>,
    sample_rate: f64,
    gain_db: Option<f64>,
    /// Q comes first.
    swapped: bool,
    ppm: Option<i32>,
    direct: Option<Direct>,
    bias_tee: bool,
    antenna: Option<String>,
}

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
    },
}

type Blocks = Box<dyn Iterator<Item = Result<Block, String>>>;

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
        usual_hz: Option<&dyn Fn(f64) -> Result<f64, String>>,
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
        let setup = Setup {
            center_hz: match last("--center") {
                Some(Some("dial")) => None,
                None if kind != "sound" && usual_hz.is_some() => {
                    let rate = need("--rate-in")?;
                    usual_hz.map(|usual| usual(rate)).transpose()?
                }
                _ => Some(need("--center")?),
            },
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
            sample_rate: need("--rate-in")?,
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
        };
        if setup.center_hz.is_some_and(|hz| hz < 0.0) {
            return Err("--center must not be negative".into());
        }
        if setup.center_hz.is_some() && (setup.offset_hz.is_some() || setup.station.is_some()) {
            return Err("--offset and --dial-of go with --center dial".into());
        }
        if !RATES.contains(&setup.sample_rate) || setup.sample_rate.fract() != 0.0 {
            return Err("--rate-in must be a whole number from 8000 to 20000000".into());
        }
        for (flag, kinds) in SPECIAL {
            if own.iter().any(|(f, _)| *f == flag) && !kinds.contains(&kind) {
                return Err(format!("{flag} is for live:{}", kinds.join(" and live:")));
            }
        }
        let seconds = get("--seconds")?;
        if seconds.is_some_and(|s| s <= 0.0) {
            return Err("--seconds must be more than 0".into());
        }
        Ok(Self::Live {
            name: name.into(),
            source: receiver(name, &setup)?,
            seconds,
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
        self.start(label, false).0
    }

    /// Start a receiver that this program will move, so that a move is
    /// nothing to tell. A recording has no control.
    pub fn moving_blocks(self) -> (Blocks, Option<Control>) {
        self.start("", true)
    }

    fn start(self, label: &str, moves: bool) -> (Blocks, Option<Control>) {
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
            } => {
                let end = seconds.map(|s| (s * source.sample_rate()).ceil() as u64);
                let mut tuned = (Some(source.center_hz()), source.gain_db());
                let label = label.to_owned();
                let mut overloaded = None;
                let live = Live::start(source);
                let control = live.control();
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
                            tuned = (b.center_hz, b.gain_db);
                        }
                    });
                (Box::new(blocks), Some(control))
            }
        }
    }
}

fn receiver(name: &str, setup: &Setup) -> Result<Box<dyn LiveSource>, String> {
    if let Some(rest) = name.strip_prefix("sound") {
        let device = match rest.strip_prefix('=') {
            Some(device) if !device.is_empty() => Some(device),
            None if rest.is_empty() => None,
            _ => return Err("write live:sound or live:sound=NAME".into()),
        };
        let center = match setup.center_hz {
            Some(hz) => Center::At(hz),
            None => {
                let usual = SocketAddr::from((Ipv4Addr::LOCALHOST, fathom_ipc::DEFAULT_PORT));
                let dial = Dial::follow(setup.station.unwrap_or(usual))?;
                Center::Above(dial, setup.offset_hz.unwrap_or(0.0))
            }
        };
        let mut source = SoundSource::open(device, center, setup.sample_rate, setup.swapped)?;
        if setup.gain_db.is_some() {
            source.set_gain(setup.gain_db)?;
        }
        return Ok(Box::new(source));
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
            "there is no receiver {name}. There are live:test, live:sound, live:rtl and live:soapy"
        ));
    }
    if setup.swapped {
        return Err("--order is for live:sound".into());
    }
    let center_hz = setup.center_hz.ok_or("--center dial is for live:sound")?;
    if let Some(wanted) = soapy {
        return through_soapy(wanted, center_hz, setup);
    }
    if let Some(addr) = rtl {
        let source = RtlSource::open(
            addr,
            &RtlSetup {
                center_hz,
                sample_rate: setup.sample_rate,
                gain_db: setup.gain_db,
                ppm: setup.ppm,
                direct: setup.direct,
                bias_tee: setup.bias_tee,
            },
        )?;
        let gain = gain_words(source.gain_db());
        eprintln!("RTL-SDR at {addr} | {} tuner | {gain}", source.tuner());
        if setup.bias_tee {
            eprintln!("there is a voltage on the antenna socket until this ends");
        }
        return Ok(Box::new(source));
    }
    let mut source = TestSource::new(center_hz, setup.sample_rate);
    source.set_gain(setup.gain_db)?;
    Ok(Box::new(source))
}

#[cfg(feature = "soapy")]
fn through_soapy(
    wanted: &str,
    center_hz: f64,
    setup: &Setup,
) -> Result<Box<dyn LiveSource>, String> {
    let source = crate::soapy::SoapySource::open(
        wanted,
        &crate::soapy::SoapySetup {
            center_hz,
            sample_rate: setup.sample_rate,
            gain_db: setup.gain_db,
            ppm: setup.ppm,
            antenna: setup.antenna.clone(),
        },
    )?;
    eprintln!("{} | {}", source.name(), gain_words(source.gain_db()));
    Ok(Box::new(source))
}

#[cfg(not(feature = "soapy"))]
fn through_soapy(_: &str, _: f64, setup: &Setup) -> Result<Box<dyn LiveSource>, String> {
    // Read here too, so that both builds take the same options.
    let _ = &setup.antenna;
    Err("this build has no SoapySDR. Build it with --features soapy".into())
}

fn gain_words(gain_db: Option<f64>) -> String {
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
    let (datatype, rate) = (source.datatype(), source.sample_rate());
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
