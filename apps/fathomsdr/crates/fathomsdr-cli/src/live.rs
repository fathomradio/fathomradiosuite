//! Where I/Q comes from: a recording, or a receiver named `live:NAME`.
//!
//! `live:test` makes signals on this computer, to try everything without a
//! receiver, and `live:sound` reads I/Q from a sound input.

use std::fs::File;
use std::io::{BufReader, Write};

use fathomsdr_core::{
    format_utc, Block, BlockReader, Live, LiveSource, Recording, RecordingWriter, TestSource,
    Tuning,
};

use crate::sound::SoundSource;
use crate::{number, open_recording, split_flags, write_new, Flag, USAGE};

/// Options of a receiver, which each take a value.
pub const OPTIONS: [&str; 5] = ["--center", "--rate-in", "--gain", "--seconds", "--order"];

/// Fastest and slowest a receiver may run.
const RATES: std::ops::RangeInclusive<f64> = 8_000.0..=20_000_000.0;

pub struct Setup {
    center_hz: f64,
    sample_rate: f64,
    gain_db: Option<f64>,
    /// Q comes first.
    swapped: bool,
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
        let get = |name: &str| {
            let found = own.iter().rev().find(|(flag, _)| *flag == name);
            found.map(|(flag, value)| number(flag, *value)).transpose()
        };
        let need = |name: &str| get(name)?.ok_or_else(|| format!("a live receiver needs {name}"));
        let setup = Setup {
            center_hz: need("--center")?,
            sample_rate: need("--rate-in")?,
            gain_db: get("--gain")?,
            swapped: match own.iter().rev().find(|(flag, _)| *flag == "--order") {
                None | Some((_, Some("iq"))) => false,
                Some((_, Some("qi"))) => true,
                _ => return Err("--order is iq or qi".into()),
            },
        };
        if setup.center_hz < 0.0 {
            return Err("--center must not be negative".into());
        }
        if !RATES.contains(&setup.sample_rate) || setup.sample_rate.fract() != 0.0 {
            return Err("--rate-in must be a whole number from 8000 to 20000000".into());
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

    /// Start. A receiver tells on standard error when samples are missing.
    pub fn blocks(self) -> Blocks {
        match self {
            Self::Recording {
                recording,
                path,
                file,
            } => Box::new(
                BlockReader::new(recording, BufReader::new(file), 4096)
                    .map(move |block| block.map_err(|err| format!("{path}: {err}"))),
            ),
            Self::Live {
                name,
                source,
                seconds,
            } => {
                let end = seconds.map(|s| (s * source.sample_rate()).ceil() as u64);
                let blocks = Live::start(source)
                    .map(move |block| block.map_err(|err| format!("{name}: {err}")))
                    .take_while(move |block| {
                        let Ok(block) = block else { return true };
                        end.is_none_or(|end| block.start_sample < end)
                    })
                    .inspect(|block| {
                        if let Ok(b) = block {
                            if b.discontinuity && b.start_sample > 0 {
                                let utc = b.utc_ns.and_then(format_utc).unwrap_or_default();
                                eprintln!("{utc} | samples were lost before this");
                            }
                        }
                    });
                Box::new(blocks)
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
        let mut source =
            SoundSource::open(device, setup.center_hz, setup.sample_rate, setup.swapped)?;
        if setup.gain_db.is_some() {
            source.set_gain(setup.gain_db)?;
        }
        return Ok(Box::new(source));
    }
    if name != "test" {
        return Err(format!(
            "there is no receiver {name}. This version has live:test and live:sound"
        ));
    }
    if setup.swapped {
        return Err("--order is for live:sound".into());
    }
    let mut source = TestSource::new(setup.center_hz, setup.sample_rate);
    source.set_gain(setup.gain_db)?;
    Ok(Box::new(source))
}

/// `fathomsdr record live:NAME OUT.sigmf-meta`.
///
/// The metadata is written again whenever an epoch starts, so a recording
/// that is cut off by a power failure can still be read.
pub fn record(from: &str, args: &[String]) -> Result<(), String> {
    let (positional, mut flags) = split_flags(args, &OPTIONS, &[])?;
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
    for block in input.blocks() {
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
    result
}
