// SPDX-License-Identifier: GPL-2.0-or-later

//! VBAN audio, from "VBAN Protocol Specifications", revision 15, by VB-Audio
//! Software. Its licensing part lets anyone use the audio protocol with PCM
//! formats. The compressed kinds are not part of that and are not read.
//!
//! Each UDP packet begins with 28 octets that name the stream and its format.
//! A stream is known by its name and the address it comes from. The packets
//! are counted, but they carry no time.

use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use fathom_stream::{Listing, StreamClient};

use crate::assemble::{Assembler, Counts, Piece, MOST_SILENCE};
use crate::net::{self, Own};
use crate::run::{close_on_stop, next_block, open_stream, Mouth, Output, Say, Watch, POLL, SILENT};
use crate::sdp::plain;
use crate::{to_octets, Coding};

/// The port that is used when none is named.
pub const PORT: u16 = 6_980;
const HEADER: usize = 28;
/// Longest name of a stream.
const NAME: usize = 16;
/// Most samples of a channel in one packet.
const MOST_SAMPLES: usize = 256;
/// A sender that gives this many packets the same number does not count them.
const UNCOUNTED: u32 = 8;
/// Most things that are told about or listed, so that a stranger cannot fill
/// the memory.
const MOST_TOLD: usize = 200;

/// Samples a second, in the order of their index.
const RATES: [u32; 21] = [
    6_000, 12_000, 24_000, 48_000, 96_000, 192_000, 384_000, 8_000, 16_000, 32_000, 64_000,
    128_000, 256_000, 512_000, 11_025, 22_050, 44_100, 88_200, 176_400, 352_800, 705_600,
];

/// How a sample is written, the lowest octet first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    U8,
    I16,
    I24,
    I32,
    F32,
    F64,
}

impl Kind {
    /// In the order of their index.
    const ALL: [Self; 6] = [
        Self::U8,
        Self::I16,
        Self::I24,
        Self::I32,
        Self::F32,
        Self::F64,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::U8 => "8-bit",
            Self::I16 => "16-bit",
            Self::I24 => "24-bit",
            Self::I32 => "32-bit",
            Self::F32 => "32-bit float",
            Self::F64 => "64-bit float",
        }
    }

    fn octets(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn read(self, at: &[u8]) -> f32 {
        let value = match (self, at) {
            (Self::U8, &[a]) => (f32::from(a) - 128.0) / 128.0,
            (Self::I16, &[a, b]) => f32::from(i16::from_le_bytes([a, b])) / 32_768.0,
            (Self::I24, &[a, b, c]) => i32::from_le_bytes([0, a, b, c]) as f32 / 2_147_483_648.0,
            (Self::I32, &[a, b, c, d]) => i32::from_le_bytes([a, b, c, d]) as f32 / 2_147_483_648.0,
            (Self::F32, &[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
            (Self::F64, &[a, b, c, d, e, f, g, h]) => {
                f64::from_le_bytes([a, b, c, d, e, f, g, h]) as f32
            }
            _ => 0.0,
        };
        if value.is_nan() {
            0.0
        } else {
            value.clamp(-1.0, 1.0)
        }
    }
}

/// The format of a packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Format {
    pub kind: Kind,
    pub rate: u32,
    /// 1 to 256.
    pub channels: u16,
}

/// The samples of a packet, as they were sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Audio<'a> {
    pub format: Format,
    octets: &'a [u8],
}

impl Audio<'_> {
    /// One channel, counted from 0. Nothing when there is no such channel.
    #[must_use]
    pub fn channel(&self, channel: u16) -> Vec<f32> {
        let long = self.format.kind.octets();
        let at = usize::from(channel) * long;
        self.octets
            .chunks_exact(long * usize::from(self.format.channels))
            .filter_map(|frame| frame.get(at..at + long))
            .map(|sample| self.format.kind.read(sample))
            .collect()
    }
}

/// One packet of the audio protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packet<'a> {
    pub name: String,
    /// Rises by one with each packet of a stream.
    pub number: u32,
    /// The audio, or why it cannot be read.
    pub audio: Result<Audio<'a>, String>,
}

impl<'a> Packet<'a> {
    /// Nothing when the octets are no VBAN packet with audio.
    #[must_use]
    pub fn read(bytes: &'a [u8]) -> Option<Self> {
        let (head, octets) = bytes.split_at_checked(HEADER)?;
        // The three top bits name the kind of protocol, and 0 is audio.
        if &head[..4] != b"VBAN" || head[4] >> 5 != 0 {
            return None;
        }
        let name = head[8..24].split(|octet| *octet == 0).next()?;
        Some(Self {
            name: String::from_utf8_lossy(name).into_owned(),
            number: u32::from_le_bytes([head[24], head[25], head[26], head[27]]),
            audio: read_audio(head, octets),
        })
    }
}

fn read_audio<'a>(head: &[u8], octets: &'a [u8]) -> Result<Audio<'a>, String> {
    if head[7] >> 4 != 0 {
        return Err("compressed audio, and only PCM is read".into());
    }
    let kind = match head[7] & 0x0F {
        6 => return Err("samples of 12 bits, which are not read".into()),
        7 => return Err("samples of 10 bits, which are not read".into()),
        n => Kind::ALL.get(usize::from(n)),
    };
    let rate = RATES.get(usize::from(head[4] & 0x1F));
    let (Some(&kind), Some(&rate)) = (kind, rate) else {
        return Err("a format that VBAN does not define".into());
    };
    let format = Format {
        kind,
        rate,
        channels: u16::from(head[6]) + 1,
    };
    let samples = usize::from(head[5]) + 1;
    if octets.len() != samples * usize::from(format.channels) * kind.octets() {
        return Err("packets that are not as long as they say".into());
    }
    Ok(Audio { format, octets })
}

/// A packet with one channel.
fn write(name: &str, number: u32, rate: u8, coding: Coding, values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + 3 * values.len());
    out.extend(b"VBAN");
    out.push(rate);
    out.push((values.len() - 1) as u8);
    out.push(0);
    // 8, 16 and 24 bits have the numbers 0, 1 and 2.
    out.push(coding.octets() as u8 - 1);
    out.extend(name.as_bytes());
    out.resize(24, 0);
    out.extend(number.to_le_bytes());
    out.extend(to_octets(values, coding, false));
    out
}

/// A name that fits a packet.
fn check_name(name: &str) -> Result<(), String> {
    let plain = |c: char| c == ' ' || c.is_ascii_graphic();
    if (1..=NAME).contains(&name.len()) && name.chars().all(plain) {
        Ok(())
    } else {
        Err(format!(
            "a VBAN stream has a name of 1 to {NAME} plain letters, digits and signs"
        ))
    }
}

fn channels_text(n: u16) -> String {
    format!("{n} channel{}", if n == 1 { "" } else { "s" })
}

/// What to receive.
#[derive(Debug, Clone)]
pub struct Receive {
    pub own: Own,
    pub port: u16,
    /// The name of the stream, as its sender has it.
    pub name: String,
    /// Hear this sender only.
    pub from: Option<IpAddr>,
    pub rate: u32,
    /// Counts from 0.
    pub channel: u16,
    pub stream: SocketAddr,
}

pub struct Receiver {
    want: Receive,
    socket: UdpSocket,
    output: Output,
}

impl Receiver {
    pub fn bind(want: Receive) -> Result<Self, String> {
        want.own.check(None)?;
        check_name(&want.name)?;
        if let Some(from) = want.from {
            net::one(from)?;
        }
        index_of(want.rate)?;
        let output = Output::bind(want.stream, want.rate)?;
        let socket = listen(want.own, want.port)?;
        Ok(Self {
            want,
            socket,
            output,
        })
    }

    /// Where the apps read it.
    #[must_use]
    pub fn stream(&self) -> SocketAddr {
        self.output.addr()
    }

    /// List the stream under `name` for as long as the result is kept.
    pub fn name(&self, dir: &Path, name: &str) -> Result<Listing, String> {
        self.output.name(dir, name)
    }

    /// The port the audio is expected at.
    pub fn port(&self) -> u16 {
        self.socket
            .local_addr()
            .map_or(self.want.port, |at| at.port())
    }

    pub fn run(&mut self, stop: &AtomicBool, say: Say<'_>) -> Result<Counts, String> {
        let want = &self.want;
        let mut order = Assembler::counting(want.rate);
        let mut count = Count::default();
        let mut watch = Watch::new();
        let mut told = HashSet::new();
        let mut pieces = Vec::new();
        let mut buffer = vec![0; 65_536];
        while !stop.load(Ordering::SeqCst) {
            let wait = order.due().map_or(POLL, |due| {
                due.saturating_duration_since(Instant::now()).min(POLL)
            });
            let got = net::receive(&self.socket, &mut buffer, wait)
                .map_err(|e| format!("the network stopped: {e}"))?;
            let now = Instant::now();
            let packet = got.and_then(|(n, from)| {
                let from = from.ip();
                let ours = net::near(from) && want.from.is_none_or(|only| only == from);
                Some((Packet::read(&buffer[..n]).filter(|_| ours)?, from))
            });
            if let Some((packet, from)) = packet {
                match samples_for(want, &packet) {
                    Ok(samples) => {
                        watch.heard(now);
                        let source = number_of(from);
                        let number = count.number(source, packet.number);
                        order.push(source, number, 0, samples, now, &mut pieces);
                        if pieces.contains(&Piece::Start) {
                            say(format!("Hearing `{}` from {from}", want.name));
                        }
                    }
                    Err(why) => {
                        let text = format!("{from} sends {why}");
                        if told.len() < MOST_TOLD && told.insert(text.clone()) {
                            say(text);
                        }
                    }
                }
            }
            order.poll(now, &mut pieces);
            for piece in pieces.drain(..) {
                self.output.put(piece);
            }
            watch.check(&order.counts(), want.rate, now, || silent_text(want), say);
        }
        self.output.end("stopped");
        Ok(order.counts())
    }
}

fn listen(own: Own, port: u16) -> Result<UdpSocket, String> {
    net::listen(own, port, &[], false).map_err(|e| {
        format!("cannot listen on {own} port {port}: {e}. Each stream that is received needs a port of its own")
    })
}

/// The wanted channel, or what is sent in its place.
fn samples_for(want: &Receive, packet: &Packet<'_>) -> Result<Vec<f32>, String> {
    let name = plain(&packet.name);
    if packet.name != want.name {
        return Err(format!(
            "the stream `{name}`, and `{}` is expected",
            want.name
        ));
    }
    let audio = packet
        .audio
        .as_ref()
        .map_err(|why| format!("`{name}` with {why}"))?;
    let Format { rate, channels, .. } = audio.format;
    if rate != want.rate {
        return Err(format!(
            "`{name}` at {rate} Hz, and {} is expected. Start again with its rate",
            want.rate
        ));
    }
    if want.channel >= channels {
        return Err(format!(
            "`{name}` with {}, and channel {} is expected",
            channels_text(channels),
            want.channel + 1
        ));
    }
    Ok(audio.channel(want.channel))
}

/// A number that tells senders apart, from their address.
fn number_of(ip: IpAddr) -> u32 {
    match ip {
        IpAddr::V4(ip) => ip.into(),
        IpAddr::V6(ip) => {
            let ip = u128::from(ip);
            (ip ^ ip >> 32 ^ ip >> 64 ^ ip >> 96) as u32
        }
    }
}

/// The numbers of the packets. The description calls them optional, so a
/// sender that always gives the same one is counted here.
#[derive(Default)]
struct Count {
    last: Option<(u32, u32)>,
    same: u32,
    own: u16,
}

impl Count {
    fn number(&mut self, source: u32, number: u32) -> u16 {
        if self.last.replace((source, number)) == Some((source, number)) {
            self.same = self.same.saturating_add(1);
        } else {
            self.same = 0;
        }
        self.own = self.own.wrapping_add(1);
        if self.same >= UNCOUNTED {
            self.own
        } else {
            number as u16
        }
    }
}

fn silent_text(want: &Receive) -> String {
    let from = want
        .from
        .map_or(String::new(), |from| format!(" from {from}"));
    format!(
        "Nothing of `{}`{from} for {} s. The sender must be on and send to {} port {}, and this computer's firewall must let that UDP port in from the private network",
        want.name,
        SILENT.as_secs(),
        want.own,
        want.port
    )
}

/// A stream that comes to this computer.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Found {
    pub from: IpAddr,
    pub name: String,
    /// Its format, or why it cannot be read.
    pub format: Result<Format, String>,
}

impl std::fmt::Display for Found {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: `{}`, ", self.from, plain(&self.name))?;
        match &self.format {
            Ok(one) => write!(
                f,
                "{} at {} Hz, {}",
                one.kind.name(),
                one.rate,
                channels_text(one.channels)
            ),
            Err(why) => f.write_str(why),
        }
    }
}

/// Hear which streams come to a port. Each is told once, and again when its
/// format changes to one it did not have before.
pub fn streams(
    own: Own,
    port: u16,
    stop: &AtomicBool,
    tell: &mut dyn FnMut(Found),
) -> Result<(), String> {
    own.check(None)?;
    let socket = listen(own, port)?;
    let mut known = HashSet::new();
    let mut buffer = vec![0; 65_536];
    while !stop.load(Ordering::SeqCst) {
        let got = net::receive(&socket, &mut buffer, POLL)
            .map_err(|e| format!("the network stopped: {e}"))?;
        let Some((n, from)) = got.filter(|(_, from)| net::near(from.ip())) else {
            continue;
        };
        let Some(packet) = Packet::read(&buffer[..n]) else {
            continue;
        };
        let found = Found {
            from: from.ip(),
            name: packet.name,
            format: packet.audio.map(|audio| audio.format),
        };
        if known.len() < MOST_TOLD && known.insert(found.clone()) {
            tell(found);
        }
    }
    Ok(())
}

/// What to send.
#[derive(Debug, Clone)]
pub struct SendTo {
    pub own: Own,
    pub to: IpAddr,
    pub port: u16,
    pub name: String,
    /// One of the kinds that are not compressed.
    pub coding: Coding,
    pub stream: SocketAddr,
}

pub struct Sender {
    want: SendTo,
    socket: UdpSocket,
    client: StreamClient,
    rate: u32,
    index: u8,
}

/// The number of a rate in a packet.
fn index_of(rate: u32) -> Result<u8, String> {
    RATES
        .iter()
        .position(|one| *one == rate)
        .map(|at| at as u8)
        .ok_or_else(|| {
            let mut all = RATES;
            all.sort_unstable();
            format!("VBAN has no rate of {rate} Hz. It has {all:?}")
        })
}

impl Sender {
    pub fn open(want: SendTo) -> Result<Self, String> {
        net::one(want.to)?;
        want.own.check(Some(want.to))?;
        check_name(&want.name)?;
        if want.coding.is_law() {
            return Err("VBAN takes L8, L16 or L24".into());
        }
        let client = open_stream(want.stream)?;
        let rate = client.agreement().sample_rate;
        Ok(Self {
            index: index_of(rate)?,
            socket: net::sender(want.own)
                .map_err(|e| format!("cannot send from {}: {e}", want.own))?,
            want,
            client,
            rate,
        })
    }

    /// The samples a second, which are those of the stream.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Send until the stream ends or `stop`. The number of packets sent.
    pub fn run(self, stop: &AtomicBool, say: Say<'_>) -> Result<u64, String> {
        let over = AtomicBool::new(false);
        let over = &over;
        thread::scope(|scope| {
            close_on_stop(scope, &self.client, stop, over)?;
            let sent = self.send(stop, say);
            over.store(true, Ordering::SeqCst);
            sent
        })
    }

    fn send(mut self, stop: &AtomicBool, say: Say<'_>) -> Result<u64, String> {
        let to = self.want.own.at(self.want.to, self.want.port);
        let mut mouth = Mouth::new(&self.socket, to);
        let most = (MOST_SILENCE.as_secs() * u64::from(self.rate)) as usize;
        // A little quicker than it plays, as with RTP.
        let pause = Duration::from_secs_f64(0.8 * MOST_SAMPLES as f64 / f64::from(self.rate));
        let mut held: Vec<f32> = Vec::new();
        let mut follows = None;
        let mut number = 0_u32;
        while let Some(block) = next_block(&mut self.client, stop, say)? {
            match follows {
                Some((epoch, next)) if epoch == block.epoch => {
                    // The packets carry no time, so a gap is filled.
                    let missing = block.start_sample.saturating_sub(next) as usize;
                    if missing <= most {
                        held.resize(held.len() + missing, 0.0);
                    }
                }
                _ => held.clear(),
            }
            follows = Some((block.epoch, block.start_sample + block.values.len() as u64));
            held.extend(block.values);
            let whole = held.len() - held.len() % MOST_SAMPLES;
            for (i, values) in held[..whole].chunks(MOST_SAMPLES).enumerate() {
                if i > 0 {
                    thread::sleep(pause);
                }
                let packet = write(
                    &self.want.name,
                    number,
                    self.index,
                    self.want.coding,
                    values,
                );
                mouth.send(&packet, say);
                number = number.wrapping_add(1);
            }
            held.drain(..whole);
        }
        Ok(mouth.sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_has_the_octets_of_the_description_and_reads_back() {
        let bytes = write("Radio", 0x0102_0304, 3, Coding::L16, &[0.5, -0.5]);
        let mut wanted = b"VBAN\x03\x01\x00\x01Radio".to_vec();
        wanted.extend([0; 11]);
        wanted.extend([4, 3, 2, 1, 0x00, 0x40, 0x00, 0xC0]);
        assert_eq!(bytes, wanted);
        let packet = Packet::read(&bytes).unwrap();
        assert_eq!(
            (packet.name.as_str(), packet.number),
            ("Radio", 0x0102_0304)
        );
        let audio = packet.audio.unwrap();
        assert_eq!(
            audio.format,
            Format {
                kind: Kind::I16,
                rate: 48_000,
                channels: 1
            }
        );
        assert_eq!(audio.channel(0), [0.5, -0.5]);
        assert!(audio.channel(1).is_empty());
        // The longest name leaves no room for an end.
        let long = write("ABCDEFGHIJKLMNOP", 0, 7, Coding::L8, &[0.0; 256]);
        assert_eq!(Packet::read(&long).unwrap().name, "ABCDEFGHIJKLMNOP");
        assert_eq!((long[5], long.len()), (255, 28 + 256));
    }

    #[test]
    fn every_kind_of_sample_is_read_from_the_chosen_channel() {
        let of = |index: u8, samples: &[&[u8]]| {
            let mut bytes = write("a", 0, 16, Coding::L8, &[0.0]);
            bytes.truncate(HEADER);
            bytes[6] = 1;
            bytes[7] = index;
            bytes.extend(samples.concat());
            let audio = Packet::read(&bytes).unwrap().audio.unwrap();
            assert_eq!((audio.format.rate, audio.format.channels), (44_100, 2));
            [audio.channel(0), audio.channel(1)].concat()
        };
        assert_eq!(of(0, &[&[128], &[0]]), [0.0, -1.0]);
        assert_eq!(of(1, &[&[0, 0x40], &[0, 0x80]]), [0.5, -1.0]);
        assert_eq!(of(2, &[&[0, 0, 0x40], &[0, 0, 0xE0]]), [0.5, -0.25]);
        assert_eq!(of(3, &[&[0, 0, 0, 0x40], &[0, 0, 0, 0x80]]), [0.5, -1.0]);
        let (a, b) = (0.25_f32.to_le_bytes(), f32::NAN.to_le_bytes());
        assert_eq!(of(4, &[&a, &b]), [0.25, 0.0]);
        let (a, b) = (0.25_f64.to_le_bytes(), (-3.0_f64).to_le_bytes());
        assert_eq!(of(5, &[&a, &b]), [0.25, -1.0]);
    }

    #[test]
    fn what_cannot_be_read_says_why_and_other_protocols_are_nothing() {
        let good = write("a", 0, 3, Coding::L16, &[0.0; 4]);
        let with = |at: usize, value: u8| {
            let mut bytes = good.clone();
            bytes[at] = value;
            Packet::read(&bytes).map(|p| p.audio.map(|a| a.format).unwrap_err())
        };
        assert_eq!(with(0, b'v'), None);
        for protocol in [0x23, 0x43, 0x63, 0xE3] {
            assert_eq!(with(4, protocol), None);
        }
        assert!(with(4, 21).unwrap().contains("not define"));
        assert!(with(7, 0x09).unwrap().contains("not define"));
        assert!(with(7, 0x11).unwrap().contains("compressed"));
        assert!(with(7, 6).unwrap().contains("12 bits"));
        assert!(with(5, 4).unwrap().contains("as long as"));
        for end in 0..good.len() {
            let packet = Packet::read(&good[..end]);
            assert!(packet.is_none_or(|p| p.audio.is_err()));
        }
    }

    #[test]
    fn names_and_rates_that_do_not_fit_are_refused() {
        for bad in ["", "ABCDEFGHIJKLMNOPQ", "a\nb", "Empfänger"] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
        assert_eq!((index_of(6_000), index_of(705_600)), (Ok(0), Ok(20)));
        assert!(index_of(47_999).is_err());
    }

    #[test]
    fn a_sender_that_does_not_count_is_counted_here() {
        let mut count = Count::default();
        assert_eq!([5, 6, 6, 7].map(|n| count.number(1, n)), [5, 6, 6, 7]);
        let all: Vec<u16> = (0..20).map(|_| count.number(1, 0)).collect();
        assert_eq!(all[..8], [0; 8]);
        assert!(all[8..].windows(2).all(|two| two[1] == two[0] + 1));
        assert_eq!(count.number(1, 0x1_0002), 2);
    }
}
