//! Sound-card input. The device name is a substring, so an SDR program's
//! virtual audio device ("SDR Audio RX 1") is the same kind of choice as a
//! plain microphone.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use fathom_audio::{AudioStream, SpscRing};

/// Samples the device callback can get ahead of the listener: about five
/// seconds at 192 kHz.
const RING: usize = 1 << 20;
/// How often the pump moves samples from the ring to the listener.
const PUMP_EVERY: Duration = Duration::from_millis(10);

/// Samples from the device, or a fault that means it has to be opened again.
/// An unplug is reported as a fault rather than an empty buffer, so the
/// listener reopens the device instead of skipping it.
#[derive(Clone, Debug)]
pub enum CaptureEvent {
    Samples(Vec<f32>),
    Fault(String),
}

/// An open input. The device callback only pushes into a ring (the shared
/// `fathom-audio` stream); a pump thread hands the samples on. Dropping it
/// stops the device and the pump.
pub struct Capture {
    pub sample_rate: u32,
    pub device_name: String,
    pub samples: Receiver<CaptureEvent>,
    stop: Arc<AtomicBool>,
    /// Kept so the device stays open. Dropping it stops the callback.
    _stream: AudioStream,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn list_inputs() -> Vec<String> {
    fathom_audio::input_devices()
        .map(|devices| devices.into_iter().map(|device| device.name).collect())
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
    let chosen = match name_contains
        .map(str::trim)
        .filter(|needle| !needle.is_empty())
    {
        Some(needle) => Some(match_input(&list_inputs(), needle)?.to_string()),
        None => None,
    };
    let ring = Arc::new(SpscRing::new(RING));
    let stream = fathom_audio::open_input_at(
        chosen.as_deref(),
        sample_rate.filter(|rate| *rate > 0),
        Arc::clone(&ring),
    )
    .map_err(|err| err.to_string())?;
    let format = stream.format().clone();
    let (tx, rx) = mpsc::channel::<CaptureEvent>();
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (health, stop) = (stream.health(), Arc::clone(&stop));
        thread::Builder::new()
            .name("fathom-audio-pump".into())
            .spawn(move || {
                pump(&ring, || health.dropped(), || health.fault(), &stop, &tx);
            })
            .map_err(|err| err.to_string())?;
    }
    Ok(Capture {
        sample_rate: format.sample_rate_hz,
        device_name: format.device,
        samples: rx,
        stop,
        _stream: stream,
    })
}

/// Move samples from the ring to the listener until the capture is dropped,
/// the listener goes, or the device reports a fault.
fn pump(
    ring: &SpscRing<f32>,
    dropped_now: impl Fn() -> u64,
    fault: impl Fn() -> Option<String>,
    stop: &AtomicBool,
    tx: &mpsc::Sender<CaptureEvent>,
) {
    let mut buf = vec![0.0_f32; 16_384];
    let mut dropped = 0;
    while !stop.load(Ordering::Relaxed) {
        loop {
            let n = ring.pop_slice(&mut buf);
            if n == 0 {
                break;
            }
            if tx.send(CaptureEvent::Samples(buf[..n].to_vec())).is_err() {
                return;
            }
        }
        let now = dropped_now();
        if now > dropped {
            eprintln!(
                "audio: {} samples did not fit the capture ring",
                now - dropped
            );
            dropped = now;
        }
        if let Some(err) = fault() {
            eprintln!("audio: {err}");
            let _ = tx.send(CaptureEvent::Fault(err));
            return;
        }
        thread::sleep(PUMP_EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn the_pump_hands_on_samples_then_a_fault() {
        let ring = SpscRing::new(64);
        assert_eq!(ring.push_slice(&[0.25, -0.5, 0.75]), 3);
        let stop = AtomicBool::new(false);
        let (tx, rx) = mpsc::channel();
        pump(&ring, || 0, || Some("device unplugged".into()), &stop, &tx);
        match rx.try_recv() {
            Ok(CaptureEvent::Samples(block)) => assert_eq!(block, vec![0.25, -0.5, 0.75]),
            other => panic!("expected the samples first, got {other:?}"),
        }
        match rx.try_recv() {
            Ok(CaptureEvent::Fault(err)) => assert!(err.contains("unplugged")),
            other => panic!("expected the fault, got {other:?}"),
        }
        assert!(rx.try_recv().is_err(), "the pump stops after a fault");
    }

    #[test]
    fn the_pump_stops_when_the_capture_is_dropped() {
        let ring = SpscRing::new(8);
        let stop = AtomicBool::new(true);
        let (tx, rx) = mpsc::channel();
        pump(&ring, || 0, || None, &stop, &tx);
        assert!(rx.try_recv().is_err());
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
