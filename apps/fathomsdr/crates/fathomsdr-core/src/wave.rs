//! The header of an I/Q recording that another program wrote as a WAV file.
//!
//! The left channel is I and the right one is Q. Where the receiver was tuned
//! is not part of the format, so programs put it in a chunk of their own:
//! `auxi` (start and end time, then the centre in Hz) or `rcvr` (the centre,
//! the number of the sample rate, then the start in seconds since 1970).

use std::io::{self, Read, Seek, SeekFrom};

use crate::{parse_utc, Datatype, MetaError};

/// Chunks that are read whole are short. A longer one is not ours.
const SHORT: u64 = 4_096;

/// How the samples are kept in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sample {
    U8,
    I16,
    I24,
    I32,
    F32,
}

/// What the header of an I/Q recording in a WAV file says.
#[derive(Debug, Clone, PartialEq)]
pub struct WaveIq {
    pub sample_rate: f64,
    /// Where the receiver was tuned, Hz, when the file says so.
    pub center_hz: Option<f64>,
    /// When the recording began, nanoseconds since 1970, as its program wrote
    /// it. Some write local time, and the file does not tell which.
    pub utc_ns: Option<i128>,
    /// Where in the file the samples start, and how many bytes there are.
    pub data_start: u64,
    pub data_bytes: u64,
    /// The header promised more than the file holds.
    pub cut_short: bool,
    sample: Sample,
}

fn bad(why: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, MetaError::new(why))
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(std::array::from_fn(|i| bytes[at + i]))
}

fn center(hz: u32) -> Option<f64> {
    (hz > 0).then_some(f64::from(hz))
}

impl WaveIq {
    /// Read the header. Where the reader is afterwards is not defined.
    pub fn read(file: &mut (impl Read + Seek)) -> io::Result<Self> {
        let length = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(0))?;
        let mut head = [0; 12];
        if length < 12 {
            return Err(bad("this is not a WAV file"));
        }
        file.read_exact(&mut head)?;
        if !matches!(&head[..4], b"RIFF" | b"RF64" | b"BW64") || &head[8..] != b"WAVE" {
            return Err(bad("this is not a WAV file"));
        }
        let (mut format, mut data, mut long) = (None, None, None);
        let (mut center_hz, mut utc_ns) = (None, None);
        let mut at = 12;
        while at + 8 <= length {
            file.seek(SeekFrom::Start(at))?;
            let mut chunk = [0; 8];
            file.read_exact(&mut chunk)?;
            let (name, claimed) = (&chunk[..4], u32_at(&chunk, 4));
            let (start, left) = (at + 8, length - at - 8);
            let mut size = u64::from(claimed);
            if name == b"data" {
                // Longer than 4 GiB, or a program that was stopped.
                if claimed == u32::MAX {
                    size = long.unwrap_or(left);
                } else if claimed == 0 {
                    size = left;
                }
                data = Some((start, size.min(left), size > left));
            } else if size <= left.min(SHORT) {
                let mut body = vec![0; size as usize];
                file.read_exact(&mut body)?;
                match name {
                    b"ds64" if body.len() >= 16 => {
                        long =
                            Some(u64::from(u32_at(&body, 8)) | u64::from(u32_at(&body, 12)) << 32);
                    }
                    b"fmt " => format = Some(body),
                    b"auxi" if body.len() >= 36 => {
                        // Some programs put something else under this name.
                        if let Some(start) = system_time(&body) {
                            utc_ns = Some(start);
                            center_hz = center(u32_at(&body, 32));
                        }
                    }
                    b"rcvr" if body.len() >= 12 => {
                        center_hz = center(u32_at(&body, 0));
                        let seconds = u32_at(&body, 8);
                        utc_ns = (seconds > 0).then(|| i128::from(seconds) * 1_000_000_000);
                    }
                    _ => {}
                }
            }
            // Chunks start at even places.
            let Some(next) = start
                .checked_add(size)
                .and_then(|e| e.checked_add(size % 2))
            else {
                break;
            };
            at = next;
        }
        let format = format
            .filter(|f| f.len() >= 16)
            .ok_or_else(|| bad("the WAV file does not say how its samples are kept"))?;
        let (data_start, data_bytes, cut_short) =
            data.ok_or_else(|| bad("the WAV file has no samples"))?;
        let (channels, rate, bits) = (u16_at(&format, 2), u32_at(&format, 4), u16_at(&format, 14));
        let tag = match u16_at(&format, 0) {
            // The extensible form has the real tag further on.
            0xFFFE if format.len() >= 26 => u16_at(&format, 24),
            tag => tag,
        };
        if channels != 2 {
            return Err(bad(format!(
                "I/Q needs two channels, and this WAV file has {channels}"
            )));
        }
        if rate == 0 {
            return Err(bad("the WAV file has no sample rate"));
        }
        let sample = match (tag, bits) {
            (1, 8) => Sample::U8,
            (1, 16) => Sample::I16,
            (1, 24) => Sample::I24,
            (1, 32) => Sample::I32,
            (3, 32) => Sample::F32,
            _ => {
                return Err(bad(format!(
                    "WAV samples of kind {tag} with {bits} bits are not supported"
                )))
            }
        };
        let mut wave = Self {
            sample_rate: f64::from(rate),
            center_hz,
            utc_ns,
            data_start,
            data_bytes,
            cut_short,
            sample,
        };
        wave.data_bytes -= wave.data_bytes % wave.sample_bytes() as u64;
        Ok(wave)
    }

    /// Bytes of one I/Q sample in the file.
    pub fn sample_bytes(&self) -> usize {
        2 * match self.sample {
            Sample::U8 => 1,
            Sample::I16 => 2,
            Sample::I24 => 3,
            Sample::I32 | Sample::F32 => 4,
        }
    }

    /// How the samples are kept after [`convert`](Self::convert). Values stay
    /// exact, except that 32-bit whole numbers keep 24 bits.
    pub fn datatype(&self) -> Datatype {
        match self.sample {
            Sample::U8 => Datatype::Cu8,
            Sample::I16 => Datatype::Ci16Le,
            Sample::I24 | Sample::I32 | Sample::F32 => Datatype::Cf32Le,
        }
    }

    /// Turn whole samples of the file into samples of
    /// [`datatype`](Self::datatype), with I and Q exchanged if `swapped`.
    pub fn convert(&self, file: &[u8], swapped: bool, out: &mut Vec<u8>) {
        out.clear();
        let one = self.sample_bytes() / 2;
        for pair in file.chunks_exact(2 * one) {
            let (left, right) = pair.split_at(one);
            let (i, q) = if swapped {
                (right, left)
            } else {
                (left, right)
            };
            for value in [i, q] {
                match self.sample {
                    Sample::U8 | Sample::I16 | Sample::F32 => out.extend_from_slice(value),
                    Sample::I24 => {
                        let whole = i32::from_le_bytes([0, value[0], value[1], value[2]]);
                        out.extend_from_slice(&scaled(whole));
                    }
                    Sample::I32 => {
                        let whole = i32::from_le_bytes(std::array::from_fn(|i| value[i]));
                        out.extend_from_slice(&scaled(whole));
                    }
                }
            }
        }
    }
}

fn scaled(whole: i32) -> [u8; 4] {
    (whole as f32 / 2_147_483_648.0).to_le_bytes()
}

/// Year, month, day of the week, day, hour, minute, second and millisecond.
fn system_time(body: &[u8]) -> Option<i128> {
    let [year, month, _, day, hour, minute, second, milli] =
        std::array::from_fn(|i| u16_at(body, 2 * i));
    if !(1970..=9999).contains(&year) || milli > 999 {
        return None;
    }
    parse_utc(&format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z"
    ))
}

/// The centre in Hz and the start that many programs put in the name of a
/// file, such as `X_20270101_120000Z_7100kHz_RF.wav`.
pub fn from_name(name: &str) -> (Option<f64>, Option<i128>) {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let parts: Vec<&str> = stem.split(['_', ' ']).collect();
    let center = parts.iter().find_map(|part| {
        let lower = part.to_ascii_lowercase();
        let number = lower.strip_suffix("hz")?;
        let (number, unit) = match number.as_bytes().last()? {
            b'k' => (&number[..number.len() - 1], 1e3),
            b'm' => (&number[..number.len() - 1], 1e6),
            _ => (number, 1.0),
        };
        let digits = number.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        let hz = number.parse::<f64>().ok().filter(|_| digits)? * unit;
        (hz > 0.0).then_some(hz.round())
    });
    let start = parts.windows(2).find_map(|pair| {
        let (day, time) = (pair[0], pair[1].strip_suffix('Z')?);
        let whole = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
        if day.len() != 8 || time.len() != 6 || !whole(day) || !whole(time) {
            return None;
        }
        parse_utc(&format!(
            "{}-{}-{}T{}:{}:{}Z",
            &day[..4],
            &day[4..6],
            &day[6..],
            &time[..2],
            &time[2..4],
            &time[4..]
        ))
    });
    (center, start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut all = name.to_vec();
        all.extend((body.len() as u32).to_le_bytes());
        all.extend(body);
        all.resize(all.len().next_multiple_of(2), 0);
        all
    }

    fn format(tag: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let mut body = tag.to_le_bytes().to_vec();
        body.extend(channels.to_le_bytes());
        body.extend(rate.to_le_bytes());
        body.extend([0; 6]);
        body.extend(bits.to_le_bytes());
        chunk(b"fmt ", &body)
    }

    fn wave(head: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut all = head.to_vec();
        all.extend([0; 4]);
        all.extend(b"WAVE");
        all.extend(chunks.concat());
        all
    }

    fn auxi(year: u16, hz: u32) -> Vec<u8> {
        let times = [year, 1, 5, 2, 3, 4, 5, 678, year, 1, 5, 2, 3, 5, 5, 0];
        let mut body: Vec<u8> = times.iter().flat_map(|t| t.to_le_bytes()).collect();
        body.extend(hz.to_le_bytes());
        body.extend([0; 32]);
        chunk(b"auxi", &body)
    }

    fn read(bytes: Vec<u8>) -> io::Result<WaveIq> {
        WaveIq::read(&mut Cursor::new(bytes))
    }

    #[test]
    fn center_and_start_come_from_either_chunk() {
        let samples = chunk(b"data", &[1, 2, 3, 4]);
        let found = read(wave(
            b"RIFF",
            &[
                format(1, 2, 196_078, 16),
                auxi(2026, 4_810_100),
                samples.clone(),
            ],
        ))
        .unwrap();
        assert_eq!(found.sample_rate, 196_078.0);
        assert_eq!(found.center_hz, Some(4_810_100.0));
        assert_eq!(found.utc_ns, parse_utc("2026-01-02T03:04:05.678Z"));
        assert_eq!((found.data_bytes, found.cut_short), (4, false));
        assert_eq!(found.datatype(), Datatype::Ci16Le);

        let mut body = 11_800_000u32.to_le_bytes().to_vec();
        body.extend(3u32.to_le_bytes());
        body.extend(1_767_323_045u32.to_le_bytes());
        // Also when it comes after the samples.
        let found = read(wave(
            b"RIFF",
            &[format(1, 2, 1_000_000, 16), samples, chunk(b"rcvr", &body)],
        ))
        .unwrap();
        assert_eq!(found.center_hz, Some(11_800_000.0));
        assert_eq!(found.utc_ns, parse_utc("2026-01-02T03:04:05Z"));
    }

    #[test]
    fn a_chunk_with_something_else_in_it_is_passed_over() {
        let samples = chunk(b"data", &[0; 4]);
        let text = chunk(b"auxi", &b"<\0?\0x\0m\0l\0".repeat(8));
        for other in [text, auxi(0, 7_100_000)] {
            let found = read(wave(
                b"RIFF",
                &[format(1, 2, 48_000, 16), other, samples.clone()],
            ));
            let found = found.unwrap();
            assert_eq!((found.center_hz, found.utc_ns), (None, None));
        }
    }

    #[test]
    fn long_and_unfinished_files_give_what_they_hold() {
        let fmt = format(1, 2, 48_000, 16);
        let with = |claimed: u32| {
            let mut data = b"data".to_vec();
            data.extend(claimed.to_le_bytes());
            data.extend([0; 11]);
            data
        };
        for (claimed, cut) in [(0, false), (4_000_000, true), (u32::MAX, false)] {
            let found = read(wave(b"RIFF", &[fmt.clone(), with(claimed)])).unwrap();
            assert_eq!((found.data_bytes, found.cut_short), (8, cut), "{claimed}");
        }
        let mut sizes = vec![0; 8];
        sizes.extend(4u64.to_le_bytes());
        sizes.extend([0; 12]);
        let long = [chunk(b"ds64", &sizes), fmt, with(u32::MAX)];
        assert_eq!(read(wave(b"RF64", &long)).unwrap().data_bytes, 4);
    }

    #[test]
    fn samples_keep_their_values() {
        let convert = |tag, bits, bytes: &[u8], swapped| {
            let file = wave(
                b"RIFF",
                &[format(tag, 2, 48_000, bits), chunk(b"data", bytes)],
            );
            let found = read(file).unwrap();
            let mut out = Vec::new();
            found.convert(bytes, swapped, &mut out);
            (found.datatype(), out)
        };
        let floats = |i: f32, q: f32| [i.to_le_bytes(), q.to_le_bytes()].concat();
        assert_eq!(convert(1, 8, &[1, 2], true), (Datatype::Cu8, vec![2, 1]));
        assert_eq!(convert(1, 16, &[1, 2, 3, 4], true).1, [3, 4, 1, 2]);
        assert_eq!(
            convert(1, 24, &[0, 0, 0x40, 0, 0, 0x80], false),
            (Datatype::Cf32Le, floats(0.5, -1.0))
        );
        assert_eq!(
            convert(1, 32, &[0, 0, 0, 0x40, 0, 0, 0, 0x80], true).1,
            floats(-1.0, 0.5)
        );
        assert_eq!(
            convert(3, 32, &floats(0.25, -2.0), false).1,
            floats(0.25, -2.0)
        );
    }

    #[test]
    fn what_is_not_iq_is_refused() {
        let samples = chunk(b"data", &[0; 4]);
        for (file, why) in [
            (b"{\"global\": {}}".to_vec(), "not a WAV"),
            (Vec::new(), "not a WAV"),
            (
                wave(b"RIFF", &[format(1, 1, 48_000, 16), samples.clone()]),
                "two channels",
            ),
            (
                wave(b"RIFF", &[format(2, 2, 48_000, 4), samples.clone()]),
                "not supported",
            ),
            (
                wave(b"RIFF", &[format(1, 2, 0, 16), samples.clone()]),
                "sample rate",
            ),
            (wave(b"RIFF", &[samples]), "how its samples"),
            (wave(b"RIFF", &[format(1, 2, 48_000, 16)]), "no samples"),
        ] {
            let said = read(file).unwrap_err().to_string();
            assert!(said.contains(why), "{said}");
        }
    }

    #[test]
    fn a_name_can_tell_center_and_start() {
        let start = parse_utc("2027-01-01T12:34:56Z");
        for (name, expected) in [
            (
                "A_20270101_123456Z_7100000Hz_IQ.wav",
                (Some(7_100_000.0), start),
            ),
            (
                "B_20270101_123456Z_7100kHz_RF.wav",
                (Some(7_100_000.0), start),
            ),
            (
                "C 20270101_123456Z 100.3MHz.wav",
                (Some(100_300_000.0), start),
            ),
            ("D_20270101_123456_kHz_0Hz.wav", (None, None)),
            ("E_20271301_123456Z_-5kHz_é.wav", (None, None)),
        ] {
            assert_eq!(from_name(name), expected, "{name}");
        }
    }
}
