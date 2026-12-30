//! `fathomsdr serve`: a recording's I/Q and one receiver's audio as receive
//! streams for programs on this computer. The I/Q can also come from a live
//! receiver, and `fathomsdr radios` serves several at once. Receive-only:
//! nothing here can transmit.

use std::time::{Duration, Instant};

use fathom_stream::{name_stream, streams_dir, Listing, Payload, StreamOffer, StreamServer};
use fathomsdr_core::{iq_block, AudioFeed, VirtualReceiver};

use crate::live::{Input, OPTIONS};
use crate::{listen_line, listener, memory, mode_name, pace, speed_option, split_flags, USAGE};

fn whole_rate(rate: f64, what: &str) -> Result<u32, String> {
    if rate.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(&rate) {
        return Ok(rate as u32);
    }
    Err(format!("{what} rate of {rate} Hz is not a whole number"))
}

/// A stream that is offered and not yet sent.
struct Serving {
    /// The radio's name, written before each line when there are several.
    label: String,
    input: Input,
    rate: f64,
    clients: usize,
    speed: Option<f64>,
    feed: Option<AudioFeed>,
    server: StreamServer,
    /// Listed for as long as it is kept.
    _listing: Option<Listing>,
}

pub fn serve(meta: &str, args: &[String]) -> Result<(), String> {
    prepare(meta, args, None)?.run()
}

/// `fathomsdr radios FILE`: every radio in the file, each on its own thread.
/// None starts unless all can. After that, one that fails leaves the others
/// running.
pub fn radios(path: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|err| format!("{path}: {err}"))?;
    let listed = parse_radios(&text).map_err(|err| format!("{path}: {err}"))?;
    let ready = listed
        .iter()
        .map(|(name, args)| {
            prepare(&args[0], &args[1..], Some(name)).map_err(|err| {
                // The usage is of no help for a line in a file.
                let err = if err == USAGE { "too many words" } else { &err };
                format!("{path}: {name}: {err}")
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let running: Vec<_> = ready
        .into_iter()
        .map(|one| {
            let label = one.label.clone();
            std::thread::spawn(move || {
                let ended = one.run();
                if let Err(err) = &ended {
                    eprintln!("{label}{err}");
                }
                ended.is_ok()
            })
        })
        .collect();
    let all = running.len();
    let ended_well = running
        .into_iter()
        .filter_map(|thread| thread.join().ok())
        .filter(|ok| *ok)
        .count();
    match all - ended_well {
        0 => Ok(()),
        bad => Err(format!("{bad} of {all} radios failed")),
    }
}

/// Each radio's name and the arguments of its `serve`, from lines such as
/// `40 m = live:sound --center 7050000 --rate-in 96000`. A `#` starts a
/// comment line, and double quotes keep a value with spaces together.
fn parse_radios(text: &str) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut radios: Vec<(String, Vec<String>)> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = |why: &str| format!("line {}: {why}", number + 1);
        let (name, rest) = line
            .split_once('=')
            .ok_or_else(|| bad("write NAME = and what to serve"))?;
        let name = name.trim();
        let args = words(rest).ok_or_else(|| bad("a quote is not closed"))?;
        if name.is_empty() || args.is_empty() {
            return Err(bad("write NAME = and what to serve"));
        }
        if args.iter().any(|arg| arg == "--as") {
            return Err(bad("the name before = takes the place of --as"));
        }
        if radios.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) {
            return Err(bad(&format!("there are two radios {name}")));
        }
        radios.push((name.to_owned(), args));
    }
    if radios.is_empty() {
        return Err("there is no radio in it".into());
    }
    Ok(radios)
}

/// The words of a line. None when a quote is not closed.
fn words(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quoted = false;
    for c in line.chars() {
        if c == '"' {
            quoted = !quoted;
            word.get_or_insert_default();
        } else if c.is_whitespace() && !quoted {
            words.extend(word.take());
        } else {
            word.get_or_insert_default().push(c);
        }
    }
    words.extend(word);
    (!quoted).then_some(words)
}

/// Open the source and offer it. `radio` names one of several.
fn prepare(meta: &str, args: &[String], radio: Option<&str>) -> Result<Serving, String> {
    let (positional, mut flags) = split_flags(
        args,
        &[
            &[
                "--listen",
                "--as",
                "--clients",
                "--open",
                "--close",
                "--speed",
                "--reduce",
            ],
            &OPTIONS[..],
        ]
        .concat(),
        &["--squelch", "--blanker"],
    )?;
    let is_receiver = |arg: &str| memory(arg, 0).is_ok();
    let (data, receiver) = match positional.as_slice() {
        [] => (None, None),
        [one] if is_receiver(one) || !std::path::Path::new(one).exists() => (None, Some(*one)),
        [one] => (Some(*one), None),
        [data, receiver] => (Some(*data), Some(*receiver)),
        _ => return Err(USAGE.into()),
    };
    let mut addr = None;
    let mut called = radio.map(str::to_owned);
    let mut clients = 1;
    for (flag, value) in
        flags.extract_if(.., |(f, _)| matches!(*f, "--listen" | "--clients" | "--as"))
    {
        let value = value.unwrap_or_default();
        let bad = || format!("invalid {flag} {value}");
        if flag == "--listen" {
            addr = Some(value.parse().map_err(|_| bad())?);
        } else if flag == "--as" {
            called = Some(value.to_owned());
        } else {
            clients = value
                .parse()
                .ok()
                .filter(|n| (1..=fathom_stream::MAX_CLIENTS).contains(n))
                .ok_or_else(bad)?;
        }
    }
    // One with a name is found by it, so any free port will do.
    let addr = addr.unwrap_or_else(|| {
        let mut usual = fathom_stream::default_addr();
        if called.is_some() {
            usual.set_port(0);
        }
        usual
    });
    let speed = speed_option(&mut flags)?;
    if radio.is_some() && flags.iter().any(|(flag, _)| *flag == "--control") {
        return Err("--control is for one receiver, with serve".into());
    }
    let input = Input::open(meta, data, &mut flags)?;
    if input.is_live() && speed.is_some() {
        return Err("a live receiver has its own speed".into());
    }
    let config = match receiver {
        None if !flags.is_empty() => {
            return Err(format!("{} needs a receiver", flags[0].0));
        }
        None => None,
        Some(arg) => {
            let (memory, grid) = memory(arg, 0)?;
            if grid.is_some() {
                return Err("serve takes FREQ_HZ:WIDTH_HZ:MODE without a grid".into());
            }
            Some(memory.config)
        }
    };

    let rate = input.sample_rate();
    let mut offers = vec![StreamOffer::new(
        Payload::Iq,
        whole_rate(rate, "the capture's")?,
    )];
    let mut lines = vec![format!("I/Q at {rate} S/s")];
    let mut feed = None;
    if let Some(config) = config {
        // The audio rate depends only on the receiver and the capture rate.
        let audio_rate = VirtualReceiver::new(config, config.dial_hz, rate)
            .map_err(|err| err.to_string())?
            .audio_rate();
        offers.push(StreamOffer::new(
            Payload::Audio,
            whole_rate(audio_rate, "the audio")?,
        ));
        lines.push(format!(
            "audio at {audio_rate} Hz from {} Hz {} {} Hz",
            config.dial_hz,
            mode_name(config.demod),
            config.bandwidth_hz
        ));
        feed = Some(AudioFeed::new(listener(config, flags)?));
    }
    let server = StreamServer::bind(addr, offers).map_err(|err| format!("{addr}: {err}"))?;
    let listing = called
        .map(|name| {
            let dir = streams_dir().ok_or("this user has no data folder")?;
            lines.push(format!("named {name}"));
            name_stream(&dir, &name, "FathomSDR", &server).map_err(|err| err.to_string())
        })
        .transpose()?;
    let label = radio.map_or_else(String::new, |name| format!("{name}: "));
    println!(
        "{label}serving on {} | {}",
        server.local_addr(),
        lines.join(" | ")
    );
    Ok(Serving {
        label,
        input,
        rate,
        clients,
        speed,
        feed,
        server,
        _listing: listing,
    })
}

impl Serving {
    /// Wait for the clients and send until the source ends.
    fn run(self) -> Result<(), String> {
        let Self {
            label,
            input,
            rate,
            clients,
            speed,
            mut feed,
            server,
            _listing,
        } = self;
        let (name, live) = (input.name().to_owned(), input.is_live());
        println!("{label}waiting for {clients} client(s)");
        while !server.wait_for_clients(clients, Duration::from_secs(3600)) {}

        let started = Instant::now();
        let mut sent = 0u64;
        let run = || -> Result<(), String> {
            let mut audio = Vec::new();
            for block in input.blocks(&label) {
                let block = block?;
                server
                    .publish(iq_block(&block))
                    .map_err(|e| e.to_string())?;
                if let Some(feed) = &mut feed {
                    for event in feed
                        .process_block(&block, &mut audio)
                        .map_err(|err| format!("{name}: {err}"))?
                    {
                        println!("{label}{}", listen_line(&event, rate));
                    }
                    for block in audio.drain(..) {
                        server.publish(block).map_err(|e| e.to_string())?;
                    }
                }
                sent += block.samples.len() as u64;
                if !live {
                    pace(started, sent, rate, speed.unwrap_or(1.0));
                }
            }
            Ok(())
        };
        let result = run();
        for client in server.clients() {
            println!(
                "{label}{} | {} | lost {} blocks",
                client.agreement.client,
                match client.agreement.payload {
                    Payload::Iq => "I/Q",
                    Payload::Audio => "audio",
                },
                client.dropped_blocks
            );
        }
        server.end(match &result {
            Ok(()) if live => "the receiver was stopped".to_owned(),
            Ok(()) => "the recording ended".to_owned(),
            Err(err) => err.clone(),
        });
        server.drain(Duration::from_secs(5));
        result?;
        println!("{label}served {:.2} s", sent as f64 / rate);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_names_each_radio_and_what_it_serves() {
        let text = "# shack\n\n40 m = live:sound=\"USB Audio, 1\" --center dial --rate-in 96000\n\
                    old=net.sigmf-meta 7106000:3000:am\n";
        let radios = parse_radios(text).unwrap();
        assert_eq!(radios.len(), 2);
        assert_eq!(radios[0].0, "40 m");
        assert_eq!(
            radios[0].1,
            [
                "live:sound=USB Audio, 1",
                "--center",
                "dial",
                "--rate-in",
                "96000"
            ]
        );
        assert_eq!(radios[1].1, ["net.sigmf-meta", "7106000:3000:am"]);
    }

    #[test]
    fn a_line_that_cannot_be_read_is_named() {
        for (text, why) in [
            ("", "no radio"),
            ("a = x\nlive:test", "line 2: write NAME"),
            ("= live:test", "line 1: write NAME"),
            ("a =", "line 1: write NAME"),
            ("a = live:sound=\"USB", "quote is not closed"),
            ("a = x --as b", "--as"),
            ("a = x\n\nA = y", "line 3: there are two radios A"),
        ] {
            let err = parse_radios(text).unwrap_err();
            assert!(err.contains(why), "{text:?}: {err}");
        }
    }
}
