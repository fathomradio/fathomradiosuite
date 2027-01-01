//! Turn an I/Q recording of another program into a SigMF one.

use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom};
use std::path::Path;

use fathomsdr_core::{format_utc, name_tells, parse_utc, RecordingWriter, Tuning, WaveIq};

use crate::{number, split_flags, write_new, USAGE};

/// Samples copied at a time.
const PART: usize = 65_536;

pub fn import(from: &str, args: &[String]) -> Result<(), String> {
    let (positional, flags) = split_flags(args, &["--center", "--start", "--order"], &[])?;
    let [out] = positional.as_slice() else {
        return Err(USAGE.into());
    };
    let stem = out
        .strip_suffix(".sigmf-meta")
        .ok_or_else(|| format!("{out} does not end in .sigmf-meta"))?;
    let last = |name: &str| flags.iter().rev().find(|(flag, _)| *flag == name);
    let told_center = last("--center")
        .map(|(flag, value)| number(flag, *value))
        .transpose()?;
    if told_center.is_some_and(|hz| hz < 0.0) {
        return Err("--center must not be negative".into());
    }
    let told_start = last("--start")
        .map(|(_, value)| {
            value
                .and_then(parse_utc)
                .ok_or("--start takes UTC such as 2027-01-01T12:00:00Z")
        })
        .transpose()?;
    let swapped = match last("--order").and_then(|(_, value)| *value) {
        None | Some("iq") => false,
        Some("qi") => true,
        _ => return Err("--order is iq or qi".into()),
    };

    let unread = |err: std::io::Error| format!("{from}: {err}");
    let mut file = File::open(from).map_err(unread)?;
    let wave = WaveIq::read(&mut file).map_err(unread)?;
    let name = Path::new(from).file_name().and_then(|name| name.to_str());
    let (name_center, name_start) = name.map_or((None, None), name_tells);
    let center_hz = told_center
        .or(wave.center_hz)
        .or(name_center)
        .ok_or_else(|| {
            format!("{from} does not say where the receiver was tuned, so say it with --center HZ")
        })?;
    let utc_ns = told_start.or(wave.utc_ns).or(name_start);

    let data_path = format!("{stem}.sigmf-data");
    let failed = |err: &dyn std::fmt::Display| format!("{data_path}: {err}");
    // Neither file is written over.
    if Path::new(out).exists() {
        return Err(format!("{out} is already there"));
    }
    let data = File::create_new(&data_path).map_err(|err| failed(&err))?;
    let mut writer = RecordingWriter::new(wave.datatype(), wave.sample_rate, BufWriter::new(data))
        .map_err(|err| failed(&err))?;
    let tuning = Tuning {
        frequency_hz: Some(center_hz),
        utc_ns,
        ..Tuning::default()
    };
    writer
        .begin_segment(tuning, false)
        .map_err(|err| failed(&err))?;
    file.seek(SeekFrom::Start(wave.data_start))
        .map_err(unread)?;
    let mut left = wave.data_bytes;
    let mut part = vec![0; PART * wave.sample_bytes()];
    let mut converted = Vec::new();
    while left > 0 {
        let part = &mut part[..left.min((PART * wave.sample_bytes()) as u64) as usize];
        file.read_exact(part).map_err(unread)?;
        wave.convert(part, swapped, &mut converted);
        writer.write_raw(&converted).map_err(|err| failed(&err))?;
        left -= part.len() as u64;
    }
    let seconds = writer.samples_written() as f64 / wave.sample_rate;
    let (_, recording) = writer.finish().map_err(|err| failed(&err))?;
    let text = recording.to_sigmf_meta().map_err(|err| err.to_string())?;
    write_new(out, &text)?;
    println!(
        "wrote {seconds:.2} s | center {center_hz} Hz | {} samples/s | {} | {out}",
        wave.sample_rate,
        utc_ns
            .and_then(format_utc)
            .unwrap_or_else(|| "start not known".into())
    );
    if wave.cut_short {
        println!("the WAV file ends before its header says");
    }
    Ok(())
}
