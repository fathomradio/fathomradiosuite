//! `fathomsdr serve`: a recording's I/Q and one receiver's audio as receive
//! streams for programs on this computer. The I/Q can also come from a live
//! receiver. Receive-only: nothing here can transmit.

use std::time::{Duration, Instant};

use fathom_stream::{name_stream, streams_dir, Payload, StreamOffer, StreamServer};
use fathomsdr_core::{iq_block, AudioFeed, VirtualReceiver};

use crate::live::{Input, OPTIONS};
use crate::{listen_line, listener, memory, mode_name, pace, speed_option, split_flags, USAGE};

fn whole_rate(rate: f64, what: &str) -> Result<u32, String> {
    if rate.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(&rate) {
        return Ok(rate as u32);
    }
    Err(format!("{what} rate of {rate} Hz is not a whole number"))
}

pub fn serve(meta: &str, args: &[String]) -> Result<(), String> {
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
    let mut called = None;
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

    let (name, live, rate) = (
        input.name().to_owned(),
        input.is_live(),
        input.sample_rate(),
    );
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
    // Listed for as long as it is kept.
    let _listing = called
        .map(|name| {
            let dir = streams_dir().ok_or("this user has no data folder")?;
            lines.push(format!("named {name}"));
            name_stream(&dir, &name, "FathomSDR", &server).map_err(|err| err.to_string())
        })
        .transpose()?;
    println!("serving on {} | {}", server.local_addr(), lines.join(" | "));
    println!("waiting for {clients} client(s)");
    while !server.wait_for_clients(clients, Duration::from_secs(3600)) {}

    let started = Instant::now();
    let mut sent = 0u64;
    let run = || -> Result<(), String> {
        let mut audio = Vec::new();
        for block in input.blocks() {
            let block = block?;
            server
                .publish(iq_block(&block))
                .map_err(|e| e.to_string())?;
            if let Some(feed) = &mut feed {
                for event in feed
                    .process_block(&block, &mut audio)
                    .map_err(|err| format!("{name}: {err}"))?
                {
                    println!("{}", listen_line(&event, rate));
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
            "{} | {} | lost {} blocks",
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
    println!("served {:.2} s", sent as f64 / rate);
    Ok(())
}
