//! Telemetry of the satellites of AMSAT-EA, the HADES family: frequency shift
//! keying at 200 to 1600 baud, heard in FM. Receive only.
//!
//! Written from the descriptions of transmissions that AMSAT-EA publishes under
//! CC BY 4.0: "HADES-L", version 1.1 (2026), "HADES-SA (SpinnyONE)", version
//! 1.0 (2026), and "MARIA-G, UNNE-1, HADES-R, HADES-ICM", version 1.04 (2025).
//! They leave some things open. These are facts from HADESx Decoder 1.7 by
//! N6RFM (MIT License), which follows AMSAT-EA's own decoder and has frames
//! from real passes. None of its code is here:
//!
//! - The scrambler leaves the lowest bit of each byte as it is, and is not
//!   used for pictures, speech and the test pattern.
//! - Numbers of 16 and 32 bits have their lowest byte first, except in the
//!   ephemeris. Those of 12 bits are packed into such numbers.
//! - The scales of voltages, currents and powers, and the order of the values
//!   of the Lofith experiment.
//! - UNNE-1B has the address of UNNE-1, and speech in packets of type 15.

use fathomdigital_core::{DecodeEvent, ModeDecoder, ModeEncoder, ModeError, ModeInfo, SampleRate};

use crate::framed::{bytes_of, Ear, Layout, Next};
use crate::packet::shape;
use crate::ssdv;

/// The speeds that are listened for at the same time.
pub const BAUDS: [u32; 4] = [200, 400, 800, 1_600];

/// First bit highest.
const SYNC: u16 = 0xBF35;
/// The scrambler starts each packet with this.
const START: u32 = 0x2C35_0000;
/// Bytes of the longest packet, with its size.
const MOST: usize = 252;

const LAYOUT: Layout = Layout {
    sync: SYNC as u32,
    sync_bits: 16,
    least: 0.8,
    header: 16,
    most: 8 * MOST,
};

/// Satellites by their address, and whether their packets begin with a size.
const SATELLITES: [(u8, &str, bool); 6] = [
    (0x2, "HADES-ICM", false),
    (0x3, "HADES-SA", true),
    (0x5, "HADES-L", true),
    (0xB, "MARIA-G", false),
    (0xC, "UNNE-1B", false),
    (0xD, "HADES-R", false),
];

fn satellite(address: u8) -> Option<(&'static str, bool)> {
    let known = SATELLITES.iter().find(|(a, ..)| *a == address);
    known.map(|(_, name, sized)| (*name, *sized))
}

/// What a packet carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Power,
    Temperatures,
    Status,
    PowerRanges,
    TemperatureRanges,
    Sun,
    Deployment,
    ExtendedPower,
    Ephemeris,
    Series,
    Story,
    Board,
    Lofith,
    /// An experiment whose values are not described.
    Experiment,
    Picture,
    Speech,
    Pattern,
}

impl Kind {
    /// What `number` means for a satellite, and the bytes from there to the
    /// end of the packet, with the checksum.
    fn of(address: u8, number: u8) -> Option<(Self, usize)> {
        let sized = satellite(address)?.1;
        Some(match (number, address) {
            (1, _) => (Self::Power, 31),
            (2, _) => (Self::Temperatures, 17),
            (3, _) => (Self::Status, if sized { 41 } else { 29 }),
            (4, _) => (Self::PowerRanges, 35),
            (5, _) => (Self::TemperatureRanges, 27),
            (6, _) if !sized => (Self::Sun, 135),
            (7, 0x5) => (Self::Lofith, 23),
            (7, 0x2) | (15, 0x5) => (Self::Story, 101),
            (8, _) => (Self::Deployment, 31),
            (9, _) => (Self::ExtendedPower, 123),
            (10, 0x3) => (Self::Picture, 251),
            (10, 0xC) => (Self::Experiment, 17),
            (11, 0xB) => (Self::Experiment, 9),
            (11, 0x3 | 0x5) => (Self::Speech, 37),
            (12, _) => (Self::Ephemeris, 64),
            (13, 0x3 | 0x5) => (Self::Pattern, 249),
            (14, _) => (Self::Series, 38),
            (15, 0x3) => (Self::Board, 73),
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Power => "power",
            Self::Temperatures => "temperatures",
            Self::Status => "status",
            Self::PowerRanges => "power, least and most",
            Self::TemperatureRanges => "temperatures, least and most",
            Self::Sun => "light sensors",
            Self::Deployment => "antenna deployment",
            Self::ExtendedPower => "power of each part",
            Self::Ephemeris => "place",
            Self::Series => "last 90 minutes",
            Self::Story => "message",
            Self::Board => "message board",
            Self::Lofith => "Lofith experiment",
            Self::Experiment => "experiment",
            Self::Picture => "part of a picture",
            Self::Speech => "speech",
            Self::Pattern => "test pattern",
        }
    }
}

/// CRC-CCITT-FALSE.
fn crc(data: &[u8]) -> u16 {
    data.iter().fold(0xffff, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte) << 8, |crc, _| {
            crc << 1 ^ if crc >> 15 == 1 { 0x1021 } else { 0 }
        })
    })
}

/// Put the scrambler x^17 + x^12 + 1 on `data`, or take it off when `data` was
/// `received`.
fn scramble(data: &mut [u8], received: bool) {
    let mut memory = START;
    for byte in data {
        for place in (1..8).rev() {
            let bit = u32::from(*byte) >> place & 1;
            let turned = bit ^ memory >> 16 & 1 ^ memory >> 11 & 1;
            *byte = *byte & !(1 << place) | (turned as u8) << place;
            // What was on the air goes into the memory.
            memory = memory << 1 | if received { bit } else { turned };
        }
    }
}

/// A packet that was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub baud: u32,
    pub kind: Kind,
    /// Type and address, and what follows, without the checksum. A part of a
    /// picture has all of its bytes.
    data: Vec<u8>,
}

/// Read the bits after a sync word.
fn read(baud: u32, bits: &[bool], out: &mut Vec<Frame>) -> Next {
    let head = bytes_of(&bits[..LAYOUT.header]);
    let kind_of = |byte: u8| Kind::of(byte & 15, byte >> 4);
    // Speech of UNNE-1B is the one packet of the older kind with a size.
    let (kind, first, len) = match kind_of(head[1]) {
        Some((kind, len)) if usize::from(head[0]) == len => (kind, 1, len),
        _ if head == [37, 0xFC] => (Kind::Speech, 1, 37),
        _ => match kind_of(head[0]) {
            Some((kind, len)) if !satellite(head[0] & 15).is_some_and(|(_, sized)| sized) => {
                (kind, 0, len)
            }
            _ => return Next::Done,
        },
    };
    let all = 8 * (first + len);
    if bits.len() < all {
        return Next::Need(all);
    }
    let mut data = bytes_of(&bits[8 * first..all]);
    if !matches!(kind, Kind::Picture | Kind::Speech | Kind::Pattern) {
        let sum = data.split_off(len - 2);
        if crc(&data).to_be_bytes() != sum[..] {
            return Next::Done;
        }
        scramble(&mut data[1..], true);
    }
    let frame = Frame { baud, kind, data };
    if kind != Kind::Picture || frame.picture().is_some() {
        out.push(frame);
    }
    Next::Done
}

/// Values of 12 bits that lie across words with their lowest byte first.
fn twelves(bytes: &[u8]) -> Vec<u16> {
    let swapped: Vec<u8> = (bytes.chunks_exact(2))
        .flat_map(|two| [two[1], two[0]])
        .collect();
    let nibble = |n: usize| u16::from(swapped[n / 2] >> (4 * (1 - n % 2)) & 15);
    (0..swapped.len() * 2 / 3)
        .map(|n| nibble(3 * n) << 8 | nibble(3 * n + 1) << 4 | nibble(3 * n + 2))
        .collect()
}

/// A value of 12 bits with a sign.
fn signed(value: u16) -> i32 {
    i32::from(value) - if value & 0x800 != 0 { 0x1000 } else { 0 }
}

/// Voltage of the satellite's own converter.
fn adc(value: u16) -> u32 {
    u32::from(value) * 1_400 / 1_000
}

/// The supply of the processor, worked out from its reference of 1.21 V.
fn supply(value: u16) -> u32 {
    (1_210 * 4_096_u32)
        .checked_div(u32::from(value))
        .unwrap_or(0)
}

fn degrees(value: u8) -> String {
    match value {
        255 => "none".to_string(),
        _ => format!("{:.1}", f32::from(value) / 2.0 - 40.0),
    }
}

/// Seconds as days and a time.
fn clock(seconds: u32) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let time = format!("{:02}:{:02}:{:02}", rest / 3_600, rest / 60 % 60, rest % 60);
    match days {
        0 => time,
        1 => format!("1 day {time}"),
        _ => format!("{days} days {time}"),
    }
}

/// Seconds since 1970 as a date and time.
fn date(seconds: u32) -> String {
    let days = i64::from(seconds / 86_400) + 719_468;
    // Years that begin in March, in rounds of 400.
    let (round, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let year = 400 * round + year + next;
    format!(
        "{year:04}-{month:02}-{day:02} {} UTC",
        clock(seconds % 86_400)
    )
}

fn letters(bytes: &[u8]) -> String {
    let plain = bytes.iter().map(|&byte| match byte {
        b' '..=b'~' => char::from(byte),
        0 => ' ',
        _ => '.',
    });
    plain.collect::<String>().trim().to_string()
}

fn row<T: ToString>(names: &[&str], values: impl IntoIterator<Item = T>) -> String {
    let each = names.iter().zip(values);
    let each = each.map(|(name, value)| format!("{name} {}", value.to_string()));
    each.collect::<Vec<_>>().join(", ")
}

/// Panel E is not used.
const PLACES: [&str; 10] = [
    "panel A",
    "panel B",
    "panel C",
    "panel D",
    "panel E",
    "power board",
    "transmitter",
    "transmitter 2",
    "receiver",
    "processor",
];

fn places(values: &[u8]) -> String {
    let each = PLACES.iter().zip(values).enumerate();
    let used = each.filter(|(n, _)| *n != 4);
    let each = used.map(|(_, (place, &value))| format!("{place} {}", degrees(value)));
    each.collect::<Vec<_>>().join(", ")
}

impl Frame {
    #[must_use]
    pub fn satellite(&self) -> &'static str {
        satellite(self.data[0] & 15).map_or("unknown", |(name, _)| name)
    }

    fn half(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.data[at], self.data[at + 1]])
    }

    fn word(&self, at: usize) -> u32 {
        let bytes = [0, 1, 2, 3].map(|n| self.data[at + n]);
        u32::from_le_bytes(bytes)
    }

    #[must_use]
    pub fn title(&self) -> String {
        let more = match self.kind {
            Kind::Picture | Kind::Speech => format!(" {}", self.number()),
            Kind::Pattern
            | Kind::Board
            | Kind::Deployment
            | Kind::ExtendedPower
            | Kind::Ephemeris => String::new(),
            Kind::Lofith => format!(" | clock {}", clock(self.word(2))),
            _ => format!(" | clock {}", clock(self.word(1))),
        };
        format!(
            "{} | {}{more} | {} baud",
            self.satellite(),
            self.kind.name(),
            self.baud
        )
    }

    /// Of a part of a picture or of speech.
    fn number(&self) -> u16 {
        match self.kind {
            Kind::Picture => u16::from_be_bytes([self.data[2], self.data[3]]),
            _ => u16::from(self.data[1]),
        }
    }

    /// The part of a picture, with the satellite in place of a callsign.
    #[must_use]
    pub fn picture(&self) -> Option<ssdv::Packet> {
        if self.kind != Kind::Picture {
            return None;
        }
        // The packet's own beginning is in the place of the callsign.
        let mut bytes = vec![0x66];
        bytes.extend(SYNC.to_be_bytes());
        bytes.push(251);
        bytes.extend(&self.data);
        let mut packet = ssdv::packets(&bytes).pop()?;
        packet.call = self.satellite().to_string();
        Some(packet)
    }

    /// What the packet says, one subject to a line.
    #[must_use]
    pub fn text(&self) -> String {
        let data = &self.data;
        let lines = match self.kind {
            Kind::Power => self.power(),
            Kind::Temperatures => vec![format!("Temperatures in °C: {}", places(&data[5..15]))],
            Kind::Status => self.status(),
            Kind::PowerRanges => self.power_ranges(),
            Kind::TemperatureRanges => vec![
                format!("Least in °C: {}", places(&data[5..15])),
                format!("Most in °C: {}", places(&data[15..25])),
            ],
            Kind::Deployment => vec![
                format!(
                    "Battery: open {} mV, drop {} mV, resistance {} mΩ",
                    self.half(1),
                    self.half(3),
                    self.half(9)
                ),
                format!(
                    "Burning: {} mA, at most {} mA, for {} s",
                    self.half(5),
                    self.half(7),
                    self.half(21)
                ),
            ],
            Kind::ExtendedPower => self.extended_power(),
            Kind::Ephemeris => self.ephemeris(),
            Kind::Series => self.series(),
            Kind::Story => vec![
                format!("Message {}", data[5]),
                letters(&data[6..data.len().min(99)]),
            ],
            Kind::Board => (0..5)
                .map(|n| {
                    let call = letters(&data[1 + 6 * n..7 + 6 * n]);
                    let text = letters(&data[31 + 7 * n..38 + 7 * n]);
                    let speech = data[66 + n];
                    format!("{}: {call} {text}, {speech} packets of speech", n + 1)
                })
                .collect(),
            Kind::Lofith => self.lofith(),
            Kind::Picture => return self.picture_line(),
            Kind::Speech => {
                vec![
                    "Codec 2 speech. It is not played, because no description says at which rate."
                        .to_string(),
                ]
            }
            Kind::Sun | Kind::Experiment | Kind::Pattern => {
                let hex: Vec<String> = data[1..].iter().map(|b| format!("{b:02x}")).collect();
                hex.chunks(16).map(|line| line.join(" ")).collect()
            }
        };
        lines.join("\n")
    }

    fn picture_line(&self) -> String {
        let repaired = self.picture().map_or(0, |packet| packet.repaired);
        format!("Picture {}, {repaired} bytes repaired", self.data[1])
    }

    fn power(&self) -> Vec<String> {
        let data = &self.data;
        let tight = twelves(&data[11..17]);
        let bus3 = self.half(17);
        // The current of the battery has 16 bits across two words.
        let battery = u16::from(data[19]) << 8 | u16::from(data[22]);
        let cpu = u16::from(data[21]) << 4 | u16::from(data[24] >> 4);
        let load = u16::from(data[24] & 15) << 8 | u16::from(data[23]);
        let battery2 = (bus3 & 15) << 8 | u16::from(data[20]);
        let watts = [5, 6, 7, 8].map(|at| 2 * u16::from(data[at]));
        vec![
            format!(
                "Panels in mW, most of the last 3 minutes: {}. Now {} together",
                row(&["A", "B", "C", "D"], watts),
                2 * u32::from(self.half(9))
            ),
            format!(
                "Supply in mV: bus {}, {}, {}, battery {}, {}, processor {}",
                adc(tight[0]),
                4 * u32::from(tight[3]),
                4 * u32::from(bus3 >> 4),
                adc(tight[1]),
                4 * u32::from(battery2),
                supply(tight[2])
            ),
            format!(
                "Current in mA: battery {} ({}), processor {}, payload {}",
                signed(battery & 0xfff),
                if signed(battery & 0xfff) < 0 {
                    "charging"
                } else {
                    "giving"
                },
                signed(cpu).abs(),
                signed(load)
            ),
            format!(
                "Receiver, in steps of half a dB: strongest {}, noise {}, last command {}, its noise {}",
                data[25], data[26], data[27], data[28]
            ),
        ]
    }

    fn status(&self) -> Vec<String> {
        let data = &self.data;
        let sized = data.len() > 30;
        let after = if sized { 17 } else { 16 };
        let reset = [
            "unknown",
            "low power",
            "window watchdog",
            "watchdog",
            "software",
            "power on",
            "reset pin",
            "brownout",
        ];
        let battery = [
            "full",
            "high",
            "charged",
            "low",
            "very low",
            "extremely low",
            "damaged",
        ];
        let name = |names: &[&'static str], n: u8| {
            names.get(usize::from(n)).copied().unwrap_or("not known")
        };
        let relay = match (data[15] & 15, data[0] & 15) {
            (0, _) => "off",
            (1, 5) => "USB to FM",
            (1, _) => "FM",
            (2, _) => "data",
            _ => "not known",
        };
        let mut lines = vec![
            format!("Running for {}", clock(self.word(5))),
            format!(
                "Battery {}, relay {relay}, last reset: {}",
                name(&battery, data[15] >> 4),
                name(&reset, data[14] & 15)
            ),
            format!(
                "Counts: {} starts, {} of the payload, {} of them failed, {} of the relay, {} tries to unfold the antenna",
                self.half(9), data[11], data[14] >> 4, data[13], data[12]
            ),
            format!(
                "Faults: {} tasks not run, {} errors of the memory",
                data[after],
                data[after + 2]
            ),
        ];
        if sized {
            let names = ["receiving", "telemetry", "relay", "high power", "low power"];
            lines.push(format!(
                "Share of the time in %: {}",
                row(&names, &data[28..33])
            ));
        }
        lines
    }

    fn power_ranges(&self) -> Vec<String> {
        let data = &self.data;
        let side = |at: usize, name: &str, most: bool| {
            // Three values of 12 bits, across two words and a byte.
            let (first, second) = (self.half(at), self.half(at + 2));
            let battery = (first & 15) << 8 | second >> 8;
            let cpu = (second & 0xff) << 4 | u16::from(data[at + 4] >> 4);
            let coarse = |n: usize| 64 * u32::from(data[at + 5 + n]);
            let current = i32::from(data[at + 8]);
            format!(
                "{name}: bus {}, {}, {} mV, battery {}, {} mV, processor {} mV, battery {} mA, processor {} mA, payload {} mA",
                adc(first >> 4),
                coarse(0),
                coarse(1),
                adc(battery),
                coarse(2),
                supply(cpu),
                if most { current } else { -current },
                i32::from(data[at + 9] as i8),
                u32::from(data[at + 10]) * if most { 4 } else { 1 },
            )
        };
        let names = [
            "receiving, charging",
            "receiving, not charging",
            "low power, charging",
            "low power, not charging",
            "high power, charging",
            "high power, not charging",
        ];
        vec![
            side(5, "Least", false),
            side(16, "Most", true),
            format!("Last battery current in mA: {}", row(&names, &data[27..33])),
        ]
    }

    fn extended_power(&self) -> Vec<String> {
        let names = [
            "Panel A",
            "Panel B",
            "Panel C",
            "Panel D",
            "Sun",
            "Battery",
            "Battery +",
            "Battery -",
            "Processor",
            "Payload",
        ];
        let each = names.iter().enumerate().map(|(n, name)| {
            let v = |k: usize| self.half(1 + 12 * n + 2 * k) as i16;
            format!(
                "{name}: {} mV, {} mA, {} mW on average, at most {} mV, {} mA, {} mW",
                v(0),
                v(1),
                v(2),
                v(3),
                v(4),
                v(5)
            )
        });
        each.collect()
    }

    fn ephemeris(&self) -> Vec<String> {
        let half = |at: usize| u16::from_be_bytes([self.data[at], self.data[at + 1]]);
        vec![
            format!("Time on board: {}", date(self.word(1).swap_bytes())),
            format!(
                "Place: latitude {}°, longitude {}°, height {} km",
                half(55) as i16,
                half(57) as i16,
                half(59)
            ),
        ]
    }

    fn series(&self) -> Vec<String> {
        let data = &self.data;
        let panel = if data[0] & 15 == 5 { "C" } else { "A" };
        let (what, kind) = match data[5] {
            0 => ("Strongest signal, in steps of half a dB".to_string(), 0),
            1 => ("Noise, in steps of half a dB".to_string(), 0),
            2 => ("Battery in mV".to_string(), 1),
            3 => ("Processor in °C".to_string(), 2),
            4 => (format!("Panel {panel} in °C"), 2),
            5 => ("Mean of the panels in °C".to_string(), 2),
            other => (format!("Value {other}"), 0),
        };
        let values: Vec<String> = data[6..36]
            .iter()
            .map(|&value| match kind {
                1 => adc(u16::from(value) << 4).to_string(),
                2 => degrees(value),
                _ => value.to_string(),
            })
            .collect();
        vec![
            format!("{what}, every 3 minutes, oldest first"),
            values.join(", "),
        ]
    }

    fn lofith(&self) -> Vec<String> {
        let data = &self.data;
        let names = ["strained gauge", "other gauge", "supply", "payload"];
        let values = [7, 9, 11, 13].map(|at| self.half(at) as i16);
        vec![
            format!("Sample {} of {}", data[6], data[1]),
            format!("Values as sent: {}", row(&names, values)),
            format!("Radiation counters: {}, {}", self.half(17), self.half(19)),
        ]
    }
}

/// Reads packets at every speed.
#[derive(Clone, Debug, Default)]
pub struct HadesReceiver {
    rate: Option<SampleRate>,
    ears: Vec<Ear>,
}

impl HadesReceiver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.rate = None;
        self.ears.clear();
    }

    /// Read `samples`. A change of rate starts over.
    ///
    /// # Errors
    ///
    /// [`ModeError::Invalid`] when the rate is too low for every speed.
    pub fn push(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<Frame>,
    ) -> Result<(), ModeError> {
        if self.rate != Some(rate) {
            let bauds = BAUDS.into_iter().filter(|baud| rate.hz() >= 2 * baud);
            let hz = f64::from(rate.hz());
            let ears: Vec<Ear> = bauds.map(|baud| Ear::new(baud, hz, LAYOUT)).collect();
            if ears.is_empty() {
                return Err(ModeError::Invalid("the sample rate is too low for HADES"));
            }
            self.ears = ears;
            self.rate = Some(rate);
        }
        for sample in samples {
            let sample = if sample.is_finite() { *sample } else { 0.0 };
            for ear in &mut self.ears {
                ear.push(sample, &mut |baud, bits| read(baud, bits, out));
            }
        }
        Ok(())
    }
}

/// [`HadesReceiver`] for the registry.
#[derive(Clone, Debug, Default)]
pub struct HadesDecoder(HadesReceiver);

impl ModeDecoder for HadesDecoder {
    fn info(&self) -> ModeInfo {
        crate::mode("hades").expect("a catalog row")
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn push_samples(
        &mut self,
        samples: &[f32],
        rate: SampleRate,
        out: &mut Vec<DecodeEvent>,
    ) -> Result<(), ModeError> {
        let mut frames = Vec::new();
        self.0.push(samples, rate, &mut frames)?;
        out.extend(frames.into_iter().map(|frame| DecodeEvent {
            mode_id: "hades".to_string(),
            text: format!("{}\n{}\n", frame.title(), frame.text()),
            snr_db: None,
            offset_hz: None,
        }));
        Ok(())
    }
}

/// Encoder for test signals. No part of the program that keys a radio offers
/// it.
#[derive(Clone, Copy, Debug)]
pub struct HadesEncoder {
    pub baud: u32,
}

impl Default for HadesEncoder {
    fn default() -> Self {
        Self { baud: 800 }
    }
}

impl HadesEncoder {
    /// One packet with `data`, which begins with its type and address and has
    /// no checksum.
    ///
    /// # Errors
    ///
    /// No satellite sends such a packet, or `rate` is too low for the speed.
    pub fn frame(
        &self,
        data: &[u8],
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        let first = data.first().copied().unwrap_or(0);
        let kind = Kind::of(first & 15, first >> 4);
        let bare = |kind| matches!(kind, Kind::Picture | Kind::Speech | Kind::Pattern);
        let sum = |kind| if bare(kind) { 0 } else { 2 };
        let Some((kind, len)) = kind.filter(|&(kind, len)| data.len() + sum(kind) == len) else {
            return Err(ModeError::Invalid("no satellite sends such a packet"));
        };
        if rate.hz() < 2 * self.baud {
            return Err(ModeError::Invalid("the sample rate is too low for HADES"));
        }
        let mut bytes = vec![0xAA; 16];
        bytes.extend(SYNC.to_be_bytes());
        if satellite(first & 15).is_some_and(|(_, sized)| sized) {
            bytes.push(len as u8);
        }
        let mut data = data.to_vec();
        if !bare(kind) {
            scramble(&mut data[1..], false);
            data.extend(crc(&data).to_be_bytes());
        }
        bytes.extend(data);
        bytes.push(0xAA);
        let bits: Vec<bool> = (bytes.iter())
            .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 0))
            .collect();
        let hz = f64::from(rate.hz());
        out.extend(shape(&bits, f64::from(self.baud), hz, true).map(|level| 0.5 * level as f32));
        Ok(())
    }

    /// `text` as a message of HADES-L.
    #[must_use]
    pub fn message(text: &str) -> Vec<u8> {
        let mut data = vec![0xF5, 60, 0, 0, 0, 1];
        data.extend(text.bytes().take(93));
        data.resize(99, b' ');
        data
    }
}

impl ModeEncoder for HadesEncoder {
    fn info(&self) -> ModeInfo {
        crate::mode("hades").expect("a catalog row")
    }

    /// The beginning of `text` as one message.
    fn encode(
        &mut self,
        text: &str,
        rate: SampleRate,
        out: &mut Vec<f32>,
    ) -> Result<(), ModeError> {
        self.frame(&Self::message(text), rate, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).unwrap() as u8).collect();
        digits.chunks(2).map(|two| two[0] << 4 | two[1]).collect()
    }

    /// `hex` as it was on the air after the sync word.
    fn on_air(hex: &str) -> Frame {
        let bytes = bytes(hex);
        let bits: Vec<bool> = (bytes.iter())
            .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 1))
            .collect();
        let mut out = Vec::new();
        let Next::Need(need) = read(800, &bits[..16], &mut out) else {
            panic!("no such packet");
        };
        assert_eq!(need, bits.len());
        read(800, &bits, &mut out);
        out.pop().expect("a frame")
    }

    #[test]
    fn the_examples_of_the_description_come_out() {
        let mut text = b"GENESIS-Genesis\0".to_vec();
        scramble(&mut text, false);
        assert_eq!(text, bytes("C7434C274B1713D76B05AAD1899747C8"));
        scramble(&mut text, true);
        assert_eq!(text, b"GENESIS-Genesis\0");
        assert_eq!(crc(b"EASAT-2"), 0x7D58);
    }

    /// Packets of HADES-L from a pass on 2026-10-04.
    #[test]
    fn packets_from_the_air_are_read() {
        let status = on_air(
            "29358b4738b0891132c2c936155b302766a50fe57e6cb4a7fd3571eb88b098527cc0ddde5e20926f2eb9",
        );
        assert_eq!(
            status.title(),
            "HADES-L | status | clock 1 day 17:10:35 | 800 baud"
        );
        assert!(status
            .text()
            .starts_with("Running for 1 day 17:10:35\nBattery full"));
        let series = on_air(
            "26e5db4572ba80610e378080cfac9ff81ba4569fafb4f19a23cd9db513b1b64870f3fe6a7dbb0f",
        );
        assert!(
            series.text().starts_with("Battery in mV"),
            "{}",
            series.text()
        );
        let lofith = on_air("177500b3fed8c09231032151f51553ef6686706aaca04c7a");
        assert_eq!(lofith.kind, Kind::Lofith);
        assert!(
            lofith.text().starts_with("Sample 14 of 128"),
            "{}",
            lofith.text()
        );
    }

    #[test]
    fn a_wrong_bit_is_not_let_through() {
        let good = "177500b3fed8c09231032151f51553ef6686706aaca04c7a";
        let bytes = bytes(good);
        let mut bits: Vec<bool> = (bytes.iter())
            .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 1))
            .collect();
        bits[60] = !bits[60];
        let mut out = Vec::new();
        read(800, &bits, &mut out);
        assert_eq!(out, []);
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(date(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(date(951_782_399), "2000-02-28 23:59:59 UTC");
        assert_eq!(date(951_782_400), "2000-02-29 00:00:00 UTC");
        assert_eq!(date(1_798_675_200), "2026-12-31 00:00:00 UTC");
    }
}
