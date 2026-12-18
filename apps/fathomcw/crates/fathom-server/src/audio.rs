//! Sound-card input. The device name is a substring, so an SDR program's
//! virtual audio device ("SDR Audio RX 1") is the same kind of choice as a
//! plain microphone.

use std::sync::mpsc::{self, Receiver};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};

/// Samples from the device, or a fault that means it has to be opened again.
/// An unplug is reported as a fault rather than an empty buffer, so the
/// listener reopens the device instead of skipping it.
#[derive(Clone, Debug)]
pub enum CaptureEvent {
    Samples(Vec<f32>),
    Fault(String),
}

pub struct Capture {
    pub sample_rate: u32,
    pub device_name: String,
    pub samples: Receiver<CaptureEvent>,
    /// Kept so the device stays open. Dropping it stops the callback.
    _stream: Stream,
}

pub fn list_inputs() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices()
        .map(|devices| devices.filter_map(|device| device.name().ok()).collect())
        .unwrap_or_default()
}

/// Resolve a menu choice or a `--audio-device` substring to one listed name.
///
/// An exact name wins, so the picker can select "SDR Audio RX 1" even when
/// another device merely contains that text. Otherwise the first substring
/// match is used, which is what the command line already did.
pub fn match_input<'a>(names: &'a [String], needle: &str) -> Result<&'a str, String> {
    let needle_l = needle.trim().to_lowercase();
    if needle_l.is_empty() {
        return Err("name an input device".into());
    }
    if let Some(exact) = names.iter().find(|name| name.to_lowercase() == needle_l) {
        return Ok(exact);
    }
    names
        .iter()
        .find(|name| name.to_lowercase().contains(&needle_l))
        .map(String::as_str)
        .ok_or_else(|| {
            format!(
                "no input device matching '{needle}'. Available: {}",
                names.join(", ")
            )
        })
}

pub fn start(name_contains: Option<&str>, sample_rate: Option<u32>) -> Result<Capture, String> {
    let host = cpal::default_host();
    let device = if let Some(needle) = name_contains
        .map(str::trim)
        .filter(|needle| !needle.is_empty())
    {
        let names = list_inputs();
        let chosen = match_input(&names, needle)?.to_string();
        host.input_devices()
            .map_err(|err| err.to_string())?
            .find(|device| device.name().ok().as_deref() == Some(chosen.as_str()))
            .ok_or_else(|| format!("input '{chosen}' disappeared"))?
    } else {
        host.default_input_device()
            .ok_or_else(|| "this machine has no default input device".to_string())?
    };
    let device_name = device.name().unwrap_or_else(|_| "input".into());
    let config = input_config(&device, sample_rate)?;
    let sample_rate = config.sample_rate().0;
    let channels = config.channels() as usize;
    let (tx, rx) = mpsc::channel::<CaptureEvent>();
    let err_tx = tx.clone();
    let stream = match config.sample_format() {
        SampleFormat::F32 => device.build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                let _ = tx.send(CaptureEvent::Samples(downmix(data, channels)));
            },
            move |err| {
                let _ = err_tx.send(CaptureEvent::Fault(err.to_string()));
                eprintln!("audio: {err}");
            },
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config.into(),
            move |data: &[i16], _| {
                let floats: Vec<f32> = data.iter().map(|sample| *sample as f32 / 32768.0).collect();
                let _ = tx.send(CaptureEvent::Samples(downmix(&floats, channels)));
            },
            move |err| {
                let _ = err_tx.send(CaptureEvent::Fault(err.to_string()));
                eprintln!("audio: {err}");
            },
            None,
        ),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|err| err.to_string())?;
    stream.play().map_err(|err| err.to_string())?;
    Ok(Capture {
        sample_rate,
        device_name,
        samples: rx,
        _stream: stream,
    })
}

fn input_config(
    device: &cpal::Device,
    sample_rate: Option<u32>,
) -> Result<cpal::SupportedStreamConfig, String> {
    if let Some(want) = sample_rate.filter(|rate| *rate > 0) {
        let ranges = device
            .supported_input_configs()
            .map_err(|err| err.to_string())?;
        for range in ranges {
            let min = range.min_sample_rate().0;
            let max = range.max_sample_rate().0;
            if want >= min && want <= max {
                return Ok(range.with_sample_rate(cpal::SampleRate(want)));
            }
        }
        return Err(format!(
            "{want} Hz is not a supported rate on {}",
            device.name().unwrap_or_else(|_| "this input".into())
        ));
    }
    device.default_input_config().map_err(|err| err.to_string())
}

pub fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_becomes_mono() {
        let mono = downmix(&[0.0, 1.0, 0.5, 0.5], 2);
        assert_eq!(mono, vec![0.5, 0.5]);
    }

    #[test]
    fn an_exact_device_name_beats_a_shorter_substring() {
        let names = vec![
            "SDR Audio RX 1".into(),
            "Virtual SDR Audio RX 1".into(),
            "USB Audio CODEC".into(),
        ];
        assert_eq!(
            match_input(&names, "SDR Audio RX 1").unwrap(),
            "SDR Audio RX 1"
        );
        assert_eq!(
            match_input(&names, "usb audio codec").unwrap(),
            "USB Audio CODEC"
        );
        assert_eq!(
            match_input(&names, "Virtual").unwrap(),
            "Virtual SDR Audio RX 1"
        );
    }

    #[test]
    fn a_missing_device_names_what_is_plugged_in() {
        let names = vec!["USB Audio CODEC".into()];
        let err = match_input(&names, "SDR Audio").unwrap_err();
        assert!(err.contains("USB Audio CODEC"), "{err}");
        assert!(err.contains("SDR Audio"), "{err}");
    }

    #[test]
    fn a_fault_is_not_an_empty_buffer() {
        let event = CaptureEvent::Fault("device unplugged".into());
        match event {
            CaptureEvent::Fault(err) => assert!(err.contains("unplugged")),
            CaptureEvent::Samples(_) => panic!("a fault must not look like silence"),
        }
    }
}
