//! Tones and waveforms: sections 4 and 5 of the QEX article.

use std::f64::consts::{LN_2, PI, TAU};

use super::code::{Code, CODE_BITS};

/// FT8, FT4 and the four speeds of JS8, which is made after FT8.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FtMode {
    Ft8,
    Ft4,
    Js8Slow,
    Js8Normal,
    Js8Fast,
    Js8Turbo,
}

impl FtMode {
    /// The modes for short contacts, with their own messages.
    pub const ALL: [Self; 2] = [Self::Ft8, Self::Ft4];
    /// The speeds of JS8.
    pub const JS8: [Self; 4] = [
        Self::Js8Slow,
        Self::Js8Normal,
        Self::Js8Fast,
        Self::Js8Turbo,
    ];

    /// One of the speeds of JS8.
    #[must_use]
    pub fn is_js8(self) -> bool {
        Self::JS8.contains(&self)
    }

    pub(super) fn code(self) -> Code {
        if self.is_js8() {
            Code::Js8
        } else {
            Code::Ft
        }
    }

    /// Catalog id.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Ft8 => "ft8",
            Self::Ft4 => "ft4",
            Self::Js8Slow => "js8-slow",
            Self::Js8Normal => "js8-normal",
            Self::Js8Fast => "js8-fast",
            Self::Js8Turbo => "js8-turbo",
        }
    }

    /// Length of a period in milliseconds. Periods start on the UTC minute.
    #[must_use]
    pub fn period_ms(self) -> u32 {
        match self {
            Self::Ft8 | Self::Js8Normal => 15_000,
            Self::Ft4 => 7_500,
            Self::Js8Slow => 30_000,
            Self::Js8Fast => 10_000,
            Self::Js8Turbo => 6_000,
        }
    }

    /// When a transmission starts in its period.
    #[must_use]
    pub fn start_s(self) -> f64 {
        match self {
            Self::Js8Fast => 0.2,
            Self::Js8Turbo => 0.1,
            _ => 0.5,
        }
    }

    /// Length of a tone in seconds, which is also one over the tone spacing.
    #[must_use]
    pub fn symbol_s(self) -> f64 {
        match self {
            Self::Ft8 | Self::Js8Normal => 0.160,
            Self::Ft4 => 0.048,
            Self::Js8Slow => 0.320,
            Self::Js8Fast => 0.100,
            Self::Js8Turbo => 0.050,
        }
    }

    /// Tones of a transmission.
    #[must_use]
    pub fn symbols(self) -> usize {
        match self {
            Self::Ft4 => 105,
            _ => 79,
        }
    }

    /// Different tones.
    pub(super) fn tones(self) -> usize {
        1 << self.bits()
    }

    /// Code bits a tone carries.
    pub(super) fn bits(self) -> usize {
        match self {
            Self::Ft4 => 2,
            _ => 3,
        }
    }

    /// Width of the signal, from the lowest tone to past the highest.
    #[must_use]
    pub fn width_hz(self) -> f64 {
        self.tones() as f64 / self.symbol_s()
    }

    /// How long a transmission is on the air.
    #[must_use]
    pub fn length_s(self) -> f64 {
        self.symbols() as f64 * self.symbol_s()
    }

    /// Bandwidth of the smoothing filter in symbols. JS8 has none.
    fn smoothing(self) -> Option<f64> {
        match self {
            Self::Ft8 => Some(2.0),
            Self::Ft4 => Some(1.0),
            _ => None,
        }
    }

    /// The known tones, and where each group of them starts.
    pub(super) fn sync(self) -> &'static [(usize, &'static [u8])] {
        const S: &[u8] = &[3, 1, 4, 0, 6, 5, 2];
        const J: &[u8] = &[4, 2, 5, 6, 1, 3, 0];
        match self {
            Self::Ft8 => &[(0, S), (36, S), (72, S)],
            Self::Js8Normal => &[(0, J), (36, J), (72, J)],
            Self::Ft4 => &[
                (1, &[0, 1, 3, 2]),
                (34, &[1, 0, 2, 3]),
                (67, &[2, 3, 1, 0]),
                (100, &[3, 2, 0, 1]),
            ],
            Self::Js8Slow | Self::Js8Fast | Self::Js8Turbo => &[
                (0, &[0, 6, 2, 3, 5, 4, 1]),
                (36, &[1, 5, 0, 2, 3, 6, 4]),
                (72, &[2, 5, 0, 6, 4, 1, 3]),
            ],
        }
    }

    /// Where each group of 29 tones with code bits starts.
    pub(super) fn data(self) -> &'static [usize] {
        match self {
            Self::Ft4 => &[5, 38, 71],
            _ => &[7, 43],
        }
    }

    /// The tone for the next bits, and the bits for a tone.
    pub(super) fn gray(self) -> &'static [u8] {
        match self {
            Self::Ft8 => &[0b000, 0b001, 0b011, 0b010, 0b110, 0b100, 0b101, 0b111],
            Self::Ft4 => &[0b00, 0b01, 0b11, 0b10],
            _ => &[0, 1, 2, 3, 4, 5, 6, 7],
        }
    }

    /// Changes the bits so that a call to anyone is not a long run of zeros.
    /// The same change brings them back.
    pub(super) fn whiten(self, message: u128) -> u128 {
        // Grouped as the article prints it.
        #[allow(clippy::unusual_byte_groupings)]
        const FT4: u128 =
            0b0100101001011110100010_0110110100101100001000_1010011110010101010110_11111000101;
        match self {
            Self::Ft4 => message ^ FT4,
            _ => message,
        }
    }
}

/// Tones in a group with code bits.
pub(super) const GROUP: usize = 29;

/// The tones that carry `message`.
#[must_use]
pub fn tones(mode: FtMode, message: u128) -> Vec<u8> {
    let word: [bool; CODE_BITS] = mode.code().encode(mode.whiten(message));
    let value = |bits: &[bool]| bits.iter().fold(0u8, |n, &bit| n << 1 | u8::from(bit));
    let tone = |bits: &[bool]| {
        let value = value(bits);
        mode.gray().iter().position(|&g| g == value).unwrap_or(0) as u8
    };
    let mut data = word.chunks(mode.bits()).map(tone);
    let mut out = vec![0; mode.symbols()];
    for &(start, known) in mode.sync() {
        out[start..start + known.len()].copy_from_slice(known);
    }
    for &start in mode.data() {
        for slot in &mut out[start..start + GROUP] {
            *slot = data.next().unwrap_or(0);
        }
    }
    out
}

/// Error function, to 1.5e-7 (Abramowitz and Stegun 7.1.26).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let sum = [
        1.061_405_429,
        -1.453_152_027,
        1.421_413_741,
        -0.284_496_736,
        0.254_829_592,
    ]
    .iter()
    .fold(0.0, |sum, c| (sum + c) * t);
    (1.0 - sum * (-x * x).exp()).copysign(x)
}

/// Phase in radians, relative to the lowest tone, and height of a
/// transmission at `rate` samples a second. Equations 1 to 3, with the ramps
/// at both ends.
pub(super) fn shape(
    mode: FtMode,
    tones: &[u8],
    rate: f64,
) -> impl Iterator<Item = (f64, f64)> + '_ {
    let symbol = mode.symbol_s() * rate;
    let k = (mode.smoothing()).map(|width| PI * (2.0 / LN_2).sqrt() * width);
    let pulse = move |t: f64| match k {
        Some(k) => 0.5 * (erf(k * (t + 0.5)) - erf(k * (t - 0.5))),
        None => f64::from((-0.5..0.5).contains(&t)),
    };
    let ramp = match mode {
        FtMode::Ft4 => 1.0,
        _ => 1.0 / 8.0,
    };
    let all = tones.len() as f64;
    let mut phase = 0.0;
    (0..(all * symbol).round() as usize).map(move |n| {
        let t = n as f64 / symbol;
        let now = t as usize;
        let near = now.saturating_sub(1)..(now + 2).min(tones.len());
        let tone: f64 = near
            .map(|at| f64::from(tones[at]) * pulse(t - at as f64 - 0.5))
            .sum();
        let out = phase;
        phase = (phase + TAU * tone / symbol) % TAU;
        let edge = t.min(all - t) / ramp;
        let height = if edge < 1.0 {
            0.5 * (1.0 - (PI * edge).cos())
        } else {
            1.0
        };
        (out, height)
    })
}

/// A transmission with its lowest tone at `base_hz`.
#[must_use]
pub fn waveform(mode: FtMode, tones: &[u8], base_hz: f64, rate: f64) -> Vec<f32> {
    shape(mode, tones, rate)
        .enumerate()
        .map(|(n, (phase, height))| {
            let carrier = TAU * (base_hz * n as f64 / rate).fract();
            (height * (carrier + phase).cos()) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::message::pack;
    use super::*;

    #[test]
    fn tones_follow_the_layout_of_the_article() {
        let message = pack("CQ K1ABC FN31").unwrap();
        for mode in FtMode::ALL {
            let sent = tones(mode, message);
            assert_eq!(sent.len(), mode.symbols());
            for &(start, known) in mode.sync() {
                assert_eq!(&sent[start..start + known.len()], known);
            }
            let known: usize = mode.sync().iter().map(|(_, known)| known.len()).sum();
            let data = mode.data().len() * GROUP;
            assert_eq!(data * mode.bits(), CODE_BITS);
            let ramps = if mode == FtMode::Ft4 { 2 } else { 0 };
            assert_eq!(known + data + ramps, mode.symbols());
        }
        assert_eq!(tones(FtMode::Ft4, message)[104], 0);
        assert!((FtMode::Ft8.length_s() - 12.64).abs() < 1.0e-9);
        assert!((FtMode::Ft4.length_s() - 5.04).abs() < 1.0e-9);
    }

    #[test]
    fn the_waveform_is_smooth_and_as_long_as_it_should_be() {
        for mode in FtMode::ALL {
            let sent = tones(mode, pack("K1ABC K1ABD RR73").unwrap());
            for rate in [8_000.0, 44_100.0, 48_000.0] {
                let audio = waveform(mode, &sent, 1_500.0, rate);
                assert_eq!(audio.len(), (mode.length_s() * rate).round() as usize);
                assert!(audio[0].abs() < 1.0e-3 && audio[audio.len() - 1].abs() < 0.01);
                assert!(audio.iter().all(|s| s.abs() <= 1.0));
            }
        }
    }

    #[test]
    fn the_error_function_is_close() {
        for (x, value) in [
            (0.0, 0.0),
            (0.5, 0.520_499_9),
            (-1.0, -0.842_700_8),
            (3.0, 0.999_977_9),
        ] {
            assert!((erf(x) - value).abs() < 1.0e-6, "{x}");
        }
    }
}
