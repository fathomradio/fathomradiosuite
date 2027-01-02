//! What is received, kept as a WAV or Opus file, and such a file read again.
//!
//! A name that ends in `.opus` makes a small file with some loss, described in
//! `opus.rs`. Any other is ordinary 16-bit mono WAV. The chunk `fath` before the audio
//! holds the UTC milliseconds since 1970 of the first sample, so that messages
//! keep their times and FT8 periods lie where they did. Programs that do not
//! know the chunk skip it.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;

use crate::opus;

/// Bytes before the first sample.
const HEAD: u32 = 60;
/// Audio of one file. The format ends at 4 GB, and some programs at 2.
const MOST_BYTES: u32 = 2_000_000_000;
/// Room left on the disk for everything else.
const LEAVE_BYTES: u64 = 100_000_000;
/// Silence put in for lost audio, at most, in seconds.
const MOST_SILENCE_S: u64 = 600;

/// Writes a recording. The file can be read after a crash, up to the last
/// second.
pub struct Recorder {
    kept: Kept,
    start_ms: i64,
}

enum Kept {
    Wav(Wav),
    Opus(Box<opus::Writer>),
}

/// A name that asks for Opus.
fn is_opus(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("opus"))
}

impl Recorder {
    /// Start `path`, whose first sample is heard at `start_ms`.
    ///
    /// # Errors
    ///
    /// The file cannot be written, or Opus does not take this rate.
    pub fn start(path: &Path, rate: SampleRate, start_ms: i64) -> io::Result<Self> {
        let kept = if is_opus(path) {
            Kept::Opus(Box::new(opus::Writer::start(path, rate, start_ms)?))
        } else {
            Kept::Wav(Wav::start(path, rate, start_ms)?)
        };
        Ok(Self { kept, start_ms })
    }

    /// Where it writes now.
    #[must_use]
    pub fn path(&self) -> &Path {
        match &self.kept {
            Kept::Wav(file) => file.path(),
            Kept::Opus(file) => file.path(),
        }
    }

    /// Every file so far: where it is, when it starts and its seconds. A long
    /// WAV recording has several.
    #[must_use]
    pub fn files(&self) -> Vec<(PathBuf, i64, f64)> {
        match &self.kept {
            Kept::Wav(file) => {
                let last = (file.path.clone(), file.file_start_ms(), file.file_seconds());
                file.done.iter().cloned().chain([last]).collect()
            }
            Kept::Opus(file) => vec![(file.path().into(), self.start_ms, file.seconds())],
        }
    }

    #[must_use]
    pub fn seconds(&self) -> f64 {
        match &self.kept {
            Kept::Wav(file) => file.seconds(),
            Kept::Opus(file) => file.seconds(),
        }
    }

    /// How many more seconds the disk has room for, leaving some of it free.
    /// Nothing when it does not say.
    #[must_use]
    pub fn room_s(&self) -> Option<f64> {
        let folder = self.path().parent().filter(|p| !p.as_os_str().is_empty());
        let free = fs4::available_space(folder.unwrap_or(Path::new("."))).ok()?;
        let bytes_s = match &self.kept {
            Kept::Wav(file) => 2 * file.rate.hz(),
            Kept::Opus(file) => file.bytes_s(),
        };
        Some(free.saturating_sub(LEAVE_BYTES) as f64 / f64::from(bytes_s))
    }

    /// Add audio. A full WAV file is followed by another one beside it.
    ///
    /// # Errors
    ///
    /// The disk is full, or gone.
    pub fn push(&mut self, samples: &[f32]) -> io::Result<()> {
        match &mut self.kept {
            Kept::Wav(file) => file.push(samples),
            Kept::Opus(file) => file.push(samples),
        }
    }

    /// Silence for `samples` that were lost, so that what follows keeps its
    /// time.
    ///
    /// # Errors
    ///
    /// See [`push`](Self::push).
    pub fn skip(&mut self, samples: u64) -> io::Result<()> {
        let hz = match &self.kept {
            Kept::Wav(file) => file.rate.hz(),
            Kept::Opus(file) => file.rate().hz(),
        };
        let mut left = samples.min(MOST_SILENCE_S * u64::from(hz));
        while left > 0 {
            let part = left.min(4_096);
            self.push(&[0.0; 4_096][..part as usize])?;
            left -= part;
        }
        Ok(())
    }

    /// End the file.
    ///
    /// # Errors
    ///
    /// See [`push`](Self::push).
    pub fn finish(self) -> io::Result<()> {
        match self.kept {
            Kept::Wav(file) => file.finish(),
            Kept::Opus(file) => file.finish(),
        }
    }
}

/// Writes WAV files.
struct Wav {
    first: PathBuf,
    path: PathBuf,
    file: BufWriter<File>,
    rate: SampleRate,
    start_ms: i64,
    /// Bytes of audio in this file, and of those that the head tells about.
    bytes: u32,
    told: u32,
    /// Samples in all files.
    samples: u64,
    files: u32,
    /// The files before this one.
    done: Vec<(PathBuf, i64, f64)>,
    most: u32,
}

impl Wav {
    /// Start `path`, whose first sample is heard at `start_ms`.
    fn start(path: &Path, rate: SampleRate, start_ms: i64) -> io::Result<Self> {
        Self::start_with(path, rate, start_ms, MOST_BYTES)
    }

    fn start_with(path: &Path, rate: SampleRate, start_ms: i64, most: u32) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(&head(rate, start_ms, 0))?;
        file.flush()?;
        Ok(Self {
            first: path.into(),
            path: path.into(),
            file,
            rate,
            start_ms,
            bytes: 0,
            told: 0,
            samples: 0,
            files: 1,
            done: Vec::new(),
            most,
        })
    }

    /// Where it writes now.
    fn path(&self) -> &Path {
        &self.path
    }

    fn seconds(&self) -> f64 {
        self.samples as f64 / f64::from(self.rate.hz())
    }

    /// Add audio. A full file is followed by another one beside it.
    fn push(&mut self, samples: &[f32]) -> io::Result<()> {
        for &sample in samples {
            if self.bytes + 2 > self.most {
                self.next()?;
            }
            let value = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
            self.file.write_all(&value.to_le_bytes())?;
            self.bytes += 2;
            self.samples += 1;
        }
        if self.bytes - self.told >= 2 * self.rate.hz() {
            self.tell()?;
        }
        Ok(())
    }

    /// End the file.
    fn finish(mut self) -> io::Result<()> {
        self.tell()
    }

    /// Write how long the audio is.
    fn tell(&mut self) -> io::Result<()> {
        let start_ms = self.file_start_ms();
        self.file.flush()?;
        let file = self.file.get_mut();
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&head(self.rate, start_ms, self.bytes))?;
        file.seek(SeekFrom::End(0))?;
        self.told = self.bytes;
        Ok(())
    }

    /// When the first sample of this file was heard.
    fn file_start_ms(&self) -> i64 {
        let before = self.samples - u64::from(self.bytes / 2);
        self.start_ms + (before * 1_000 / u64::from(self.rate.hz())) as i64
    }

    /// How long this file is.
    fn file_seconds(&self) -> f64 {
        f64::from(self.bytes / 2) / f64::from(self.rate.hz())
    }

    fn next(&mut self) -> io::Result<()> {
        self.tell()?;
        let full = (self.path.clone(), self.file_start_ms(), self.file_seconds());
        self.files += 1;
        let stem = self.first.file_stem().unwrap_or_default();
        let mut name = stem.to_os_string();
        name.push(format!("-{}.wav", self.files));
        // Nobody was asked about this name, so no file is written over.
        let path = self.first.with_file_name(name);
        let file = File::options().write(true).create_new(true).open(&path)?;
        self.file = BufWriter::new(file);
        self.path = path;
        self.done.push(full);
        (self.bytes, self.told) = (0, 0);
        self.file
            .write_all(&head(self.rate, self.file_start_ms(), 0))
    }
}

fn head(rate: SampleRate, start_ms: i64, bytes: u32) -> Vec<u8> {
    let mut head = Vec::with_capacity(HEAD as usize);
    head.extend(b"RIFF");
    head.extend((HEAD - 8 + bytes).to_le_bytes());
    head.extend(b"WAVEfmt ");
    head.extend(16u32.to_le_bytes());
    // PCM, one channel.
    head.extend([1, 0, 1, 0]);
    head.extend(rate.hz().to_le_bytes());
    head.extend((2 * rate.hz()).to_le_bytes());
    head.extend([2, 0, 16, 0]);
    head.extend(b"fath");
    head.extend(8u32.to_le_bytes());
    head.extend(start_ms.to_le_bytes());
    head.extend(b"data");
    head.extend(bytes.to_le_bytes());
    head
}

#[derive(Clone, Copy)]
enum Kind {
    Int(usize),
    Float,
}

/// A recording being read. Of several channels in a WAV file the first is taken.
pub struct Recording(Played);

enum Played {
    Wav(WavFile),
    Opus(Box<opus::Reader>),
}

impl Recording {
    /// # Errors
    ///
    /// The file cannot be read, or is not a WAV or Opus file of a usual kind.
    pub fn open(path: &Path) -> Result<Self, String> {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        // What it holds counts, not its name.
        let open = || {
            let mut head = [0; 4];
            let mut file = File::open(path)?;
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("this is not a file"));
            }
            file.read_exact(&mut head)?;
            Ok(if opus::is_ogg(&head) {
                Played::Opus(Box::new(opus::Reader::open(path)?))
            } else {
                Played::Wav(WavFile::read_head(path)?)
            })
        };
        open().map(Self).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => format!("{name} has no audio"),
            _ => format!("{name}: {e}"),
        })
    }

    #[must_use]
    pub fn rate(&self) -> SampleRate {
        match &self.0 {
            Played::Wav(file) => file.rate(),
            Played::Opus(file) => file.rate(),
        }
    }

    /// UTC of the first sample in milliseconds since 1970, when it is known.
    #[must_use]
    pub fn start_ms(&self) -> Option<i64> {
        match &self.0 {
            Played::Wav(file) => file.start_ms(),
            Played::Opus(file) => file.start_ms(),
        }
    }

    #[must_use]
    pub fn seconds(&self) -> f64 {
        match &self.0 {
            Played::Wav(file) => file.seconds(),
            Played::Opus(file) => file.seconds(),
        }
    }

    /// The next samples, at most `count`. Nothing at the end.
    ///
    /// # Errors
    ///
    /// The file cannot be read any more.
    pub fn read(&mut self, count: usize) -> io::Result<Vec<f32>> {
        match &mut self.0 {
            Played::Wav(file) => file.read(count),
            Played::Opus(file) => file.read(count),
        }
    }
}

struct WavFile {
    file: BufReader<File>,
    rate: SampleRate,
    start_ms: Option<i64>,
    kind: Kind,
    /// Bytes of one sample of every channel.
    step: usize,
    /// Of those, how many there are and how many are left.
    length: u64,
    left: u64,
}

impl WavFile {
    fn read_head(path: &Path) -> io::Result<Self> {
        let bad = |text: &str| io::Error::other(text.to_string());
        let file = File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(bad("this is not a file"));
        }
        let size = file.metadata()?.len();
        let mut file = BufReader::new(file);
        let mut riff = [0; 12];
        file.read_exact(&mut riff)?;
        if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
            return Err(bad("this is not a WAV or Opus file"));
        }
        let (mut format, mut start_ms) = (None, None);
        loop {
            let mut chunk = [0; 8];
            file.read_exact(&mut chunk)?;
            let length = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            match &chunk[..4] {
                b"fmt " if (16..=64).contains(&length) => {
                    let mut fmt = vec![0; length as usize];
                    file.read_exact(&mut fmt)?;
                    format = Some(fmt);
                }
                b"fath" if length == 8 => {
                    let mut time = [0; 8];
                    file.read_exact(&mut time)?;
                    start_ms = Some(i64::from_le_bytes(time));
                }
                b"data" => {
                    let fmt = format.ok_or_else(|| bad("its format is missing"))?;
                    let word = |at: usize| u16::from_le_bytes([fmt[at], fmt[at + 1]]);
                    let hz = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
                    // An extensible format has the real one further on.
                    let tag = match word(0) {
                        0xFFFE if fmt.len() >= 26 => word(24),
                        tag => tag,
                    };
                    let kind = match (tag, word(14)) {
                        (1, 16) => Kind::Int(2),
                        (1, 24) => Kind::Int(3),
                        (1, 32) => Kind::Int(4),
                        (3, 32) => Kind::Float,
                        _ => return Err(bad("this kind of WAV file is not read")),
                    };
                    let one = match kind {
                        Kind::Int(bytes) => bytes,
                        Kind::Float => 4,
                    };
                    let step = one * usize::from(word(2));
                    let rate = SampleRate::new(hz).filter(|r| (4_000..=384_000).contains(&r.hz()));
                    let rate = rate.ok_or_else(|| bad("it has no usual sample rate"))?;
                    if step == 0 {
                        return Err(bad("it has no channel"));
                    }
                    // A program that was cut off may not have told the length.
                    let there = size.saturating_sub(file.stream_position()?);
                    let told = u64::from(length);
                    let told = if told == 0 || told > there {
                        there
                    } else {
                        told
                    };
                    let length = told / step as u64;
                    return Ok(Self {
                        file,
                        rate,
                        start_ms: start_ms.filter(|ms| (0..=253_402_300_799_999).contains(ms)),
                        kind,
                        step,
                        length,
                        left: length,
                    });
                }
                _ => file.seek_relative(i64::from(length) + i64::from(length % 2))?,
            }
        }
    }

    fn rate(&self) -> SampleRate {
        self.rate
    }

    /// UTC of the first sample in milliseconds since 1970, when it is known.
    fn start_ms(&self) -> Option<i64> {
        self.start_ms
    }

    fn seconds(&self) -> f64 {
        self.length as f64 / f64::from(self.rate.hz())
    }

    /// The next samples, at most `count`. Nothing at the end.
    fn read(&mut self, count: usize) -> io::Result<Vec<f32>> {
        let count = self.left.min(count as u64) as usize;
        let mut bytes = vec![0; count * self.step];
        self.file.read_exact(&mut bytes)?;
        self.left -= count as u64;
        let one = |b: &[u8]| match self.kind {
            Kind::Float => {
                let value = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if value.is_finite() {
                    value
                } else {
                    0.0
                }
            }
            Kind::Int(size) => {
                // The sample's bytes are the highest of four.
                let mut all = [0; 4];
                all[4 - size..].copy_from_slice(&b[..size]);
                i32::from_le_bytes(all) as f32 / 2_147_483_648.0
            }
        };
        Ok(bytes.chunks_exact(self.step).map(one).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let name = format!("fathomdigital-{name}-{}", std::process::id());
            let dir = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_recording_is_read_as_it_was_with_its_time() {
        let dir = Dir::new("recording");
        let path = dir.0.join("a.wav");
        let rate = SampleRate::HZ_12K;
        let start = 1_900_000_000_123;
        let mut to = Recorder::start(&path, rate, start).unwrap();
        let samples: Vec<f32> = (0..18_000).map(|n| (n as f32 * 0.1).sin()).collect();
        to.push(&samples).unwrap();
        // Not ended yet: a second and a half can be read already.
        assert!(Recording::open(&path).unwrap().seconds() >= 1.0);
        to.skip(6_000).unwrap();
        assert_eq!(to.seconds(), 2.0);
        to.finish().unwrap();
        let mut from = Recording::open(&path).unwrap();
        assert_eq!((from.rate(), from.start_ms()), (rate, Some(start)));
        assert_eq!(from.seconds(), 2.0);
        let read = from.read(18_000).unwrap();
        assert!(read.iter().zip(&samples).all(|(a, b)| (a - b).abs() < 1e-3));
        assert!(from.read(9_000).unwrap().iter().all(|s| *s == 0.0));
        assert!(from.read(10).unwrap().is_empty());
    }

    #[test]
    fn a_full_file_is_followed_by_another_and_nothing_is_written_over() {
        let dir = Dir::new("roll");
        let path = dir.0.join("a.wav");
        let rate = SampleRate::HZ_12K;
        let mut to = Wav::start_with(&path, rate, 5_000, 24_000).unwrap();
        to.push(&vec![0.5; 18_000]).unwrap();
        assert_eq!(to.path(), dir.0.join("a-2.wav"));
        std::fs::write(dir.0.join("a-3.wav"), "mine").unwrap();
        assert!(to.push(&vec![0.5; 12_000]).is_err());
        to.finish().unwrap();
        let second = Recording::open(&dir.0.join("a-2.wav")).unwrap();
        assert_eq!((second.start_ms(), second.seconds()), (Some(6_000), 1.0));
        assert_eq!(std::fs::read(dir.0.join("a-3.wav")).unwrap(), b"mine");
    }

    #[test]
    fn usual_files_are_read_and_others_are_refused() {
        let dir = Dir::new("kinds");
        let path = dir.0.join("b.wav");
        let file = |tag: u16, bits: u16, channels: u16, hz: u32, data: &[u8]| {
            let mut all = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
            let step = bits / 8 * channels;
            for word in [tag, channels] {
                all.extend(word.to_le_bytes());
            }
            all.extend(hz.to_le_bytes());
            all.extend((hz * u32::from(step)).to_le_bytes());
            for word in [step, bits] {
                all.extend(word.to_le_bytes());
            }
            // A chunk of an odd length that nobody knows.
            all.extend(b"note\x03\0\0\0abc\0data");
            all.extend((data.len() as u32).to_le_bytes());
            all.extend(data);
            std::fs::write(&path, all).unwrap();
            Recording::open(&path)
        };
        let mut stereo = file(1, 16, 2, 48_000, &[0, 0x40, 9, 9, 0, 0xC0, 9, 9]).unwrap();
        assert_eq!(stereo.start_ms(), None);
        assert_eq!(stereo.read(9).unwrap(), [0.5, -0.5]);
        let mut wide = file(1, 24, 1, 44_100, &[0, 0, 0x40]).unwrap();
        assert_eq!(wide.read(9).unwrap(), [0.5]);
        let mut float = file(3, 32, 1, 8_000, &0.25f32.to_le_bytes()).unwrap();
        assert_eq!(float.read(9).unwrap(), [0.25]);
        for (tag, bits, channels, hz) in [
            (2, 16, 1, 8_000),
            (1, 8, 1, 8_000),
            (1, 16, 0, 8_000),
            (1, 16, 1, 0),
            (1, 16, 1, 100),
        ] {
            assert!(
                file(tag, bits, channels, hz, &[0; 8]).is_err(),
                "{tag} {bits}"
            );
        }
        std::fs::write(&path, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        assert!(Recording::open(&path).is_err());
        assert!(Recording::open(&dir.0).is_err());
    }
}
