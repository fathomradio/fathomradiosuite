//! What is in a FUNcube frame. From "FUNcube-1 Downlink Data", issue 1.0,
//! final as flown.
//!
//! It names each value and its size in bits, but no units or scales. So the
//! values are shown as they are sent.

use super::code::BYTES;

/// Bytes before the payload.
const HEADER: usize = 56;
/// Records of a minute each in the whole orbit data, and their bytes.
const MINUTES: usize = 104;
const MINUTE: usize = 23;
/// Bytes of one second of the high resolution data.
const SECOND: usize = 10;

/// Names and sizes of the values of one source.
type Source = (&'static str, &'static [(u8, &'static str)]);

const NOW: &[Source] = &[
    (
        "Power",
        &[
            (16, "photo voltage 1"),
            (16, "photo voltage 2"),
            (16, "photo voltage 3"),
            (16, "total photo current"),
            (16, "battery voltage"),
            (16, "total system current"),
            (16, "reboots"),
            (16, "software errors"),
            (8, "boost converter temperature 1"),
            (8, "boost converter temperature 2"),
            (8, "boost converter temperature 3"),
            (8, "battery temperature"),
            (8, "latch-ups 5 V"),
            (8, "latch-ups 3.3 V"),
            (8, "reset cause"),
            (8, "power point tracking"),
        ],
    ),
    (
        "Panels",
        &[
            (10, "sun sensor X+"),
            (10, "sun sensor Y+"),
            (10, "sun sensor Z+"),
            (10, "temperature X+"),
            (10, "temperature X-"),
            (10, "temperature Y+"),
            (10, "temperature Y-"),
            (10, "3.3 V bus voltage"),
            (10, "3.3 V bus current"),
            (10, "5 V bus voltage"),
        ],
    ),
    (
        "Radio",
        &[
            (8, "receiver Doppler"),
            (8, "receiver RSSI"),
            (8, "temperature"),
            (8, "receive current"),
            (8, "transmit current 3.3 V"),
            (8, "transmit current 5 V"),
        ],
    ),
    (
        "Amplifier",
        &[
            (8, "reverse power"),
            (8, "forward power"),
            (8, "temperature"),
            (8, "current"),
        ],
    ),
    (
        "Antennas",
        &[
            (8, "temperature 0"),
            (8, "temperature 1"),
            (1, "deployed 0"),
            (1, "deployed 1"),
            (1, "deployed 2"),
            (1, "deployed 3"),
        ],
    ),
    (
        "Software",
        &[
            (24, SEQUENCE),
            (6, "DTMF commands"),
            (5, "last DTMF command"),
            (1, "DTMF command worked"),
            (1, "panel data valid"),
            (1, "power data valid"),
            (1, "amplifier data valid"),
            (1, "radio data valid"),
            (1, "experiment data valid"),
            (1, "antenna bus B data valid"),
            (1, "antenna bus A data valid"),
            (1, ECLIPSE),
            (1, SAFE),
            (1, "hardware ABF"),
            (1, "software ABF"),
            (1, "deployment waits at next boot"),
        ],
    ),
];
const SEQUENCE: &str = "sequence number";
const ECLIPSE: &str = "in eclipse";
const SAFE: &str = "safe mode";

const EACH_MINUTE: &[(u8, &str)] = &[
    (12, "black chassis"),
    (12, "silver chassis"),
    (12, "black panel"),
    (12, "silver panel"),
    (10, "panel X+"),
    (10, "panel X-"),
    (10, "panel Y+"),
    (10, "panel Y-"),
    (16, "photo voltage 1"),
    (16, "photo voltage 2"),
    (16, "photo voltage 3"),
    (16, "photo current"),
    (16, "battery voltage"),
    (16, "system current"),
];

const EACH_SECOND: &[(u8, &str)] = &[
    (10, "sun X+"),
    (10, "sun Y+"),
    (10, "sun Y-"),
    (10, "sun Z+"),
    (10, "sun Z-"),
    (15, "photo current"),
    (15, "battery voltage"),
];

/// Takes values out of bytes, the highest bit first.
struct Bits<'a>(&'a [u8], usize);

impl Bits<'_> {
    fn next(&mut self, count: u8) -> u32 {
        (0..count).fold(0, |value, _| {
            let bit = self.0[self.1 / 8] >> (7 - self.1 % 8) & 1;
            self.1 += 1;
            value << 1 | u32::from(bit)
        })
    }
}

/// What a frame carries besides the values of now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Payload {
    /// A part of the last 104 minutes, from 1 to 12.
    Orbit(usize),
    /// A part of a minute, second by second, from 1 to 3.
    Seconds(usize),
    /// A text message, from 1 to 9.
    Message(usize),
    /// A type that is not described.
    Unknown(u8),
}

impl Payload {
    fn of(kind: u8) -> Self {
        let n = usize::from(kind);
        match kind {
            1..=12 => Self::Orbit(n),
            13 | 17 | 21 => Self::Seconds((n - 13) / 4 + 1),
            // Three between two parts of the seconds.
            14..=24 => Self::Message(n - 13 - (n - 13) / 4),
            _ => Self::Unknown(kind),
        }
    }
}

/// A frame that was read without a doubt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub data: [u8; BYTES],
    /// Bytes the outer code repaired.
    pub repaired: usize,
}

/// Something to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub title: String,
    pub text: String,
}

impl Frame {
    #[must_use]
    pub fn satellite(&self) -> &'static str {
        match self.data[0] >> 6 {
            0 => "FUNcube-1 engineering model",
            1 => "FUNcube-2 on UKube",
            2 => "FUNcube-1",
            _ => "Extended protocol",
        }
    }

    /// Whether the document describes the frame. The extended protocol only
    /// has the same size.
    fn described(&self) -> bool {
        self.data[0] >> 6 != 3
    }

    #[must_use]
    pub fn payload(&self) -> Payload {
        Payload::of(self.data[0] & 0x3F)
    }

    fn sent(&self) -> &[u8] {
        &self.data[HEADER..]
    }

    /// Every value of now with its source.
    fn values(&self) -> Vec<(&'static str, Vec<(&'static str, u32)>)> {
        let mut bits = Bits(&self.data, 8);
        NOW.iter()
            .map(|(source, values)| {
                let read = |(size, name): &(u8, _)| (*name, bits.next(*size));
                (*source, values.iter().map(read).collect())
            })
            .collect()
    }

    /// The value of now with this name.
    #[must_use]
    pub fn value(&self, source: &str, name: &str) -> Option<u32> {
        let values = self.values();
        let (_, values) = values.iter().find(|(s, _)| *s == source)?;
        values.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
    }

    #[must_use]
    pub fn report(&self) -> Report {
        let satellite = self.satellite();
        if !self.described() {
            return Report {
                title: format!("{satellite} | not described"),
                text: self
                    .data
                    .chunks(32)
                    .map(|part| part.iter().map(|b| format!("{b:02X}")).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
        }
        let what = match self.payload() {
            Payload::Orbit(n) => format!("whole orbit data {n} of 12"),
            Payload::Seconds(n) => format!("high resolution data {n} of 3"),
            Payload::Message(n) => format!("message {n}"),
            Payload::Unknown(n) => format!("frame type {n}"),
        };
        let software = |name| self.value("Software", name).unwrap_or(0);
        let mut title = format!("{satellite} | {what} | sequence {}", software(SEQUENCE));
        for (name, told) in [(ECLIPSE, " | in eclipse"), (SAFE, " | safe mode")] {
            if software(name) == 1 {
                title += told;
            }
        }
        let mut lines = Vec::new();
        match self.payload() {
            Payload::Message(_) => lines.extend(message(self.sent())),
            Payload::Seconds(_) => lines.push(table(EACH_SECOND, SECOND, self.sent())),
            Payload::Orbit(_) | Payload::Unknown(_) => {}
        }
        lines.extend(self.values().into_iter().map(|(source, values)| {
            let values: Vec<String> = values.iter().map(|(n, v)| format!("{n} {v}")).collect();
            format!("{source}: {}", values.join(", "))
        }));
        Report {
            title,
            text: lines.join("\n"),
        }
    }
}

/// Text up to its end. What is no ASCII is shown as a dot.
fn message(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let text: String = bytes[..end]
        .iter()
        .map(|b| match b {
            b' '..=b'~' => char::from(*b),
            b'\r' | b'\n' => ' ',
            _ => '.',
        })
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Records of `size` bytes, one in each line under their names.
fn table(values: &[(u8, &str)], size: usize, bytes: &[u8]) -> String {
    let names: Vec<&str> = values.iter().map(|(_, name)| *name).collect();
    let mut lines = vec![names.join(", ")];
    for record in bytes.chunks_exact(size) {
        let mut bits = Bits(record, 0);
        let row: Vec<String> = values
            .iter()
            .map(|(size, _)| bits.next(*size).to_string())
            .collect();
        lines.push(row.join(", "));
    }
    lines.join("\n")
}

/// Puts the twelve parts of the whole orbit data together. They count only
/// when they come one after another.
#[derive(Clone, Debug, Default)]
pub struct Orbit {
    satellite: &'static str,
    bytes: Vec<u8>,
}

impl Orbit {
    /// The table when `frame` is the last part and none is missing.
    pub fn push(&mut self, frame: &Frame) -> Option<Report> {
        let Payload::Orbit(part) = frame.payload() else {
            return None;
        };
        if !frame.described() {
            return None;
        }
        let satellite = frame.satellite();
        let size = BYTES - HEADER;
        if part == 1 {
            self.bytes.clear();
            self.satellite = satellite;
        }
        if self.bytes.len() != (part - 1) * size || self.satellite != satellite {
            self.bytes.clear();
            return None;
        }
        self.bytes.extend(frame.sent());
        if part < 12 {
            return None;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let (minutes, call) = bytes.split_at(MINUTES * MINUTE);
        let call = message(call).map_or(String::new(), |call| format!(" | {call}"));
        Some(Report {
            title: format!("{satellite}{call} | whole orbit, {MINUTES} minutes in the order sent"),
            text: table(EACH_MINUTE, MINUTE, minutes),
        })
    }
}

/// Puts values into bytes, for made-up frames.
fn put(bytes: &mut [u8], at: &mut usize, size: u8, value: u32) {
    for n in (0..size).rev() {
        if value >> n & 1 != 0 {
            bytes[*at / 8] |= 0x80 >> (*at % 8);
        }
        *at += 1;
    }
}

/// A made-up frame of FUNcube-1 of the type `kind`, for tests and test
/// signals. Its values count up from `seed`.
#[must_use]
pub fn made_up(kind: u8, sequence: u32, seed: u32, payload: &[u8]) -> [u8; BYTES] {
    let mut data = [0; BYTES];
    data[0] = 0b1000_0000 | kind & 0x3F;
    let mut at = 8;
    for (n, (size, name)) in NOW.iter().flat_map(|(_, values)| *values).enumerate() {
        let value = match (*name, size) {
            (SEQUENCE, _) => sequence,
            (_, 1) => u32::from(*name != ECLIPSE && *name != SAFE),
            _ => seed + n as u32,
        };
        put(&mut data, &mut at, *size, value & (u32::MAX >> (32 - size)));
    }
    let end = payload.len().min(BYTES - HEADER);
    data[HEADER..HEADER + end].copy_from_slice(&payload[..end]);
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(kind: u8, payload: &[u8]) -> Frame {
        Frame {
            data: made_up(kind, 70_000, 5, payload),
            repaired: 0,
        }
    }

    #[test]
    fn the_sizes_add_up_to_the_published_ones() {
        let sum =
            |values: &[(u8, &str)]| values.iter().map(|(n, _)| usize::from(*n)).sum::<usize>();
        let each: Vec<usize> = NOW.iter().map(|(_, values)| sum(values)).collect();
        assert_eq!(each, [192, 100, 48, 32, 20, 48]);
        assert_eq!(8 + each.iter().sum::<usize>(), 8 * HEADER);
        assert_eq!(sum(EACH_MINUTE), 8 * MINUTE);
        assert_eq!(sum(EACH_SECOND), 8 * SECOND);
        assert_eq!(MINUTES * MINUTE + 8, 12 * (BYTES - HEADER));
    }

    #[test]
    fn the_types_follow_the_schedule() {
        let kinds: Vec<Payload> = (12..=25).map(Payload::of).collect();
        use Payload::{Message as M, Orbit as O, Seconds as S, Unknown as U};
        assert_eq!(
            kinds,
            [
                O(12),
                S(1),
                M(1),
                M(2),
                M(3),
                S(2),
                M(4),
                M(5),
                M(6),
                S(3),
                M(7),
                M(8),
                M(9),
                U(25)
            ]
        );
    }

    #[test]
    fn a_message_comes_with_the_values_of_now() {
        let frame = frame(15, b"TEST ONLY\r\nDE K1ABC\0rest");
        assert_eq!(frame.value("Power", "photo voltage 1"), Some(5));
        assert_eq!(frame.value("Software", SEQUENCE), Some(70_000));
        let report = frame.report();
        assert_eq!(report.title, "FUNcube-1 | message 2 | sequence 70000");
        let lines: Vec<&str> = report.text.lines().collect();
        assert_eq!(lines[0], "TEST ONLY  DE K1ABC");
        assert!(lines[1].starts_with("Power: photo voltage 1 5, photo voltage 2 6,"));
        assert_eq!(lines.len(), 7);
    }

    #[test]
    fn the_whole_orbit_needs_every_part_in_order() {
        let mut bytes = Vec::new();
        for minute in 0..MINUTES {
            let mut record = [0; MINUTE];
            let mut at = 0;
            for (n, (size, _)) in EACH_MINUTE.iter().enumerate() {
                put(&mut record, &mut at, *size, (minute + n) as u32);
            }
            bytes.extend(record);
        }
        bytes.extend(b"N0CALL\0\0");
        let parts: Vec<Frame> = (1..=12)
            .zip(bytes.chunks(200))
            .map(|(kind, part)| frame(kind, part))
            .collect();
        let mut orbit = Orbit::default();
        let heard = |orbit: &mut Orbit, skip: usize| -> Vec<Report> {
            let parts = parts.iter().enumerate().filter(|(n, _)| *n != skip);
            parts.filter_map(|(_, part)| orbit.push(part)).collect()
        };
        assert_eq!(heard(&mut orbit, 6), []);
        let reports = heard(&mut orbit, 99);
        assert_eq!(reports.len(), 1);
        assert!(reports[0]
            .title
            .starts_with("FUNcube-1 | N0CALL | whole orbit"));
        let lines: Vec<&str> = reports[0].text.lines().collect();
        assert_eq!(lines.len(), 1 + MINUTES);
        assert_eq!(
            lines[104],
            "103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116"
        );
    }

    #[test]
    fn a_frame_nobody_described_is_shown_as_bytes() {
        let mut frame = frame(3, b"");
        frame.data[0] |= 0xC0;
        let report = frame.report();
        assert_eq!(report.title, "Extended protocol | not described");
        assert!(report.text.starts_with("C3"));
        assert_eq!(Orbit::default().push(&frame), None);
    }
}
