// SPDX-License-Identifier: GPL-2.0-or-later

//! OFDM numerology of each profile.
//!
//! A profile fixes the carrier spacing, the number of carriers, the
//! cyclic prefix, the pilot pattern and the preamble. Audio runs at
//! [`AUDIO_RATE`]. The receiver mixes the audio down to complex baseband
//! and decimates it by [`Profile::decimation`]; its FFT runs at that
//! lower rate.

/// Audio sample rate of every profile, in hertz.
pub const AUDIO_RATE: u32 = 8000;

/// Start of the 500 Hz profile's reference symbol within the
/// pseudo-random sequence, the start that gives its reference symbol the
/// lowest peak-to-average power.
const NARROW_REFERENCE_OFFSET: usize = 396;
/// Start of the 2800 Hz profile's reference symbol within the
/// pseudo-random sequence, chosen the same way.
const WIDE_2800_REFERENCE_OFFSET: usize = 229;

/// Which profile a frame uses. The value is sent in the frame header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProfileId {
    /// About 2300 Hz occupied bandwidth.
    Wide2300,
    /// The robust low-SNR profile: the carriers of the 2300 Hz profile
    /// with a longer preamble, a longer header and extra parity sent
    /// with every codeword.
    Robust2300,
    /// About 500 Hz occupied bandwidth, for narrow channels and low
    /// SNR: the same power in a fifth of the bandwidth.
    Narrow500,
    /// About 2700 Hz occupied bandwidth, the widest that fits the 2.8 kHz
    /// limit and a 2.8 kHz transmit filter.
    Wide2800,
}

impl ProfileId {
    /// Every profile that is implemented. Automatic mode detection
    /// listens for all of them: one receiver per set of carriers, each
    /// with one demodulator per profile on those carriers.
    pub const ALL: [Self; 4] = [
        Self::Wide2300,
        Self::Robust2300,
        Self::Narrow500,
        Self::Wide2800,
    ];

    /// One profile for each set of carriers among [`ProfileId::ALL`], in
    /// that order. A [`Receiver`](crate::Receiver) made for each one
    /// hears every profile: the 2300 Hz profile (with the robust
    /// profile), the 500 Hz profile and the 2800 Hz profile.
    #[must_use]
    pub fn carrier_sets() -> alloc::vec::Vec<Profile> {
        let mut sets: alloc::vec::Vec<Profile> = alloc::vec::Vec::new();
        for id in Self::ALL {
            let p = id.profile();
            if !sets.iter().any(|s| s.shares_carriers(&p)) {
                sets.push(p);
            }
        }
        sets
    }

    /// Short name of the profile's bandwidth, for reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Wide2300 => "2300",
            Self::Robust2300 => "robust",
            Self::Narrow500 => "500",
            Self::Wide2800 => "2800",
        }
    }

    /// The profile's parameters.
    #[must_use]
    pub const fn profile(self) -> Profile {
        match self {
            Self::Wide2300 => Profile::WIDE_2300,
            Self::Robust2300 => Profile::ROBUST_2300,
            Self::Narrow500 => Profile::NARROW_500,
            Self::Wide2800 => Profile::WIDE_2800,
        }
    }

    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Wide2300 => 0,
            Self::Robust2300 => 1,
            Self::Narrow500 => 2,
            Self::Wide2800 => 3,
        }
    }

    pub(crate) const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Wide2300),
            1 => Some(Self::Robust2300),
            2 => Some(Self::Narrow500),
            3 => Some(Self::Wide2800),
            _ => None,
        }
    }
}

/// OFDM parameters of one profile.
///
/// Carriers are numbered `0..carriers`. Carrier `i` sits at
/// `center_hz + (first_carrier + i) * carrier_spacing_hz()`. Every
/// `pilot_spacing`-th carrier, starting with carrier 0, is a pilot in
/// every symbol; the last carrier is a pilot too, so the pilots span the
/// whole band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Which profile this is.
    pub id: ProfileId,
    /// Audio samples per baseband sample in the receiver.
    pub decimation: usize,
    /// FFT length at the baseband rate.
    pub fft_len: usize,
    /// Cyclic prefix at the baseband rate, in samples.
    pub cp_len: usize,
    /// Length of the raised-cosine edge of each symbol, in audio samples.
    /// Neighbouring symbols overlap by this much inside the cyclic prefix.
    pub taper_len: usize,
    /// Offset of carrier 0 from the centre, in carrier spacings.
    pub first_carrier: i32,
    /// Number of carriers.
    pub carriers: usize,
    /// Distance between pilot carriers.
    pub pilot_spacing: usize,
    /// Centre of the signal in the audio passband, in hertz. Must be a
    /// whole number of carrier spacings.
    pub center_hz: u32,
    /// Period of the synchronisation preamble, at the baseband rate.
    pub sync_period: usize,
    /// Periods in the synchronisation preamble.
    pub sync_repeats: usize,
    /// Header symbols after the reference symbol.
    pub header_symbols: usize,
    /// Silence after each frame, in audio samples.
    pub guard_len: usize,
    /// Start of the reference symbol's values within the pseudo-random
    /// sequence. Profiles that share carriers have different reference
    /// symbols, so a receiver tells their frames apart.
    pub reference_offset: usize,
    /// How far each repetition of the coded header is rotated, in coded
    /// bits, so that the copies of one bit land on different carriers.
    pub header_rotation: usize,
    /// Detection threshold of the normalised preamble correlation.
    pub detect_threshold: f32,
    /// Increments of extra parity sent with each codeword of a first
    /// transmission.
    pub extra_parity: usize,
    /// Whether the transmitter cuts what is left beyond the outer
    /// carriers with a filter.
    pub filtered: bool,
}

impl Profile {
    /// 73 carriers 31.25 Hz apart around 1500 Hz: 2281 Hz occupied,
    /// 32 ms symbols with a 5 ms cyclic prefix, 2 ms of which is the
    /// overlapping edge.
    pub const WIDE_2300: Self = Self {
        id: ProfileId::Wide2300,
        decimation: 2,
        fft_len: 128,
        cp_len: 20,
        taper_len: 16,
        first_carrier: -36,
        carriers: 73,
        pilot_spacing: 4,
        center_hz: 1500,
        sync_period: 64,
        sync_repeats: 6,
        header_symbols: 3,
        guard_len: 64,
        reference_offset: crate::pn::REFERENCE_OFFSET,
        header_rotation: 0,
        detect_threshold: 0.05,
        extra_parity: 0,
        filtered: false,
    };

    /// The robust low-SNR profile. It has the carriers and symbols of
    /// the 2300 Hz profile, so one receiver front end serves both, but a
    /// preamble twice as long, for detection at lower SNR, eight header
    /// symbols that send the coded header four times on different
    /// carriers, and three increments of extra parity after every
    /// codeword, which leave a quarter of the code rate.
    pub const ROBUST_2300: Self = Self {
        id: ProfileId::Robust2300,
        sync_repeats: 12,
        header_symbols: 8,
        reference_offset: 263,
        header_rotation: 27,
        detect_threshold: 0.01,
        extra_parity: 3,
        ..Self::WIDE_2300
    };

    /// 31 carriers 15.625 Hz apart around 1500 Hz: 484 Hz occupied,
    /// 64 ms symbols with a 5 ms cyclic prefix. The receiver decimates
    /// by 4, so its FFT is as long as the 2300 Hz profile's. The longer
    /// symbols halve the carrier spacing; a pilot on every sixth carrier
    /// keeps the pilots about 94 Hz apart. Five header symbols carry the
    /// coded header a little more than once, which the higher power per
    /// carrier makes up for.
    pub const NARROW_500: Self = Self {
        id: ProfileId::Narrow500,
        decimation: 4,
        fft_len: 128,
        cp_len: 10,
        taper_len: 16,
        first_carrier: -15,
        carriers: 31,
        pilot_spacing: 6,
        center_hz: 1500,
        sync_period: 64,
        sync_repeats: 6,
        header_symbols: 5,
        guard_len: 64,
        reference_offset: NARROW_REFERENCE_OFFSET,
        header_rotation: 0,
        detect_threshold: 0.05,
        extra_parity: 0,
        filtered: false,
    };

    /// 87 carriers 31.25 Hz apart around 1625 Hz: 2719 Hz occupied, from
    /// 266 Hz to 2984 Hz, with the symbols, pilots and header of the
    /// 2300 Hz profile.
    pub const WIDE_2800: Self = Self {
        id: ProfileId::Wide2800,
        first_carrier: -43,
        carriers: 87,
        center_hz: 1625,
        filtered: true,
        reference_offset: WIDE_2800_REFERENCE_OFFSET,
        ..Self::WIDE_2300
    };

    /// Whether `other` has the same carriers, symbols and audio
    /// processing, so that one transmitter and one receiver front end
    /// serve both.
    #[must_use]
    pub const fn shares_carriers(&self, other: &Self) -> bool {
        self.decimation == other.decimation
            && self.fft_len == other.fft_len
            && self.cp_len == other.cp_len
            && self.taper_len == other.taper_len
            && self.first_carrier == other.first_carrier
            && self.carriers == other.carriers
            && self.pilot_spacing == other.pilot_spacing
            && self.center_hz == other.center_hz
            && self.sync_period == other.sync_period
    }

    /// Baseband sample rate in the receiver, in hertz.
    #[must_use]
    pub const fn baseband_rate(&self) -> u32 {
        AUDIO_RATE / self.decimation as u32
    }

    /// Carrier spacing, in hertz.
    #[must_use]
    pub fn carrier_spacing_hz(&self) -> f32 {
        self.baseband_rate() as f32 / self.fft_len as f32
    }

    /// Bandwidth from the lower edge of the lowest carrier to the upper
    /// edge of the highest, in hertz.
    #[must_use]
    pub fn occupied_bandwidth_hz(&self) -> f32 {
        self.carriers as f32 * self.carrier_spacing_hz()
    }

    /// Whether carrier `i` is a pilot.
    #[must_use]
    pub const fn is_pilot(&self, i: usize) -> bool {
        i.is_multiple_of(self.pilot_spacing) || i + 1 == self.carriers
    }

    /// Pilot carriers per symbol.
    #[must_use]
    pub const fn pilots(&self) -> usize {
        let mut count = 0;
        let mut i = 0;
        while i < self.carriers {
            if self.is_pilot(i) {
                count += 1;
            }
            i += 1;
        }
        count
    }

    /// Data carriers per symbol.
    #[must_use]
    pub const fn data_carriers(&self) -> usize {
        self.carriers - self.pilots()
    }

    /// FFT length at the audio rate.
    #[must_use]
    pub const fn audio_fft_len(&self) -> usize {
        self.fft_len * self.decimation
    }

    /// One symbol with its cyclic prefix, at the baseband rate.
    #[must_use]
    pub const fn symbol_len(&self) -> usize {
        self.fft_len + self.cp_len
    }

    /// One symbol with its cyclic prefix, in audio samples.
    #[must_use]
    pub const fn audio_symbol_len(&self) -> usize {
        self.symbol_len() * self.decimation
    }

    /// Length of one symbol, in seconds.
    #[must_use]
    pub fn symbol_duration_s(&self) -> f64 {
        self.audio_symbol_len() as f64 / f64::from(AUDIO_RATE)
    }

    /// Length of the synchronisation preamble, at the baseband rate.
    #[must_use]
    pub const fn sync_len(&self) -> usize {
        self.sync_period * self.sync_repeats
    }

    /// Audio samples before the first payload symbol: preamble,
    /// reference symbol and header.
    #[must_use]
    pub const fn audio_preamble_len(&self) -> usize {
        (self.sync_len() + (1 + self.header_symbols) * self.symbol_len()) * self.decimation
    }

    /// FFT bin, at the audio rate, of the centre frequency.
    #[must_use]
    pub const fn center_bin(&self) -> usize {
        self.center_hz as usize * self.audio_fft_len() / AUDIO_RATE as usize
    }

    /// Offset of carrier `i` from the centre, in carrier spacings.
    #[must_use]
    pub const fn carrier_offset(&self, i: usize) -> i32 {
        self.first_carrier + i as i32
    }

    /// FFT bin of carrier `i` in a transform of `len` points centred on
    /// the centre frequency.
    #[must_use]
    pub const fn carrier_bin(&self, i: usize, len: usize) -> usize {
        self.carrier_offset(i).rem_euclid(len as i32) as usize
    }

    /// Largest carrier offset the receiver acquires, in hertz.
    #[must_use]
    pub fn max_offset_hz(&self) -> f32 {
        // The receive filter passes the occupied band plus this much on
        // either side.
        150.0
    }
}

#[cfg(test)]
mod tests {
    use super::{Profile, ProfileId, AUDIO_RATE};
    use crate::MAX_OCCUPIED_BANDWIDTH_HZ;

    #[test]
    fn wide_profile_numbers() {
        let p = Profile::WIDE_2300;
        assert_eq!(p.baseband_rate(), 4000);
        assert!((p.carrier_spacing_hz() - 31.25).abs() < 1e-6);
        assert!((p.occupied_bandwidth_hz() - 2281.25).abs() < 1e-3);
        assert_eq!(p.pilots(), 19);
        assert_eq!(p.data_carriers(), 54);
        assert_eq!(p.center_bin(), 48);
        assert!((p.symbol_duration_s() - 0.037).abs() < 1e-12);
        // The centre is a whole number of carrier spacings.
        assert_eq!(
            p.center_bin() * AUDIO_RATE as usize,
            p.center_hz as usize * p.audio_fft_len()
        );
    }

    #[test]
    fn every_profile_fits_the_band() {
        for id in ProfileId::ALL {
            let p = id.profile();
            assert!(p.occupied_bandwidth_hz() <= MAX_OCCUPIED_BANDWIDTH_HZ as f32);
            let low = p.center_hz as f32 + (p.first_carrier as f32 - 0.5) * p.carrier_spacing_hz();
            assert!(low > 200.0);
            let high = low + p.occupied_bandwidth_hz();
            assert!(high < 3000.0);
            assert!(p.is_pilot(0) && p.is_pilot(p.carriers - 1));
            assert_eq!(ProfileId::from_code(id.code()), Some(id));
        }
    }

    #[test]
    fn new_profile_numbers() {
        let n = Profile::NARROW_500;
        assert_eq!(n.baseband_rate(), 2000);
        assert!((n.carrier_spacing_hz() - 15.625).abs() < 1e-6);
        assert!((n.occupied_bandwidth_hz() - 484.375).abs() < 1e-3);
        assert_eq!((n.pilots(), n.data_carriers()), (6, 25));
        assert!((n.symbol_duration_s() - 0.069).abs() < 1e-12);
        assert_eq!(n.sync_period * 2, n.fft_len);
        let w = Profile::WIDE_2800;
        assert!((w.occupied_bandwidth_hz() - 2718.75).abs() < 1e-3);
        assert_eq!((w.pilots(), w.data_carriers()), (23, 64));
        assert_eq!(w.center_bin(), 52);
        let ids: Vec<ProfileId> = ProfileId::carrier_sets().iter().map(|p| p.id).collect();
        assert_eq!(
            ids,
            [
                ProfileId::Wide2300,
                ProfileId::Narrow500,
                ProfileId::Wide2800
            ]
        );
        // The header fits in the header symbols of every profile.
        for id in ProfileId::ALL {
            let p = id.profile();
            assert!(p.header_symbols * p.data_carriers() >= 108, "{id:?}");
        }
    }
}
