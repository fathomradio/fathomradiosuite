// SPDX-License-Identifier: GPL-2.0-or-later

//! The input gain that a sound card or sound server has itself.
//!
//! It is a setting of the whole computer: every program that listens to the
//! input hears it. It is read when somebody looks, and set only when the
//! operator moves it. The switch that chooses or mutes an input is left alone.
//!
//! Linux with the `input-gain` feature, through ALSA's mixer. Elsewhere there
//! is none to tell.

/// The gain of an input.
#[derive(Clone, Debug, PartialEq)]
pub struct InputGain {
    /// Its name in the mixer, such as `Capture`.
    pub control: String,
    /// From nothing to the most, 0 to 100.
    pub percent: u8,
    /// In decibels, when the card says so.
    pub db: Option<f32>,
}

/// The names that mean the whole input, best first.
#[cfg(all(target_os = "linux", feature = "input-gain"))]
const WHOLE: [&str; 3] = ["Capture", "Mic", "Line"];

/// The mixer that belongs to the device with this ID from
/// [`crate::AudioDevice::id`]. None is the default input.
#[cfg(any(all(target_os = "linux", feature = "input-gain"), test))]
fn mixer_of(id: Option<&str>) -> String {
    let Some(id) = id else {
        return "default".into();
    };
    let pcm = id.strip_prefix("alsa:").unwrap_or(id);
    if let Some((_, rest)) = pcm.split_once("CARD=") {
        let card = rest.split(',').next().unwrap_or_default();
        return format!("hw:{card}");
    }
    match pcm.split_once(':') {
        // `hw:1,0` and `plughw:1,0` name the card first.
        Some((_, rest)) => format!("hw:{}", rest.split(',').next().unwrap_or_default()),
        None => pcm.into(),
    }
}

/// Where a volume lies between the least and the most.
#[cfg(any(all(target_os = "linux", feature = "input-gain"), test))]
fn percent_of(volume: i64, (least, most): (i64, i64)) -> u8 {
    let part = (volume - least) as f64 / (most - least).max(1) as f64;
    (part.clamp(0.0, 1.0) * 100.0).round() as u8
}

#[cfg(all(target_os = "linux", feature = "input-gain"))]
mod mixer {
    use alsa::mixer::{Mixer, Selem, SelemChannelId};

    use super::{mixer_of, percent_of, InputGain, WHOLE};

    fn with<T>(
        id: Option<&str>,
        work: impl FnOnce(&Selem<'_>) -> alsa::Result<T>,
    ) -> Result<T, String> {
        let name = mixer_of(id);
        let none = || "this input has no gain of its own to set".to_string();
        let mixer = Mixer::new(&name, false).map_err(|_| none())?;
        let mut controls: Vec<Selem<'_>> = mixer
            .iter()
            .filter_map(Selem::new)
            .filter(|s| s.has_capture_volume() && s.get_capture_volume_range().1 > 0)
            .collect();
        controls.sort_by_key(|s| {
            let id = s.get_id();
            let name = id.get_name().unwrap_or_default();
            let rank = WHOLE.iter().position(|w| *w == name);
            (rank.unwrap_or(WHOLE.len()), id.get_index())
        });
        let first = controls.first().ok_or_else(none)?;
        work(first).map_err(|e| format!("the mixer refused: {e}"))
    }

    fn read(control: &Selem<'_>) -> alsa::Result<InputGain> {
        let channel = SelemChannelId::mono();
        let range = control.get_capture_volume_range();
        Ok(InputGain {
            control: control.get_id().get_name().unwrap_or_default().into(),
            percent: percent_of(control.get_capture_volume(channel)?, range),
            db: control.get_capture_vol_db(channel).ok().map(|m| m.to_db()),
        })
    }

    pub(super) fn get(id: Option<&str>) -> Result<InputGain, String> {
        with(id, read)
    }

    pub(super) fn set(id: Option<&str>, percent: u8) -> Result<InputGain, String> {
        with(id, |control| {
            let (least, most) = control.get_capture_volume_range();
            let part = f64::from(percent.min(100)) / 100.0;
            let to = least + ((most - least) as f64 * part).round() as i64;
            control.set_capture_volume_all(to)?;
            read(control)
        })
    }
}

#[cfg(not(all(target_os = "linux", feature = "input-gain")))]
mod mixer {
    use super::InputGain;

    const NONE: &str = "the gain of a sound card can be set here on Linux only";

    pub(super) fn get(_: Option<&str>) -> Result<InputGain, String> {
        Err(NONE.into())
    }

    pub(super) fn set(_: Option<&str>, _: u8) -> Result<InputGain, String> {
        Err(NONE.into())
    }
}

/// The gain of the input with this ID, or of the default input.
///
/// # Errors
///
/// It has none that can be set.
pub fn input_gain(id: Option<&str>) -> Result<InputGain, String> {
    mixer::get(id)
}

/// Set it to a part of the most, and read what became of it. Every program on
/// this computer hears the change, so only the operator should ask for it.
///
/// # Errors
///
/// It has none that can be set, or the mixer refused.
pub fn set_input_gain(id: Option<&str>, percent: u8) -> Result<InputGain, String> {
    mixer::set(id, percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_input_has_the_mixer_of_its_card() {
        for (id, mixer) in [
            (None, "default"),
            (Some("alsa:default"), "default"),
            (Some("alsa:pulse"), "pulse"),
            (Some("alsa:hw:CARD=CODEC,DEV=0"), "hw:CODEC"),
            (Some("alsa:sysdefault:CARD=PCH"), "hw:PCH"),
            (Some("plughw:1,0"), "hw:1"),
        ] {
            assert_eq!(mixer_of(id), mixer, "{id:?}");
        }
    }

    #[test]
    fn a_volume_is_a_part_of_its_range() {
        assert_eq!(percent_of(23, (0, 46)), 50);
        assert_eq!(percent_of(-10, (-10, 30)), 0);
        assert_eq!(percent_of(65_536, (0, 65_536)), 100);
        assert_eq!(percent_of(5, (5, 5)), 0);
    }

    #[test]
    fn a_card_that_is_not_there_has_none() {
        assert!(input_gain(Some("alsa:hw:CARD=NoSuchCard,DEV=0")).is_err());
    }
}
