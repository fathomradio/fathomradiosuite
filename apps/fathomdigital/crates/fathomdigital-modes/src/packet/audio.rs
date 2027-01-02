//! Packet audio: AX.25 frames as two keyed tones, 1200 baud for VHF FM and
//! 300 baud for HF. The faster kinds are in [`super::baseband`].
//!
//! Written from the AX.25 2.2 specification (flags, bit stuffing, bit order
//! and frame check sequence), the Bell 202 tones (1200 and 2200 Hz at 1200
//! baud) and, for HF, a 200 Hz shift at 300 baud on 1600 and 1800 Hz. A 0 bit
//! changes the tone and a 1 bit keeps it.
//!
//! The receiver mixes each tone to zero and sums it over one bit. FM
//! equipment often makes one tone much stronger than the other, and an SSB
//! receiver may be tuned a little off, so several decisions are made side by
//! side. Any frame whose check sequence is right is kept, once.

use std::f64::consts::TAU;

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use super::baseband::{scramble, shape, FastReceiver};
use super::Frame;
use crate::ax25_fcs;
use crate::rtty::ToneFilter;

const FLAG: u8 = 0x7E;
/// Address, control and check sequence of the shortest frame.
const SHORTEST: usize = 17;
/// Longest frame kept: ten addresses, control, PID, 256 octets and the check.
const LONGEST: usize = 70 + 2 + 256 + 2;
/// Flag time before a frame, for the receiver at the other end to settle.
const LEAD_SECONDS: f64 = 0.15;
const TAIL_FLAGS: usize = 3;
const AMPLITUDE: f64 = 0.5;
const RAMP_SECONDS: f64 = 0.002;

/// How the bits of a packet signal are sent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Keying {
    /// As two tones, the lower one first.
    Tones(f64, f64),
    /// As the frequency of the FM signal itself, scrambled or not.
    Fsk { scrambled: bool },
    /// As the phase of a carrier, which is usually here.
    Bpsk { centre_hz: f64 },
}

/// Speed and kind of a packet signal, one per catalog row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketSpeed {
    /// 300 baud, 1600 and 1800 Hz.
    Hf300,
    /// 1200 baud, 1200 and 2200 Hz.
    Vhf1200,
    /// 9600 baud FSK, scrambled.
    Fsk9600,
    /// 19200 baud FSK, scrambled.
    Fsk19200,
    /// 1200 baud FSK.
    Fsk1200,
    /// 2400 baud FSK.
    Fsk2400,
    /// 4800 baud FSK, scrambled.
    Fsk4800,
    /// 1200 baud BPSK.
    Bpsk1200,
    /// 2400 baud BPSK.
    Bpsk2400,
}

impl PacketSpeed {
    pub const ALL: [Self; 9] = [
        Self::Hf300,
        Self::Vhf1200,
        Self::Fsk9600,
        Self::Fsk19200,
        Self::Fsk1200,
        Self::Fsk2400,
        Self::Fsk4800,
        Self::Bpsk1200,
        Self::Bpsk2400,
    ];

    /// Bits a second.
    #[must_use]
    pub fn baud(self) -> f64 {
        match self {
            Self::Hf300 => 300.0,
            Self::Vhf1200 | Self::Fsk1200 | Self::Bpsk1200 => 1200.0,
            Self::Fsk2400 | Self::Bpsk2400 => 2400.0,
            Self::Fsk4800 => 4800.0,
            Self::Fsk9600 => 9600.0,
            Self::Fsk19200 => 19_200.0,
        }
    }

    fn keying(self) -> Keying {
        match self {
            Self::Hf300 => Keying::Tones(1600.0, 1800.0),
            Self::Vhf1200 => Keying::Tones(1200.0, 2200.0),
            Self::Fsk1200 | Self::Fsk2400 => Keying::Fsk { scrambled: false },
            Self::Fsk4800 | Self::Fsk9600 | Self::Fsk19200 => Keying::Fsk { scrambled: true },
            Self::Bpsk1200 => Keying::Bpsk { centre_hz: 1500.0 },
            Self::Bpsk2400 => Keying::Bpsk { centre_hz: 1800.0 },
        }
    }

    /// Where the carrier of a BPSK signal is looked for, unless it is said.
    #[must_use]
    pub fn centre_hz(self) -> Option<f64> {
        match self.keying() {
            Keying::Bpsk { centre_hz } => Some(centre_hz),
            _ => None,
        }
    }

    /// The bits are the frequency of the FM signal, so the audio has to come
    /// from the discriminator, without the filters for speech.
    #[must_use]
    pub fn is_fsk(self) -> bool {
        matches!(self.keying(), Keying::Fsk { .. })
    }

    /// Catalog id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Hf300 => "packet-300",
            Self::Vhf1200 => "packet-1200",
            Self::Fsk9600 => "packet-9600",
            Self::Fsk19200 => "packet-19200",
            Self::Fsk1200 => "fsk-1200",
            Self::Fsk2400 => "fsk-2400",
            Self::Fsk4800 => "fsk-4800",
            Self::Bpsk1200 => "bpsk-1200",
            Self::Bpsk2400 => "bpsk-2400",
        }
    }

    fn info(self) -> ModeInfo {
        crate::mode(self.id()).expect("every speed is a catalog row")
    }

    /// How far from the usual tones each tone filter pair listens, in hertz.
    /// On HF it is the whole width of a voice channel: stations also use other
    /// tones, 2110 and 2310 Hz for example, and dials differ.
    fn offsets(self) -> Vec<f64> {
        match self {
            Self::Hf300 => (-24..=18).map(|n| f64::from(n) * 45.0).collect(),
            _ => vec![0.0],
        }
    }

    /// Weights of the higher tone's power against the lower one's.
    fn weights(self) -> &'static [f64] {
        match self {
            Self::Hf300 => &[1.0],
            _ => &[0.05, 0.25, 1.0, 4.0, 20.0],
        }
    }

    /// The lowest sample rate that holds the signal, in hertz.
    #[must_use]
    pub fn least_rate_hz(self) -> u32 {
        let least = match self.keying() {
            Keying::Tones(..) => 6.0 * self.baud(),
            // Its spectrum ends at 11/16 of the bit rate.
            Keying::Fsk { .. } => 2.0 * self.baud(),
            Keying::Bpsk { centre_hz } => 2.0 * (centre_hz + self.baud()),
        };
        least.max(6_000.0) as u32
    }

    fn check(self, rate: SampleRate) -> Result<(), ModeError> {
        if rate.hz() >= self.least_rate_hz() {
            return Ok(());
        }
        Err(ModeError::Invalid(match self {
            Self::Fsk19200 => "19200 baud needs audio of at least 38400 samples a second",
            Self::Fsk9600 => "9600 baud needs audio of at least 19200 samples a second",
            _ => "the sample rate is too low for packet",
        }))
    }
}

/// Turn a frame into audio, appended to `out`.
///
/// # Errors
///
/// [`ModeError::Invalid`] when the rate is too low.
pub fn modulate(
    frame: &Frame,
    speed: PacketSpeed,
    rate: SampleRate,
    out: &mut Vec<f32>,
) -> Result<(), ModeError> {
    speed.check(rate)?;
    let mut octets = frame.encode();
    octets.extend(ax25_fcs(&octets).to_le_bytes());
    let flag = (0..8).map(|bit| FLAG >> bit & 1 == 1);
    let lead = (LEAD_SECONDS * speed.baud() / 8.0).ceil() as usize;
    let mut bits: Vec<bool> = flag.clone().cycle().take(8 * lead).collect();
    let mut ones = 0;
    for octet in octets {
        for bit in (0..8).map(|bit| octet >> bit & 1 == 1) {
            bits.push(bit);
            ones = if bit { ones + 1 } else { 0 };
            if ones == 5 {
                bits.push(false);
                ones = 0;
            }
        }
    }
    bits.extend(flag.cycle().take(8 * TAIL_FLAGS));

    let hz = f64::from(rate.hz());
    let (low, high) = match speed.keying() {
        Keying::Tones(low, high) => (low, high),
        Keying::Fsk { scrambled } => {
            let mut levels = levels(&bits);
            if scrambled {
                scramble(&mut levels);
            }
            // Room for where the shaped bits add up to more than one.
            out.extend(
                shape(&levels, speed.baud(), hz, true).map(|v| (0.6 * AMPLITUDE * v) as f32),
            );
            return Ok(());
        }
        Keying::Bpsk { centre_hz } => {
            let turn = TAU * centre_hz / hz;
            let shaped = shape(&levels(&bits), speed.baud(), hz, false)
                .enumerate()
                .map(|(n, v)| (AMPLITUDE * v * (turn * n as f64).sin()) as f32)
                .collect::<Vec<_>>();
            out.extend(shaped);
            return Ok(());
        }
    };
    let bit_samples = hz / speed.baud();
    let total = (bits.len() as f64 * bit_samples).round();
    let ramp = RAMP_SECONDS * hz;
    let (mut n, mut phase, mut is_low) = (0.0, 0.0_f64, true);
    for (at, bit) in bits.into_iter().enumerate() {
        if !bit {
            is_low = !is_low;
        }
        let step = TAU * if is_low { low } else { high } / hz;
        let end = ((at + 1) as f64 * bit_samples).min(total);
        while n < end {
            let level = (n / ramp).min((total - 1.0 - n) / ramp).min(1.0);
            out.push((AMPLITUDE * level * phase.sin()) as f32);
            phase = (phase + step) % TAU;
            n += 1.0;
        }
    }
    Ok(())
}

/// A 0 changes the level and a 1 keeps it.
fn levels(bits: &[bool]) -> Vec<bool> {
    let mut level = false;
    bits.iter()
        .map(|bit| {
            level ^= !bit;
            level
        })
        .collect()
}

/// Finds frames in a stream of bits, least significant bit first.
#[derive(Clone, Debug, Default)]
pub(super) struct Deframer {
    /// Last eight bits, newest highest.
    recent: u8,
    ones: u32,
    octets: Vec<u8>,
    partial: u8,
    count: u32,
    inside: bool,
}

impl Deframer {
    /// Take a bit. A frame whose check sequence is right comes back without it.
    pub(super) fn push(&mut self, bit: bool) -> Option<Vec<u8>> {
        self.recent = self.recent >> 1 | u8::from(bit) << 7;
        if self.recent == FLAG {
            // Seven bits of the flag are already in the partial octet.
            let whole = self.inside && self.count == 7 && self.octets.len() >= SHORTEST;
            let frame = whole.then(|| self.checked()).flatten();
            self.octets.clear();
            self.partial = 0;
            self.count = 0;
            self.ones = 0;
            self.inside = true;
            return frame;
        }
        let ones = self.ones;
        self.ones = if bit { ones + 1 } else { 0 };
        if self.ones >= 7 {
            self.inside = false;
        }
        // The 0 after five 1s was put in by the sender.
        if !self.inside || (ones == 5 && !bit) {
            return None;
        }
        self.partial = self.partial >> 1 | u8::from(bit) << 7;
        self.count += 1;
        if self.count == 8 {
            self.octets.push(self.partial);
            self.partial = 0;
            self.count = 0;
            self.inside = self.octets.len() <= LONGEST;
        }
        None
    }

    /// No frame has begun, or only just.
    pub(super) fn is_early(&self) -> bool {
        !self.inside || self.octets.len() <= 2
    }

    fn checked(&self) -> Option<Vec<u8>> {
        let (body, sent) = self.octets.split_at(self.octets.len() - 2);
        (ax25_fcs(body).to_le_bytes() == sent).then(|| body.to_vec())
    }
}

/// One decision between the tones, with its own bit clock.
#[derive(Clone, Debug)]
struct Slicer {
    weight: f64,
    last: f64,
    /// Where in a bit we are: tone changes fall at 0, bits are read at one half.
    phase: f64,
    was_low: bool,
    deframer: Deframer,
}

impl Slicer {
    fn new(weight: f64) -> Self {
        Self {
            weight,
            last: 0.0,
            phase: 0.0,
            was_low: true,
            deframer: Deframer::default(),
        }
    }

    fn push(&mut self, low_power: f64, high_power: f64, step: f64) -> Option<Vec<u8>> {
        let level = low_power - self.weight * high_power;
        let last = std::mem::replace(&mut self.last, level);
        let before = self.phase;
        self.phase += step;
        let mut frame = None;
        if before < 0.5 && self.phase >= 0.5 {
            // The level at the middle of the bit, between two samples.
            let part = (0.5 - before) / step;
            let is_low = last + (level - last) * part > 0.0;
            frame = self.deframer.push(is_low == self.was_low);
            self.was_low = is_low;
        }
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        if (last > 0.0) != (level > 0.0) {
            let since = level / (level - last) * step;
            let crossed = (self.phase - since).rem_euclid(1.0);
            let error = if crossed < 0.5 {
                crossed
            } else {
                crossed - 1.0
            };
            // Settle quickly on flags, then ride out noise.
            let pull = if self.deframer.octets.len() > 2 {
                0.12
            } else {
                0.4
            };
            // Never pull back over the reading point, or a bit counts twice.
            let next = self.phase - pull * error;
            if (self.phase < 0.5) == (next < 0.5) {
                self.phase = next.rem_euclid(1.0);
            }
        }
        frame
    }
}

/// Filters for one pair of tones.
#[derive(Clone, Debug)]
struct Pair {
    low: ToneFilter,
    high: ToneFilter,
    slicers: Vec<Slicer>,
}

/// Receives packet audio at any sample rate from
/// [`PacketSpeed::least_rate_hz`]. A change of rate starts over.
#[derive(Clone, Debug)]
pub struct PacketDemodulator {
    speed: PacketSpeed,
    rate: Option<SampleRate>,
    /// Where a carrier is looked for, when it is not the usual place.
    centre_hz: Option<f64>,
    pairs: Vec<Pair>,
    fast: Option<FastReceiver>,
    slot: usize,
    length: usize,
    now: u64,
    /// Frames just heard, so each is reported once.
    recent: Vec<(u64, Vec<u8>)>,
    /// Bits of clear data since the last frame, and whether that was told.
    foreign_bits: f64,
    foreign_told: bool,
}

/// The rhythm of data that could be read if it were packet, and that of none.
/// See `tests/wide_packet.rs`.
const CLEAR_DATA: f64 = 0.045;
const NO_DATA: f64 = 0.03;
/// Longer than the longest usual frame, several times.
const FOREIGN_BITS: f64 = 10_000.0;

impl PacketDemodulator {
    #[must_use]
    pub fn new(speed: PacketSpeed) -> Self {
        Self {
            speed,
            rate: None,
            centre_hz: None,
            pairs: Vec::new(),
            fast: None,
            slot: 0,
            length: 1,
            now: 0,
            recent: Vec::new(),
            foreign_bits: 0.0,
            foreign_told: false,
        }
    }

    /// Look for the carrier of a BPSK signal at `centre_hz`. The other kinds
    /// have no carrier.
    #[must_use]
    pub fn at(mut self, centre_hz: f64) -> Self {
        self.centre_hz = Some(centre_hz);
        self
    }

    /// What it listens for.
    #[must_use]
    pub fn speed(&self) -> PacketSpeed {
        self.speed
    }

    /// Read `samples` and return the frames that ended in them, without their
    /// check sequence.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the rate is too low.
    pub fn push(&mut self, samples: &[f32], rate: SampleRate) -> Result<Vec<Vec<u8>>, ModeError> {
        if self.rate != Some(rate) {
            self.speed.check(rate)?;
            self.start(rate);
        }
        let step = self.speed.baud() / f64::from(rate.hz());
        let mut frames = Vec::new();
        for &sample in samples {
            // One bad sample would stay in the running sums for good.
            let sample = if sample.is_finite() {
                f64::from(sample)
            } else {
                0.0
            };
            let mut ended = Vec::new();
            for pair in &mut self.pairs {
                let low = pair.low.push(sample, self.slot);
                let high = pair.high.push(sample, self.slot);
                let slicers = pair.slicers.iter_mut();
                ended.extend(slicers.filter_map(|slicer| slicer.push(low, high, step)));
            }
            if let Some(fast) = &mut self.fast {
                fast.push(sample, &mut |frame| ended.push(frame));
            }
            for frame in ended {
                // Two frames cannot end this close together.
                let bits = SHORTEST as f64 * 8.0;
                let window = (bits / step) as u64;
                self.recent.retain(|(at, _)| self.now - at < window);
                if !self.recent.iter().any(|(_, heard)| *heard == frame) {
                    self.recent.push((self.now, frame.clone()));
                    frames.push(frame);
                }
            }
            self.slot = (self.slot + 1) % self.length;
            self.now += 1;
        }
        let rhythm = self.rhythm();
        if !frames.is_empty() || rhythm < NO_DATA {
            self.foreign_bits = 0.0;
            self.foreign_told &= rhythm >= NO_DATA;
        } else if rhythm > CLEAR_DATA {
            self.foreign_bits += samples.len() as f64 * step;
        }
        Ok(frames)
    }

    fn start(&mut self, rate: SampleRate) {
        self.reset();
        self.rate = Some(rate);
        let hz = f64::from(rate.hz());
        let length = (hz / self.speed.baud()).round() as usize;
        let Keying::Tones(low, high) = self.speed.keying() else {
            let centre_hz = (self.speed.centre_hz()).map(|usual| self.centre_hz.unwrap_or(usual));
            self.fast = Some(FastReceiver::new(self.speed.baud(), centre_hz, hz));
            return;
        };
        let slicers: Vec<Slicer> = self
            .speed
            .weights()
            .iter()
            .copied()
            .map(Slicer::new)
            .collect();
        self.pairs = (self.speed.offsets().into_iter())
            // At a low rate the highest ones do not fit.
            .filter(|off| *off == 0.0 || high + off < 0.45 * hz)
            .map(|off| Pair {
                low: ToneFilter::new(low + off, hz, length),
                high: ToneFilter::new(high + off, hz, length),
                slicers: slicers.clone(),
            })
            .collect();
        self.length = length;
    }

    /// Whether there was data at this speed for a while, in which no frame
    /// could be read: telemetry of another kind, or a weak signal. Said once
    /// for each signal, and never for the kinds with tones.
    pub fn take_foreign(&mut self) -> bool {
        let now = self.foreign_bits >= FOREIGN_BITS && !self.foreign_told;
        self.foreign_told |= now;
        now
    }

    /// How clearly data at this speed was there in about the last 4,000 bits,
    /// whatever it says, from 0 to about 0.1. Zero for the kinds with tones.
    #[must_use]
    pub fn rhythm(&self) -> f64 {
        self.fast.as_ref().map_or(0.0, FastReceiver::rhythm)
    }

    /// Forget what was half received.
    pub fn reset(&mut self) {
        let centre_hz = self.centre_hz;
        *self = Self::new(self.speed);
        self.centre_hz = centre_hz;
    }
}

/// Packet as text: `N0CALL>APZ001,WIDE1-1:information`, one line a frame.
#[derive(Clone, Debug)]
pub struct PacketDecoder(PacketDemodulator);

impl PacketDecoder {
    #[must_use]
    pub fn new(speed: PacketSpeed) -> Self {
        Self(PacketDemodulator::new(speed))
    }
}

impl ModeDecoder for PacketDecoder {
    fn info(&self) -> ModeInfo {
        self.0.speed.info()
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        for octets in self.0.push(samples, rate)? {
            let Ok(frame) = Frame::parse(&octets) else {
                continue;
            };
            out.push(DecodeEvent {
                mode_id: self.0.speed.id().to_string(),
                text: format!("{frame}:{}\n", String::from_utf8_lossy(&frame.info)),
                snr_db: None,
                offset_hz: None,
            });
        }
        Ok(())
    }
}

/// Makes audio from the same text, one UI frame a line.
#[derive(Clone, Debug)]
pub struct PacketEncoder(PacketSpeed);

impl PacketEncoder {
    #[must_use]
    pub fn new(speed: PacketSpeed) -> Self {
        Self(speed)
    }
}

impl ModeEncoder for PacketEncoder {
    fn info(&self) -> ModeInfo {
        self.0.info()
    }

    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.0.check(rate)?;
        let frames = text
            .lines()
            .map(line_to_frame)
            .collect::<Option<Vec<_>>>()
            .filter(|frames| !frames.is_empty())
            .ok_or(ModeError::Invalid(
                "a packet is written SOURCE>DEST,PATH:information",
            ))?;
        for frame in frames {
            modulate(&frame, self.0, rate, out)?;
        }
        Ok(())
    }
}

fn line_to_frame(line: &str) -> Option<Frame> {
    let (header, info) = line.split_once(':')?;
    let (source, route) = header.split_once('>')?;
    let mut route = route.split(',');
    let dest = route.next()?;
    let path: Vec<&str> = route.collect();
    Frame::ui(source, dest, &path, info.as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(octets: &[u8]) -> impl Iterator<Item = bool> + '_ {
        octets
            .iter()
            .flat_map(|octet| (0..8).map(move |bit| octet >> bit & 1 == 1))
    }

    #[test]
    fn frames_share_a_flag_and_broken_ones_are_dropped() {
        let mut octets: Vec<u8> = (1..=20).collect();
        octets.extend(ax25_fcs(&octets).to_le_bytes());
        let mut wrong = octets.clone();
        wrong[4] ^= 8;
        let mut deframer = Deframer::default();
        let mut found = Vec::new();
        for part in [
            &[FLAG][..],
            &octets,
            &[FLAG],
            &octets,
            &[FLAG],
            &wrong,
            &[FLAG],
        ] {
            found.extend(bits(part).filter_map(|bit| deframer.push(bit)));
        }
        assert_eq!(found, [&octets[..20], &octets[..20]]);

        // Seven 1s abort a frame, and one cut short is not a frame.
        for part in [
            &octets[..9],
            &[0xFF, 0xFF],
            &octets,
            &[FLAG],
            &[1, 2, 3],
            &[FLAG],
        ] {
            assert_eq!(bits(part).find_map(|bit| deframer.push(bit)), None);
        }
    }
}
