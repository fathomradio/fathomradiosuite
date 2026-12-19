use fathomsdr_core::{BlockReader, Capture, Channel, Recording};
use std::process::ExitCode;
const USAGE: &str = "Usage:
  fathomsdr plan CENTER_HZ SAMPLE_RATE GUARD_HZ CHANNEL_HZ:WIDTH_HZ [...]
  fathomsdr inspect RECORDING.sigmf-meta [RECORDING.sigmf-data]";

fn run(args: &[String]) -> Result<(), String> {
    match args {
        [] => println!("{USAGE}"),
        [flag] if flag == "--help" || flag == "-h" => println!("{USAGE}"),
        [cmd, center, rate, guard, receivers @ ..] if cmd == "plan" => {
            let capture = Capture::new(
                center.parse().map_err(|_| "invalid center")?,
                rate.parse().map_err(|_| "invalid rate")?,
                guard.parse().map_err(|_| "invalid guard")?,
            )?;
            let channels = receivers
                .iter()
                .map(|arg| {
                    let (hz, width) = arg.split_once(':').ok_or(USAGE)?;
                    Ok::<_, String>(Channel {
                        center_hz: hz.parse().map_err(|_| "invalid frequency")?,
                        width_hz: width.parse().map_err(|_| "invalid width")?,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            for (index, offset) in capture.plan(&channels)?.iter().enumerate() {
                println!("RX {} | offset {offset:+} Hz", index + 1);
            }
        }
        [cmd, meta] if cmd == "inspect" => inspect(meta, None)?,
        [cmd, meta, data] if cmd == "inspect" => inspect(meta, Some(data))?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// Summarize a SigMF recording: one line per capture segment.
fn inspect(meta: &str, data: Option<&String>) -> Result<(), String> {
    let text = std::fs::read_to_string(meta).map_err(|err| format!("{meta}: {err}"))?;
    let recording = Recording::from_sigmf_meta(&text).map_err(|err| format!("{meta}: {err}"))?;
    let data_path = match data {
        Some(path) => path.clone(),
        None => meta
            .strip_suffix(".sigmf-meta")
            .map(|base| format!("{base}.sigmf-data"))
            .ok_or("pass the data file when the metadata is not named .sigmf-meta")?,
    };
    let file = std::fs::File::open(&data_path).map_err(|err| format!("{data_path}: {err}"))?;
    let segments = recording.segments.len();
    let mut counts = vec![(0u64, 0usize); segments];
    let reader = BlockReader::new(recording.clone(), std::io::BufReader::new(file), 4096);
    for block in reader {
        let block = block.map_err(|err| format!("{data_path}: {err}"))?;
        counts[block.epoch].0 += block.samples.len() as u64;
        counts[block.epoch].1 += block.clipped;
    }
    let total: u64 = counts.iter().map(|c| c.0).sum();
    let mut lines = vec![format!(
        "{} | {} samples/s | {segments} captures | {total} samples",
        recording.datatype.name(),
        recording.sample_rate
    )];
    for (index, segment) in recording.segments.iter().enumerate() {
        let hz = segment
            .frequency_hz
            .map_or_else(|| "frequency unknown".to_owned(), |f| format!("{f} Hz"));
        let gain = segment
            .gain_db
            .map_or_else(|| "gain unknown".to_owned(), |g| format!("gain {g:.1} dB"));
        let joins = if index == 0 {
            "start"
        } else if recording.starts_discontinuity(index) {
            "discontinuity"
        } else {
            "continuous"
        };
        let (samples, clipped) = counts[index];
        lines.push(format!(
            "capture {index} | sample {} | {hz} | {gain} | {joins} | {samples} samples | clipped {clipped}",
            segment.sample_start
        ));
    }
    println!("{}", lines.join("\n"));
    Ok(())
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
