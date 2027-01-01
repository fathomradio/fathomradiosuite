//! HamDRM digital pictures for the window: what was heard, and what is sent.

use std::panic::{catch_unwind, AssertUnwindSafe};

use fathomdigital_core::SampleRate;
use fathomdigital_modes::drm::{
    DrmEvent, DrmReceiver, DrmSend, File, Form, Points, Robustness, Signal,
};
use serde::Deserialize;

use crate::base64;
use crate::receive::Heard;

/// The largest picture that is opened, in pixels.
const MOST_PIXELS: u64 = 12_000_000;
/// The longest text that is shown.
const MOST_TEXT: usize = 20_000;

/// How a file is sent.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Parcel {
    /// `a`, `b` or `e`.
    pub robustness: char,
    /// 4, 16 or 64.
    pub points: u8,
    /// Parts to spare, 0 to 4.
    pub spare: u8,
    pub call: String,
    /// The name of the file.
    pub name: String,
}

impl Parcel {
    fn send(&self) -> Result<DrmSend, String> {
        let robustness = Robustness::ALL
            .into_iter()
            .find(|r| r.letter().eq_ignore_ascii_case(&self.robustness));
        let points = [Points::Four, Points::Sixteen, Points::SixtyFour]
            .into_iter()
            .find(|p| p.count() == usize::from(self.points));
        let (Some(robustness), Some(points), 0..=4) = (robustness, points, self.spare) else {
            return Err("there is no such form of a digital picture".into());
        };
        Ok(DrmSend {
            robustness,
            form: Form {
                wide: false,
                long: true,
                points,
                strong: true,
            },
            call: self.call.to_ascii_uppercase(),
            spare: self.spare,
        })
    }

    /// Seconds to send a file of this many bytes.
    ///
    /// # Errors
    ///
    /// There is no such form, or the file is empty or too long.
    pub fn seconds(&self, bytes: usize) -> Result<f64, String> {
        let send = self.send()?;
        send.seconds(&self.name, bytes).map_err(|e| e.to_string())
    }

    /// The audio of a file in base64.
    ///
    /// # Errors
    ///
    /// As for [`Self::seconds`], or the callsign is missing.
    pub fn audio(&self, file: &str, rate: SampleRate) -> Result<Vec<f32>, String> {
        let file = base64::decode(file).ok_or("the picture is not whole")?;
        let send = self.send()?;
        let pcm = send.audio(&self.name, &file, rate);
        pcm.map_err(|e| e.to_string())
    }
}

/// Listens, and says only what is new.
#[derive(Default)]
pub(crate) struct Ear {
    receiver: DrmReceiver,
    /// The last signal that was told, and frames since then.
    told: Option<(Signal, u32)>,
    /// The file under way.
    now: Option<File>,
}

impl Ear {
    pub(crate) fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        at_ms: i64,
        out: &mut Vec<Heard>,
    ) -> Result<(), fathomdigital_core::ModeError> {
        let mut events = Vec::new();
        self.receiver.push(samples, rate, &mut events)?;
        for event in events {
            match event {
                DrmEvent::Signal(signal) => self.signal(signal, out),
                DrmEvent::File(file) => {
                    if self.now.as_ref().is_some_and(|old| old.id != file.id) {
                        self.leave(at_ms, out);
                    }
                    out.push(news(&file, false, at_ms));
                    self.now = Some(file).filter(|f| f.data.is_none());
                }
                DrmEvent::Lost => self.end(at_ms, out),
            }
        }
        Ok(())
    }

    /// Once a second, or at once when something else than its strength changed.
    fn signal(&mut self, signal: Signal, out: &mut Vec<Heard>) {
        if let Some((old, frames)) = &mut self.told {
            *frames += 1;
            let same = (&old.call, old.robustness, old.form, old.audio)
                == (&signal.call, signal.robustness, signal.form, signal.audio);
            if same && *frames < 3 {
                return;
            }
        }
        out.push(Heard::DigitalSignal {
            call: signal.call.clone(),
            robustness: signal.robustness.letter(),
            wide: signal.form.wide,
            points: signal.form.points.count() as u8,
            snr_db: signal.snr_db,
            off_hz: signal.zero_hz - 350.0,
            good: signal.good,
            audio: signal.audio,
        });
        self.told = Some((signal, 0));
    }

    /// The file under way does not go on.
    fn leave(&mut self, at_ms: i64, out: &mut Vec<Heard>) {
        out.extend(self.now.take().map(|file| news(&file, true, at_ms)));
    }

    fn end(&mut self, at_ms: i64, out: &mut Vec<Heard>) {
        self.leave(at_ms, out);
        if self.told.take().is_some() {
            out.push(Heard::DigitalLost);
        }
    }

    pub(crate) fn reset(&mut self, at_ms: i64, out: &mut Vec<Heard>) {
        self.receiver.reset();
        self.end(at_ms, out);
    }
}

fn news(file: &File, over: bool, at_ms: i64) -> Heard {
    let (mut image, mut text, mut why) = (None, None, None);
    if let Some(data) = &file.data {
        let name = file.name.to_ascii_lowercase();
        if file.is_request() {
            why = Some("The station asks for missing parts of a file".into());
        } else if name.ends_with(".txt") {
            let start = &data[..data.len().min(MOST_TEXT)];
            text = Some(String::from_utf8_lossy(start).into_owned());
        } else {
            match shown(data) {
                Ok(bytes) => image = Some(base64::encode(&bytes)),
                Err(e) => why = Some(e),
            }
        }
    }
    Heard::DigitalFile {
        file: file.id,
        name: file.safe_name(),
        parts: file.parts,
        of: file.of,
        whole: file.data.is_some(),
        over: over || file.data.is_some(),
        at_ms,
        image,
        text,
        why,
    }
}

/// The picture in a kind that the page opens: JPEG 2000 becomes PNG.
fn shown(data: &[u8]) -> Result<Vec<u8>, String> {
    let begins = |start: &[u8]| data.starts_with(start);
    let known = begins(b"\xFF\xD8\xFF")
        || begins(b"\x89PNG\r\n\x1a\n")
        || begins(b"GIF8")
        || begins(b"BM")
        || (begins(b"RIFF") && data.get(8..12) == Some(b"WEBP"));
    if known {
        return Ok(data.into());
    }
    if !begins(b"\0\0\0\x0CjP  ") && !begins(b"\xFF\x4F\xFF\x51") {
        return Err("This file is no picture that can be shown here".into());
    }
    // What came over the air may be anything, and must not end the receiver.
    catch_unwind(AssertUnwindSafe(|| from_jpeg_2000(data)))
        .ok()
        .flatten()
        .ok_or_else(|| "This JPEG 2000 picture cannot be opened".into())
}

fn from_jpeg_2000(data: &[u8]) -> Option<Vec<u8>> {
    use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};
    let image = Image::new(data, &DecodeSettings::default()).ok()?;
    let (width, height) = (image.width(), image.height());
    if u64::from(width) * u64::from(height) > MOST_PIXELS {
        return None;
    }
    let channels = image.color_space().num_channels();
    let color = match (channels, image.has_alpha()) {
        (1, false) => png::ColorType::Grayscale,
        (1, true) => png::ColorType::GrayscaleAlpha,
        (3, false) => png::ColorType::Rgb,
        (3, true) => png::ColorType::Rgba,
        _ => return None,
    };
    let mut context = DecoderContext::default();
    let bytes = image.decode(&mut context).ok()?.data_u8().ok()?;
    png_of(width, height, color, &bytes)
}

fn png_of(width: u32, height: u32, color: png::ColorType, bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut png = png::Encoder::new(&mut out, width, height);
    png.set_color(color);
    let mut writer = png.write_header().ok()?;
    writer.write_image_data(bytes).ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// A made-up picture and a text, with pauses after them, in noise.
pub(crate) fn test_audio(rate: SampleRate) -> Result<Vec<f32>, String> {
    let (width, height) = (160_u32, 120_u32);
    let mut rgb = Vec::new();
    for (y, x) in (0..height).flat_map(|y| (0..width).map(move |x| (y, x))) {
        let bar = (x * 8 / width) as u8;
        let on = |bit: u8| if bar & bit == 0 { 220 } else { 30 };
        let inside = (40..80).contains(&y) && (20..140).contains(&x);
        rgb.extend(if inside {
            [240, 180, 40]
        } else {
            [on(2), on(4), on(1)]
        });
    }
    let png = png_of(width, height, png::ColorType::Rgb, &rgb).ok_or("there is no picture")?;
    let text = b"TEST ONLY. NOT ON THE AIR. DE N0CALL FN31".to_vec();
    let mut pcm = Vec::new();
    for (name, file) in [("test.png", png), ("test.txt", text)] {
        let parcel = Parcel {
            robustness: 'b',
            points: 16,
            spare: 0,
            call: "N0CALL".into(),
            name: name.into(),
        };
        pcm.extend(parcel.audio(&base64::encode(&file), rate)?);
        pcm.resize(pcm.len() + 5 * rate.hz() as usize, 0.0);
    }
    let mut x = 1_u32;
    for sample in &mut pcm {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *sample = 0.4 * *sample + 0.02 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    Ok(pcm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_and_a_text_are_told_as_they_come() {
        let rate = SampleRate::HZ_12K;
        let (mut ear, mut heard) = (Ear::default(), Vec::new());
        for block in test_audio(rate).unwrap().chunks(1_200) {
            ear.push(block, rate, 7, &mut heard).unwrap();
        }
        let files = heard.iter().filter_map(|h| match h {
            Heard::DigitalFile {
                name,
                whole: true,
                image,
                text,
                why: None,
                ..
            } => Some((name.as_str(), image.as_deref(), text.as_deref())),
            _ => None,
        });
        let files: Vec<_> = files.collect();
        let [("test.png", Some(image), None), ("test.txt", None, Some(text))] = files[..] else {
            panic!("{files:?}");
        };
        assert!(base64::decode(image).unwrap().starts_with(b"\x89PNG"));
        assert!(text.contains("TEST ONLY"));
        let count = |f: fn(&Heard) -> bool| heard.iter().filter(|h| f(h)).count();
        assert_eq!(count(|h| matches!(h, Heard::DigitalLost)), 2);
        assert!(count(|h| matches!(h, Heard::DigitalSignal { call, .. } if call == "N0CALL")) > 4);
        assert!(count(|h| matches!(h, Heard::DigitalFile { whole: false, .. })) > 1);
    }

    #[test]
    fn a_file_that_stops_is_over_and_others_are_named() {
        let file = |name: &str, data: Option<&[u8]>| File {
            id: 3,
            name: name.into(),
            parts: 2,
            of: Some(5),
            missing: vec![2, 3, 4],
            data: data.map(Into::into),
        };
        let mut ear = Ear {
            now: Some(file("a.jpg", None)),
            ..Ear::default()
        };
        let mut heard = Vec::new();
        ear.reset(0, &mut heard);
        assert!(matches!(
            heard[..],
            [Heard::DigitalFile {
                whole: false,
                over: true,
                ..
            }]
        ));
        let why = |name: &str, data: &[u8]| match news(&file(name, Some(data)), false, 0) {
            Heard::DigitalFile { why, image, .. } => (why.unwrap_or_default(), image.is_some()),
            _ => unreachable!(),
        };
        assert!(why("a.exe", b"MZ").0.contains("no picture"));
        assert!(why("a.jp2", b"\0\0\0\x0CjP  \r\n\x87\n").0.contains("2000"));
        assert!(why("bsr.bin", b"1").0.contains("missing parts"));
        assert_eq!(why("a.jpg", b"\xFF\xD8\xFF\xE0"), (String::new(), true));
    }

    /// 16 by 8, blue on the left and red on the right, made here.
    const JPEG_2000: &str =
        "AAAADGpQICANCocKAAAAFGZ0eXBqcDIgAAAAAGpwMiAAAAAtanAyaAAAABZpaGRyAAAACAAAABAA\
             AwcHAAAAAAAPY29scgEAAAAAABAAAADvanAyY/9P/1EALwAAAAAAEAAAAAgAAAAAAAAAAAAAABAA\
             AAAIAAAAAAAAAAAAAwcBAQcBAQcBAf9SAAwAAAABAAMEBAAB/1wADUBASEhQSEhQSEhQ/2QAJQAB\
             Q3JlYXRlZCBieSBPcGVuSlBFRyB2ZXJzaW9uIDIuNS40/5AACgAAAAAAbgAB/5PfgBgHDPXPtBAL\
             225/34AYBF9ux9oGAAWcv8D5AYAC23/H2gYAAt2Hx9oMAA4QlW2s78D5AYANDiLH2gwADQ4i20Ff\
             x9oMACFuHMB7v8D5AoAiGhzrf8faDAAiGh7Ae7//2Q==";

    #[test]
    fn jpeg_2000_is_opened_and_broken_ones_are_no_harm() {
        let data = base64::decode(JPEG_2000).unwrap();
        let png = shown(&data).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgb).unwrap();
        assert_eq!((info.width, info.height), (16, 8));
        let near = |at: usize, color: [u8; 3]| {
            let pairs = rgb[3 * at..].iter().zip(color);
            pairs.take(3).all(|(a, b)| a.abs_diff(b) < 6)
        };
        assert!(near(0, [20, 60, 220]) && near(15, [200, 40, 40]));
        for n in 0..data.len() {
            let _ = shown(&data[..n]);
            let mut bad = data.clone();
            bad[n] ^= 0x55;
            let _ = shown(&bad);
        }
    }

    #[test]
    fn a_form_that_is_not_there_is_refused() {
        let parcel = Parcel {
            robustness: 'e',
            points: 4,
            spare: 1,
            call: "n0call".into(),
            name: "a.jpg".into(),
        };
        let long = parcel.seconds(5_000).unwrap();
        let fast = Parcel {
            robustness: 'a',
            points: 64,
            ..parcel.clone()
        };
        assert!(long > 3.0 * fast.seconds(5_000).unwrap() / 2.0);
        for bad in [
            Parcel {
                points: 8,
                ..parcel.clone()
            },
            Parcel {
                robustness: 'c',
                ..parcel.clone()
            },
            Parcel {
                spare: 5,
                ..parcel.clone()
            },
        ] {
            assert!(bad.seconds(100).is_err());
        }
        assert!(parcel.audio("!", SampleRate::HZ_12K).is_err());
    }
}
