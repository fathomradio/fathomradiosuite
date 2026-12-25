//! `fathomdigital listen`: decode live audio, receive only.
//!
//! Audio comes from a sound device or from a receive stream another Fathom
//! program offers on loopback. `--save` keeps the text too. Nothing here opens a radio, so it cannot key
//! one.

use std::io::Write;
use std::net::SocketAddr;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fathom_stream::{Event, Payload, StreamClient, StreamRequest};
use fathomdigital_audio::{input_devices, open_input, output_devices, samples_for, SpscRing};
use fathomdigital_core::SampleRate;

use crate::capture::{self, Capture, Tee};
use crate::keyboard::{io_err, Reader, MODE_USAGE};

pub const USAGE: &str = "\
usage: fathomdigital devices
       fathomdigital listen [--input NAME] [--seconds N] [--save FILE] [--find [rtty|psk|tones] | MODE OPTIONS]
       fathomdigital listen --stream [127.0.0.1:7312] [--seconds N] [--save FILE] [--find [rtty|psk|tones] | MODE OPTIONS]
";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the ring is emptied.
const POLL: Duration = Duration::from_millis(20);

/// Something that turns live audio into printed lines.
pub(crate) trait Listener {
    fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut dyn Write,
    ) -> Result<(), String>;
    /// Start over after a retune or a gap.
    fn reset(&mut self, out: &mut dyn Write) -> Result<(), String>;
    /// The audio has ended.
    fn finish(&mut self, out: &mut dyn Write) -> Result<(), String>;
}

enum Source {
    Device(Option<String>),
    Stream(SocketAddr),
    /// The stream with this name, wherever it is now.
    Named(String),
}

/// `devices`: the sound devices `listen --input` takes.
pub fn devices(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    if !args.is_empty() {
        return Err(usage());
    }
    for (label, found) in [("input", input_devices()), ("output", output_devices())] {
        for device in found.map_err(|e| e.to_string())? {
            let mark = if device.is_default { "\tdefault" } else { "" };
            writeln!(out, "{label}\t{}{mark}", device.label).map_err(io_err)?;
        }
    }
    Ok(())
}

/// `listen`: print text as it is decoded, until the source ends.
pub fn listen(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (file, rest) = capture::take(args)?;
    let (mut reader, rest) = Reader::take(&rest, true)?;
    let chosen = parse(&rest)?;
    let Some(file) = file else {
        return hear(&mut reader, chosen, out);
    };
    let capture = Capture::open(&file, "rx")?;
    let mut both = Tee { out, capture };
    let result = hear(&mut reader, chosen, &mut both);
    result.and(both.capture.finish())
}

/// Read a sound device or a receive stream, chosen as `listen` does.
pub(crate) fn hear_args(
    listener: &mut dyn Listener,
    args: &[String],
    out: &mut dyn Write,
) -> Option<Result<(), String>> {
    let chosen = parse(args).ok()?;
    Some(hear(listener, chosen, out))
}

fn hear(
    listener: &mut dyn Listener,
    (source, limit): (Source, Option<Duration>),
    out: &mut dyn Write,
) -> Result<(), String> {
    match source {
        Source::Device(name) => from_device(listener, name.as_deref(), limit, out),
        Source::Stream(addr) => from_stream(listener, addr, limit, out),
        Source::Named(name) => {
            let addr = find(&name).map_err(|e| format!("--stream: {e}"))?;
            from_stream(listener, addr, limit, out)
        }
    }
}

fn usage() -> String {
    format!("{USAGE}{MODE_USAGE}")
}

fn parse(args: &[String]) -> Result<(Source, Option<Duration>), String> {
    let (mut source, mut limit) = (None, None);
    let mut args = args.iter().peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--seconds" => {
                let seconds = args.next().and_then(|n| n.parse().ok()).ok_or_else(usage)?;
                limit = Some(Duration::from_secs(seconds));
            }
            "--input" if source.is_none() => {
                let name = args.next().ok_or_else(usage)?;
                source = Some(Source::Device(Some(name.clone())));
            }
            "--stream" if source.is_none() => {
                source = Some(match args.next_if(|next| !next.starts_with("--")) {
                    Some(text) => match text.parse() {
                        Ok(addr) => Source::Stream(addr),
                        Err(_) => Source::Named(text.clone()),
                    },
                    None => Source::Stream(fathom_stream::default_addr()),
                });
            }
            _ => return Err(usage()),
        }
    }
    Ok((source.unwrap_or(Source::Device(None)), limit))
}

/// The address of the stream with this name.
fn find(name: &str) -> Result<SocketAddr, String> {
    let dir = fathom_stream::streams_dir().ok_or("this user has no data folder")?;
    fathom_stream::find_stream(&dir, name)
        .map(|one| one.addr)
        .map_err(|e| e.to_string())
}

fn from_device(
    listener: &mut dyn Listener,
    name: Option<&str>,
    limit: Option<Duration>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let ring = Arc::new(SpscRing::new(samples_for(SampleRate::HZ_48K, 1_000)));
    let stream = open_input(name, Arc::clone(&ring)).map_err(|e| e.to_string())?;
    let rate = SampleRate::new(stream.format().sample_rate_hz).ok_or("the device has no rate")?;
    eprintln!(
        "listening to {} at {} Hz",
        stream.format().device,
        rate.hz()
    );
    let started = Instant::now();
    let mut lost = 0;
    let mut block = vec![0.0; 4096];
    loop {
        // Looked at before the ring, so what arrived before a fault is decoded.
        let fault = stream.fault();
        let done = limit.is_some_and(|limit| started.elapsed() >= limit);
        loop {
            let n = ring.pop_slice(&mut block);
            if n == 0 {
                break;
            }
            listener.push(&block[..n], rate, out)?;
        }
        if stream.dropped() > lost {
            eprintln!("{} samples lost", stream.dropped() - lost);
            lost = stream.dropped();
        }
        if let Some(fault) = fault {
            return Err(fault);
        }
        if done {
            return listener.finish(out);
        }
        thread::sleep(POLL);
    }
}

fn from_stream(
    listener: &mut dyn Listener,
    addr: SocketAddr,
    limit: Option<Duration>,
    out: &mut dyn Write,
) -> Result<(), String> {
    let request = StreamRequest::new("FathomDigital", Payload::Audio);
    let mut client = StreamClient::connect(addr, &request, CONNECT_TIMEOUT)
        .map_err(|e| format!("audio stream at {addr}: {e}"))?;
    let rate = SampleRate::new(client.agreement().sample_rate).ok_or("the stream has no rate")?;
    eprintln!("listening to the stream at {addr}, {} Hz", rate.hz());
    if let Some(limit) = limit {
        let close = client.closer().map_err(io_err)?;
        thread::spawn(move || {
            thread::sleep(limit);
            close();
        });
    }
    let started = Instant::now();
    let mut epoch = None;
    let ended = loop {
        match client.next_event() {
            Ok(Some(Event::Block(block))) => {
                // What was half received belongs to another signal or time.
                if block.discontinuity || epoch.is_some_and(|epoch| epoch != block.epoch) {
                    listener.reset(out)?;
                }
                epoch = Some(block.epoch);
                listener.push(&block.values, rate, out)?;
            }
            Ok(Some(Event::Gap { samples, .. })) => {
                eprintln!("{samples} samples lost");
                listener.reset(out)?;
            }
            Ok(Some(Event::Ended(reason))) => break Ok(reason),
            Ok(None) => break Ok("the source closed the stream".into()),
            Err(e) => break Err(e.to_string()),
        }
    };
    listener.finish(out)?;
    if limit.is_some_and(|limit| started.elapsed() >= limit) {
        return Ok(());
    }
    eprintln!("stream ended: {}", ended?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use fathom_stream::{Block, StreamOffer, StreamServer};
    use fathomdigital_modes::rtty::{RttyConfig, RttyEncoder, RttySpeed};

    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    fn signal(text: &str) -> Vec<f32> {
        use fathomdigital_core::ModeEncoder;
        let mut pcm = Vec::new();
        RttyEncoder::new(RttyConfig::new(RttySpeed::Baud45))
            .encode(text, SampleRate::HZ_12K, &mut pcm)
            .unwrap();
        pcm
    }

    #[test]
    fn a_stream_is_decoded_across_a_retune() {
        let offer = StreamOffer::new(Payload::Audio, 12_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let addr = server.local_addr().to_string();
        let source = thread::spawn(move || {
            assert!(server.wait_for_clients(1, Duration::from_secs(5)));
            let first = signal("CQ DE N0CALL");
            // The retune cuts the first signal off in the middle of a character.
            let cut = first.len() - 12_000 / 3;
            let mut at = 0;
            for (epoch, pcm) in [(1, &first[..cut]), (2, &signal("FN31 K")[..])] {
                for (n, values) in pcm.chunks(1200).enumerate() {
                    server
                        .publish(Block {
                            epoch,
                            start_sample: at,
                            center_hz: None,
                            utc_ns: None,
                            gain_db: None,
                            clipped: 0,
                            discontinuity: n == 0,
                            payload: Payload::Audio,
                            values: values.to_vec(),
                        })
                        .unwrap();
                    at += values.len() as u64;
                    // Slower than the queue can fill, far faster than real time.
                    thread::sleep(Duration::from_millis(2));
                }
            }
            server.end("done");
            server.drain(Duration::from_secs(5));
        });
        let mut out = Vec::new();
        listen(&args(&["--stream", &addr]), &mut out).unwrap();
        source.join().unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), "CQ DE N0CALFN31 K\n");
    }

    #[test]
    fn live_periods_follow_the_clock() {
        let offer = StreamOffer::new(Payload::Audio, 12_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let addr = server.local_addr().to_string();
        let source = thread::spawn(move || {
            use fathomdigital_core::ModeEncoder;
            use fathomdigital_modes::ft::{FtEncoder, FtMode};
            assert!(server.wait_for_clients(1, Duration::from_secs(5)));
            let mut pcm = Vec::new();
            FtEncoder::new(FtMode::Ft4, 1_000.0)
                .encode("CQ K1ABC FN31", SampleRate::HZ_12K, &mut pcm)
                .unwrap();
            // Whatever the time is, the audio is where it belongs in its period.
            let started = Instant::now();
            let first = crate::packet::now_ms();
            for n in 0..150u64 {
                let at = first + n as i64 * 100;
                let from = (at.rem_euclid(7_500) * 12) as usize;
                let values = (0..1_200).map(|k| pcm[(from + k) % pcm.len()]).collect();
                server
                    .publish(Block {
                        epoch: 1,
                        start_sample: n * 1_200,
                        center_hz: None,
                        utc_ns: None,
                        gain_db: None,
                        clipped: 0,
                        discontinuity: n == 0,
                        payload: Payload::Audio,
                        values,
                    })
                    .unwrap();
                let next = Duration::from_millis((n + 1) * 100);
                thread::sleep(next.saturating_sub(started.elapsed()));
            }
            server.end("done");
            server.drain(Duration::from_secs(5));
        });
        let mut out = Vec::new();
        listen(&args(&["--stream", &addr, "--mode", "ft4"]), &mut out).unwrap();
        source.join().unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!((1..=2).contains(&out.lines().count()), "{out}");
        for line in out.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let off: f32 = parts[2].trim_end_matches(" s").parse().unwrap();
            assert!(off.abs() <= 0.2, "{line}");
            assert!(["00", "07", "15", "22", "30", "37", "45", "52"].contains(&&parts[0][6..]));
            assert_eq!(parts[4], "CQ K1ABC FN31");
        }
    }

    #[test]
    fn heard_text_is_saved_as_well() {
        let offer = StreamOffer::new(Payload::Audio, 12_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let addr = server.local_addr().to_string();
        let source = thread::spawn(move || {
            assert!(server.wait_for_clients(1, Duration::from_secs(5)));
            for (n, values) in signal("CQ DE N0CALL\r\nFN31 K").chunks(1200).enumerate() {
                server
                    .publish(Block {
                        epoch: 1,
                        start_sample: n as u64 * 1200,
                        center_hz: None,
                        utc_ns: None,
                        gain_db: None,
                        clipped: 0,
                        discontinuity: n == 0,
                        payload: Payload::Audio,
                        values: values.to_vec(),
                    })
                    .unwrap();
                thread::sleep(Duration::from_millis(2));
            }
            server.end("done");
            server.drain(Duration::from_secs(5));
        });
        let file = std::env::temp_dir().join(format!("fathomdigital-rx-{}", std::process::id()));
        let name = file.display().to_string();
        let mut out = Vec::new();
        listen(&args(&["--stream", &addr, "--save", &name]), &mut out).unwrap();
        source.join().unwrap();
        let saved = std::fs::read_to_string(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let text: Vec<_> = saved
            .lines()
            .map(|l| l.split_once(" UTC\t").unwrap().1)
            .collect();
        assert_eq!(text, ["rx\tCQ DE N0CALL", "rx\tFN31 K"]);
        assert!(String::from_utf8(out).unwrap().contains("CQ DE N0CALL"));
    }

    #[test]
    fn a_time_limit_ends_a_quiet_stream() {
        let offer = StreamOffer::new(Payload::Audio, 12_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let addr = server.local_addr().to_string();
        let mut out = Vec::new();
        listen(&args(&["--stream", &addr, "--seconds", "1"]), &mut out).unwrap();
        assert_eq!(out, b"\n");
        out.clear();
        let find = ["--stream", &addr, "--seconds", "1", "--find"];
        listen(&args(&find), &mut out).unwrap();
        assert!(out.is_empty());
    }

    #[test]
    fn only_loopback_streams_that_carry_audio_are_used() {
        let mut out = Vec::new();
        let refused = listen(&args(&["--stream", "192.0.2.1:7312"]), &mut out);
        assert!(refused.unwrap_err().contains("loopback"));

        let offer = StreamOffer::new(Payload::Iq, 48_000);
        let server = StreamServer::bind("127.0.0.1:0".parse().unwrap(), vec![offer]).unwrap();
        let addr = server.local_addr().to_string();
        let refused = listen(&args(&["--stream", &addr]), &mut out);
        assert!(refused.unwrap_err().contains("audio is not offered"));

        for bad in [
            &["--input"][..],
            &["--seconds", "x"],
            &["--stream", "--input", "a"],
            &["x"],
        ] {
            assert!(listen(&args(bad), &mut out).is_err(), "{bad:?}");
        }
        assert!(out.is_empty());
    }
}
