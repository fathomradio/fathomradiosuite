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
//!
//! What the symbol edges leave beyond the outer carriers would take the
//! 2800 Hz profile past 2.8 kHz, so its finished frames go through a short
//! band-pass filter. To a receiver the filter is part of the channel: the
//! pilots measure its gain. It moves the signal later by half its length,
//! into the silence that ends each frame. The other profiles have room,
//! and go without it because it costs 64-QAM some margin on fading paths.

use alloc::vec;
use alloc::vec::Vec;
use core::f64::consts::TAU;

use fathommodem_dsp::{fir, Complex32, Fft, Window};

use crate::conv;
use crate::error::PhyError;
use crate::header::{FrameHeader, HEADER_BITS};
use crate::profile::{Profile, AUDIO_RATE};
use crate::symbols::Known;

/// Taps of the band-pass filter: one more than the shortest silence after
/// a frame, so its tail ends with the frame.
const FILTER_TAPS: usize = 65;
/// Distance from the outer carriers to the filter's -6 dB points, in hertz.
const FILTER_EDGE_HZ: f32 = 10.0;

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
pub fn payload_symbols(header: &FrameHeader) -> usize {
    let profile = header.profile.profile();
    let per_symbol = profile.data_carriers() * header.modulation.bits_per_symbol();
    header.payload_bits().div_ceil(per_symbol)
}

/// Header slots on the air: the header bits repeated over the data
/// carriers of the header symbols.
pub(crate) fn header_slots(profile: &Profile) -> usize {
    profile.header_symbols * profile.data_carriers()
}

/// Coded header bits. The header slots carry them in order, starting
/// again when they run out; each repetition starts
/// [`Profile::header_rotation`] bits further on.
pub(crate) const HEADER_CODED_BITS: usize = 2 * (HEADER_BITS + conv::TAIL);

/// The coded header bit that header slot `slot` carries.
pub(crate) fn header_bit(profile: &Profile, slot: usize) -> usize {
    let copy = slot / HEADER_CODED_BITS;
    (slot + copy * profile.header_rotation) % HEADER_CODED_BITS
}

/// Audio samples in a frame with `header`.
#[must_use]
pub fn frame_len(header: &FrameHeader) -> usize {
    let profile = header.profile.profile();
    profile.audio_preamble_len()
        + payload_symbols(header) * profile.audio_symbol_len()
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

/// Builds frames for one profile and every other profile that shares
/// its carriers.
#[derive(Clone, Debug)]
pub struct Transmitter {
    profile: Profile,
    /// Known symbols of each profile this transmitter sends.
    known: Vec<(Profile, Known)>,
    fft: Fft,
    papr: PaprControl,
    /// Carrier at the centre frequency, one FFT length of it.
    up: Vec<Complex32>,
    /// Rising edge of a symbol.
    ramp: Vec<f32>,
    in_band: Vec<bool>,
    gain: f32,
    /// Band-pass filter for finished frames; empty for none.
    filter: Vec<f32>,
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
        let filter = band_filter(&profile);
        let known = crate::profile::ProfileId::ALL
            .iter()
            .map(|id| id.profile())
            .filter(|p| p.shares_carriers(&profile))
            .map(|p| (p, Known::new(&p)))
            .collect();
        Self {
            known,
            profile,
            fft,
            papr,
            up,
            ramp,
            in_band,
            gain,
            filter,
            buf: vec![Complex32::ZERO; n],
            stats: PaprStats::default(),
            stats_count: 0,
        }
    }

    /// The profile the transmitter was made for.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Whether the transmitter sends frames of `profile`: the profile
    /// it was made for, or one that shares its carriers.
    #[must_use]
    pub fn sends(&self, profile: crate::ProfileId) -> bool {
        self.known.iter().any(|(p, _)| p.id == profile)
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
    /// [`FrameHeader::payload_bits`] bits. The frame uses the profile
    /// the header names.
    ///
    /// # Errors
    ///
    /// [`PhyError::BadHeader`] if the header is out of range or names a
    /// profile this transmitter does not send (see
    /// [`Transmitter::sends`]), [`PhyError::PayloadLength`] if `payload`
    /// has the wrong length.
    pub fn modulate(
        &mut self,
        header: &FrameHeader,
        payload: &[bool],
        out: &mut Vec<f32>,
    ) -> Result<(), PhyError> {
        let Some(index) = self.known.iter().position(|(p, _)| p.id == header.profile) else {
            return Err(PhyError::BadHeader);
        };
        if !header.is_valid() {
            return Err(PhyError::BadHeader);
        }
        if payload.len() != header.payload_bits() {
            return Err(PhyError::PayloadLength);
        }
        let p = self.known[index].0;
        let known = self.known[index].1.clone();
        let start = out.len();
        out.resize(start + frame_len(header), 0.0);
        let frame = &mut out[start..];
        self.stats = PaprStats::default();
        self.stats_count = 0;
        let mut pos = 0;
        let mut bins = vec![Complex32::ZERO; p.carriers];

        bins.copy_from_slice(&known.sync);
        self.symbol(&bins, false);
        pos = self.emit(frame, pos, 0, p.sync_len() * p.decimation);

        bins.copy_from_slice(&known.reference);
        self.symbol(&bins, false);
        let cp = p.cp_len * p.decimation;
        let body = p.audio_fft_len();
        pos = self.emit(frame, pos, cp, body);

        let coded = conv::encode(&header.to_bits());
        let mut slot_bits = vec![false; header_slots(&p)];
        for (j, bit) in slot_bits.iter_mut().enumerate() {
            *bit = coded[header_bit(&p, j)] ^ known.header_whitening(j);
        }
        let per_header_symbol = p.data_carriers();
        for (h, chunk) in slot_bits.chunks(per_header_symbol).enumerate() {
            fill_symbol(&p, &known, &mut bins, 1 + h, chunk, crate::Modulation::Bpsk);
            self.symbol(&bins, true);
            pos = self.emit(frame, pos, cp, body);
        }

        let modulation = header.modulation;
        let per_symbol = p.data_carriers() * modulation.bits_per_symbol();
        let symbols = payload_symbols(header);
        let mut bits = vec![false; per_symbol];
        for s in 0..symbols {
            for (k, bit) in bits.iter_mut().enumerate() {
                let index = s * per_symbol + k;
                let value = payload.get(index).copied().unwrap_or(false);
                *bit = value ^ known.payload_whitening(index);
            }
            fill_symbol(
                &p,
                &known,
                &mut bins,
                1 + p.header_symbols + s,
                &bits,
                modulation,
            );
            self.symbol(&bins, true);
            pos = self.emit(frame, pos, cp, body);
        }
        if self.stats_count > 0 {
            self.stats.mean /= self.stats_count as f32;
        }
        if !self.filter.is_empty() {
            self.narrow(&mut out[start..]);
        }
        Ok(())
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

    /// Send a finished frame through the band-pass filter, in place.
    fn narrow(&self, frame: &mut [f32]) {
        // From the end, so the samples still needed are unchanged.
        for t in (0..frame.len()).rev() {
            let first = t.saturating_sub(self.filter.len() - 1);
            frame[t] = frame[first..=t]
                .iter()
                .rev()
                .zip(&self.filter)
                .map(|(x, h)| x * h)
                .sum();
        }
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

/// Put pilots and the mapped `bits` on the carriers of symbol `symbol`
/// (the reference symbol being 0).
fn fill_symbol(
    profile: &Profile,
    known: &Known,
    bins: &mut [Complex32],
    symbol: usize,
    bits: &[bool],
    modulation: crate::Modulation,
) {
    let bps = modulation.bits_per_symbol();
    let mut chunks = bits.chunks_exact(bps);
    let mut pilot = 0;
    for (i, bin) in bins.iter_mut().enumerate() {
        if profile.is_pilot(i) {
            *bin = known.pilot(symbol, pilot, i);
            pilot += 1;
        } else {
            *bin = chunks.next().map_or(Complex32::ZERO, |c| modulation.map(c));
        }
    }
}

/// The band-pass filter for frames of `profile`, or nothing.
fn band_filter(profile: &Profile) -> Vec<f32> {
    if !profile.filtered {
        return Vec::new();
    }
    let outer = (profile.carriers - 1) as f32 / 2.0 * profile.carrier_spacing_hz();
    let reach = outer + FILTER_EDGE_HZ;
    let centre = profile.center_hz as f32;
    let mut taps = vec![0.0; FILTER_TAPS];
    fir::bandpass(
        (centre - reach) / AUDIO_RATE as f32,
        (centre + reach) / AUDIO_RATE as f32,
        Window::Kaiser { beta: 2.0 },
        &mut taps,
    )
    .expect("the profile lies inside the audio band");
    taps
}

/// Duration of a frame with `header`, in seconds.
#[must_use]
pub fn frame_duration_s(header: &FrameHeader) -> f64 {
    frame_len(header) as f64 / f64::from(AUDIO_RATE)
}

#[cfg(test)]
mod tests {
    use super::{header_bit, header_slots, HEADER_CODED_BITS};
    use crate::Profile;

    #[test]
    fn the_wide_header_repeats_in_order() {
        let p = Profile::WIDE_2300;
        for slot in 0..header_slots(&p) {
            assert_eq!(header_bit(&p, slot), slot % HEADER_CODED_BITS);
        }
    }

    #[test]
    fn robust_header_copies_land_on_different_symbols_and_carriers() {
        let p = Profile::ROBUST_2300;
        let per_symbol = p.data_carriers();
        let slots = header_slots(&p);
        assert_eq!(slots, 4 * HEADER_CODED_BITS);
        for bit in 0..HEADER_CODED_BITS {
            let places: Vec<(usize, usize)> = (0..slots)
                .filter(|&s| header_bit(&p, s) == bit)
                .map(|s| (s / per_symbol, s % per_symbol))
                .collect();
            assert_eq!(places.len(), 4);
            let mut symbols: Vec<usize> = places.iter().map(|p| p.0).collect();
            symbols.dedup();
            assert_eq!(symbols.len(), 4, "{bit}");
            let carriers: Vec<usize> = places.iter().map(|p| p.1).collect();
            let spread = carriers.iter().max().unwrap() - carriers.iter().min().unwrap();
            assert!(spread >= per_symbol / 2 - 1, "{bit} {carriers:?}");
        }
    }
}
