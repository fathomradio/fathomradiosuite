//! Write a recording of made-up signals.

use std::fs::File;
use std::io::BufWriter;

use fathomsdr_core::{Demod, RecordingWriter, Scene, Simulation, Tuning};

use crate::{mode_name, number, split_flags, write_new, USAGE};

/// Samples made at a time.
const PART: usize = 16_384;

pub fn simulate(name: &str, args: &[String]) -> Result<(), String> {
    let scene = Scene::named(name).ok_or_else(|| format!("{name} is not modes or fm"))?;
    let (positional, flags) = split_flags(args, &["--seconds"], &[])?;
    let [out] = positional.as_slice() else {
        return Err(USAGE.into());
    };
    let stem = out
        .strip_suffix(".sigmf-meta")
        .ok_or_else(|| format!("{out} does not end in .sigmf-meta"))?;
    let seconds = match flags.last() {
        Some((flag, value)) => number(flag, *value)?,
        _ => 5.0,
    };
    if !(0.1..=600.0).contains(&seconds) {
        return Err("--seconds is from 0.1 to 600".into());
    }
    let data_path = format!("{stem}.sigmf-data");
    let failed = |err: &dyn std::fmt::Display| format!("{data_path}: {err}");
    // Neither file is written over.
    if std::path::Path::new(out).exists() {
        return Err(format!("{out} is already there"));
    }
    let data = File::create_new(&data_path).map_err(|err| failed(&err))?;
    let mut writer =
        RecordingWriter::new(scene.datatype(), scene.sample_rate(), BufWriter::new(data))
            .map_err(|err| failed(&err))?;
    let tuning = Tuning {
        frequency_hz: Some(scene.center_hz()),
        ..Tuning::default()
    };
    writer
        .begin_segment(tuning, false)
        .map_err(|err| failed(&err))?;
    let mut simulation = Simulation::new(scene);
    let mut left = (seconds * scene.sample_rate()).round() as usize;
    let mut samples = vec![[0.0; 2]; PART];
    while left > 0 {
        let part = &mut samples[..left.min(PART)];
        simulation.fill(part);
        writer.write_iq(part).map_err(|err| failed(&err))?;
        left -= part.len();
    }
    let (_, recording) = writer.finish().map_err(|err| failed(&err))?;
    let text = recording.to_sigmf_meta().map_err(|err| err.to_string())?;
    write_new(out, &text)?;
    println!("wrote {seconds} s of made-up signals | {out}");
    for signal in scene.signals() {
        let wide = scene == Scene::Broadcast;
        let mode = match signal.demod {
            Demod::Fm { .. } if wide => "broadcast FM",
            other => mode_name(other),
        };
        println!("{:.0} Hz | {mode} | {}", signal.dial_hz, signal.about);
    }
    Ok(())
}
