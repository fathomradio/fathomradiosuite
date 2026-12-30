// SPDX-License-Identifier: GPL-2.0-or-later

//! The OFDM physical layer as a simulator modem.
//!
//! [`OfdmModem`] sends raw bits and [`CodedOfdm`] sends LDPC codewords,
//! interleaved together, one interleaver frame per PHY frame. Both split
//! a burst into frames with consecutive sequence numbers. Their stream
//! receivers find the frames on their own, with no help from the
//! simulator's timing, and use the sequence numbers to keep the output
//! in step when a frame is lost: a missed frame comes out as erasures,
//! soft values of zero, so the bits after it still line up.
//!
//! With [`OfdmSettings::detect_all`] the stream receivers listen for
//! every profile through a [`ModeDetector`], one receiver per set of
//! carriers, as a station does when it does not know which profile is
//! coming; the simulator then measures what automatic mode detection
//! costs.

use fathommodem_fec::{BlockSize, FecError, Interleaver, LdpcCode, Rate};
use fathommodem_phy::{
    tx, FrameHeader, FrameType, Modulation, PaprControl, Profile, Receiver, RxFrame, Transmitter,
};
use fathommodem_sim::{Modem, StreamReceiver, StreamingModem};

use crate::detect::ModeDetector;
use crate::fec::{DecodePool, FecDecodeStage};
use crate::pipeline::ThreadReport;
use crate::sim::{decode_llrs, encode_frames, CodedModem, SoftReceiver};

/// Frame settings shared by the coded and uncoded modems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OfdmSettings {
    /// Profile.
    pub profile: Profile,
    /// Payload modulation.
    pub modulation: Modulation,
    /// Codeword length; without a code, the size of one block of raw
    /// bits.
    pub block_size: BlockSize,
    /// Blocks per frame, which is also the interleaver depth.
    pub blocks: u8,
    /// Peak-to-average power control.
    pub papr: PaprControl,
    /// Whether the receiver notches strong carriers out of the band.
    pub notch: bool,
    /// Whether the receiver listens for every profile, as for automatic
    /// mode detection, instead of the frames' own profile alone.
    pub detect_all: bool,
    /// With `detect_all`, whether each set of carriers' receiver runs on
    /// a thread of its own.
    pub detect_threads: bool,
}

impl OfdmSettings {
    /// Settings for the 2300 Hz profile.
    #[must_use]
    pub fn wide(modulation: Modulation, block_size: BlockSize, blocks: u8) -> Self {
        Self::for_profile(Profile::WIDE_2300, modulation, block_size, blocks)
    }

    /// Settings for `profile`.
    #[must_use]
    pub fn for_profile(
        profile: Profile,
        modulation: Modulation,
        block_size: BlockSize,
        blocks: u8,
    ) -> Self {
        Self {
            profile,
            modulation,
            block_size,
            blocks,
            papr: PaprControl::default(),
            notch: true,
            detect_all: false,
            detect_threads: false,
        }
    }

    fn header(&self, rate: Option<Rate>, sequence: u8) -> FrameHeader {
        FrameHeader {
            version: fathommodem_phy::VERSION,
            frame_type: FrameType::ArqData,
            profile: self.profile.id,
            modulation: self.modulation,
            rate,
            block_size: self.block_size,
            blocks: self.blocks,
            sequence,
            redundancy: 0,
        }
    }

    /// Bits on the payload carriers per second, before coding and
    /// framing.
    #[must_use]
    pub fn raw_bit_rate(&self) -> f64 {
        (self.profile.data_carriers() * self.modulation.bits_per_symbol()) as f64
            / self.profile.symbol_duration_s()
    }

    /// Air time of one frame, in seconds.
    #[must_use]
    pub fn frame_duration_s(&self) -> f64 {
        tx::frame_duration_s(&self.header(None, 0))
    }

    fn payload_bits(&self) -> usize {
        usize::from(self.blocks) * self.block_size.codeword_bits()
    }
}

/// Send `air`, a whole number of frames of payload bits, as frames.
fn send(settings: &OfdmSettings, rate: Option<Rate>, air: &[bool]) -> Vec<f64> {
    let mut transmitter = Transmitter::new(settings.profile, settings.papr);
    let mut audio = Vec::new();
    for (i, payload) in air.chunks(settings.payload_bits()).enumerate() {
        let header = settings.header(rate, i as u8);
        transmitter
            .modulate(&header, payload, &mut audio)
            .expect("payload length");
    }
    audio.into_iter().map(f64::from).collect()
}

/// The receiver behind a stream receiver.
enum Listener {
    /// One receiver for the frames' own carriers.
    One(Box<Receiver>),
    /// Every profile's receiver.
    All(ModeDetector),
}

/// OFDM soft-decision receiver for a stream of frames with consecutive
/// sequence numbers.
pub struct OfdmSoftReceiver {
    receiver: Listener,
    expected: u8,
    frames: Vec<RxFrame>,
    audio: Vec<f32>,
    stats: FrameStats,
}

/// What a stream receiver has seen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameStats {
    /// Frames received.
    pub received: u64,
    /// Frames missed, from gaps in the sequence numbers.
    pub missed: u64,
    /// Sum of the SNR estimates of the received frames, in dB.
    pub snr_db_sum: f64,
}

impl OfdmSoftReceiver {
    /// A receiver for `profile`.
    #[must_use]
    pub fn new(profile: Profile) -> Self {
        Self::with_listener(Listener::One(Box::new(Receiver::new(profile))))
    }

    /// A receiver that listens for every profile, each set of carriers'
    /// receiver on a thread of its own when `threaded` is set.
    #[must_use]
    pub fn all_profiles(notch: bool, threaded: bool) -> Self {
        Self::with_listener(Listener::All(ModeDetector::all(notch, threaded)))
    }

    fn with_listener(receiver: Listener) -> Self {
        Self {
            receiver,
            expected: 0,
            frames: Vec::new(),
            audio: Vec::new(),
            stats: FrameStats::default(),
        }
    }

    fn for_settings(settings: &OfdmSettings) -> Self {
        if settings.detect_all {
            return Self::all_profiles(settings.notch, settings.detect_threads);
        }
        let mut receiver = Receiver::new(settings.profile);
        receiver.set_notch(settings.notch);
        Self::with_listener(Listener::One(Box::new(receiver)))
    }

    /// Frame counts so far.
    #[must_use]
    pub fn stats(&self) -> FrameStats {
        self.stats
    }
}

impl SoftReceiver for OfdmSoftReceiver {
    fn push(&mut self, samples: &[f64], llrs: &mut Vec<f32>) {
        self.audio.clear();
        self.audio.extend(samples.iter().map(|&x| x as f32));
        match &mut self.receiver {
            Listener::One(r) => r.push(&self.audio, &mut self.frames),
            Listener::All(d) => d.push(&self.audio, &mut self.frames),
        }
        for frame in self.frames.drain(..) {
            let gap = frame.header.sequence.wrapping_sub(self.expected);
            if gap >= 128 {
                // An old or repeated frame.
                continue;
            }
            let len = frame.llrs.len();
            llrs.resize(llrs.len() + usize::from(gap) * len, 0.0);
            llrs.extend_from_slice(&frame.llrs);
            self.expected = frame.header.sequence.wrapping_add(1);
            self.stats.received += 1;
            self.stats.missed += u64::from(gap);
            self.stats.snr_db_sum += f64::from(frame.snr_db);
        }
    }

    fn worker_reports(&mut self) -> Vec<ThreadReport> {
        match &mut self.receiver {
            Listener::One(_) => Vec::new(),
            Listener::All(d) => d.shutdown(),
        }
    }
}

/// Hard-decision form of [`OfdmSoftReceiver`].
pub struct OfdmHardReceiver {
    inner: OfdmSoftReceiver,
    llrs: Vec<f32>,
}

impl StreamReceiver for OfdmHardReceiver {
    fn push(&mut self, samples: &[f64], bits: &mut Vec<bool>) {
        self.llrs.clear();
        self.inner.push(samples, &mut self.llrs);
        bits.extend(self.llrs.iter().map(|&l| l < 0.0));
    }
}

/// Uncoded OFDM modem.
#[derive(Clone, Debug)]
pub struct OfdmModem {
    settings: OfdmSettings,
}

impl OfdmModem {
    /// A modem with `settings`.
    #[must_use]
    pub fn new(settings: OfdmSettings) -> Self {
        Self { settings }
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &OfdmSettings {
        &self.settings
    }
}

impl Modem for OfdmModem {
    fn sample_rate(&self) -> u32 {
        fathommodem_phy::AUDIO_RATE
    }

    fn bit_rate(&self) -> f64 {
        self.settings.raw_bit_rate()
    }

    fn modulate(&mut self, bits: &[bool]) -> Vec<f64> {
        let per_frame = self.settings.payload_bits();
        let mut air = bits.to_vec();
        air.resize(bits.len().div_ceil(per_frame) * per_frame, false);
        send(&self.settings, None, &air)
    }

    fn demodulate(&mut self, samples: &[f64], bit_count: usize) -> Vec<bool> {
        let mut receiver = self.receiver();
        let mut bits = Vec::new();
        receiver.push(samples, &mut bits);
        bits.truncate(bit_count);
        bits
    }
}

impl StreamingModem for OfdmModem {
    type Receiver = OfdmHardReceiver;

    fn receiver(&self) -> OfdmHardReceiver {
        OfdmHardReceiver {
            inner: OfdmSoftReceiver::for_settings(&self.settings),
            llrs: Vec::new(),
        }
    }
}

/// OFDM modem with an LDPC code and an interleaver.
#[derive(Clone, Debug)]
pub struct CodedOfdm {
    settings: OfdmSettings,
    code: LdpcCode,
    interleaver: Interleaver,
    max_iterations: u32,
}

impl CodedOfdm {
    /// `settings` carrying LDPC codewords at `rate`, decoded with at most
    /// `max_iterations`.
    ///
    /// # Errors
    ///
    /// If the block count cannot form an interleaver.
    pub fn new(settings: OfdmSettings, rate: Rate, max_iterations: u32) -> Result<Self, FecError> {
        let code = LdpcCode::new(rate, settings.block_size);
        let interleaver = Interleaver::new(code.codeword_bits(), usize::from(settings.blocks))?;
        Ok(Self {
            settings,
            code,
            interleaver,
            max_iterations,
        })
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &OfdmSettings {
        &self.settings
    }

    /// The code.
    #[must_use]
    pub fn code(&self) -> &LdpcCode {
        &self.code
    }

    /// Iteration limit of the decoder.
    #[must_use]
    pub fn max_iterations(&self) -> u32 {
        self.max_iterations
    }

    /// Information bits in one frame.
    #[must_use]
    pub fn frame_info_bits(&self) -> usize {
        self.interleaver.depth() * self.code.info_bits()
    }
}

impl Modem for CodedOfdm {
    fn sample_rate(&self) -> u32 {
        fathommodem_phy::AUDIO_RATE
    }

    fn bit_rate(&self) -> f64 {
        self.settings.raw_bit_rate() * self.code.rate().value()
    }

    fn modulate(&mut self, bits: &[bool]) -> Vec<f64> {
        let air = encode_frames(&self.code, &self.interleaver, bits);
        send(&self.settings, Some(self.code.rate()), &air)
    }

    fn demodulate(&mut self, samples: &[f64], bit_count: usize) -> Vec<bool> {
        let mut receiver = self.soft_receiver();
        let mut llrs = Vec::new();
        receiver.push(samples, &mut llrs);
        decode_llrs(self, llrs, bit_count)
    }
}

impl CodedModem for CodedOfdm {
    type Receiver = OfdmSoftReceiver;

    fn code(&self) -> &LdpcCode {
        &self.code
    }

    fn soft_receiver(&self) -> OfdmSoftReceiver {
        OfdmSoftReceiver::for_settings(&self.settings)
    }

    fn air_bits(&self, bit_count: usize) -> usize {
        bit_count.div_ceil(self.frame_info_bits()) * self.interleaver.frame_len()
    }

    fn decode_stage(&self, workers: usize) -> FecDecodeStage {
        let pool = DecodePool::new(&self.code, workers, self.max_iterations);
        FecDecodeStage::new(pool, self.interleaver.clone())
    }
}
