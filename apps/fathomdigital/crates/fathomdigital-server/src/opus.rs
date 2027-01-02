//! Recordings in Opus, which need a tenth of the room of a WAV file.
//!
//! The file is written after RFC 7845, "Ogg Encapsulation for the Opus Audio
//! Codec". Its tag `FATHOM_START_MS` holds the UTC milliseconds since 1970 of
//! the first sample. Opus leaves out some of the sound. In simulated noise FT8
//! and FT4 lose about 0.1 dB by it.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use fathomdigital_core::SampleRate;
use ogg::{PacketReader, PacketWriteEndInfo, PacketWriter};
use ropus::{Application, Bitrate, Channels, DecodeMode, Decoder, Encoder};

/// Bits a second. Enough that every tone of a voice channel stays.
const BITS: u32 = 64_000;
/// The clock of the format, whatever the rate of the audio.
const CLOCK: u32 = 48_000;
/// One packet is 20 ms.
const PACKETS_S: u32 = 50;
const PACKET: u64 = (CLOCK / PACKETS_S) as u64;
/// The rates that Opus takes as they are.
const RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, CLOCK];
const START: &str = "FATHOM_START_MS=";
/// The last page is looked for in this much of the end of a file.
const TAIL: u64 = 128 * 1024;

fn bad(text: impl Into<String>) -> io::Error {
    io::Error::other(text.into())
}

/// Writes one file. It can be read after a crash, up to the last second.
pub(crate) struct Writer {
    path: PathBuf,
    file: PacketWriter<'static, BufWriter<File>>,
    encoder: Encoder,
    rate: SampleRate,
    serial: u32,
    skip: u64,
    /// Samples that wait for the rest of their packet.
    waiting: Vec<f32>,
    samples: u64,
    packets: u64,
}

impl Writer {
    pub(crate) fn start(path: &Path, rate: SampleRate, start_ms: i64) -> io::Result<Self> {
        if !RATES.contains(&rate.hz()) {
            return Err(bad(format!(
                "Opus cannot take {} samples a second. Record to a WAV file",
                rate.hz()
            )));
        }
        let encoder = Encoder::builder(rate.hz(), Channels::Mono, Application::Audio)
            .bitrate(Bitrate::Bits(BITS))
            .complexity(5)
            .build()
            .map_err(|e| bad(e.to_string()))?;
        let skip = u64::from(encoder.lookahead()) * u64::from(CLOCK / rate.hz());
        let mut file = Self {
            path: path.into(),
            file: PacketWriter::new(BufWriter::new(File::create(path)?)),
            encoder,
            rate,
            serial: start_ms as u32,
            skip,
            waiting: Vec::new(),
            samples: 0,
            packets: 0,
        };
        let mut head = b"OpusHead\x01\x01".to_vec();
        head.extend((skip as u16).to_le_bytes());
        head.extend(rate.hz().to_le_bytes());
        head.extend([0, 0, 0]);
        let mut tags = b"OpusTags".to_vec();
        for text in ["FathomDigital".to_string(), format!("{START}{start_ms}")] {
            if text.starts_with(START) {
                tags.extend(1u32.to_le_bytes());
            }
            tags.extend((text.len() as u32).to_le_bytes());
            tags.extend(text.as_bytes());
        }
        file.write(head, PacketWriteEndInfo::EndPage, 0)?;
        file.write(tags, PacketWriteEndInfo::EndPage, 0)?;
        file.flush()?;
        Ok(file)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn seconds(&self) -> f64 {
        self.samples as f64 / f64::from(self.rate.hz())
    }

    pub(crate) fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Bytes that a second takes, with some to spare.
    pub(crate) fn bytes_s(&self) -> u32 {
        BITS / 8 * 5 / 4
    }

    pub(crate) fn push(&mut self, samples: &[f32]) -> io::Result<()> {
        self.samples += samples.len() as u64;
        self.waiting.extend_from_slice(samples);
        let size = self.size();
        let waiting = std::mem::take(&mut self.waiting);
        let mut parts = waiting.chunks_exact(size);
        for part in &mut parts {
            let packet = self.encode(part)?;
            // A page a second.
            let end = if self.packets.is_multiple_of(u64::from(PACKETS_S)) {
                PacketWriteEndInfo::EndPage
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            let page = matches!(end, PacketWriteEndInfo::EndPage);
            self.write(packet, end, self.packets * PACKET)?;
            if page {
                self.flush()?;
            }
        }
        self.waiting = parts.remainder().to_vec();
        Ok(())
    }

    /// Fill the last packet with silence, and say where the audio ends.
    pub(crate) fn finish(mut self) -> io::Result<()> {
        let end = self.skip + self.samples * u64::from(CLOCK / self.rate.hz());
        let size = self.size();
        loop {
            let mut part = std::mem::take(&mut self.waiting);
            part.resize(size, 0.0);
            let packet = self.encode(&part)?;
            if self.packets * PACKET >= end {
                self.write(packet, PacketWriteEndInfo::EndStream, end)?;
                return self.flush();
            }
            let at = self.packets * PACKET;
            self.write(packet, PacketWriteEndInfo::NormalPacket, at)?;
        }
    }

    /// Samples of one packet.
    fn size(&self) -> usize {
        (self.rate.hz() / PACKETS_S) as usize
    }

    fn encode(&mut self, samples: &[f32]) -> io::Result<Vec<u8>> {
        let mut packet = vec![0; 1_500];
        let length = self.encoder.encode_float(samples, &mut packet);
        packet.truncate(length.map_err(|e| bad(e.to_string()))?);
        self.packets += 1;
        Ok(packet)
    }

    fn write(&mut self, packet: Vec<u8>, end: PacketWriteEndInfo, at: u64) -> io::Result<()> {
        self.file.write_packet(packet, self.serial, end, at)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.inner_mut().flush()
    }
}

/// Whether a file begins as an Ogg file does.
pub(crate) fn is_ogg(head: &[u8]) -> bool {
    head.starts_with(b"OggS")
}

/// A file being read. Two channels are made one.
pub(crate) struct Reader {
    file: PacketReader<BufReader<File>>,
    decoder: Decoder,
    rate: SampleRate,
    start_ms: Option<i64>,
    gain: f32,
    /// Samples still to leave out at the start.
    skip: usize,
    length: u64,
    left: u64,
    ready: Vec<f32>,
}

impl Reader {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let last = last_place(&mut file)?;
        file.seek(SeekFrom::Start(0))?;
        let mut file = PacketReader::new(BufReader::new(file));
        let mut next = || match file.read_packet() {
            Ok(Some(packet)) => Ok(packet.data),
            _ => Err(bad("this is not an Opus file")),
        };
        let head = next()?;
        // Version 1.x, with one or two channels of one stream.
        if head.len() < 19
            || !head.starts_with(b"OpusHead")
            || head[8] > 15
            || !(1..=2).contains(&head[9])
            || head[18] != 0
        {
            return Err(bad("this kind of Ogg file is not read"));
        }
        let start_ms = start_of(&next()?);
        let told = u32::from_le_bytes([head[12], head[13], head[14], head[15]]);
        let hz = if RATES.contains(&told) { told } else { CLOCK };
        let rate = SampleRate::new(hz).ok_or_else(|| bad("it has no usual sample rate"))?;
        let step = u64::from(CLOCK / hz);
        let skip = u64::from(u16::from_le_bytes([head[10], head[11]]));
        let gain = f32::from(i16::from_le_bytes([head[16], head[17]])) / 256.0;
        let length = last.saturating_sub(skip) / step;
        Ok(Self {
            file,
            decoder: Decoder::new(hz, Channels::Mono).map_err(|e| bad(e.to_string()))?,
            rate,
            start_ms,
            gain: 10.0_f32.powf(gain / 20.0),
            skip: (skip / step) as usize,
            length,
            left: length,
            ready: Vec::new(),
        })
    }

    pub(crate) fn rate(&self) -> SampleRate {
        self.rate
    }

    pub(crate) fn start_ms(&self) -> Option<i64> {
        self.start_ms
    }

    pub(crate) fn seconds(&self) -> f64 {
        self.length as f64 / f64::from(self.rate.hz())
    }

    pub(crate) fn read(&mut self, count: usize) -> io::Result<Vec<f32>> {
        let count = self.left.min(count as u64) as usize;
        while self.ready.len() < count {
            // A file that was cut off ends here.
            let Ok(Some(packet)) = self.file.read_packet() else {
                self.left = 0;
                return Ok(std::mem::take(&mut self.ready));
            };
            let mut audio = vec![0.0; self.decoder.max_frame_samples_per_channel()];
            let got = self
                .decoder
                .decode_float(&packet.data, &mut audio, DecodeMode::Normal)
                .map_err(|e| bad(e.to_string()))?;
            let skipped = self.skip.min(got);
            self.skip -= skipped;
            let gain = self.gain;
            self.ready
                .extend(audio[skipped..got].iter().map(|s| s * gain));
        }
        self.left -= count as u64;
        let rest = self.ready.split_off(count);
        Ok(std::mem::replace(&mut self.ready, rest))
    }
}

/// The place that the last whole page of a file tells, in 48 kHz samples.
fn last_place(file: &mut File) -> io::Result<u64> {
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL)))?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail)?;
    let page = |at: usize| -> Option<u64> {
        let head = tail.get(at..at + 27).filter(|h| is_ogg(h) && h[4] == 0)?;
        let lengths = tail.get(at + 27..at + 27 + usize::from(head[26]))?;
        let body: usize = lengths.iter().map(|l| usize::from(*l)).sum();
        tail.get(at + 27 + lengths.len() + body..)?;
        let place = u64::from_le_bytes(head[6..14].try_into().ok()?);
        // All ones: no packet ends on this page.
        (place != u64::MAX).then_some(place)
    };
    Ok((0..tail.len()).rev().find_map(page).unwrap_or(0))
}

/// The time in the tags, when it is there and can be true.
fn start_of(tags: &[u8]) -> Option<i64> {
    let mut rest = tags.strip_prefix(b"OpusTags")?;
    let mut take = |count: usize| {
        let (one, more) = rest.split_at_checked(count)?;
        rest = more;
        Some(one)
    };
    let number = |b: &[u8]| Some(u32::from_le_bytes(b.try_into().ok()?) as usize);
    let vendor = number(take(4)?)?;
    take(vendor)?;
    let count = number(take(4)?)?;
    for _ in 0..count {
        let length = number(take(4)?)?;
        let text = std::str::from_utf8(take(length)?).unwrap_or_default();
        if let Some(ms) = text.strip_prefix(START) {
            let ms = ms.parse().ok();
            return ms.filter(|ms| (0..=253_402_300_799_999).contains(ms));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::recording::{Recorder, Recording};

    use super::*;

    struct Gone(PathBuf);

    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn file(name: &str) -> Gone {
        let name = format!("fathomdigital-{name}-{}.opus", std::process::id());
        Gone(std::env::temp_dir().join(name))
    }

    /// Tones that come and go, so that a wrong place shows.
    fn audio(hz: u32) -> Vec<f32> {
        (0..hz * 5 / 2 + 77)
            .map(|n| {
                let t = f64::from(n) / f64::from(hz);
                let tone = 500.0 + 250.0 * (t * 4.0).floor();
                let loud = if (t * 10.0).floor() % 2.0 == 0.0 {
                    0.4
                } else {
                    0.05
                };
                (loud * (std::f64::consts::TAU * tone * t).sin()) as f32
            })
            .collect()
    }

    /// How much of `want` is not in `got`, in decibels.
    fn error_db(want: &[f32], got: &[f32]) -> f32 {
        let power = |of: &mut dyn Iterator<Item = f32>| of.map(|s| s * s).sum::<f32>();
        let off = power(&mut want.iter().zip(got).map(|(a, b)| a - b));
        10.0 * (off / power(&mut want.iter().copied())).log10()
    }

    #[test]
    fn every_rate_comes_back_with_its_length_time_and_place() {
        for hz in RATES {
            let path = file(&format!("rate-{hz}"));
            let rate = SampleRate::new(hz).unwrap();
            let start = 1_900_000_000_123;
            let mut to = Recorder::start(&path.0, rate, start).unwrap();
            let want = audio(hz);
            for part in want.chunks(333) {
                to.push(part).unwrap();
            }
            to.finish().unwrap();
            let mut from = Recording::open(&path.0).unwrap();
            assert_eq!((from.rate(), from.start_ms()), (rate, Some(start)));
            assert_eq!(from.seconds(), want.len() as f64 / f64::from(hz));
            let mut got = Vec::new();
            loop {
                let part = from.read(1_000).unwrap();
                if part.is_empty() {
                    break;
                }
                got.extend(part);
            }
            assert_eq!(got.len(), want.len());
            let off = error_db(&want, &got);
            assert!(off < -15.0, "{hz}: {off} dB");
        }
    }

    #[test]
    fn a_file_that_was_cut_off_is_read_up_to_there() {
        let path = file("cut");
        let mut to = Recorder::start(&path.0, SampleRate::HZ_12K, 5_000).unwrap();
        to.push(&audio(12_000)).unwrap();
        // The app is gone without an end.
        std::mem::forget(to);
        assert!((1.9..=2.0).contains(&Recording::open(&path.0).unwrap().seconds()));
        let all = std::fs::read(&path.0).unwrap();
        std::fs::write(&path.0, &all[..all.len() - 100]).unwrap();
        let mut from = Recording::open(&path.0).unwrap();
        assert!((0.9..=1.0).contains(&from.seconds()));
        assert!(from.read(100_000).unwrap().len() > 11_000);
        for length in [0, 3, 30, 60, 100] {
            std::fs::write(&path.0, &all[..length]).unwrap();
            assert!(Recording::open(&path.0).map_or(true, |f| f.seconds() == 0.0));
        }
    }

    #[test]
    fn a_rate_that_opus_does_not_take_is_refused_before_a_file_is_made() {
        let path = file("44100");
        let rate = SampleRate::new(44_100).unwrap();
        let why = Recorder::start(&path.0, rate, 0).err().unwrap();
        assert!(why.to_string().contains("WAV") && !path.0.exists());
    }

    #[test]
    fn damaged_tags_are_no_time() {
        assert_eq!(start_of(b"OpusTags"), None);
        assert_eq!(start_of(b"OpusTags\xff\xff\xff\xff"), None);
        let long = b"OpusTags\0\0\0\0\xff\xff\xff\xff\xff\xff\xff\xff";
        assert_eq!(start_of(long), None);
    }
}
