//! Pictures the operator sends from a window.

use fathomdigital_core::SampleRate;
use fathomdigital_modes::sstv::{self, Picture, PictureEvent, SstvMode, SstvReceiver};

use crate::base64;

/// Noise in [`rehearse`], against a picture at 0.8.
const NOISE: f32 = 0.15;

fn read(mode: SstvMode, rgb: &str) -> Result<Picture, String> {
    let rgb = base64::decode(rgb).ok_or("the picture is not whole")?;
    let (width, height) = mode.size();
    if rgb.len() != width * height * 3 {
        return Err(format!("{} takes {width} by {height}", mode.name()));
    }
    Ok(Picture { width, height, rgb })
}

/// The audio of a picture, given as red, green and blue in base64.
///
/// # Errors
///
/// The picture is not of the mode's size, or the rate is too low.
pub fn audio(mode: SstvMode, rgb: &str, rate: SampleRate) -> Result<Vec<f32>, String> {
    let mut pcm = Vec::new();
    sstv::encode(mode, &read(mode, rgb)?, rate, &mut pcm).map_err(|e| e.to_string())?;
    Ok(pcm)
}

/// What a receiver makes of the picture through noise. No device and no
/// radio takes part in it.
///
/// # Errors
///
/// As for [`audio`], or there is no such mode.
pub fn rehearse(mode: &str, rgb: &str) -> Result<String, String> {
    let mode = SstvMode::named(mode).ok_or("there is no such picture mode")?;
    let rate = SampleRate::HZ_12K;
    let mut pcm = audio(mode, rgb, rate)?;
    pcm.resize(pcm.len() + 2 * rate.hz() as usize, 0.0);
    // Any steady stream of numbers will do.
    let mut state = 1_u64;
    let mut chance = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 40) as f32 / (1_u64 << 24) as f32 - 0.5
    };
    for sample in &mut pcm {
        // Four together are close enough to normal, with a spread of 0.58.
        *sample += NOISE * (chance() + chance() + chance() + chance()) / 0.577;
    }
    let mut out = Vec::new();
    let mut receiver = SstvReceiver::new();
    receiver
        .push(&pcm, rate, &mut out)
        .map_err(|e| e.to_string())?;
    receiver.reset(&mut out);
    out.into_iter()
        .find_map(|event| match event {
            PictureEvent::Done { picture, .. }
                if (picture.width, picture.height) == mode.size() =>
            {
                Some(base64::encode(&picture.rgb))
            }
            _ => None,
        })
        .ok_or_else(|| "it was not received".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rehearsal_gives_the_picture_back_with_noise() {
        for mode in [SstvMode::Martin1, SstvMode::Pd120] {
            let sent = sstv::test_picture(mode);
            let back = rehearse(mode.id(), &base64::encode(&sent.rgb)).unwrap();
            let back = base64::decode(&back).unwrap();
            let off: f64 = sent
                .rgb
                .iter()
                .zip(&back)
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum::<f64>()
                / back.len() as f64;
            assert!((2.0..40.0).contains(&off), "{off}");
        }
        assert!(rehearse("martin-9", "").is_err());
        assert!(rehearse("martin-1", "AAAA").is_err());
    }

    #[test]
    fn the_window_knows_the_same_formats() {
        let page = include_str!("../../../web/cards.ts");
        for mode in SstvMode::ALL {
            let (w, h) = mode.size();
            let row = format!(
                "  \"{}\": [\"{}\", {w}, {h}, {:.1}],\n",
                mode.id(),
                mode.name(),
                mode.seconds()
            );
            assert!(page.contains(&row), "{row}");
        }
    }
}
