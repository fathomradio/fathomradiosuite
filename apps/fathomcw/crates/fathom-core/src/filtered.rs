//! One signal, copied once more through a filter of the operator's choice.
//!
//! The decoder tries several widths and keeps the copy that reads best. By
//! hand, a narrow filter can part a station from its neighbour and a wide one
//! can hold a carrier that drifts or keys fast, where that choice was wrong.

use crate::analyze::{accept_channel, ChannelResult};
use crate::decode::{decode_envelope_at, order_stats, SpeedRange};
use crate::envelope::{quadrature_envelope_iq, quadrature_envelope_with};

/// Widths that can be asked for, in hertz.
pub const FILTER_HZ: std::ops::RangeInclusive<f32> = 20.0..=500.0;
/// The level the decoder's thresholds are made for.
const LEVEL: f32 = 0.5;

/// Copy the carrier at `freq_hz` through a filter `width_hz` wide, with steep
/// sides. `q` is the second half of an I/Q recording. `None` when nothing is
/// read there, or the filter cannot be made.
#[must_use]
pub fn copy_filtered(
    i: &[f32],
    q: Option<&[f32]>,
    sample_rate: u32,
    freq_hz: f32,
    width_hz: f32,
) -> Option<ChannelResult> {
    if sample_rate == 0 || !freq_hz.is_finite() || !FILTER_HZ.contains(&width_hz) {
        return None;
    }
    let (mut env, rate) = match q {
        Some(q) => quadrature_envelope_iq(i, q, sample_rate, freq_hz, width_hz, true),
        None => quadrature_envelope_with(i, sample_rate, freq_hz, width_hz, true),
    };
    if env.is_empty() {
        return None;
    }
    let mut sorted = env.clone();
    let [top] = order_stats(&mut sorted, &[(env.len() - 1) * 95 / 100]);
    if top.is_nan() || top <= 0.0 {
        return None;
    }
    env.iter_mut().for_each(|v| *v *= LEVEL / top);
    let decoded = decode_envelope_at(&env, rate, 1.25, SpeedRange::ANY);
    // It was asked for, so little text is enough.
    accept_channel(1, freq_hz, decoded, 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_audio, render_iq, Station};

    const RATE: u32 = 8_000;

    fn pair() -> [Station; 2] {
        let mut loud = Station::new("TEST DE W1AMXY W1AMXY TEST K", 780.0, 27.0, 12.0);
        loud.seed = 3;
        [Station::new("CQ DE K1ABC K1ABC K", 700.0, 20.0, 6.0), loud]
    }

    #[test]
    fn a_narrow_filter_parts_two_stations_that_a_wide_one_mixes() {
        let audio = render_audio(&pair(), RATE, 14.0, 0.02, 5);
        let narrow = copy_filtered(&audio, None, RATE, 700.0, 40.0).unwrap();
        assert!(narrow.text.contains("K1ABC K1ABC"), "{}", narrow.text);
        assert_eq!(narrow.callsigns, ["K1ABC"]);
        let wide = copy_filtered(&audio, None, RATE, 700.0, 300.0);
        assert!(
            wide.is_none_or(|wide| !wide.text.contains("K1ABC K1ABC")),
            "the neighbour made no difference"
        );
    }

    #[test]
    fn it_reads_iq_on_both_sides_of_the_centre() {
        let rate = 48_000;
        for freq in [-3_000.0, 3_000.0] {
            let station = Station::new("CQ DE K1ABC K1ABC K", freq, 22.0, 0.0);
            let (i, q) = render_iq(&[station], rate, 12.0, 0.02, 5);
            let copy = copy_filtered(&i, Some(&q), rate, freq, 80.0).unwrap();
            assert!(copy.text.contains("K1ABC K1ABC"), "{}", copy.text);
        }
    }

    #[test]
    fn a_fast_station_needs_a_wide_one() {
        let station = Station::new("CQ DE K1ABC K1ABC K", 700.0, 45.0, 10.0);
        let audio = render_audio(&[station], RATE, 8.0, 0.02, 5);
        let read = |width| copy_filtered(&audio, None, RATE, 700.0, width);
        assert!(read(150.0).unwrap().text.contains("K1ABC K1ABC"));
        assert!(read(20.0).is_none_or(|c| !c.text.contains("K1ABC")));
    }

    #[test]
    fn silence_and_odd_requests_give_nothing() {
        let audio = vec![0.0; 80_000];
        for (rate, freq, width) in [
            (RATE, 700.0, 80.0),
            (RATE, 700.0, 5.0),
            (RATE, 700.0, f32::NAN),
            (RATE, f32::NAN, 80.0),
            (0, 700.0, 80.0),
        ] {
            assert!(copy_filtered(&audio, None, rate, freq, width).is_none());
        }
        assert!(copy_filtered(&[], None, RATE, 700.0, 80.0).is_none());
    }
}
