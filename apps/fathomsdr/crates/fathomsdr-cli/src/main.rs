use fathomsdr_core::{
    captures, format_utc, locator, AudioLog, Bank, BankMemory, Block, BlockReader, Capture,
    Channel, Demod, ListenEvent, Listener, Memory, ReceiverConfig, Recording, ScanConfig,
    ScanEvent, Scanner, Schedule, ScheduledRecorder, Squelch, WavWriter,
};
use std::process::ExitCode;

use live::Input;

mod broadcast;
mod control;
mod dial;
mod draft;
mod hunt;
mod last;
mod live;
mod pipe;
mod rtl;
mod serve;
mod simulate;
#[cfg(feature = "soapy")]
mod soapy;
mod sound;
mod supply;
mod tell;

const USAGE: &str = "Usage:
  fathomsdr plan CENTER_HZ SAMPLE_RATE GUARD_HZ CHANNEL_HZ:WIDTH_HZ [...]
  fathomsdr inspect RECORDING.sigmf-meta [RECORDING.sigmf-data]
  fathomsdr scan RECORDING.sigmf-meta [RECORDING.sigmf-data] FREQ_HZ:WIDTH_HZ:MODE[:GRID] [...]
      [--bank FILE] [--group NAME]
      [--dwell SECONDS] [--hang SECONDS] [--open DB] [--close DB] [--tunes]
      [--publish [127.0.0.1:7311]]
  fathomsdr audio RECORDING.sigmf-meta [RECORDING.sigmf-data] FREQ_HZ:WIDTH_HZ:MODE OUT.wav
      [--squelch] [--open DB] [--close DB] [--blanker] [--reduce DB]
  fathomsdr stations RECORDING.sigmf-meta [RECORDING.sigmf-data] fm|fm-200|am|am-10
      [--bank FILE]
  fathomsdr broadcast RECORDING.sigmf-meta [RECORDING.sigmf-data] FREQ_HZ OUT.wav
      [--75us] [--mono]
  fathomsdr schedule RECORDING.sigmf-meta [RECORDING.sigmf-data] SCHEDULE OUT_DIR [--check]
      [--station 127.0.0.1:7311]
  fathomsdr pipe RECORDING.sigmf-meta [RECORDING.sigmf-data] FREQ_HZ:WIDTH_HZ:MODE
      [--squelch] [--open DB] [--close DB] [--blanker] [--reduce DB]
      [--speed TIMES] [--rate HZ] [--udp 127.0.0.1:7355]
  fathomsdr serve RECORDING.sigmf-meta [RECORDING.sigmf-data] [FREQ_HZ:WIDTH_HZ:MODE]
      [--listen 127.0.0.1:7312] [--as NAME] [--clients N] [--speed TIMES]
      [--squelch] [--open DB] [--close DB] [--blanker] [--reduce DB]
  fathomsdr hunt live:test|live:sound[=NAME]|live:rtl[=HOST:PORT]|live:soapy[=ARGS] RECEIVER OPTIONS
      [--as NAME] [--station 127.0.0.1:7311]
  fathomsdr radios FILE
  fathomsdr record live:test|live:sound[=NAME]|live:rtl[=HOST:PORT]|live:soapy[=ARGS] OUT.sigmf-meta RECEIVER OPTIONS
      [--station 127.0.0.1:7311]
  fathomsdr recordings
  fathomsdr inputs [live:rtl[=HOST:PORT]|live:soapy[=ARGS]]
  fathomsdr simulate modes|fm OUT.sigmf-meta [--seconds N]
  fathomsdr draft RECORDING.sigmf-meta FREQ_HZ:MODE CALL [--at SECONDS]
      [--note TEXT] [--station 127.0.0.1:7311]
  fathomsdr memories list FILE [...] [--find TEXT] [--group NAME]
  fathomsdr memories add FILE LABEL FREQ_HZ:WIDTH_HZ:MODE[:GRID] [--group NAME] [--lockout]
  fathomsdr memories import CHIRP.csv FILE
  fathomsdr memories export FILE CHIRP.csv

pipe and serve also take live:test, live:sound, live:rtl or live:soapy in place of a recording,
with RECEIVER OPTIONS: --center HZ --rate-in HZ [--gain DB] [--seconds N]
[--order iq|qi]. live:test makes signals on this computer. live:sound reads
I and Q from the left and right channel of a sound input; inputs lists them
with their rates. --center is where the radio is tuned, and --order qi
swaps the channels when the band is mirrored. record also puts the
recording on the list that the Fathom apps on this computer share, and
recordings prints that list. With --station it also adds a line to the list
of what happened on the panel of that station, as schedule does. --center dial takes it from
the radio of the station on this computer, also when the dial is turned;
--offset HZ is how far the middle of the capture is above the dial, and
--dial-of ADDR names another station than 127.0.0.1:7311.

live:rtl reads an RTL-SDR through its program rtl_tcp, at 127.0.0.1:1234
unless told. Without --gain the tuner sets it. Its own options are --ppm N,
how far its oscillator is off; --direct i|q, shortwave without the tuner on
receivers wired for it; and --bias-tee on, a voltage on the antenna socket
until the program ends. inputs live:rtl tells what the receiver is.
scan, stations, audio and broadcast take live:rtl and live:soapy too.
stations moves the receiver through the band, and scan to each memory.
--center can be left out there and in pipe.
live:soapy reads Airspy, HackRF, SDRplay and others in a build with SoapySDR.
ARGS choose one, such as driver=airspy; inputs lists them, and with one of
them tells its firmware and what it can do. It takes --ppm, --antenna NAME
and, where its driver can, --bias-tee on.
Both take --center last, where they were last used, and --converter HZ, how
far a box before the receiver moves signals up, or down when negative. All
frequencies are then those on the air.
--control stdin takes changes while it runs, one on each line: gain DB,
gain auto or center HZ. pipe also takes dial HZ, which moves the capture
when the signal would leave it, mute and unmute.

MODE is am, fm, usb, lsb or cw. FM deviation is a fifth of the width; CW
is heard at 600 Hz. GRID is the transmitter's known Maidenhead locator.
--publish sends each opening on a memory with a GRID to fathom-stationd
on loopback for FathomMap. Memories without one are never published.

scan --bank reads named memories from a CSV file and can be repeated.
--group keeps one group of them. memories add makes the file if needed.
import and export exchange lists with CHIRP. Exported rows have transmit off.

audio writes the receiver's audio to OUT.wav and its timing to OUT.json.
--squelch keeps only audio heard while a signal holds the squelch open.
--blanker silences impulses such as ignition noise before the receiver.
--reduce lowers steady noise in the audio by up to that many dB; 12 suits
most listening. Both are off by default. Leave them off for a decoder.
simulate writes a recording of made-up signals and lists them: modes has AM,
FM, both sidebands and Morse, fm has three broadcast stations.
stations looks for broadcast stations: fm every 100 kHz, fm-200 every
200 kHz as in the Americas, am every 9 kHz or am-10 every 10 kHz. --bank
keeps them as memories in a new file.
broadcast writes one FM station in stereo, or in mono when the signal is
weak, and prints the name, program and text it sends. The treble is set
for 50 us; use --75us in the Americas. Below 30 MHz it writes an AM station,
in stereo when that sends C-QUAM. --width is how much of it is heard, 10000
Hz unless given.
pipe writes the same audio to standard output as raw 16-bit little-endian
mono at the audio rate, for a decoder reading standard input; messages go
to standard error. --speed paces the output at that many times real time
(1 for real time); without it the recording is sent as fast as it reads.
--udp sends it to a program on this computer instead, in real time.
--rate sets the output rate. In pipe, MODE can also be iq: the filtered
passband as two channels, I then Q, with FREQ_HZ at 0 Hz.
serve offers the capture's I/Q, and one receiver's audio when given, to
Fathom programs on this computer. It waits for N clients (1 unless told),
then sends the recording in real time or at --speed times that. --as gives
the stream a name that the programs list, at any free port.
hunt listens at every station that FathomLogger lists, as far as the receiver
hears it, and tells the logger where there is a signal. Its scan can then
leave out the silent ones.
radios serves several at once. Each line of FILE is NAME = and what would
follow serve. None starts unless all can; one that fails later leaves the
others running.
draft opens a contact in FathomLogger for review, through fathom-stationd
on loopback, with the frequency listened on and the time in the recording.
Nothing is saved until the operator does it there.
schedule copies each window in SCHEDULE into its own recording in
OUT_DIR. Each SCHEDULE line is NAME START SECONDS [every=SECONDS]
[count=N] [center=HZ]. --check lists the plan without writing.";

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
        [cmd, rest @ ..] if cmd == "memories" => memories(rest)?,
        [cmd, meta, rest @ ..] if cmd == "audio" => audio(meta, rest)?,
        [cmd, meta, rest @ ..] if cmd == "stations" => broadcast::stations(meta, rest)?,
        [cmd, meta, rest @ ..] if cmd == "broadcast" => broadcast::listen(meta, rest)?,
        [cmd, meta, rest @ ..] if cmd == "pipe" => pipe::pipe(meta, rest)?,
        [cmd, meta, rest @ ..] if cmd == "serve" => serve::serve(meta, rest)?,
        [cmd, file] if cmd == "radios" => serve::radios(file)?,
        [cmd, what, rest @ ..] if cmd == "simulate" => simulate::simulate(what, rest)?,
        [cmd] if cmd == "recordings" => live::recordings()?,
        [cmd] if cmd == "inputs" => sound::list()?,
        [cmd, from] if cmd == "inputs" => live::about(from)?,
        [cmd, from, rest @ ..] if cmd == "record" => live::record(from, rest)?,
        [cmd, from, rest @ ..] if cmd == "hunt" => hunt::hunt(from, rest)?,
        [cmd, meta, rest @ ..] if cmd == "draft" => draft::draft(meta, rest)?,
        [cmd, meta, rest @ ..] if cmd == "schedule" => schedule(meta, rest)?,
        [cmd, ..] => return Err(misused(cmd)),
    }
    Ok(())
}

/// What to say when a command is unknown or its arguments do not fit: only
/// that command's lines, where the whole list would scroll the reason away.
fn misused(cmd: &str) -> String {
    let own: Vec<_> = USAGE
        .lines()
        .skip_while(|line| line.split_whitespace().nth(1) != Some(cmd))
        .enumerate()
        .take_while(|(i, line)| *i == 0 || line.starts_with("      "))
        .map(|(_, line)| line)
        .collect();
    if own.is_empty() {
        format!("there is no command {cmd:?}\n{USAGE}")
    } else {
        format!("{cmd} needs other arguments\nUsage:\n{}", own.join("\n"))
    }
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

fn read_bank(file: &str) -> Result<Bank, String> {
    let text = std::fs::read_to_string(file).map_err(|err| format!("{file}: {err}"))?;
    Bank::parse(&text).map_err(|err| format!("{file}: {err}"))
}

/// Write a new file and never replace one.
fn write_new(file: &str, text: &str) -> Result<(), String> {
    use std::io::Write;
    std::fs::File::create_new(file)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|err| format!("{file}: {err}"))
}

/// Keep and exchange memory banks.
fn memories(args: &[String]) -> Result<(), String> {
    let (positional, flags) = split_flags(args, &["--find", "--group"], &["--lockout"])?;
    let words: Vec<&str> = positional.iter().map(|s| s.as_str()).collect();
    let flag = |name: &str| flags.iter().rev().find(|(f, _)| *f == name);
    let group = flag("--group").and_then(|(_, v)| *v);
    let allowed: &[&str] = match words.first() {
        Some(&"list") => &["--find", "--group"],
        Some(&"add") => &["--group", "--lockout"],
        _ => &[],
    };
    if let Some((name, _)) = flags.iter().find(|(f, _)| !allowed.contains(f)) {
        return Err(format!("{name} does not apply here\n{USAGE}"));
    }
    match words[..] {
        ["list", _, ..] => {
            let find = flag("--find").and_then(|(_, v)| *v).unwrap_or("");
            let mut lines = Vec::new();
            for file in &words[1..] {
                let bank = read_bank(file)?;
                for m in bank
                    .find(find)
                    .filter(|m| group.is_none_or(|g| g == m.group))
                {
                    let c = &m.memory.config;
                    let mut line = format!(
                        "{} | {} Hz {} {} Hz",
                        m.memory.label,
                        c.dial_hz,
                        mode_name(c.demod),
                        c.bandwidth_hz
                    );
                    if !m.group.is_empty() {
                        line += &format!(" | group {}", m.group);
                    }
                    if let Some(grid) = &m.grid {
                        line += &format!(" | {grid}");
                    }
                    if m.memory.lockout {
                        line += " | locked out";
                    }
                    lines.push(line);
                }
            }
            lines.push(format!(
                "{} {}",
                lines.len(),
                if lines.len() == 1 {
                    "memory"
                } else {
                    "memories"
                }
            ));
            println!("{}", lines.join("\n"));
        }
        ["add", file, label, spec] => {
            let mut bank = if std::path::Path::new(file).exists() {
                read_bank(file)?
            } else {
                Bank::new()
            };
            let (mut memory, grid) = memory(spec, 0)?;
            label.trim().clone_into(&mut memory.label);
            memory.lockout = flag("--lockout").is_some();
            bank.add(BankMemory {
                memory,
                grid,
                group: group.unwrap_or("").trim().to_owned(),
            })?;
            // Replace the file in one step, so a failure keeps the old one.
            let partial = format!("{file}.partial");
            write_new(&partial, &bank.to_csv())?;
            std::fs::rename(&partial, file).map_err(|err| {
                let _ = std::fs::remove_file(&partial);
                format!("{file}: {err}")
            })?;
            println!(
                "added {} | {} in {file}",
                label.trim(),
                bank.memories().len()
            );
        }
        ["import", chirp, file] => {
            let text = std::fs::read_to_string(chirp).map_err(|err| format!("{chirp}: {err}"))?;
            let (bank, left_out) =
                Bank::from_chirp(&text).map_err(|err| format!("{chirp}: {err}"))?;
            write_new(file, &bank.to_csv())?;
            println!("imported {} to {file}", bank.memories().len());
            for row in left_out {
                println!("left out {row}");
            }
        }
        ["export", file, chirp] => {
            let bank = read_bank(file)?;
            write_new(chirp, &bank.to_chirp())?;
            println!(
                "exported {} to {chirp} | transmit off, without widths, grids or groups",
                bank.memories().len()
            );
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// Scan a recording's memories and print what the scanner did.
fn scan(meta: &str, args: &[String]) -> Result<(), String> {
    // The receiver's options are taken out first. A recording has none.
    let mut receiver: Vec<Flag<'_>> = Vec::new();
    let mut own = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if live::OPTIONS.contains(&arg.as_str()) {
            let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
            receiver.push((arg.as_str(), Some(value.as_str())));
        } else {
            own.push(arg.clone());
        }
    }
    let args = own;
    let mut config = ScanConfig::default();
    let mut data = None;
    let mut memories = Vec::new();
    let mut grids = Vec::new();
    let mut publish = None;
    let mut tunes_shown = false;
    let mut banks = Vec::new();
    let mut group: Option<String> = None;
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
        if arg == "--bank" || arg == "--group" {
            let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
            if arg == "--group" {
                group = Some(value.clone());
            } else {
                banks.push(value.clone());
            }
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
    if group.is_some() && banks.is_empty() {
        return Err("--group needs --bank".into());
    }
    for file in &banks {
        for m in read_bank(file)?.memories() {
            if group.as_ref().is_none_or(|g| *g == m.group) {
                memories.push(m.memory.clone());
                grids.push(m.grid.clone());
            }
        }
    }
    if memories.is_empty() {
        return Err("expected at least one memory".into());
    }
    // With the centre said, the receiver stays there, as in a recording.
    let stays = receiver.iter().any(|(flag, _)| *flag == "--center");
    let mut places = Vec::new();
    let plan = |rate: f64| {
        captures(&memories, rate).map_err(|m| {
            let label = &memories[m].label;
            format!("{label} is too wide for {rate} samples a second")
        })
    };
    let first = |rate: f64| {
        let places = plan(rate)?;
        let (center, _) = places.first().ok_or("no memory to scan")?;
        Ok(*center)
    };
    let input = Input::open_for(meta, data.as_ref(), &mut receiver, Some(&first))?;
    let rate = input.sample_rate();
    if input.is_live() && !stays {
        places = plan(rate)?;
    }
    if input.is_live() && publish.is_some() && input.is_endless() {
        return Err("--publish sends at the end, so say how long with --seconds".into());
    }
    let mut notices = Vec::new();
    // Moving on is worth it only when all in this capture had their turn.
    config.wait_for_floor = places.len() > 1;
    let mut turn = Turn::new(places);
    let mut scanner = Scanner::new(memories, config).map_err(|err| err.to_string())?;
    let live = input.is_live();
    let name = input.name().to_owned();
    // What a receiver hears is told as it comes.
    let mut lines = Lines {
        live,
        kept: Vec::new(),
    };
    lines.push(format!(
        "{rate} samples/s | {} memories | dwell {} s | hang {} s | open {:.1} dB, close {:.1} dB",
        scanner.memories().len(),
        config.dwell_s,
        config.hang_s,
        config.open_db,
        config.close_db
    ));
    if turn.places.len() > 1 {
        lines.push(format!(
            "in {} captures, one after another",
            turn.places.len()
        ));
    }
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
    let (blocks, control) = input.moving_blocks();
    for block in blocks {
        let block = block?;
        end = block.start_sample + block.samples.len() as u64;
        if !turn.is_here(&block) {
            continue;
        }
        // UTC of a sample, when the source has a time.
        let utc_ms = |sample: u64| -> Option<i64> {
            let into = (sample - block.start_sample) as f64 / rate * 1e9;
            i64::try_from((block.utc_ns? + into as i128).div_euclid(1_000_000)).ok()
        };
        // A time of day for a receiver that runs for hours.
        let when = |sample: u64| match utc_ms(sample).filter(|_| live) {
            Some(ms) => format_utc(i128::from(ms / 1_000) * 1_000_000_000).unwrap_or_default(),
            None => at(sample, rate),
        };
        audio.clear();
        let events = scanner
            .process_block(&block, &mut audio)
            .map_err(|err| format!("{name}: {err}"))?;
        let mut audio_memory = open;
        for event in events {
            let memories = scanner.memories();
            match event {
                ScanEvent::Tuned {
                    memory,
                    at_sample,
                    audio_rate,
                } => {
                    if let (Some(hz), Some(control)) = (turn.next(memory), &control) {
                        control.tune(hz);
                        break;
                    }
                    tunes += 1;
                    rates[memory] = audio_rate;
                    if tunes_shown {
                        lines.push(format!(
                            "{} | tune {}",
                            when(at_sample),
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
                            footprint_km: None,
                            path: Vec::new(),
                            locator: grid.clone(),
                            freq_hz: Some(m.config.dial_hz.round() as u64),
                            predicted: false,
                            source: "fathomsdr".into(),
                        });
                    }
                    lines.push(format!(
                        "{} | open {} | SNR {snr_db:.1} dB",
                        when(at_sample),
                        describe(&memories[memory])
                    ));
                }
                ScanEvent::Closed { memory, at_sample } => {
                    open = None;
                    lines.push(format!(
                        "{} | close {}",
                        when(at_sample),
                        memories[memory].label
                    ));
                }
                ScanEvent::Unavailable {
                    memory,
                    at_sample,
                    error,
                } => {
                    // Those of another capture have their turn there.
                    if turn.places.is_empty() {
                        lines.push(format!(
                            "{} | skip {}: {error}",
                            when(at_sample),
                            describe(&memories[memory])
                        ));
                    }
                }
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
    if !live {
        println!("{}", lines.kept.join("\n"));
    }
    Ok(())
}

/// Lines to print: at once from a receiver, and at the end from a recording,
/// so that one that cannot be read prints nothing else.
struct Lines {
    live: bool,
    kept: Vec<String>,
}

impl Lines {
    fn push(&mut self, line: String) {
        if self.live {
            println!("{line}");
        } else {
            self.kept.push(line);
        }
    }
}

/// Which capture a moving scan is on. Without places it never moves.
struct Turn {
    /// Each centre and the memories that are heard there.
    places: Vec<(f64, Vec<usize>)>,
    at: usize,
    heard: Vec<usize>,
}

impl Turn {
    fn new(places: Vec<(f64, Vec<usize>)>) -> Self {
        Self {
            places,
            at: 0,
            heard: Vec::new(),
        }
    }

    /// Whether the receiver has arrived. What comes before is still from the
    /// last place.
    fn is_here(&self, block: &Block) -> bool {
        self.places.get(self.at).is_none_or(|(hz, _)| {
            // A driver may tune a little beside what was asked.
            block.center_hz.is_some_and(|is| (is - hz).abs() <= 100.0)
        })
    }

    /// The scan listens on `memory` now. When that one had its turn here
    /// already, or belongs elsewhere, this is where to go next.
    fn next(&mut self, memory: usize) -> Option<f64> {
        if self.places.len() < 2 {
            return None;
        }
        let (_, held) = &self.places[self.at];
        if held.contains(&memory) && !self.heard.contains(&memory) {
            self.heard.push(memory);
            return None;
        }
        // Others can fit here by chance. They are heard, and go on counting
        // where they belong.
        if !held.contains(&memory) && !held.iter().all(|m| self.heard.contains(m)) {
            return None;
        }
        self.heard.clear();
        self.at = (self.at + 1) % self.places.len();
        Some(self.places[self.at].0)
    }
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

/// A `--flag` and its value, if it takes one.
type Flag<'a> = (&'a str, Option<&'a str>);

/// Split positional arguments from `--flags`, keeping each flag's value.
/// Take the noise options out of `flags`.
fn noise_options(flags: &mut Vec<Flag<'_>>) -> Result<(bool, Option<f64>), String> {
    let mut blank = false;
    let mut reduce = None;
    for (flag, value) in flags.extract_if(.., |(f, _)| matches!(*f, "--blanker" | "--reduce")) {
        if flag == "--blanker" {
            blank = true;
            continue;
        }
        let db = number(flag, value)?;
        if !(1.0..=30.0).contains(&db) {
            return Err("--reduce must be between 1 and 30".into());
        }
        reduce = Some(db);
    }
    Ok((blank, reduce))
}

fn split_flags<'a>(
    args: &'a [String],
    with_value: &[&str],
    bare: &[&str],
) -> Result<(Vec<&'a String>, Vec<Flag<'a>>), String> {
    let mut positional = Vec::new();
    let mut flags = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if with_value.contains(&arg.as_str()) {
            let value = iter.next().ok_or_else(|| format!("{arg} needs a value"))?;
            flags.push((arg.as_str(), Some(value.as_str())));
        } else if bare.contains(&arg.as_str()) {
            flags.push((arg.as_str(), None));
        } else if arg.starts_with("--") {
            return Err(format!("unknown option {arg}\n{USAGE}"));
        } else {
            positional.push(arg);
        }
    }
    Ok((positional, flags))
}

/// Take `--speed` out of `flags`: how many times real time to run.
fn speed_option(flags: &mut Vec<Flag<'_>>) -> Result<Option<f64>, String> {
    let mut speed = None;
    for (flag, value) in flags.extract_if(.., |(flag, _)| *flag == "--speed") {
        let x = number(flag, value)?;
        if !(0.1..=100.0).contains(&x) {
            return Err("--speed must be between 0.1 and 100".into());
        }
        speed = Some(x);
    }
    Ok(speed)
}

/// A listener on `config` with the squelch and noise options in `flags`.
fn listener(config: ReceiverConfig, mut flags: Vec<Flag<'_>>) -> Result<Listener, String> {
    let (blank, reduce) = noise_options(&mut flags)?;
    let mut gate: Option<(f64, f64)> = None;
    for (flag, value) in flags {
        let g = gate.get_or_insert((8.0, 5.0));
        match flag {
            "--open" => g.0 = number(flag, value)?,
            "--close" => g.1 = number(flag, value)?,
            _ => {}
        }
    }
    let mut listener = Listener::new(config, gate.map(|(open, close)| Squelch::new(open, close)));
    if blank {
        listener = listener.with_blanker();
    }
    if let Some(db) = reduce {
        listener = listener.with_noise_reduction(db);
    }
    Ok(listener)
}

/// One line on something the listener noticed.
fn listen_line(event: &ListenEvent, rate: f64) -> String {
    match event {
        ListenEvent::Opened { at_sample, snr_db } => {
            format!("{} | open | SNR {snr_db:.1} dB", at(*at_sample, rate))
        }
        ListenEvent::Closed { at_sample } => format!("{} | close", at(*at_sample, rate)),
        ListenEvent::Unavailable { at_sample, error } => {
            format!("{} | unavailable | {error}", at(*at_sample, rate))
        }
    }
}

/// Sleep until `samples` of a source at `rate` are due at `speed` times
/// real time.
fn pace(started: std::time::Instant, samples: u64, rate: f64, speed: f64) {
    let due = std::time::Duration::from_secs_f64(samples as f64 / rate / speed);
    if let Some(wait) = due.checked_sub(started.elapsed()) {
        std::thread::sleep(wait);
    }
}

fn number(flag: &str, value: Option<&str>) -> Result<f64, String> {
    value
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{flag} needs a number"))
}

/// Seconds since the start of the capture, for printing.
fn at(sample: u64, rate: f64) -> String {
    format!("{:.3} s", sample as f64 / rate)
}

/// Write one receiver's audio and its timing sidecar.
fn audio(meta: &str, args: &[String]) -> Result<(), String> {
    let (positional, mut flags) = split_flags(
        args,
        &[&["--open", "--close", "--reduce"], &live::OPTIONS[..]].concat(),
        &["--squelch", "--blanker"],
    )?;
    let (data, mem, out) = match positional.as_slice() {
        [mem, out] => (None, *mem, *out),
        [data, mem, out] => (Some(*data), *mem, *out),
        _ => return Err(USAGE.into()),
    };
    let base = out
        .strip_suffix(".wav")
        .ok_or("the audio file name must end in .wav")?;
    let log_path = format!("{base}.json");
    let (memory, grid) = memory(mem, 0)?;
    if grid.is_some() {
        return Err("audio takes FREQ_HZ:WIDTH_HZ:MODE without a grid".into());
    }
    let config = memory.config;
    let input = Input::open_for(
        meta,
        data,
        &mut flags,
        Some(&|rate| {
            Ok(fathomsdr_core::beside(
                config.dial_hz,
                config.bandwidth_hz,
                rate,
            ))
        }),
    )?;
    if input.is_endless() {
        return Err("say how long to listen with --seconds".into());
    }
    let (blank, reduce) = noise_options(&mut flags)?;
    let mut gate: Option<(f64, f64)> = None;
    for (flag, value) in flags {
        let g = gate.get_or_insert((8.0, 5.0));
        match flag {
            "--open" => g.0 = number(flag, value)?,
            "--close" => g.1 = number(flag, value)?,
            _ => {}
        }
    }
    let squelch = gate.map(|(open, close)| Squelch::new(open, close));
    let (name, rate) = (input.name().to_owned(), input.sample_rate());
    let mut listener = Listener::new(config, squelch);
    if blank {
        listener = listener.with_blanker();
    }
    if let Some(db) = reduce {
        listener = listener.with_noise_reduction(db);
    }
    // Find the audio rate from the first tuning before creating files.
    let probe =
        fathomsdr_core::VirtualReceiver::new(config, input.center_hz().unwrap_or(f64::NAN), rate);
    let audio_rate = match probe {
        Ok(rx) => rx.audio_rate(),
        Err(err) => return Err(format!("{mem}: {err}")),
    };
    if (audio_rate - audio_rate.round()).abs() > 1e-6 {
        return Err(format!(
            "the audio rate {audio_rate} Hz is not a whole number; choose a capture rate that divides evenly"
        ));
    }
    let audio_rate = audio_rate.round() as u32;
    let wav_file = std::fs::File::create_new(out).map_err(|err| format!("{out}: {err}"))?;
    let mut wav = WavWriter::new(std::io::BufWriter::new(wav_file), audio_rate)
        .map_err(|err| format!("{out}: {err}"))?;
    let mut lines = vec![format!(
        "{} Hz {} {} Hz | {audio_rate} Hz audio | {}",
        config.dial_hz,
        mode_name(config.demod),
        config.bandwidth_hz,
        squelch.map_or_else(
            || "no squelch".to_owned(),
            |s| format!(
                "squelch open {:.1} dB, close {:.1} dB",
                s.open_db, s.close_db
            )
        )
    )];
    let mut buf = Vec::new();
    for block in input.blocks("") {
        let block = block?;
        buf.clear();
        let events = listener
            .process_block(&block, &mut buf)
            .map_err(|err| format!("{name}: {err}"))?;
        if listener
            .audio_rate()
            .is_some_and(|r| r.round() as u32 != audio_rate)
        {
            return Err(format!(
                "{name}: the capture changed sample rate; record each rate separately"
            ));
        }
        wav.write(&buf).map_err(|err| format!("{out}: {err}"))?;
        for event in events {
            lines.push(match event {
                ListenEvent::Opened { at_sample, snr_db } => {
                    format!("{} | open | SNR {snr_db:.1} dB", at(at_sample, rate))
                }
                ListenEvent::Closed { at_sample } => format!("{} | close", at(at_sample, rate)),
                ListenEvent::Unavailable { at_sample, error } => {
                    format!("{} | unavailable | {error}", at(at_sample, rate))
                }
            });
        }
    }
    buf.clear();
    listener.finish(&mut buf);
    wav.write(&buf).map_err(|err| format!("{out}: {err}"))?;
    wav.finish().map_err(|err| format!("{out}: {err}"))?;
    let log = AudioLog::from_listener(&listener, audio_rate);
    std::fs::write(&log_path, log.to_json()).map_err(|err| format!("{log_path}: {err}"))?;
    lines.push(format!(
        "wrote {:.2} s of audio in {} | {} | {out} and {log_path}",
        log.samples as f64 / f64::from(audio_rate),
        match log.spans.len() {
            1 => "1 run".to_owned(),
            n => format!("{n} runs"),
        },
        if log.complete {
            "complete"
        } else {
            "incomplete: samples lost or passband unavailable"
        }
    ));
    println!("{}", lines.join("\n"));
    Ok(())
}

/// Replace `bytes` with `audio` as 16-bit little-endian samples.
fn s16le(audio: &[f32], bytes: &mut Vec<u8>) {
    bytes.clear();
    for &x in audio {
        let x = if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
        bytes.extend_from_slice(&((x * f32::from(i16::MAX)).round() as i16).to_le_bytes());
    }
}

/// The UTC span a recording covers, from its segment times and data size.
fn recording_span(recording: &Recording, data_path: &str) -> Result<(i128, i128), String> {
    let bytes = std::fs::metadata(data_path)
        .map_err(|err| format!("{data_path}: {err}"))?
        .len();
    let total = bytes / recording.datatype.sample_bytes() as u64;
    let first = recording.segments[0].utc_ns.ok_or_else(|| {
        format!("{data_path}: the recording has no start time to schedule against")
    })?;
    let (end, from) = recording
        .segments
        .iter()
        .rev()
        .find_map(|s| s.utc_ns.map(|t| (t, s.sample_start)))
        .expect("the first segment is timed");
    let tail = total.saturating_sub(from) as f64 / recording.sample_rate;
    Ok((first, end + (tail * 1e9).round() as i128))
}

fn utc(ns: i128) -> String {
    format_utc(ns).unwrap_or_else(|| ns.to_string())
}

/// Copy scheduled windows of a recording into separate recordings.
fn schedule(meta: &str, args: &[String]) -> Result<(), String> {
    let (positional, mut flags) = split_flags(args, &["--station"], &["--check"])?;
    let station = tell::station_option(&mut flags)?;
    let check = !flags.is_empty();
    let (data, plan_path, dir) = match positional.as_slice() {
        [plan, dir] => (None, *plan, *dir),
        [data, plan, dir] => (Some(*data), *plan, *dir),
        _ => return Err(USAGE.into()),
    };
    let text = std::fs::read_to_string(plan_path).map_err(|err| format!("{plan_path}: {err}"))?;
    let plan = Schedule::parse(&text).map_err(|err| format!("{plan_path}: {err}"))?;
    let (recording, data_path) = open_recording(meta, data)?;
    let (from, to) = recording_span(&recording, &data_path)?;
    let name = |o: &fathomsdr_core::Occurrence| {
        format!("{}-{}", plan.entries()[o.entry].name, o.index + 1)
    };
    let mut lines = vec![format!("source {} to {}", utc(from), utc(to))];
    let occurrences = plan.occurrences(from, to);
    for o in &occurrences {
        let e = &plan.entries()[o.entry];
        lines.push(format!(
            "plan {} | {} | {:.3} s | {}",
            name(o),
            utc(o.start_ns),
            (o.end_ns - o.start_ns) as f64 / 1e9,
            e.center_hz
                .map_or_else(|| "any frequency".to_owned(), |hz| format!("{hz} Hz"))
        ));
    }
    for c in plan.conflicts(from, to) {
        lines.push(format!(
            "conflict {} and {} | overlap from {} on different frequencies",
            name(&c.first),
            name(&c.second),
            utc(c.second.start_ns)
        ));
    }
    if check {
        println!("{}", lines.join("\n"));
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|err| format!("{dir}: {err}"))?;
    let dir_path = std::path::Path::new(dir);
    let data_of = |o: &fathomsdr_core::Occurrence| dir_path.join(format!("{}.sigmf-data", name(o)));
    // Refuse before writing anything if an output already exists.
    for o in &occurrences {
        for path in [data_of(o), dir_path.join(format!("{}.sigmf-meta", name(o)))] {
            if path.exists() {
                return Err(format!("{}: already exists", path.display()));
            }
        }
    }
    let file = std::fs::File::open(&data_path).map_err(|err| format!("{data_path}: {err}"))?;
    let datatype = recording.datatype;
    let mut recorder = ScheduledRecorder::new(plan.clone(), datatype, from, to, |o| {
        let path = data_of(o);
        std::fs::File::create_new(&path)
            .map(std::io::BufWriter::new)
            .map_err(|err| std::io::Error::new(err.kind(), format!("{}: {err}", path.display())))
    });
    let reader = BlockReader::new(recording, std::io::BufReader::new(file), 4096);
    let mut outcomes = Vec::new();
    let mut faulty = 0;
    for block in reader {
        let block = block.map_err(|err| format!("{data_path}: {err}"))?;
        outcomes.extend(recorder.process_block(&block).map_err(|e| e.to_string())?);
    }
    outcomes.extend(recorder.finish().map_err(|e| e.to_string())?);
    outcomes.sort_by_key(|o| (o.occurrence.start_ns, o.occurrence.entry));
    let all = outcomes.len();
    for outcome in outcomes {
        faulty += usize::from(!outcome.issues.is_empty());
        let label = name(&outcome.occurrence);
        let status = if outcome.issues.is_empty() {
            "complete".to_owned()
        } else {
            outcome
                .issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        };
        if let Some((_, written)) = &outcome.recording {
            let meta_path = dir_path.join(format!("{label}.sigmf-meta"));
            let text = written
                .to_sigmf_meta()
                .map_err(|err| format!("{}: {err}", meta_path.display()))?;
            std::fs::write(&meta_path, text)
                .map_err(|err| format!("{}: {err}", meta_path.display()))?;
        }
        lines.push(format!(
            "{label} | {} samples | {} captures | {status}",
            outcome.samples,
            outcome
                .recording
                .as_ref()
                .map_or(0, |(_, r)| r.segments.len())
        ));
    }
    println!("{}", lines.join("\n"));
    let text = format!(
        "Schedule into {dir}: {} of {all} recordings are complete",
        all - faulty
    );
    tell::recording(station, faulty == 0, &text, None);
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

#[cfg(test)]
mod usage_tests {
    use super::*;

    #[test]
    fn a_misused_command_shows_its_own_lines() {
        let bogus = run(&["bogus".into()]).unwrap_err();
        assert!(bogus.starts_with("there is no command \"bogus\"\nUsage:"));
        let own = misused("scan");
        assert!(own.contains("  fathomsdr scan RECORDING"));
        assert!(own.contains("--dwell"));
        assert_eq!(own.matches("  fathomsdr ").count(), 1);
    }
}
