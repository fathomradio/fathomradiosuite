//! Sound as the voice panel keeps it: one channel at 16 kHz, how loud it is,
//! a microphone's own settings, and WAV files. Nothing here opens a device.

use std::collections::VecDeque;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use fathom_dsp::{Fir, Resampler};
use serde::{Deserialize, Serialize};

/// Samples a second in memory and in every file.
pub const RATE: u32 = 16_000;
/// A sample this close to the end of the scale counts as clipped.
const CLIP: f32 = 0.985;
/// The most sound read from one file, in seconds.
const MOST_S: usize = 15 * 60;

/// How loud the last moments were, in dB below the end of the scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    pub peak_db: f32,
    pub mean_db: f32,
    /// Samples cut off since the count began.
    pub clipped: u32,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            peak_db: SILENT_DB,
            mean_db: SILENT_DB,
            clipped: 0,
        }
    }
}

/// Quieter than any sound card.
const SILENT_DB: f32 = -120.0;

fn db(level: f32) -> f32 {
    if level > 1e-6 {
        20.0 * level.log10()
    } else {
        SILENT_DB
    }
}

pub fn level(samples: &[f32]) -> Level {
    let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    let mean = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    Level {
        peak_db: db(peak),
        mean_db: db(mean.sqrt()),
        clipped: samples.iter().filter(|s| s.abs() >= CLIP).count() as u32,
    }
}

/// One channel at a device's rate to [`RATE`], or back.
pub struct Convert {
    keep_below: Option<Fir>,
    rate: Resampler,
    filtered: Vec<f32>,
}

impl Convert {
    pub fn new(from: u32, to: u32) -> Result<Self, String> {
        let odd = |_| "the device has no usable sample rate".to_string();
        // What the slower side cannot carry would come back as other tones.
        let keep_below = if from > to {
            let cutoff = 0.42 * f64::from(to) / f64::from(from);
            Some(Fir::lowpass(cutoff as f32, 95).map_err(odd)?)
        } else {
            None
        };
        Ok(Self {
            keep_below,
            rate: Resampler::new(from, to).map_err(odd)?,
            filtered: Vec::new(),
        })
    }

    pub fn add(&mut self, input: &[f32], out: &mut Vec<f32>) {
        match &mut self.keep_below {
            Some(fir) => {
                self.filtered.resize(input.len(), 0.0);
                fir.process(input, &mut self.filtered);
                self.rate.process(&self.filtered, out);
            }
            None => self.rate.process(input, out),
        }
    }
}

/// Which radio is heard in which ear, when there are two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ears {
    /// The first radio on the left, the second on the right.
    #[default]
    Own,
    /// The radio of the line that is typed on, in both.
    Typed,
}

impl Ears {
    /// The radio for the left and the right ear. While one of them `sends`,
    /// both hear the other.
    pub fn radios(self, typed: usize, sends: Option<usize>) -> [usize; 2] {
        match (sends, self) {
            (Some(sender), _) => [1 - sender.min(1); 2],
            (None, Self::Own) => [0, 1],
            (None, Self::Typed) => [typed.min(1); 2],
        }
    }
}

/// One or two radios at [`RATE`] into two ears. Two sound cards never run
/// alike, so each has a queue, and one that is late is not waited for.
#[derive(Default)]
pub struct Mixer {
    waiting: [VecDeque<f32>; 2],
    /// How much of each radio is in each ear now.
    gain: [[f32; 2]; 2],
}

impl Mixer {
    /// A card may be this far behind the other one before it counts as silent.
    const LATE: usize = RATE as usize / 10;
    /// Changing over takes this many samples, so that it does not click.
    const FADE: f32 = 80.0;

    pub fn add(&mut self, radio: usize, sound: &[f32]) {
        self.waiting[radio].extend(sound);
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// What can be heard now, left and right. `radios` as from [`Ears::radios`].
    /// `two` says that the second radio is there to be waited for.
    pub fn take(&mut self, radios: [usize; 2], two: bool) -> [Vec<f32>; 2] {
        let [a, b] = [self.waiting[0].len(), self.waiting[1].len()];
        let most = a.max(b);
        let ready = if !two || most - a.min(b) > Self::LATE {
            most
        } else {
            a.min(b)
        };
        let mut out = [Vec::with_capacity(ready), Vec::with_capacity(ready)];
        for _ in 0..ready {
            let sound = [0, 1].map(|r| self.waiting[r].pop_front().unwrap_or(0.0));
            for ear in 0..2 {
                let mut heard = 0.0;
                for radio in 0..2 {
                    let gain = &mut self.gain[radio][ear];
                    let to = f32::from(u8::from(radios[ear] == radio));
                    *gain += (to - *gain).clamp(-1.0 / Self::FADE, 1.0 / Self::FADE);
                    heard += *gain * sound[radio];
                }
                out[ear].push(heard);
            }
        }
        out
    }
}

/// What one operator's microphone needs. Applied to a message as it is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Profile {
    /// The microphone, by the name the system gives it.
    pub mic: String,
    pub gain_db: f32,
    pub low_cut_hz: f32,
    pub high_cut_hz: f32,
    /// Lift or lower of the range around 2 kHz, where speech is told apart.
    pub presence_db: f32,
    /// Voice keying takes what is louder than this for speech.
    pub vox_db: f32,
    /// How long the radio stays keyed after the last word.
    pub hang_ms: u32,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            mic: String::new(),
            gain_db: 0.0,
            low_cut_hz: 150.0,
            high_cut_hz: 3_200.0,
            presence_db: 0.0,
            vox_db: -30.0,
            hang_ms: 600,
        }
    }
}

impl Profile {
    /// Within what the panel offers, whatever a file says.
    pub fn sane(self) -> Self {
        let within = |v: f32, low: f32, high: f32, usual: f32| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                usual
            }
        };
        Self {
            mic: self
                .mic
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect(),
            gain_db: within(self.gain_db, -20.0, 20.0, 0.0),
            low_cut_hz: within(self.low_cut_hz, 0.0, 400.0, 150.0),
            high_cut_hz: within(self.high_cut_hz, 2_000.0, 6_000.0, 3_200.0),
            presence_db: within(self.presence_db, -12.0, 12.0, 0.0),
            vox_db: within(self.vox_db, -60.0, -3.0, -30.0),
            hang_ms: self.hang_ms.clamp(100, 3_000),
        }
    }

    /// `samples` as this profile has them, held to the scale.
    pub fn shape(&self, samples: &[f32]) -> Vec<f32> {
        let gain = 10_f32.powf(self.gain_db / 20.0);
        let mut chain = Vec::new();
        if self.low_cut_hz >= 20.0 {
            chain.push(Biquad::high_pass(self.low_cut_hz));
        }
        chain.push(Biquad::low_pass(self.high_cut_hz));
        if self.presence_db.abs() >= 0.1 {
            chain.push(Biquad::peak(2_000.0, self.presence_db));
        }
        samples
            .iter()
            .map(|&s| {
                chain
                    .iter_mut()
                    .fold(s * gain, |s, filter| filter.step(s))
                    .clamp(-1.0, 1.0)
            })
            .collect()
    }
}

/// A second-order filter, by the usual formulas for a digital one.
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn new(b: [f32; 3], a: [f32; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    /// The angle's cosine and the width term.
    fn at(hz: f32, q: f32) -> (f32, f32) {
        let angle = std::f32::consts::TAU * hz / RATE as f32;
        (angle.cos(), angle.sin() / (2.0 * q))
    }

    fn low_pass(hz: f32) -> Self {
        let (cos, wide) = Self::at(hz, std::f32::consts::FRAC_1_SQRT_2);
        let half = (1.0 - cos) / 2.0;
        Self::new(
            [half, 1.0 - cos, half],
            [1.0 + wide, -2.0 * cos, 1.0 - wide],
        )
    }

    fn high_pass(hz: f32) -> Self {
        let (cos, wide) = Self::at(hz, std::f32::consts::FRAC_1_SQRT_2);
        let half = (1.0 + cos) / 2.0;
        Self::new(
            [half, -(1.0 + cos), half],
            [1.0 + wide, -2.0 * cos, 1.0 - wide],
        )
    }

    fn peak(hz: f32, lift_db: f32) -> Self {
        let (cos, wide) = Self::at(hz, 0.9);
        let lift = 10_f32.powf(lift_db / 40.0);
        Self::new(
            [1.0 + wide * lift, -2.0 * cos, 1.0 - wide * lift],
            [1.0 + wide / lift, -2.0 * cos, 1.0 - wide / lift],
        )
    }

    fn step(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// `samples` without the quiet before and after, and a little left of it.
pub fn trimmed(samples: &[f32]) -> &[f32] {
    const PIECE: usize = RATE as usize / 50;
    const LEFT: usize = RATE as usize / 10;
    let loudest = level(samples).peak_db;
    // Speech, not the room: well above silence and not far below the loudest.
    let floor = (loudest - 30.0).max(-50.0);
    let loud = |piece: &[f32]| level(piece).peak_db >= floor;
    let mut pieces = samples.chunks(PIECE);
    let Some(first) = pieces.position(loud) else {
        return &[];
    };
    let last = samples
        .chunks(PIECE)
        .rposition(loud)
        .map_or(samples.len(), |at| (at + 1) * PIECE);
    let from = (first * PIECE).saturating_sub(LEFT);
    &samples[from..(last + LEFT).min(samples.len())]
}

pub fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
}

pub fn from_i16(sample: i16) -> f32 {
    f32::from(sample) / 32_768.0
}

/// Write one channel of 16-bit sound at [`RATE`]. The file is complete or
/// not there at all.
pub fn write_wav(path: &Path, samples: &[i16]) -> Result<(), String> {
    let part = path.with_extension("part");
    let write = || -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&part)?);
        file.write_all(&wav(samples))?;
        file.flush()?;
        std::fs::rename(&part, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("cannot save the recording: {e}")
    })
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let mut out = head(RATE, samples.len() as u32 * 2);
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

/// The start of a file of `bytes` bytes of sound.
fn head(rate: u32, bytes: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // plain samples
    out.extend_from_slice(&1u16.to_le_bytes()); // one channel
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    out
}

/// Samples a second on a tape. It carries speech and CW, 58 MB an hour.
pub const TAPE_RATE: u32 = 8_000;

/// A long recording that is written as it comes. Its head is brought up to
/// date every few seconds, so a file that a crash left behind can be played.
pub struct Tape {
    file: std::fs::File,
    bytes: u32,
    /// How much of it the head tells of.
    told: u32,
}

impl Tape {
    /// # Errors
    ///
    /// There is such a file already, or it cannot be written.
    pub fn create(path: &Path) -> std::io::Result<Self> {
        let mut file = std::fs::File::create_new(path)?;
        file.write_all(&head(TAPE_RATE, 0))?;
        Ok(Self {
            file,
            bytes: 0,
            told: 0,
        })
    }

    pub fn add(&mut self, samples: &[i16]) -> std::io::Result<()> {
        let sound: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        self.file.write_all(&sound)?;
        self.bytes += sound.len() as u32;
        if self.bytes - self.told >= TAPE_RATE * 2 * 5 {
            self.tell()?;
        }
        Ok(())
    }

    fn tell(&mut self) -> std::io::Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&head(TAPE_RATE, self.bytes))?;
        self.file.seek(SeekFrom::End(0))?;
        self.told = self.bytes;
        Ok(())
    }
}

impl Drop for Tape {
    fn drop(&mut self) {
        let _ = self.tell();
    }
}

/// Read a file that [`write_wav`] made.
pub fn read_wav(path: &Path) -> Result<Vec<i16>, String> {
    let bad = || "that recording cannot be read".to_string();
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot open the recording: {e}"))?
        .len();
    if size > (MOST_S * RATE as usize * 2 + 44) as u64 {
        return Err("that recording is too long".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot open the recording: {e}"))?;
    let (head, data) = bytes.split_at_checked(44).ok_or_else(bad)?;
    if head[..4] != *b"RIFF" || head[..40] != wav(&vec![0; data.len() / 2])[..40] {
        return Err(bad());
    }
    Ok(data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, amp: f32, seconds: f32, rate: u32) -> Vec<f32> {
        (0..(seconds * rate as f32) as usize)
            .map(|i| amp * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
            .collect()
    }

    #[test]
    fn loudness_and_clipping_are_told() {
        let quiet = level(&tone(500.0, 0.1, 0.5, RATE));
        assert!((quiet.peak_db + 20.0).abs() < 0.1 && (quiet.mean_db + 23.0).abs() < 0.1);
        assert_eq!(quiet.clipped, 0);
        let hard: Vec<f32> = tone(500.0, 2.0, 0.5, RATE)
            .iter()
            .map(|s| s.clamp(-1.0, 1.0))
            .collect();
        assert!(level(&hard).clipped > 100);
        assert_eq!(level(&[]).peak_db, SILENT_DB);
    }

    #[test]
    fn two_radios_go_to_the_ears_they_belong_to() {
        assert_eq!(Ears::Own.radios(1, None), [0, 1]);
        assert_eq!(Ears::Typed.radios(1, None), [1, 1]);
        for ears in [Ears::Own, Ears::Typed] {
            assert_eq!(ears.radios(0, Some(0)), [1, 1], "the one that receives");
            assert_eq!(ears.radios(0, Some(1)), [0, 0]);
        }
        let mut mixer = Mixer::default();
        mixer.add(0, &[0.5; 1_000]);
        mixer.add(1, &[0.25; 900]);
        let [left, right] = mixer.take([0, 1], true);
        assert_eq!((left.len(), right.len()), (900, 900));
        assert!(left[0] < 0.01 && (left[899] - 0.5).abs() < 1e-3);
        assert!((right[899] - 0.25).abs() < 1e-3);
        // Changing over is a short slope and no jump.
        mixer.add(0, &[0.5; 900]);
        mixer.add(1, &[0.25; 1_000]);
        let [left, _] = mixer.take([1, 1], true);
        assert!(left.windows(2).all(|w| (w[0] - w[1]).abs() < 0.02));
        assert!((left[900] - 0.25).abs() < 1e-3);
        // A card that stopped does not stop the other.
        mixer.add(0, &[0.5; 1_000]);
        assert!(mixer.take([0, 1], true)[0].is_empty());
        mixer.add(0, &[0.5; 1_000]);
        assert_eq!(mixer.take([0, 1], true)[0].len(), 2_000);
        mixer.add(0, &[0.5; 10]);
        assert_eq!(mixer.take([0, 0], false)[0].len(), 10);
    }

    #[test]
    fn a_device_rate_becomes_ours_without_false_tones() {
        for (hz, kept) in [(1_000.0, true), (13_000.0, false)] {
            let mut out = Vec::new();
            let mut convert = Convert::new(48_000, RATE).unwrap();
            for piece in tone(hz, 0.5, 1.0, 48_000).chunks(700) {
                convert.add(piece, &mut out);
            }
            assert!((out.len() as i32 - RATE as i32).abs() <= 1);
            let peak = level(&out[1_000..]).peak_db;
            assert_eq!(peak > -8.0, kept, "{hz} Hz at {peak} dB");
        }
        assert!(Convert::new(0, RATE).is_err());
    }

    #[test]
    fn a_profile_shapes_the_sound_and_never_passes_the_end_of_the_scale() {
        let profile = Profile {
            gain_db: 6.0,
            presence_db: 6.0,
            ..Profile::default()
        };
        let peak = |hz: f32, p: &Profile| {
            level(&p.shape(&tone(hz, 0.1, 0.5, RATE))[RATE as usize / 10..]).peak_db
        };
        assert!((peak(800.0, &Profile::default()) + 20.0).abs() < 1.0);
        assert!((peak(2_000.0, &profile) + 8.0).abs() < 1.5);
        assert!(peak(50.0, &profile) < -28.0);
        assert!(peak(6_500.0, &profile) < -28.0);
        let loud = Profile {
            gain_db: 900.0,
            low_cut_hz: f32::NAN,
            ..Profile::default()
        }
        .sane();
        assert!(loud.gain_db == 20.0 && loud.low_cut_hz == 150.0);
        let shaped = loud.shape(&tone(800.0, 0.9, 0.1, RATE));
        assert!(shaped.iter().all(|s| s.abs() <= 1.0));
    }

    #[test]
    fn the_quiet_around_a_message_goes() {
        let mut take = vec![0.001; RATE as usize];
        take.extend(tone(700.0, 0.3, 0.5, RATE));
        take.extend(vec![0.001; RATE as usize * 2]);
        let kept = trimmed(&take).len() as f32 / RATE as f32;
        assert!((0.65..0.75).contains(&kept), "{kept}");
        assert!(trimmed(&vec![0.0005; 4_000]).is_empty());
    }

    #[test]
    fn a_file_reads_back_and_others_are_refused() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.wav");
        write_wav(&path, &[1, -2, i16::MAX]).unwrap();
        assert_eq!(read_wav(&path).unwrap(), vec![1, -2, i16::MAX]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::write(&path, b"RIFF").unwrap();
        assert!(read_wav(&path).is_err());
        std::fs::write(&path, vec![0; 100]).unwrap();
        assert!(read_wav(&path).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
