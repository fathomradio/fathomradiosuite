//! `fathomsdr pipe`: one receiver's audio, or its filtered I/Q, as raw
//! samples for a decoder in another program. They go to standard output or
//! to a UDP port on this computer. The I/Q comes from a recording or a live
//! receiver.

use std::io::{self, BufWriter, ErrorKind, StdoutLock, Write};
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};

use fathom_dsp::Resampler;
use fathomsdr_core::{
    beside, follow, Block, Control, Iq, ListenError, Listener, ReceiverConfig, ReceiverError,
    VirtualReceiver,
};

use crate::control::Turn;
use crate::live::{Input, OPTIONS};
use crate::{
    at, listen_line, listener, memory, mode_name, number, pace, s16le, speed_option, split_flags,
    USAGE,
};

/// Bytes in one datagram: small enough for any link, and whole frames.
const DATAGRAM: usize = 960;

/// Where the samples come from.
enum Tap {
    Audio(Box<Listener>),
    Iq {
        config: ReceiverConfig,
        rx: Option<Box<VirtualReceiver>>,
        out: Vec<Iq>,
        /// The passband did not fit the last block.
        unavailable: bool,
        lost: bool,
    },
}

impl Tap {
    fn channels(&self) -> usize {
        match self {
            Self::Audio(_) => 1,
            Self::Iq { .. } => 2,
        }
    }

    /// Append one block's samples to `values`, returning lines to show.
    fn process(&mut self, block: &Block, values: &mut Vec<f32>) -> Result<Vec<String>, String> {
        let rate = block.sample_rate;
        match self {
            Self::Audio(listener) => Ok(listener
                .process_block(block, values)
                .map_err(|err| err.to_string())?
                .iter()
                .map(|event| listen_line(event, rate))
                .collect()),
            Self::Iq {
                config,
                rx,
                out,
                unavailable,
                lost,
            } => {
                out.clear();
                // The first block has nothing before it to lose.
                *lost |= block.discontinuity && rx.is_some();
                let result = match rx {
                    Some(rx) => rx.process_block_iq(block, out),
                    None => {
                        let center = block
                            .center_hz
                            .ok_or_else(|| ListenError::UnknownCenter.to_string())?;
                        VirtualReceiver::new(*config, center, rate)
                            .and_then(|new| rx.insert(Box::new(new)).process_block_iq(block, out))
                    }
                };
                values.extend(out.iter().flatten());
                match result {
                    Ok(()) => {
                        *unavailable = false;
                        Ok(Vec::new())
                    }
                    Err(error @ ReceiverError::OutsideCapture { .. }) => {
                        *lost = true;
                        *rx = None;
                        let first = !std::mem::replace(unavailable, true);
                        let line =
                            format!("{} | unavailable | {error}", at(block.start_sample, rate));
                        Ok(first.then_some(line).into_iter().collect())
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
        }
    }

    /// Turn the dial, from the next block on.
    fn turn(&mut self, dial_hz: f64) {
        match self {
            Self::Audio(listener) => listener.turn(dial_hz),
            Self::Iq { config, rx, .. } => {
                config.dial_hz = dial_hz;
                *rx = None;
            }
        }
    }

    fn config(&self) -> &ReceiverConfig {
        match self {
            Self::Audio(listener) => listener.config(),
            Self::Iq { config, .. } => config,
        }
    }

    fn complete(&self) -> bool {
        match self {
            Self::Audio(listener) => listener.complete(),
            Self::Iq { lost, .. } => !lost,
        }
    }
}

/// A dial to turn to once the capture has moved. Until then the old one is
/// heard.
struct Next {
    dial_hz: f64,
    from: Option<f64>,
    to: f64,
}

/// Follows the operator's dial, and moves the capture when it has to.
#[derive(Default)]
struct Following {
    next: Option<Next>,
    muted: bool,
}

impl Following {
    fn turn(&mut self, turn: Turn, tap: &mut Tap, block: &Block, control: &Control) {
        let dial_hz = match turn {
            Turn::Mute(muted) => {
                self.muted = muted;
                eprintln!("{}", if muted { "muted" } else { "heard again" });
                return;
            }
            Turn::Dial(hz) => hz,
        };
        let mut wanted = *tap.config();
        wanted.dial_hz = dial_hz;
        // On its way elsewhere, it is judged by where it will be.
        let coming = self.next.as_ref().map(|next| next.to);
        let Some(center) = coming.or(block.center_hz) else {
            eprintln!("not changed: {}", ListenError::UnknownCenter);
            return;
        };
        let to = match follow(&wanted, center, block.sample_rate) {
            None => {
                eprintln!("dial {dial_hz} Hz");
                center
            }
            Some(to) => match control.try_tune(to) {
                Ok(to) => {
                    eprintln!("dial {dial_hz} Hz | the capture moves to {to} Hz");
                    to
                }
                Err(why) => {
                    eprintln!("not changed: {why}");
                    return;
                }
            },
        };
        self.next = Some(Next {
            dial_hz,
            from: block.center_hz,
            to,
        });
    }

    /// Before each block.
    fn arrive(&mut self, tap: &mut Tap, block: &Block) {
        // The operator can have moved it elsewhere since.
        let moved = |next: &mut Next| {
            block.center_hz != next.from
                || block.center_hz.is_some_and(|hz| (hz - next.to).abs() < 1.0)
        };
        if let Some(next) = self.next.take_if(moved) {
            tap.turn(next.dial_hz);
        }
    }
}

/// Where the samples go.
enum Sink {
    Stdout(BufWriter<StdoutLock<'static>>),
    Udp { socket: UdpSocket, dropped: u64 },
}

impl Sink {
    fn udp(to: SocketAddr) -> Result<Self, String> {
        if !to.ip().is_loopback() {
            return Err(format!(
                "{to} is not loopback; --udp stays on this computer"
            ));
        }
        let from: SocketAddr = if to.is_ipv4() {
            (Ipv4Addr::LOCALHOST, 0).into()
        } else {
            (std::net::Ipv6Addr::LOCALHOST, 0).into()
        };
        UdpSocket::bind(from)
            .and_then(|socket| {
                socket.connect(to)?;
                // A full buffer drops the datagram. The source never waits.
                socket.set_nonblocking(true)?;
                Ok(Self::Udp { socket, dropped: 0 })
            })
            .map_err(|err| format!("{to}: {err}"))
    }

    /// Returns false when the reader has gone and the pipe is done.
    fn write(&mut self, bytes: &[u8], flush: bool) -> Result<bool, String> {
        match self {
            Self::Stdout(out) => {
                let result =
                    out.write_all(bytes)
                        .and_then(|()| if flush { out.flush() } else { Ok(()) });
                match result {
                    Ok(()) => Ok(true),
                    // The decoder closed its input: stop quietly.
                    Err(err) if err.kind() == ErrorKind::BrokenPipe => Ok(false),
                    Err(err) => Err(format!("standard output: {err}")),
                }
            }
            Self::Udp { socket, dropped } => {
                for datagram in bytes.chunks(DATAGRAM) {
                    match socket.send(datagram) {
                        Ok(_) => {}
                        // Nothing is listening yet, or it is too slow.
                        Err(err)
                            if matches!(
                                err.kind(),
                                ErrorKind::ConnectionRefused
                                    | ErrorKind::ConnectionReset
                                    | ErrorKind::WouldBlock
                            ) =>
                        {
                            *dropped += 1;
                        }
                        Err(err) => return Err(format!("UDP: {err}")),
                    }
                }
                Ok(true)
            }
        }
    }
}

/// Resamples interleaved channels.
struct Rates {
    each: Vec<Resampler>,
    one: Vec<f32>,
    out: Vec<Vec<f32>>,
}

impl Rates {
    fn new(from: u32, to: u32, channels: usize) -> Result<Self, String> {
        Ok(Self {
            each: (0..channels)
                .map(|_| Resampler::new(from, to).map_err(|err| err.to_string()))
                .collect::<Result<_, _>>()?,
            one: Vec::new(),
            out: vec![Vec::new(); channels],
        })
    }

    fn process(&mut self, values: &mut Vec<f32>) {
        let channels = self.each.len();
        for (c, resampler) in self.each.iter_mut().enumerate() {
            self.one.clear();
            self.one.extend(values.iter().skip(c).step_by(channels));
            self.out[c].clear();
            resampler.process(&self.one, &mut self.out[c]);
        }
        values.clear();
        for i in 0..self.out[0].len() {
            values.extend(self.out.iter().map(|channel| channel[i]));
        }
    }
}

pub fn pipe(meta: &str, args: &[String]) -> Result<(), String> {
    let (positional, mut flags) = split_flags(
        args,
        &[
            &[
                "--open", "--close", "--speed", "--reduce", "--rate", "--udp",
            ],
            &OPTIONS[..],
        ]
        .concat(),
        &["--squelch", "--blanker", "--fixed-level"],
    )?;
    let (data, spec) = match positional.as_slice() {
        [spec] => (None, *spec),
        [data, spec] => (Some(*data), *spec),
        _ => return Err(USAGE.into()),
    };
    let iq = spec.strip_suffix(":iq");
    // Filtered I/Q is centred on the frequency, as AM is.
    let (memory, grid) = match iq {
        Some(rest) => memory(&format!("{rest}:am"), 0)?,
        None => memory(spec, 0)?,
    };
    if grid.is_some() {
        return Err("pipe takes FREQ_HZ:WIDTH_HZ:MODE without a grid".into());
    }
    let mut config = memory.config;
    let mut speed = speed_option(&mut flags)?;
    let mut wanted = None;
    let mut sink = None;
    for (flag, value) in flags.extract_if(.., |(f, _)| matches!(*f, "--rate" | "--udp")) {
        if flag == "--udp" {
            let value = value.unwrap_or_default();
            let to = value
                .parse()
                .map_err(|_| format!("invalid --udp {value}"))?;
            sink = Some(Sink::udp(to)?);
            continue;
        }
        let hz = number(flag, value)?;
        if hz.fract() != 0.0 || !(2.0 * config.bandwidth_hz..=384_000.0).contains(&hz) {
            return Err(format!(
                "--rate must be a whole number from {} (twice the width) to 384000",
                2.0 * config.bandwidth_hz
            ));
        }
        wanted = Some(hz as u32);
    }
    let beside = |rate| Ok(beside(config.dial_hz, config.bandwidth_hz, rate));
    let input = Input::open_for(meta, data, &mut flags, Some(&beside))?;
    let live = input.is_live();
    if live && speed.is_some() {
        return Err("a live receiver has its own speed".into());
    }
    let udp = sink.is_some();
    if udp && speed.is_none() && !live {
        speed = Some(1.0);
    }
    if let Some(flag) = flags.first().filter(|_| iq.is_some()) {
        return Err(format!("{} applies to audio, not I/Q", flag.0));
    }

    let (name, rate) = (input.name().to_owned(), input.sample_rate());
    if let Some(hz) = wanted {
        config.audio_rate_hz = f64::from(hz).min(rate);
    }
    // The receiver's rate depends only on its settings and the capture rate.
    let native = VirtualReceiver::new(config, config.dial_hz, rate)
        .map_err(|err| format!("{name}: {err}"))?
        .audio_rate();
    let mut tap = match iq {
        Some(_) => Tap::Iq {
            config,
            rx: None,
            out: Vec::new(),
            unavailable: false,
            lost: false,
        },
        None => {
            let fixed = flags.extract_if(.., |(f, _)| *f == "--fixed-level").count() > 0;
            let mut listener = listener(config, flags)?;
            if !fixed {
                listener = listener.with_auto_level();
            }
            Tap::Audio(Box::new(listener))
        }
    };
    let mut rates = match wanted {
        Some(hz) if f64::from(hz) != native => Some(Rates::new(native as u32, hz, tap.channels())?),
        _ => None,
    };
    let out_rate = wanted.map_or(native, f64::from);
    let mut sink = sink.unwrap_or_else(|| Sink::Stdout(BufWriter::new(io::stdout().lock())));
    eprintln!(
        "{} Hz {} {} Hz | raw s16le {} at {out_rate} Hz {}",
        config.dial_hz,
        if iq.is_some() {
            "I/Q"
        } else {
            mode_name(config.demod)
        },
        config.bandwidth_hz,
        if iq.is_some() {
            "stereo, I then Q,"
        } else {
            "mono"
        },
        match &sink {
            Sink::Stdout(_) => "on standard output".to_owned(),
            Sink::Udp { socket, .. } => format!(
                "to UDP {}",
                socket.peer_addr().map_err(|err| err.to_string())?
            ),
        }
    );

    let started = std::time::Instant::now();
    let mut source_samples = 0u64;
    let mut frames = 0u64;
    let mut values = Vec::new();
    let mut bytes = Vec::new();
    let mut send = |values: &mut Vec<f32>, sink: &mut Sink, flush| {
        if let Some(rates) = &mut rates {
            rates.process(values);
        }
        s16le(values, &mut bytes);
        sink.write(&bytes, flush)
    };
    let (blocks, control, turns) = input.turned_blocks();
    let mut following = Following::default();
    for block in blocks {
        let block = block?;
        if let Some(control) = &control {
            for turn in turns.try_iter() {
                following.turn(turn, &mut tap, &block, control);
            }
        }
        following.arrive(&mut tap, &block);
        values.clear();
        for line in tap
            .process(&block, &mut values)
            .map_err(|err| format!("{name}: {err}"))?
        {
            eprintln!("{line}");
        }
        if following.muted {
            // Only what is heard. The squelch goes on and tells.
            values.fill(0.0);
        }
        frames += (values.len() / tap.channels()) as u64;
        if !send(&mut values, &mut sink, live || speed.is_some())? {
            return Ok(());
        }
        // Pace by the capture's own sample count, not the audio kept, so a
        // closed squelch still takes its time.
        source_samples += block.samples.len() as u64;
        if let Some(x) = speed {
            pace(started, source_samples, rate, x);
        }
    }
    if let Tap::Audio(listener) = &mut tap {
        values.clear();
        listener.finish(&mut values);
        frames += values.len() as u64;
        if !send(&mut values, &mut sink, true)? {
            return Ok(());
        }
    }
    if !sink.write(&[], true)? {
        return Ok(());
    }
    if let Sink::Udp { dropped, .. } = sink {
        if dropped > 0 {
            eprintln!("{dropped} datagrams were not taken");
        }
    }
    eprintln!(
        "piped {:.2} s of {} | {}",
        frames as f64 / native,
        if iq.is_some() { "I/Q" } else { "audio" },
        if tap.complete() {
            "complete"
        } else {
            "incomplete: samples lost or passband unavailable"
        }
    );
    Ok(())
}
