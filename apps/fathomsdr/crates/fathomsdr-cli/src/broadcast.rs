//! Broadcast stations: find them, and write one in stereo.

use std::fs::File;
use std::io::BufWriter;

use fathomsdr_core::{
    beside, format_utc, Bank, BankMemory, Broadcast, DataRegion, DeEmphasis, Demod, FoundStation,
    Iq, Memory, ReceiverConfig, StationBand, StationData, StationReceiver, StationScan, WavWriter,
};

use crate::live::{Input, OPTIONS};
use crate::{at, split_flags, write_new, Lines, USAGE};

/// How wide an FM station is.
const BROADCAST_HZ: f64 = 200_000.0;
/// How wide an AM station is heard, unless told otherwise.
const AM_HZ: f64 = 10_000.0;
/// Below this a station sends AM.
const FM_FROM_HZ: f64 = 30e6;

/// Print the stations of each tuning in a recording.
pub fn stations(meta: &str, args: &[String]) -> Result<(), String> {
    let known = [&["--bank"], &OPTIONS[..]].concat();
    let (positional, mut flags) = split_flags(args, &known, &[])?;
    let (data, band) = match positional.as_slice() {
        [band] => (None, *band),
        [data, band] => (Some(*data), *band),
        _ => return Err(USAGE.into()),
    };
    let band = match band.as_str() {
        "fm" => StationBand::Fm100,
        "fm-200" => StationBand::Fm200,
        "am" => StationBand::Am9,
        "am-10" => StationBand::Am10,
        "sw" => StationBand::Shortwave,
        _ => return Err(format!("{band} is not fm, fm-200, am, am-10 or sw")),
    };
    if let Some((flag, _)) = flags
        .iter()
        .find(|(flag, _)| ["--center", "--seconds"].contains(flag))
    {
        return Err(format!("{flag} is not needed: the whole band is searched"));
    }
    if meta.starts_with("live:sound") {
        return Err("a sound input cannot be tuned, so record and search that".into());
    }
    let first = |rate: f64| {
        let first = band.tunings(rate).first().copied();
        first.ok_or_else(|| format!("{rate} samples a second is too few for this band"))
    };
    let input = Input::open_for(meta, data, &mut flags, Some(&first))?;
    let rate = input.sample_rate();
    // Where a receiver has to go. A recording is what it is.
    let tunings = if input.is_live() {
        band.tunings(rate)
    } else {
        Vec::new()
    };
    let name_of = input.name().to_owned();
    let wanted = StationScan::samples_wanted(rate);
    let mut found: Vec<FoundStation> = Vec::new();
    let mut searched = 0;
    // The center of a recording that holds no channel of the band.
    let mut elsewhere = None;
    let mut search = |samples: Vec<Iq>, center: f64| {
        searched += 1;
        if !band.channels().any(|hz| (hz - center).abs() < rate / 2.0) {
            elsewhere = Some(center);
        }
        let mut scan = StationScan::new(samples, center, rate, band);
        while let Some(station) = scan.step() {
            let Some(station) = station else { continue };
            // Two tunings can hold the same station. The better one counts.
            match found.iter_mut().find(|s| s.hz == station.hz) {
                // One that a receiver may have made itself is worth less.
                Some(old)
                    if (!old.at_center, old.snr_db) >= (!station.at_center, station.snr_db) => {}
                Some(old) => *old = station,
                None => found.push(station),
            }
        }
    };
    // The start of each tuning, as far as it goes without a gap.
    let mut held: Option<(usize, f64, Vec<Iq>)> = None;
    let mut done = None;
    let mut turn = 0;
    let (blocks, control) = input.moving_blocks();
    for block in blocks {
        let block = block?;
        // What is still from before a move is of no use.
        let there = |hz: &f64| block.center_hz.is_some_and(|is| (is - hz).abs() <= 100.0);
        if tunings.get(turn).is_some_and(|hz| !there(hz)) {
            continue;
        }
        if done == Some(block.epoch) {
            continue;
        }
        let same = held
            .as_ref()
            .is_some_and(|(epoch, ..)| *epoch == block.epoch);
        if !same {
            held = block.center_hz.map(|hz| (block.epoch, hz, Vec::new()));
        }
        let Some((epoch, _, samples)) = &mut held else {
            continue;
        };
        samples.extend_from_slice(&block.samples);
        if samples.len() >= wanted {
            done = Some(*epoch);
            if let Some((_, center, samples)) = held.take() {
                if !tunings.is_empty() {
                    turn += 1;
                    eprintln!(
                        "{turn} of {} | around {:.3} MHz",
                        tunings.len(),
                        center / 1e6
                    );
                    match (tunings.get(turn), &control) {
                        // The receiver goes on while this one is searched.
                        (Some(hz), Some(control)) => control.tune(*hz),
                        _ => {
                            search(samples, center);
                            break;
                        }
                    }
                }
                search(samples, center);
            }
        }
    }
    if searched == 0 {
        return Err(format!(
            "{name_of}: no tuning lasts {} with a known frequency",
            at(wanted as u64, rate)
        ));
    }
    if let (Some(center), true) = (elsewhere, found.is_empty()) {
        return Err(format!(
            "{name_of}: nothing of this band is in it. It holds {:.3} to {:.3} MHz",
            (center - rate / 2.0) / 1e6,
            (center + rate / 2.0) / 1e6
        ));
    }
    found.sort_by(|a, b| a.hz.total_cmp(&b.hz));
    let mut lines: Vec<String> = found
        .iter()
        .map(|s| {
            let kind = match (band.is_fm(), s.stereo, s.at_center) {
                (true, true, _) => " | stereo",
                (true, false, _) => " | mono",
                (false, _, true) => " | at the center, so it may be the receiver itself",
                _ => "",
            };
            format!("{} | {:.0} dB{kind}", name(s, band), s.snr_db)
        })
        .collect();
    lines.push(format!("{} found", found.len()));
    for (_, value) in flags {
        let file = value.expect("--bank takes a value");
        let mut bank = Bank::new();
        for station in &found {
            bank.add(memory(station, band))?;
        }
        write_new(file, &bank.to_csv())?;
        lines.push(format!("kept in {file}"));
    }
    println!("{}", lines.join("\n"));
    Ok(())
}

fn name(station: &FoundStation, band: StationBand) -> String {
    if band.is_fm() {
        format!("{:.1} MHz", station.hz / 1e6)
    } else {
        format!("{:.0} kHz", station.hz / 1e3)
    }
}

fn memory(station: &FoundStation, band: StationBand) -> BankMemory {
    let (bandwidth_hz, demod) = if band.is_fm() {
        (
            200_000.0,
            Demod::Fm {
                deviation_hz: 75_000.0,
            },
        )
    } else {
        (8_000.0, Demod::Am)
    };
    BankMemory {
        memory: Memory {
            label: name(station, band),
            config: ReceiverConfig {
                dial_hz: station.hz,
                bandwidth_hz,
                demod,
                audio_rate_hz: 8_000.0,
            },
            lockout: false,
        },
        grid: None,
        group: "Broadcast".into(),
    }
}

/// Write one station's left and right.
pub fn listen(meta: &str, args: &[String]) -> Result<(), String> {
    let (positional, mut flags) = split_flags(
        args,
        &[&["--width"], &OPTIONS[..]].concat(),
        &["--75us", "--mono", "--fixed-level"],
    )?;
    let (data, dial, out) = match positional.as_slice() {
        [dial, out] => (None, *dial, *out),
        [data, dial, out] => (Some(*data), *dial, *out),
        _ => return Err(USAGE.into()),
    };
    let dial_hz: f64 = dial
        .parse()
        .ok()
        .filter(|hz: &f64| hz.is_finite())
        .ok_or_else(|| format!("invalid frequency {dial}"))?;
    let fm = dial_hz >= FM_FROM_HZ;
    let mut width_hz = if fm { BROADCAST_HZ } else { AM_HZ };
    let mut said = fm;
    if let Some(at) = flags.iter().position(|(flag, _)| *flag == "--width") {
        let (_, value) = flags.remove(at);
        let value = value.unwrap_or_default();
        width_hz = value
            .parse()
            .ok()
            .filter(|hz| !fm && (2_000.0..=20_000.0).contains(hz))
            .ok_or("--width is from 2000 to 20000 Hz, and for AM only")?;
        said = true;
    }
    if !fm && flags.iter().any(|(flag, _)| *flag == "--75us") {
        return Err("--75us is for FM only".into());
    }
    // The usual width gives way to a narrow capture, as of a KiwiSDR.
    let fits = |rate: f64| {
        if said {
            width_hz
        } else {
            width_hz.min(rate / 2.0)
        }
    };
    let input = Input::open_for(
        meta,
        data,
        &mut flags,
        Some(&|rate| Ok(beside(dial_hz, fits(rate), rate))),
    )?;
    if input.is_endless() {
        return Err("say how long to listen with --seconds".into());
    }
    let has = |name: &str| flags.iter().any(|(flag, _)| *flag == name);
    let de_emphasis = if has("--75us") {
        DeEmphasis::Us75
    } else {
        DeEmphasis::Us50
    };
    let rate = input.sample_rate();
    if fits(rate) < width_hz {
        eprintln!(
            "the filter is {} Hz wide, as the capture is narrow",
            fits(rate)
        );
    }
    let width_hz = fits(rate);
    let center = input.center_hz().unwrap_or(f64::NAN);
    let kind = if fm {
        Broadcast::Fm(de_emphasis)
    } else {
        Broadcast::Am { width_hz }
    };
    let mut rx = StationReceiver::new(dial_hz, kind, center, rate)
        .map_err(|err| format!("{dial}: {err}"))?;
    rx.set_mono(has("--mono"));
    rx.set_auto_level(!has("--fixed-level"));
    let audio_rate = rx.audio_rate();
    let failed = |err: std::io::Error| format!("{out}: {err}");
    let wav_file = File::create_new(out).map_err(failed)?;
    let mut wav =
        WavWriter::stereo(BufWriter::new(wav_file), audio_rate.round() as u32).map_err(failed)?;
    let region = if has("--75us") {
        DataRegion::NorthAmerica
    } else {
        DataRegion::Elsewhere
    };
    let mut told: Vec<String> = Vec::new();
    let live = input.is_live();
    let mut lines = Lines {
        live,
        kept: Vec::new(),
    };
    let mut pilot = false;
    let (mut most, mut skipped) = (0.0f32, 0);
    let mut audio = Vec::new();
    for block in input.blocks("") {
        let block = block?;
        audio.clear();
        if let Err(err) = rx.process_block(&block, &mut audio) {
            // The dial is outside this tuning. It may come back.
            if skipped == 0 {
                lines.push(format!(
                    "{} | unavailable | {err}",
                    at(block.start_sample, rate)
                ));
            }
            skipped += block.samples.len() as u64;
            continue;
        }
        let stereo = rx.stereo();
        most = most.max(stereo.blend);
        if stereo.pilot != pilot {
            pilot = stereo.pilot;
            let what = if pilot { "stereo pilot" } else { "no pilot" };
            lines.push(format!("{} | {what}", at(block.start_sample, rate)));
        }
        let now = rx.station().map_or_else(Vec::new, |s| about(s, region));
        for line in now.iter().filter(|line| !told.contains(line)) {
            lines.push(format!("{} | {line}", at(block.start_sample, rate)));
        }
        told = now;
        wav.write(audio.as_flattened()).map_err(failed)?;
    }
    let seconds = wav.samples() as f64 / 2.0 / audio_rate;
    wav.finish().map_err(failed)?;
    // A text that never came whole, with its gaps.
    if let Some(text) = rx.station().and_then(StationData::text) {
        if !text.complete && !text.text.is_empty() {
            lines.push(format!("text so far: {}", text.text));
        }
    }
    if skipped > 0 {
        lines.push(format!(
            "left out {} without the station",
            at(skipped, rate)
        ));
    }
    let heard = if most > 0.0 {
        format!("stereo up to {:.0}%", 100.0 * most)
    } else {
        "mono".into()
    };
    lines.push(format!(
        "wrote {seconds:.2} s at {audio_rate} Hz, {heard} | {out}"
    ));
    if !live {
        println!("{}", lines.kept.join("\n"));
    }
    Ok(())
}

/// What the station says about itself and is certain, one line for each.
fn about(station: &StationData, region: DataRegion) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(identity) = station.identity() {
        let call = station
            .call_letters()
            .filter(|_| region == DataRegion::NorthAmerica);
        lines.push(match call {
            Some(call) => format!("station {identity:04X}, perhaps {call}"),
            None => format!("station {identity:04X}"),
        });
    }
    lines.extend(station.names().iter().map(|name| format!("name {name}")));
    lines.extend(station.kind(region).map(|kind| format!("program {kind}")));
    if let Some(text) = station.text().filter(|t| t.complete && !t.text.is_empty()) {
        lines.push(format!("text {}", text.text));
    }
    if station.traffic().1 {
        lines.push("traffic news".into());
    }
    if let Some(time) = station.time() {
        lines.extend(format_utc(i128::from(time.utc_ms) * 1_000_000).map(|t| format!("clock {t}")));
    }
    lines
}
