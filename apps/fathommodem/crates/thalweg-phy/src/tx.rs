// SPDX-License-Identifier: GPL-2.0-or-later

//! The transmitter: one frame of header and payload bits to audio.
//!
//! A frame is the synchronisation preamble, the reference symbol, the
//! header symbols, the payload symbols and a short silence. Symbols are
//! built at the audio rate with an inverse FFT, so the carriers land
//! exactly on their frequencies and no interpolation filter is needed.
//! Each symbol starts and ends with a raised-cosine edge that overlaps
//! its neighbour inside the cyclic prefix, which keeps the spectrum
//! compact.
//!
//! Peak-to-average power is limited by clipping and filtering: the
//! complex envelope of each header and payload symbol is clipped to a
//! set level above its mean, the clipped symbol is transformed back to
//! the carriers, and everything outside the occupied carriers is
//! removed. A few rounds of this bring the peaks close to the set level
//! without adding any out-of-band power. The known preamble and
//! reference symbols are not clipped; their phases are chosen for low
//! peaks instead.

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use thalweg_dsp::{Complex32, Fft};

use crate::conv;
use crate::error::PhyError;
use crate::header::{FrameHeader, HEADER_BITS};
use crate::profile::{Profile, AUDIO_RATE};
use crate::symbols::Known;

/// RMS level of the payload audio, before clipping.
pub const AUDIO_RMS: f32 = 0.25;

/// Settings for peak-to-average power control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaprControl {
    /// Clip level above the mean envelope power, in dB, or `None` to
    /// send symbols unclipped.
    pub clip_db: Option<f32>,
    /// Rounds of clipping and filtering.
    pub iterations: usize,
}

impl Default for PaprControl {
    fn default() -> Self {
        Self {
            clip_db: Some(DEFAULT_CLIP_DB),
            iterations: 3,
        }
    }
}

/// Default clip level, in dB above the mean envelope power.
pub const DEFAULT_CLIP_DB: f32 = 6.5;

/// Number of payload symbols in a frame with `header`.
#[must_use]
pub fn payload_symbols(profile: &Profile, header: &FrameHeader) -> usize {
    let per_symbol = profile.data_carriers() * header.modulation.bits_per_symbol();
    header.payload_bits().div_ceil(per_symbol)
}

/// Header slots on the air: the header bits repeated over the data
/// carriers of the header symbols.
pub(crate) fn header_slots(profile: &Profile) -> usize {
    profile.header_symbols * profile.data_carriers()
}

/// Coded header bits. The header slots carry them in order, starting
/// again from the first when they run out.
pub(crate) const HEADER_CODED_BITS: usize = 2 * (HEADER_BITS + conv::TAIL);

/// Audio samples in a frame with `header`.
#[must_use]
pub fn frame_len(profile: &Profile, header: &FrameHeader) -> usize {
    profile.audio_preamble_len()
        + payload_symbols(profile, header) * profile.audio_symbol_len()
        + profile.taper_len
        + profile.guard_len
}

/// Envelope peak and mean power of the clipped symbols of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PaprStats {
    /// Largest envelope power.
    pub peak: f32,
    /// Mean envelope power.
    pub mean: f32,
}

impl PaprStats {
    /// Peak-to-average power ratio, in dB.
    #[must_use]
    pub fn papr_db(&self) -> f32 {
        if self.mean > 0.0 {
            10.0 * libm::log10f(self.peak / self.mean)
        } else {
            0.0
        }
    }
}

/// Builds frames for one profile.
#[derive(Clone, Debug)]
pub struct Transmitter {
    profile: Profile,
    known: Known,
    fft: Fft,
    papr: PaprControl,
    /// Carrier at the centre frequency, one FFT length of it.
    up: Vec<Complex32>,
    /// Rising edge of a symbol.
    ramp: Vec<f32>,
    in_band: Vec<bool>,
    gain: f32,
    buf: Vec<Complex32>,
    stats: PaprStats,
    stats_count: usize,
}

impl Transmitter {
    /// A transmitter for `profile` with the given PAPR control.
    ///
    /// # Panics
    ///
    /// Panics if the profile's FFT length is not a power of two.
    #[must_use]
    pub fn new(profile: Profile, papr: PaprControl) -> Self {
        let n = profile.audio_fft_len();
        let fft = Fft::new(n).expect("profile FFT length");
        let bin = profile.center_bin();
        let up = (0..n)
            .map(|t| {
                let angle = TAU * ((bin * t) % n) as f64 / n as f64;
                Complex32::new(libm::cos(angle) as f32, libm::sin(angle) as f32)
            })
            .collect();
        let w = profile.taper_len;
        let ramp = (0..w)
            .map(|m| {
                let x = core::f32::consts::PI * (m as f32 + 0.5) / w as f32;
                0.5 * (1.0 - libm::cosf(x))
            })
            .collect();
        let mut in_band = vec![false; n];
        for i in 0..profile.carriers {
            in_band[profile.carrier_bin(i, n)] = true;
        }
        // The inverse FFT divides by n; a carrier of unit power then has
        // envelope power 1 / n^2, and the real part half of that.
        let envelope_rms = libm::sqrtf(profile.carriers as f32) / n as f32;
        let gain = AUDIO_RMS * core::f32::consts::SQRT_2 / envelope_rms;
        Self {
            known: Known::new(&profile),
            profile,
            fft,
            papr,
            up,
            ramp,
            in_band,
            gain,
            buf: vec![Complex32::ZERO; n],
            stats: PaprStats::default(),
            stats_count: 0,
        }
    }

    /// The profile.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The PAPR control settings.
    #[must_use]
    pub fn papr_control(&self) -> PaprControl {
        self.papr
    }

    /// Envelope peak and mean power of the clipped symbols of the last
    /// frame, relative to the audio level.
    #[must_use]
    pub fn last_papr(&self) -> PaprStats {
        self.stats
    }

    /// Append one frame to `out`. `payload` holds
    /// [`FrameHeader::payload_bits`] bits.
    ///
    /// # Errors
    ///
    /// [`PhyError::BadHeader`] if the header is out of range or names
    /// another profile, [`PhyError::PayloadLength`] if `payload` has the
    /// wrong length.
    pub fn modulate(
        &mut self,
        header: &FrameHeader,
        payload: &[bool],
        out: &mut Vec<f32>,
    ) -> Result<(), PhyError> {
        if !header.is_valid() || header.profile != self.profile.id {
            return Err(PhyError::BadHeader);
        }
        if payload.len() != header.payload_bits() {
            return Err(PhyError::PayloadLength);
        }
        let p = self.profile;
        let start = out.len();
        out.resize(start + frame_len(&p, header), 0.0);
        let frame = &mut out[start..];
        self.stats = PaprStats::default();
        self.stats_count = 0;
        let mut pos = 0;
        let mut bins = vec![Complex32::ZERO; p.carriers];

        bins.copy_from_slice(&self.known.sync);
        self.symbol(&bins, false);
        pos = self.emit(frame, pos, 0, p.sync_len() * p.decimation);

        bins.copy_from_slice(&self.known.reference);
        self.symbol(&bins, false);
        let cp = p.cp_len * p.decimation;
        let body = p.audio_fft_len();
        pos = self.emit(frame, pos, cp, body);

        let coded = conv::encode(&header.to_bits());
        let mut slot_bits = vec![false; header_slots(&p)];
        for (j, bit) in slot_bits.iter_mut().enumerate() {
            *bit = coded[j % HEADER_CODED_BITS] ^ self.known.header_whitening(j);
        }
        let per_header_symbol = p.data_carriers();
        for (h, chunk) in slot_bits.chunks(per_header_symbol).enumerate() {
            self.fill_symbol(&mut bins, 1 + h, chunk, crate::Modulation::Bpsk);
            self.symbol(&bins, true);
            pos = self.emit(frame, pos, cp, body);
        }

        let modulation = header.modulation;
        let per_symbol = p.data_carriers() * modulation.bits_per_symbol();
        let symbols = payload_symbols(&p, header);
        let mut bits = vec![false; per_symbol];
        for s in 0..symbols {
            for (k, bit) in bits.iter_mut().enumerate() {
                let index = s * per_symbol + k;
                let value = payload.get(index).copied().unwrap_or(false);
                *bit = value ^ self.known.payload_whitening(index);
            }
            self.fill_symbol(&mut bins, 1 + p.header_symbols + s, &bits, modulation);
            self.symbol(&bins, true);
            pos = self.emit(frame, pos, cp, body);
        }
        if self.stats_count > 0 {
            self.stats.mean /= self.stats_count as f32;
        }
        Ok(())
    }

    /// Put pilots and the mapped `bits` on the carriers of symbol
    /// `symbol` (the reference symbol being 0).
    fn fill_symbol(
        &self,
        bins: &mut [Complex32],
        symbol: usize,
        bits: &[bool],
        modulation: crate::Modulation,
    ) {
        let bps = modulation.bits_per_symbol();
        let mut chunks = bits.chunks_exact(bps);
        let mut pilot = 0;
        for (i, bin) in bins.iter_mut().enumerate() {
            if self.profile.is_pilot(i) {
                *bin = self.known.pilot(symbol, pilot, i);
                pilot += 1;
            } else {
                *bin = chunks.next().map_or(Complex32::ZERO, |c| modulation.map(c));
            }
        }
    }

    /// Build the complex envelope of one symbol in `self.buf`, clipped
    /// and filtered when `clip` is set.
    fn symbol(&mut self, bins: &[Complex32], clip: bool) {
        let n = self.buf.len();
        self.buf.fill(Complex32::ZERO);
        for (i, &value) in bins.iter().enumerate() {
            self.buf[self.profile.carrier_bin(i, n)] = value;
        }
        self.fft.inverse(&mut self.buf);
        if !clip {
            return;
        }
        let mean = bins.iter().map(|b| b.norm_sqr()).sum::<f32>() / (n * n) as f32;
        if let Some(clip_db) = self.papr.clip_db {
            let limit = mean * libm::powf(10.0, clip_db / 10.0);
            let amplitude = libm::sqrtf(limit);
            for _ in 0..self.papr.iterations {
                for x in self.buf.iter_mut() {
                    let power = x.norm_sqr();
                    if power > limit {
                        *x = x.scale(amplitude / libm::sqrtf(power));
                    }
                }
                self.fft.forward(&mut self.buf);
                for (x, &keep) in self.buf.iter_mut().zip(&self.in_band) {
                    if !keep {
                        *x = Complex32::ZERO;
                    }
                }
                self.fft.inverse(&mut self.buf);
            }
        }
        let gain2 = self.gain * self.gain;
        for x in &self.buf {
            let power = x.norm_sqr() * gain2;
            self.stats.peak = self.stats.peak.max(power);
            self.stats.mean += power / n as f32;
        }
        self.stats_count += 1;
    }

    /// Write the symbol in `self.buf` at `pos` with a cyclic prefix of
    /// `cp` samples and a body of `len` samples, tapered at both ends.
    /// Returns the start of the next symbol.
    fn emit(&self, frame: &mut [f32], pos: usize, cp: usize, len: usize) -> usize {
        let n = self.buf.len();
        let w = self.ramp.len();
        for m in 0..cp + len + w {
            let value = self.buf[(m + n - cp % n) % n];
            let t = pos + m;
            let mut sample = (value * self.up[t % n]).re * self.gain;
            if m < w {
                sample *= self.ramp[m];
            } else if m >= cp + len {
                sample *= self.ramp[w - 1 - (m - cp - len)];
            }
            frame[t] += sample;
        }
        pos + cp + len
    }
}

/// Duration of a frame with `header`, in seconds.
#[must_use]
pub fn frame_duration_s(profile: &Profile, header: &FrameHeader) -> f64 {
    frame_len(profile, header) as f64 / f64::from(AUDIO_RATE)
}
