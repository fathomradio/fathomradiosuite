// SPDX-License-Identifier: GPL-2.0-or-later

//! Two-station sessions over the simulated channel.
//!
//! [`run_session`] connects two [`Station`]s through the OFDM PHY and
//! one simulated HF channel per direction, sends a file from the first
//! to the second and, optionally, a reply from the second to the first
//! in the same session. Each over is modulated, played through the
//! channel for its direction with a little noise before and after, and
//! demodulated by the other station's receiver, which runs for the
//! whole session as it would on the air. The clock is simulated, so a
//! session runs much faster than real time, and the same settings give
//! the same session every time.
//!
//! The stations decode through a [`ParallelDecoder`], which spreads the
//! codewords of each over across worker threads. The result does not
//! depend on the number of workers.

use std::thread;
use std::time::{Duration, Instant};

use fathommodem_fec::{Decoder, LdpcCode};
use fathommodem_link::exchange::{self, Log, Side};
use fathommodem_link::{
    Callsign, Checkpoint, CodewordDecoder, Event, LinkError, LinkStats, LocalDecoder, Station,
    StationConfig, Transmission,
};
use fathommodem_phy::{PaprControl, Profile, Receiver, RxFrame, Transmitter, AUDIO_RATE};
use fathommodem_sim::{Channel, ChannelConfig, SimError};

use crate::cpu::thread_cpu_time;

/// Decodes the codewords of a batch on several threads.
///
/// Each worker has its own decoder per code. A batch is split into
/// equal runs of codewords, one per worker, so the output is the same
/// as decoding them in order on one thread.
pub struct ParallelDecoder {
    workers: usize,
    max_iterations: u32,
    local: LocalDecoder,
    /// Per code, one decoder per worker.
    decoders: Vec<Vec<Decoder>>,
    worker_cpu: Duration,
    worker_busy: Duration,
}

impl ParallelDecoder {
    /// A decoder with `workers` threads, or the caller's thread alone for
    /// zero or one, running at most `max_iterations` per codeword.
    #[must_use]
    pub fn new(workers: usize, max_iterations: u32) -> Self {
        Self {
            workers,
            max_iterations,
            local: LocalDecoder::new(max_iterations),
            decoders: Vec::new(),
            worker_cpu: Duration::ZERO,
            worker_busy: Duration::ZERO,
        }
    }

    /// Worker threads, zero when decoding on the caller's thread.
    #[must_use]
    pub fn workers(&self) -> usize {
        if self.workers > 1 {
            self.workers
        } else {
            0
        }
    }

    /// CPU time the worker threads have used, where the OS reports it,
    /// and their busy time.
    #[must_use]
    pub fn worker_time(&self) -> (Duration, Duration) {
        (self.worker_cpu, self.worker_busy)
    }
}

impl CodewordDecoder for ParallelDecoder {
    fn decode(&mut self, code: &LdpcCode, llrs: &[f32], info: &mut [u8], ok: &mut [bool]) {
        let count = ok.len();
        if self.workers <= 1 || count < 2 {
            self.local.decode(code, llrs, info, ok);
            return;
        }
        let i = match self
            .decoders
            .iter()
            .position(|d| d.first().is_some_and(|d| d.code() == code))
        {
            Some(i) => i,
            None => {
                let decoder = Decoder::new(code).with_max_iterations(self.max_iterations);
                self.decoders.push(vec![decoder; self.workers]);
                self.decoders.len() - 1
            }
        };
        let n = code.codeword_bits();
        let k = code.info_bytes();
        let per = count.div_ceil(self.workers);
        let times: Vec<(Option<Duration>, Duration)> = thread::scope(|scope| {
            let handles: Vec<_> = self.decoders[i]
                .iter_mut()
                .zip(llrs.chunks(per * n))
                .zip(info.chunks_mut(per * k).zip(ok.chunks_mut(per)))
                .map(|((decoder, llrs), (info, ok))| {
                    scope.spawn(move || {
                        let cpu = thread_cpu_time();
                        let start = Instant::now();
                        for ((word, out), ok) in
                            llrs.chunks_exact(n).zip(info.chunks_exact_mut(k)).zip(ok)
                        {
                            *ok = decoder.decode(word, out).is_ok_and(|r| r.converged);
                        }
                        let busy = start.elapsed();
                        let cpu = cpu.and_then(|c| thread_cpu_time().map(|d| d - c));
                        (cpu, busy)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("decoder thread"))
                .collect()
        });
        for (cpu, busy) in times {
            self.worker_cpu += cpu.unwrap_or(busy);
            self.worker_busy += busy;
        }
    }
}

/// Settings of a simulated session.
#[derive(Clone, Debug)]
pub struct SessionConfig {
    /// Channel for both directions; each gets its own random state.
    pub channel: ChannelConfig,
    /// Seed for both channels. Must be non-zero.
    pub seed: u64,
    /// Calling station: sends the file and asks to end the session.
    pub caller: StationConfig,
    /// Called station: receives the file and sends the reply.
    pub called: StationConfig,
    /// Decoder threads per station; zero decodes on the caller's thread.
    pub decode_workers: usize,
    /// Most LDPC iterations per codeword.
    pub max_iterations: u32,
    /// Peak-to-average power control of both transmitters.
    pub papr: PaprControl,
    /// Whether the receivers notch strong carriers out of the band.
    pub notch: bool,
    /// Lose every over after this many until both stations give up, then
    /// start both again and have the caller resume the session. Uses on-air
    /// version 4.
    pub interrupt_after: Option<usize>,
    /// Give up after this much simulated time, in milliseconds.
    pub limit_ms: u64,
}

impl SessionConfig {
    /// A session between N0CALL and K1AMXT over `channel`.
    #[must_use]
    pub fn new(channel: ChannelConfig, seed: u64) -> Self {
        let call = |c| Callsign::new(c).expect("example call");
        Self {
            channel,
            seed,
            caller: StationConfig::new(call("N0CALL")),
            called: StationConfig::new(call("K1AMXT")),
            decode_workers: 0,
            max_iterations: 20,
            papr: PaprControl::default(),
            notch: true,
            interrupt_after: None,
            limit_ms: 3_600_000,
        }
    }
}

/// Where the time went, on the thread that ran the session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SessionTiming {
    /// Building frames and modulating them.
    pub transmit: Duration,
    /// The channel simulator.
    pub channel: Duration,
    /// The PHY receivers.
    pub demodulate: Duration,
    /// The link layer, including LDPC decoding on this thread.
    pub link: Duration,
    /// CPU time of this thread, where the OS reports it.
    pub cpu: Option<Duration>,
    /// CPU time of the decoder threads, or their busy time.
    pub decode_workers_cpu: Duration,
    /// Wall-clock time of the whole run.
    pub wall: Duration,
}

impl SessionTiming {
    /// CPU time of the modem: everything but the channel simulator.
    #[must_use]
    pub fn modem_cpu(&self) -> Duration {
        let here = self
            .cpu
            .unwrap_or(self.transmit + self.channel + self.demodulate + self.link);
        here.saturating_sub(self.channel) + self.decode_workers_cpu
    }
}

/// What a simulated session did.
#[derive(Clone, Debug)]
pub struct SessionResult {
    /// Every over.
    pub log: Log,
    /// Events at the caller, with the simulated time each was taken.
    pub caller_events: Vec<(u64, Event)>,
    /// Events at the called station, with their times.
    pub called_events: Vec<(u64, Event)>,
    /// Counters at the caller.
    pub caller_stats: LinkStats,
    /// Counters at the called station.
    pub called_stats: LinkStats,
    /// Whether the called station got the file and the caller the reply,
    /// byte for byte.
    pub delivered: bool,
    /// Simulated time from the first connect request until the caller
    /// heard the file confirmed, in milliseconds.
    pub forward_ms: Option<u64>,
    /// Simulated time from the first connect request until the called
    /// station heard the reply confirmed, in milliseconds.
    pub reply_ms: Option<u64>,
    /// Simulated time from the first connect request until both were
    /// confirmed, in milliseconds.
    pub transfer_ms: Option<u64>,
    /// Audio both stations sent, in seconds.
    pub airtime_s: f64,
    /// Time spent, by part.
    pub timing: SessionTiming,
}

impl SessionResult {
    /// Bits per second of session time, handshake included, for `bytes`
    /// carried in both directions together.
    #[must_use]
    pub fn goodput_bps(&self, bytes: usize) -> Option<f64> {
        self.transfer_ms
            .map(|ms| bytes as f64 * 8.0 * 1000.0 / ms.max(1) as f64)
    }
}

/// Error from a simulated session.
#[derive(Debug)]
pub enum SessionError {
    /// The channel settings are invalid.
    Sim(SimError),
    /// The link settings are invalid.
    Link(LinkError),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sim(e) => e.fmt(f),
            Self::Link(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SessionError {}

/// Token of an interrupted simulated session.
const SIM_TOKEN: u64 = 0xFA74;

/// Noise played before and after each over, in audio samples.
const PAD: usize = AUDIO_RATE as usize / 4;

/// One direction: a channel and the receiver at its far end.
struct Path {
    channel: Channel,
    receiver: Receiver,
    audio: Vec<f32>,
    frames: Vec<RxFrame>,
}

impl Path {
    fn new(
        config: &ChannelConfig,
        power: f64,
        seed: u64,
        profile: Profile,
        notch: bool,
    ) -> Result<Self, SimError> {
        let mut receiver = Receiver::new(profile);
        receiver.set_notch(notch);
        Ok(Self {
            channel: Channel::new(config, power, seed)?,
            receiver,
            audio: Vec::new(),
            frames: Vec::new(),
        })
    }
}

/// The simulated air between the stations.
struct Air {
    transmitter: Transmitter,
    paths: [Path; 2],
    timing: SessionTiming,
    airtime_s: f64,
}

impl Air {
    fn pass(&mut self, side: Side, over: &Transmission) -> Vec<RxFrame> {
        let start = Instant::now();
        let mut tx = Vec::new();
        for frame in &over.frames {
            self.transmitter
                .modulate(&frame.header, &frame.bits, &mut tx)
                .expect("the link builds valid frames");
        }
        self.airtime_s += tx.len() as f64 / f64::from(AUDIO_RATE);
        let mut input = vec![0.0f64; PAD];
        input.extend(tx.iter().map(|&x| f64::from(x)));
        input.resize(input.len() + PAD, 0.0);
        let modulated = Instant::now();
        self.timing.transmit += modulated - start;

        let path = &mut self.paths[match side {
            Side::A => 0,
            Side::B => 1,
        }];
        let rx = path.channel.process(&input);
        let passed = Instant::now();
        self.timing.channel += passed - modulated;

        path.audio.clear();
        path.audio.extend(rx.iter().map(|&x| x as f32));
        path.receiver.push(&path.audio, &mut path.frames);
        self.timing.demodulate += passed.elapsed();
        std::mem::take(&mut path.frames)
    }
}

/// A seed for stream `n` of `seed`, never zero.
fn stream_seed(seed: u64, n: u64) -> u64 {
    let mut x = seed ^ n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    x.max(1)
}

/// Mean square of the transmitter's output for a typical frame: one of
/// the most robust data mode on the 2300 Hz profile. Channel SNRs are
/// set against it.
fn reference_power(papr: PaprControl) -> f64 {
    let profile = Profile::WIDE_2300;
    let mode = fathommodem_link::MODES
        .iter()
        .find(|m| m.profile == profile.id)
        .expect("a mode on the 2300 Hz profile");
    let header = mode.header(0);
    let bits: Vec<bool> = (0..header.payload_bits())
        .map(|i| (i * 7 + i / 3) % 5 < 2)
        .collect();
    let mut tx = Transmitter::new(profile, papr);
    let mut audio = Vec::new();
    tx.modulate(&header, &bits, &mut audio).expect("frame");
    audio
        .iter()
        .map(|&x| f64::from(x) * f64::from(x))
        .sum::<f64>()
        / audio.len() as f64
}

/// Bytes the events say arrived, in order.
fn arrived(events: &[(u64, Event)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (_, e) in events {
        if let Event::Received { data, .. } = e {
            out.extend_from_slice(data);
        }
    }
    out
}

/// When the other station confirmed the first `bytes` of the stream.
fn confirmed_at(events: &[(u64, Event)], bytes: usize) -> Option<u64> {
    events.iter().find_map(|(t, e)| match e {
        Event::Delivered { bytes: n, .. } if *n >= bytes as u64 => Some(*t),
        Event::Resumed { sent, .. } if *sent as usize >= bytes => Some(*t),
        _ => None,
    })
}

/// Send `data` from the caller to the called station and, in the same
/// session, `reply` back once the session is up. The caller asks to
/// end the session at the start, so it ends once both have gone
/// through.
///
/// # Errors
///
/// If the channel or station settings are invalid, or the data is too
/// long.
pub fn run_session(
    config: &SessionConfig,
    data: &[u8],
    reply: &[u8],
) -> Result<SessionResult, SessionError> {
    let wall = Instant::now();
    let cpu_start = thread_cpu_time();
    let profile = Profile::WIDE_2300;
    let power = reference_power(config.papr);
    // A sample clock offset is between the two sound cards, so the
    // called station hears the caller's clock off the other way.
    let reverse = ChannelConfig {
        clock_ppm: -config.channel.clock_ppm,
        ..config.channel.clone()
    };
    let paths = [
        Path::new(
            &config.channel,
            power,
            stream_seed(config.seed, 1),
            profile,
            config.notch,
        )
        .map_err(SessionError::Sim)?,
        Path::new(
            &reverse,
            power,
            stream_seed(config.seed, 2),
            profile,
            config.notch,
        )
        .map_err(SessionError::Sim)?,
    ];
    let resumable = config.interrupt_after.is_some();
    let settings = [config.caller, config.called].map(|station| StationConfig {
        resumable,
        ..station
    });
    let start = |i: usize| Station::new(settings[i]).map_err(SessionError::Link);
    let (mut a, mut b) = (start(0)?, start(1)?);
    if resumable {
        a.connect_resumable(config.called.call, SIM_TOKEN)
    } else {
        a.connect(config.called.call)
    }
    .map_err(SessionError::Link)?;
    a.send(data).map_err(SessionError::Link)?;
    a.disconnect();
    if reply.len() > fathommodem_link::station::MAX_TRANSFER_BYTES {
        return Err(SessionError::Link(LinkError::TooLong));
    }
    let mut air = Air {
        transmitter: Transmitter::new(profile, config.papr),
        paths,
        timing: SessionTiming::default(),
        airtime_s: 0.0,
    };
    let mut decoder = ParallelDecoder::new(config.decode_workers, config.max_iterations);
    let mut caller_events = Vec::new();
    let mut called_events = Vec::new();
    let mut reply_queued = reply.is_empty();
    let mut caller_stats = LinkStats::default();
    let mut called_stats = LinkStats::default();
    let mut log = Log::default();
    let mut left = config.interrupt_after;
    loop {
        let interrupting = left.is_some();
        let part = exchange::run_with(
            &mut a,
            &mut b,
            log.end_ms,
            config.limit_ms,
            &mut |side, over| {
                let heard = air.pass(side, over);
                match &mut left {
                    Some(0) => return Vec::new(),
                    Some(left) => *left -= 1,
                    None => {}
                }
                heard
            },
            &mut decoder,
            &mut |a, b, now| {
                caller_events.extend(a.take_events().into_iter().map(|e| (now, e)));
                called_events.extend(b.take_events().into_iter().map(|e| (now, e)));
                if !reply_queued && b.is_connected() {
                    reply_queued = b.send(reply).is_ok();
                }
            },
        );
        log.overs.extend(part.overs);
        log.end_ms = part.end_ms;
        log.timed_out = part.timed_out;
        let end = log.end_ms;
        caller_events.extend(a.take_events().into_iter().map(|e| (end, e)));
        called_events.extend(b.take_events().into_iter().map(|e| (end, e)));
        caller_stats.add(a.stats());
        called_stats.add(b.stats());
        if !interrupting || log.timed_out || a.checkpoints().is_empty() {
            break;
        }
        // Both programs start again with only what they saved.
        left = None;
        for (i, station) in [&mut a, &mut b].into_iter().enumerate() {
            let mut fresh = start(i)?;
            for kept in station.checkpoints() {
                fresh.keep(Checkpoint::from_bytes(&kept.to_bytes()).expect("just saved"));
            }
            *station = fresh;
        }
        a.resume(config.called.call, SIM_TOKEN)
            .map_err(SessionError::Link)?;
        a.disconnect();
    }
    let delivered = arrived(&called_events) == data && arrived(&caller_events) == reply;
    let forward_ms = if data.is_empty() {
        Some(0)
    } else {
        confirmed_at(&caller_events, data.len())
    };
    let reply_ms = if reply.is_empty() {
        Some(0)
    } else {
        confirmed_at(&called_events, reply.len())
    };
    let transfer_ms = match (forward_ms, reply_ms) {
        (Some(f), Some(r)) if delivered => Some(f.max(r)),
        _ => None,
    };
    let mut timing = air.timing;
    let (worker_cpu, _) = decoder.worker_time();
    timing.decode_workers_cpu = worker_cpu;
    timing.wall = wall.elapsed();
    timing.cpu = cpu_start.and_then(|c| thread_cpu_time().map(|d| d - c));
    timing.link = timing
        .wall
        .saturating_sub(timing.transmit + timing.channel + timing.demodulate);
    Ok(SessionResult {
        log,
        caller_events,
        called_events,
        caller_stats,
        called_stats,
        delivered,
        forward_ms: forward_ms.filter(|_| delivered),
        reply_ms: reply_ms.filter(|_| delivered),
        transfer_ms,
        airtime_s: air.airtime_s,
        timing,
    })
}

#[cfg(test)]
mod tests {
    use super::{run_session, ParallelDecoder, SessionConfig};
    use fathommodem_fec::{BlockSize, LdpcCode, Rate};
    use fathommodem_link::{CodewordDecoder, Event, LocalDecoder, OverKind};
    use fathommodem_sim::{ChannelConfig, Profile};

    fn file(len: usize) -> Vec<u8> {
        let mut x = 12_345u32;
        (0..len)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            })
            .collect()
    }

    #[test]
    fn parallel_decoding_matches_one_thread() {
        let code = LdpcCode::new(Rate::R2_3, BlockSize::Long);
        let n = code.codeword_bits();
        let count = 7;
        let mut x = 99u32;
        let llrs: Vec<f32> = (0..n * count)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                ((x >> 16) % 200) as f32 / 10.0 - 6.0
            })
            .collect();
        let mut info1 = vec![0u8; count * code.info_bytes()];
        let mut ok1 = vec![false; count];
        LocalDecoder::new(20).decode(&code, &llrs, &mut info1, &mut ok1);
        for workers in [2, 3, 4] {
            let mut info = vec![0u8; count * code.info_bytes()];
            let mut ok = vec![false; count];
            ParallelDecoder::new(workers, 20).decode(&code, &llrs, &mut info, &mut ok);
            assert_eq!(info, info1);
            assert_eq!(ok, ok1);
        }
    }

    #[test]
    fn a_file_crosses_a_fading_channel_through_the_phy() {
        let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
        channel.fading = Some(Profile::Moderate.params());
        channel.snr_db = Some(15.0);
        channel.offset_hz = 7.0;
        let mut config = SessionConfig::new(channel, 5);
        config.decode_workers = 2;
        let data = file(6000);
        let result = run_session(&config, &data, &[]).unwrap();
        assert!(result.delivered, "{:?}", result.log);
        assert!(result.transfer_ms.is_some());
        assert!(result
            .caller_events
            .iter()
            .any(|(_, e)| matches!(e, Event::Disconnected { .. })));
        // Same settings, any number of decoder threads: the same session.
        config.decode_workers = 0;
        let again = run_session(&config, &data, &[]).unwrap();
        assert_eq!(again.log, result.log);
        assert_eq!(again.called_stats, result.called_stats);
    }

    #[test]
    fn a_reply_comes_back_in_the_same_session_through_the_phy() {
        let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
        channel.fading = Some(Profile::Good.params());
        channel.snr_db = Some(12.0);
        let config = SessionConfig::new(channel, 11);
        let data = file(4000);
        let reply: Vec<u8> = file(3000).into_iter().map(|x| !x).collect();
        let result = run_session(&config, &data, &reply).unwrap();
        assert!(result.delivered, "{:?}", result.log);
        let forward = result.forward_ms.unwrap();
        let back = result.reply_ms.unwrap();
        assert!(forward > 0 && back > 0);
        assert_eq!(result.transfer_ms, Some(forward.max(back)));
        assert!(result.caller_stats.turns >= 1);
        assert!(result.called_stats.turns >= 1);
        assert_eq!(
            result
                .log
                .overs
                .iter()
                .filter(|o| o.kind == OverKind::Connect)
                .count(),
            1
        );
    }

    #[test]
    fn an_interrupted_session_is_resumed_through_the_phy() {
        let mut channel = ChannelConfig::clean(fathommodem_phy::AUDIO_RATE);
        channel.fading = Some(Profile::Moderate.params());
        channel.snr_db = Some(12.0);
        let mut config = SessionConfig::new(channel, 5);
        config.interrupt_after = Some(12);
        let data = file(12_000);
        let reply: Vec<u8> = file(3000).into_iter().map(|x| !x).collect();
        let result = run_session(&config, &data, &reply).unwrap();
        assert!(result.delivered, "{:?}", result.log);
        assert!(result.transfer_ms.is_some());
        let failures = |events: &[(u64, Event)]| {
            events
                .iter()
                .filter(|(_, e)| matches!(e, Event::Failed { .. }))
                .count()
        };
        assert_eq!(failures(&result.caller_events), 1);
        assert_eq!(failures(&result.called_events), 1);
        // It went on from what had arrived, not from the start.
        let went_on = result.caller_events.iter().find_map(|(_, e)| match e {
            Event::Resumed { sent, .. } => Some(*sent as usize),
            _ => None,
        });
        assert!(went_on.is_some_and(|n| n > 0 && n < data.len()));
    }
}
