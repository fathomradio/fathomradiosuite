use fathomsdr_core::{
    BlockReader, Capture, Channel, Demod, Memory, ReceiverConfig, Recording, ScanConfig, ScanEvent,
    Scanner,
};
use std::process::ExitCode;
const USAGE: &str = "Usage:
  fathomsdr plan CENTER_HZ SAMPLE_RATE GUARD_HZ CHANNEL_HZ:WIDTH_HZ [...]
  fathomsdr inspect RECORDING.sigmf-meta [RECORDING.sigmf-data]
  fathomsdr scan RECORDING.sigmf-meta [RECORDING.sigmf-data] FREQ_HZ:WIDTH_HZ:MODE[:GRID] [...]
      [--dwell SECONDS] [--hang SECONDS] [--open DB] [--close DB] [--tunes]
      [--publish [127.0.0.1:7311]]

MODE is am, fm, usb, lsb or cw. FM deviation is a fifth of the width; CW
is heard at 600 Hz. GRID is the transmitter's known Maidenhead locator.
--publish sends each opening on a memory with a GRID to fathom-stationd
on loopback for FathomMap. Memories without one are never published.";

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
        [cmd, meta, rest @ ..] if cmd == "scan" => scan(meta, rest)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// The metadata and the path of its data file.
fn open_recording(meta: &str, data: Option<&String>) -> Result<(Recording, String), String> {
    let text = std::fs::read_to_string(meta).map_err(|err| format!("{meta}: {err}"))?;
    let recording = Recording::from_sigmf_meta(&text).map_err(|err| format!("{meta}: {err}"))?;
    let data_path = match data {
        Some(path) => path.clone(),
        None => meta
            .strip_suffix(".sigmf-meta")
            .map(|base| format!("{base}.sigmf-data"))
            .ok_or("pass the data file when the metadata is not named .sigmf-meta")?,
    };
    Ok((recording, data_path))
}

/// Parse `FREQ_HZ:WIDTH_HZ:MODE`.
/// A 4, 6 or 8 character Maidenhead locator, normalized, or `None`.
fn locator(text: &str) -> Option<String> {
    let b = text.as_bytes();
    if !matches!(b.len(), 4 | 6 | 8) {
        return None;
    }
    let ok = b.iter().enumerate().all(|(i, &c)| match i {
        0 | 1 => (b'A'..=b'R').contains(&c.to_ascii_uppercase()),
        2 | 3 | 6 | 7 => c.is_ascii_digit(),
        _ => (b'A'..=b'X').contains(&c.to_ascii_uppercase()),
    });
    ok.then(|| {
        text.char_indices()
            .map(|(i, c)| {
                if (4..6).contains(&i) {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect()
    })
}

fn memory(arg: &str, index: usize) -> Result<(Memory, Option<String>), String> {
    let invalid = || format!("invalid memory {arg}: expected FREQ_HZ:WIDTH_HZ:MODE[:GRID]");
    let mut parts = arg.split(':');
    let (Some(freq), Some(width), Some(mode), grid, None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Err(invalid());
    };
    let grid = match grid {
        None => None,
        Some(g) => {
            Some(locator(g).ok_or_else(|| format!("invalid memory {arg}: {g} is not a grid"))?)
        }
    };
    let dial_hz: f64 = freq.parse().map_err(|_| invalid())?;
    let bandwidth_hz: f64 = width.parse().map_err(|_| invalid())?;
    let demod = match mode.to_ascii_lowercase().as_str() {
        "am" => Demod::Am,
        "fm" => Demod::Fm {
            deviation_hz: bandwidth_hz / 5.0,
        },
        "usb" => Demod::Usb,
        "lsb" => Demod::Lsb,
        "cw" => Demod::Cw { pitch_hz: 600.0 },
        _ => return Err(invalid()),
    };
    Ok((
        Memory {
            label: format!("RX {}", index + 1),
            config: ReceiverConfig {
                dial_hz,
                bandwidth_hz,
                demod,
                audio_rate_hz: 8000.0,
            },
            lockout: false,
        },
        grid,
    ))
}

fn mode_name(demod: Demod) -> &'static str {
    match demod {
        Demod::Am => "AM",
        Demod::Fm { .. } => "FM",
        Demod::Usb => "USB",
        Demod::Lsb => "LSB",
        Demod::Cw { .. } => "CW",
    }
}

/// Scan a recording's memories and print what the scanner did.
fn scan(meta: &str, args: &[String]) -> Result<(), String> {
    let mut config = ScanConfig::default();
    let mut data = None;
    let mut memories = Vec::new();
    let mut grids = Vec::new();
    let mut publish = None;
    let mut tunes_shown = false;
    let mut iter = args.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg == "--publish" {
            // The next argument is the station only if it is an address;
            // memories and file names never parse as one.
            let addr = match iter
                .peek()
                .and_then(|a| a.parse::<std::net::SocketAddr>().ok())
            {
                Some(addr) => {
                    iter.next();
                    addr
                }
                None => std::net::SocketAddr::from((
                    std::net::Ipv4Addr::LOCALHOST,
                    fathom_ipc::DEFAULT_PORT,
                )),
            };
            if !addr.ip().is_loopback() {
                return Err(format!("--publish: {addr} is not loopback"));
            }
            publish = Some(addr);
            continue;
        }
        let mut seconds = |what: &str| -> Result<f64, String> {
            iter.next()
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("{what} needs a number"))
        };
        match arg.as_str() {
            "--dwell" => config.dwell_s = seconds("--dwell")?,
            "--hang" => config.hang_s = seconds("--hang")?,
            "--open" => config.open_db = seconds("--open")?,
            "--close" => config.close_db = seconds("--close")?,
            "--tunes" => tunes_shown = true,
            other if other.contains(':') => {
                let (m, grid) = memory(other, memories.len())?;
                memories.push(m);
                grids.push(grid);
            }
            other if data.is_none() && memories.is_empty() => data = Some(other.to_owned()),
            _ => return Err(USAGE.into()),
        }
    }
    if memories.is_empty() {
        return Err("expected at least one memory".into());
    }
    let (recording, data_path) = open_recording(meta, data.as_ref())?;
    let rate = recording.sample_rate;
    let segments = recording.segments.clone();
    // UTC of a sample, when its segment has a time.
    let utc_ms = |sample: u64| -> Option<i64> {
        let seg = segments.iter().rev().find(|s| s.sample_start <= sample)?;
        let ns = seg.utc_ns? + ((sample - seg.sample_start) as f64 / rate * 1e9) as i128;
        i64::try_from(ns.div_euclid(1_000_000)).ok()
    };
    let mut notices = Vec::new();
    let file = std::fs::File::open(&data_path).map_err(|err| format!("{data_path}: {err}"))?;
    let mut scanner = Scanner::new(memories, config).map_err(|err| err.to_string())?;
    let reader = BlockReader::new(recording, std::io::BufReader::new(file), 4096);
    let mut lines = vec![format!(
        "{rate} samples/s | {} memories | dwell {} s | hang {} s | open {:.1} dB, close {:.1} dB",
        scanner.memories().len(),
        config.dwell_s,
        config.hang_s,
        config.open_db,
        config.close_db
    )];
    let describe = |m: &Memory| {
        format!(
            "{} {:.0} Hz {} {:.0} Hz",
            m.label,
            m.config.dial_hz,
            mode_name(m.config.demod),
            m.config.bandwidth_hz
        )
    };
    let mut audio = Vec::new();
    let mut audio_s = 0.0;
    let mut tunes = 0;
    let mut rates = vec![0.0; scanner.memories().len()];
    let mut open: Option<usize> = None;
    let mut end = 0u64;
    for block in reader {
        let block = block.map_err(|err| format!("{data_path}: {err}"))?;
        end = block.start_sample + block.samples.len() as u64;
        audio.clear();
        let events = scanner
            .process_block(&block, &mut audio)
            .map_err(|err| format!("{data_path}: {err}"))?;
        let mut audio_memory = open;
        for event in events {
            let memories = scanner.memories();
            match event {
                ScanEvent::Tuned {
                    memory,
                    at_sample,
                    audio_rate,
                } => {
                    tunes += 1;
                    rates[memory] = audio_rate;
                    if tunes_shown {
                        lines.push(format!(
                            "{:.3} s | tune {}",
                            at_sample as f64 / rate,
                            describe(&memories[memory])
                        ));
                    }
                }
                ScanEvent::Opened {
                    memory,
                    at_sample,
                    snr_db,
                } => {
                    open = Some(memory);
                    audio_memory = Some(memory);
                    if let (Some(_), Some(grid)) = (publish, &grids[memory]) {
                        let m = &memories[memory];
                        let at = utc_ms(at_sample);
                        notices.push(fathom_ipc::MapNotice {
                            event_id: format!(
                                "sdr:{:.0}:{}",
                                m.config.dial_hz,
                                at.map_or_else(|| format!("s{at_sample}"), |t| t.to_string())
                            ),
                            layer: "sdr".into(),
                            label: format!(
                                "{} {} SNR {snr_db:.0} dB",
                                m.label,
                                mode_name(m.config.demod)
                            ),
                            utc_ms: at,
                            lat: None,
                            lon: None,
                            precision_km: None,
                            locator: grid.clone(),
                            freq_hz: Some(m.config.dial_hz.round() as u64),
                            predicted: false,
                            source: "fathomsdr".into(),
                        });
                    }
                    lines.push(format!(
                        "{:.3} s | open {} | SNR {snr_db:.1} dB",
                        at_sample as f64 / rate,
                        describe(&memories[memory])
                    ));
                }
                ScanEvent::Closed { memory, at_sample } => {
                    open = None;
                    lines.push(format!(
                        "{:.3} s | close {}",
                        at_sample as f64 / rate,
                        memories[memory].label
                    ));
                }
                ScanEvent::Unavailable {
                    memory,
                    at_sample,
                    error,
                } => lines.push(format!(
                    "{:.3} s | skip {}: {error}",
                    at_sample as f64 / rate,
                    describe(&memories[memory])
                )),
            }
        }
        if let Some(memory) = audio_memory.filter(|&m| rates[m] > 0.0) {
            audio_s += audio.len() as f64 / rates[memory];
        }
    }
    lines.push(format!(
        "end {:.3} s | {tunes} tunes | {audio_s:.2} s of audio",
        end as f64 / rate
    ));
    if let Some(addr) = publish {
        lines.push(publish_notices(addr, notices)?);
    }
    println!("{}", lines.join("\n"));
    Ok(())
}

/// Send openings to the station. A station that is not running is not an
/// error: the scan is already done. Receive only: nothing goes to a device.
fn publish_notices(
    addr: std::net::SocketAddr,
    notices: Vec<fathom_ipc::MapNotice>,
) -> Result<String, String> {
    let options = fathom_ipc::ConnectOptions {
        addr,
        peer: fathom_ipc::SuitePeer::FathomSdr,
        version: env!("CARGO_PKG_VERSION").into(),
        client: "fathomsdr".into(),
        timeout: std::time::Duration::from_secs(2),
    };
    let mut session = match fathom_ipc::open(&options).map_err(|e| e.to_string())? {
        fathom_ipc::StationLink::Live(session) => session,
        fathom_ipc::StationLink::Standalone { reason } => {
            return Ok(format!("not published: {reason}"))
        }
    };
    let count = notices.len();
    for observation in notices {
        session
            .send(&fathom_ipc::SuiteEvent::MapObservation { observation })
            .map_err(|e| format!("station at {addr}: {e}"))?;
    }
    Ok(format!(
        "published {count} openings to the station at {addr}"
    ))
}

/// Summarize a SigMF recording: one line per capture segment.
fn inspect(meta: &str, data: Option<&String>) -> Result<(), String> {
    let (recording, data_path) = open_recording(meta, data)?;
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
